//! Copie vers le PC, puis suppression ou déplacement sur le smartphone.
//!
//! Un original n'est touché qu'une fois sa copie écrite sur le disque et sa
//! taille vérifiée.

use super::date::{Day, ole_to_system_time};
use super::device::{COPIED, DCIM, Folder, MediaFile, Phone};
use super::error::{Error, Result};
use crate::i18n::Tr;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, ERROR_FILE_EXISTS};
use windows::Win32::Storage::FileSystem::{MOVE_FILE_FLAGS, MoveFileExW};
use windows::Win32::System::Power::{ES_CONTINUOUS, ES_SYSTEM_REQUIRED, SetThreadExecutionState};
use windows::core::HSTRING;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Action {
    #[default]
    Delete,
    Keep,
    MoveToCopied,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Layout {
    #[default]
    Flat,
    Year,
    YearMonth,
}

pub struct Job {
    pub files: Vec<MediaFile>,
    pub source: Folder,
    pub destination: PathBuf,
    pub action: Action,
    pub layout: Layout,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Progress {
    pub files_done: usize,
    pub files_total: usize,
    pub bytes_done: u64,
    pub bytes_total: u64,
}

#[derive(Default)]
pub struct Report {
    pub copied: usize,
    /// Fichiers déjà présents à l'identique dans la destination.
    pub identical: usize,
    pub failed: Vec<(String, Error)>,
    pub cancelled: bool,
    /// Arrêt anticipé : disque plein ou smartphone débranché.
    pub aborted: bool,
}

enum Outcome {
    Copied,
    Identical,
}

/// Empêche la mise en veille du PC pendant la copie.
struct KeepAwake;

impl KeepAwake {
    fn new() -> Self {
        unsafe { SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED) };
        Self
    }
}

impl Drop for KeepAwake {
    fn drop(&mut self) {
        unsafe { SetThreadExecutionState(ES_CONTINUOUS) };
    }
}

/// Fichier temporaire, effacé s'il n'a pas été renommé.
struct Partial(PathBuf);

impl Drop for Partial {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

pub fn run(
    phone: &Phone,
    job: &Job,
    cancel: &AtomicBool,
    on_progress: &mut dyn FnMut(Progress),
) -> Report {
    let _awake = KeepAwake::new();
    let mut report = Report::default();
    let mut progress = Progress {
        files_total: job.files.len(),
        bytes_total: job.files.iter().filter_map(|f| f.size).sum(),
        ..Default::default()
    };
    on_progress(progress);

    let copied_folder = match job.action {
        Action::MoveToCopied => match phone.copied_folder(&job.source) {
            Ok(id) => id,
            Err(e) => {
                report.failed.push((format!("{DCIM}/{COPIED}"), e));
                report.aborted = true;
                return report;
            }
        },
        _ => String::new(),
    };

    for file in &job.files {
        let start = progress.bytes_done;
        let result = copy_one(phone, job, file, cancel, &mut |bytes| {
            progress.bytes_done = start + bytes;
            on_progress(progress);
        });
        let result = result.and_then(|outcome| {
            let after = match job.action {
                Action::Keep => Ok(()),
                _ if file.size.is_none() => return Err(Error::Unverified),
                Action::Delete => phone.delete(file),
                Action::MoveToCopied => phone.move_to(file, &copied_folder),
            };
            after.map(|()| outcome).map_err(|e| Error::AfterCopy(Box::new(e)))
        });
        match result {
            Ok(Outcome::Copied) => report.copied += 1,
            Ok(Outcome::Identical) => report.identical += 1,
            Err(Error::Cancelled) => {
                report.cancelled = true;
                return report;
            }
            Err(e) => {
                let stop = e.is_disk_full() || !phone.is_ready();
                report.failed.push((file.name.clone(), e));
                if stop {
                    report.aborted = true;
                    return report;
                }
            }
        }
        progress.files_done += 1;
        if let Some(size) = file.size {
            progress.bytes_done = start + size;
        }
        on_progress(progress);
    }
    report
}

fn copy_one(
    phone: &Phone,
    job: &Job,
    file: &MediaFile,
    cancel: &AtomicBool,
    on_bytes: &mut dyn FnMut(u64),
) -> Result<Outcome> {
    if cancel.load(Ordering::Relaxed) {
        return Err(Error::Cancelled);
    }
    let folder = target_folder(&job.destination, job.layout, file.day);
    fs::create_dir_all(&folder)?;
    let partial = Partial(folder.join(format!(".dcimcopy-{}.part", std::process::id())));
    let size = download(phone, file, &partial.0, cancel, on_bytes)?;

    let name = safe_name(&file.name);
    for n in 1.. {
        let target = folder.join(numbered(&name, n));
        match rename_new(&partial.0, &target) {
            Ok(()) => return Ok(Outcome::Copied),
            Err(_) if target.exists() => {
                if target.is_file() && same_content(&partial.0, &target, size)? {
                    return Ok(Outcome::Identical);
                }
            }
            Err(e) => return Err(e.into()),
        }
    }
    unreachable!()
}

fn download(
    phone: &Phone,
    file: &MediaFile,
    path: &Path,
    cancel: &AtomicBool,
    on_bytes: &mut dyn FnMut(u64),
) -> Result<u64> {
    let (stream, block) = phone.read(file)?;
    let mut out = File::create(path)?;
    let mut buf = vec![0u8; block];
    let mut total = 0u64;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(Error::Cancelled);
        }
        let mut read = 0u32;
        unsafe { stream.Read(buf.as_mut_ptr() as _, buf.len() as u32, Some(&mut read)) }.ok()?;
        if read == 0 {
            break;
        }
        out.write_all(&buf[..read as usize])?;
        total += u64::from(read);
        on_bytes(total);
    }
    if let Some(expected) = file.size.filter(|&s| s != total) {
        return Err(Error::Size { expected, got: total });
    }
    if let Some(time) = file.modified.and_then(ole_to_system_time) {
        let _ = out.set_modified(time);
    }
    out.sync_all()?;
    Ok(total)
}

