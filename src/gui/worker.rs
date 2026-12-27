//! Thread dialoguant avec le smartphone, pour ne jamais bloquer la fenêtre.

use crate::core::copy::{self, Action, Job, Layout, Progress, Report};
use crate::core::device::{self, MediaFile, Phone, Probe};
use crate::core::error::Error;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

/// Étape bloquante de la connexion ; l'ordre est celui de la barre d'étapes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Phone,
    Storage,
    Dcim,
}

pub enum Event {
    Waiting(Stage),
    Ready { folders: Vec<String>, default: usize },
    Scanning { generation: u64, count: usize },
    Scanned { generation: u64, result: Result<Vec<MediaFile>, Error> },
    Progress(Progress),
    Done(Report),
}

pub enum Command {
    Scan { generation: u64, folder: usize },
    Copy {
        files: Vec<MediaFile>,
        folder: usize,
        destination: PathBuf,
        action: Action,
        layout: Layout,
    },
}

#[derive(Default)]
pub struct Shared {
    /// Numéro de la dernière lecture demandée ; les précédentes s'arrêtent.
    pub generation: AtomicU64,
    pub cancel: AtomicBool,
}

pub fn spawn(commands: Receiver<Command>, shared: Arc<Shared>, send: impl Fn(Event) + Send + 'static) {
    std::thread::spawn(move || {
        if device::init_com().is_ok() {
            while let Some(phone) = connect(&commands, &send) {
                send(Event::Ready {
                    folders: phone.folders.iter().map(|f| f.label.clone()).collect(),
                    default: phone.default_folder(),
                });
                if !serve(&phone, &commands, &shared, &send) {
                    break;
                }
            }
        }
    });
}

/// Attend un smartphone prêt ; `None` quand la fenêtre est fermée.
fn connect(commands: &Receiver<Command>, send: &impl Fn(Event)) -> Option<Phone> {
    loop {
        send(Event::Waiting(match device::probe() {
            Ok(Probe::Ready(phone)) => {
                while let Ok(command) = commands.try_recv() {
                    discard(command, send);
                }
                return Some(phone);
            }
            Ok(Probe::NoDcim) => Stage::Dcim,
            Ok(Probe::NoStorage) => Stage::Storage,
            Ok(Probe::NoDevice) | Err(_) => Stage::Phone,
        }));
        match commands.recv_timeout(Duration::from_secs(1)) {
            Ok(command) => discard(command, send),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return None,
        }
    }
}

/// Écarte une commande visant un smartphone débranché entre-temps.
fn discard(command: Command, send: &impl Fn(Event)) {
    if let Command::Copy { .. } = command {
        send(Event::Done(Report { aborted: true, ..Default::default() }));
    }
}

/// Exécute les commandes ; renvoie `false` quand la fenêtre est fermée.
fn serve(phone: &Phone, commands: &Receiver<Command>, shared: &Shared, send: &impl Fn(Event)) -> bool {
    loop {
        match commands.recv_timeout(Duration::from_secs(2)) {
            Ok(Command::Scan { generation, folder }) => {
                let result = phone.list(&phone.folders[folder], |count| {
                    send(Event::Scanning { generation, count });
                    shared.generation.load(Ordering::Relaxed) == generation
                });
                send(Event::Scanned { generation, result });
            }
            Ok(Command::Copy { files, folder, destination, action, layout }) => {
                let source = phone.folders[folder].clone();
                let job = Job { files, source, destination, action, layout };
                let mut last: Option<Instant> = None;
                let report = copy::run(phone, &job, &shared.cancel, &mut |p| {
                    let finished = p.files_done == p.files_total;
                    if finished || last.is_none_or(|t| t.elapsed() > Duration::from_millis(100)) {
                        last = Some(Instant::now());
                        send(Event::Progress(p));
                    }
                });
                send(Event::Done(report));
            }
            Err(RecvTimeoutError::Timeout) if !phone.is_ready() => return true,
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return false,
        }
    }
}