/// Renomme sans jamais écraser un fichier existant.
fn rename_new(from: &Path, to: &Path) -> std::io::Result<()> {
    let result = unsafe {
        MoveFileExW(&HSTRING::from(from), &HSTRING::from(to), MOVE_FILE_FLAGS(0))
    };
    result.map_err(|e| {
        if e.code() == ERROR_ALREADY_EXISTS.to_hresult() || e.code() == ERROR_FILE_EXISTS.to_hresult() {
            std::io::ErrorKind::AlreadyExists.into()
        } else {
            e.into()
        }
    })
}

fn target_folder(root: &Path, layout: Layout, day: Day) -> PathBuf {
    if day == Day::UNKNOWN {
        return root.to_owned();
    }
    match layout {
        Layout::Flat => root.to_owned(),
        Layout::Year => root.join(day.year.to_string()),
        Layout::YearMonth => {
            root.join(day.year.to_string()).join(format!("{}-{:02}", day.year, day.month))
        }
    }
}

fn numbered(name: &str, n: usize) -> String {
    if n == 1 {
        return name.to_owned();
    }
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => format!("{stem} ({n}).{ext}"),
        _ => format!("{name} ({n})"),
    }
}

/// Rend un nom Android acceptable pour Windows.
fn safe_name(name: &str) -> String {
    let clean: String = name
        .chars()
        .map(|c| if c.is_control() || "<>:\"/\\|?*".contains(c) { '_' } else { c })
        .collect();
    let clean = clean.trim_end_matches(['.', ' ']);
    let stem = clean.split('.').next().unwrap_or("").trim_end().to_ascii_uppercase();
    let numbered_port = stem.len() == 4
        && (stem.starts_with("COM") || stem.starts_with("LPT"))
        && stem.ends_with(|c: char| c.is_ascii_digit());
    if clean.is_empty() || numbered_port || matches!(&*stem, "CON" | "PRN" | "AUX" | "NUL") {
        format!("_{clean}")
    } else {
        clean.to_owned()
    }
}

fn same_content(a: &Path, b: &Path, size: u64) -> std::io::Result<bool> {
    if fs::metadata(b)?.len() != size {
        return Ok(false);
    }
    const BLOCK: u64 = 1 << 20;
    let (mut fa, mut fb) = (File::open(a)?, File::open(b)?);
    let (mut ba, mut bb) = (Vec::new(), Vec::new());
    loop {
        ba.clear();
        bb.clear();
        (&mut fa).take(BLOCK).read_to_end(&mut ba)?;
        (&mut fb).take(BLOCK).read_to_end(&mut bb)?;
        if ba != bb {
            return Ok(false);
        }
        if ba.is_empty() {
            return Ok(true);
        }
    }
}

/// Bilan en une ligne.
pub fn report_text(tr: &Tr, report: &Report) -> String {
    let key = if report.cancelled {
        "done_cancelled"
    } else if report.aborted {
        "done_aborted"
    } else {
        "done_ok"
    };
    let number = |n: usize| tr.number(n as u64);
    tr.fmt(
        key,
        &[
            ("copied", &number(report.copied)),
            ("identical", &number(report.identical)),
            ("failed", &number(report.failed.len())),
        ],
    )
}

/// Liste des échecs, limitée à `max` lignes.
pub fn failures_text(tr: &Tr, failed: &[(String, Error)], max: usize) -> String {
    let mut text = format!("{}\n", tr.get("err_title"));
    for (name, error) in failed.iter().take(max) {
        text += &format!("\n{name} : {}", error.text(tr));
    }
    if failed.len() > max {
        text += &format!("\n{}", tr.fmt("err_more", &[("n", &tr.number((failed.len() - max) as u64))]));
    }
    text
}
