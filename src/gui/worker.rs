//! Thread dialoguant avec le smartphone, pour ne jamais bloquer la fenêtre.

use crate::core::copy::{self, Action, Job, Layout, Progress, Report};
use crate::core::device::{self, Folder, MediaFile, Phone, Probe};
use crate::core::error::{Error, Result};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// Certains smartphones coupent puis rétablissent la connexion USB quand le
/// transfert de fichiers est activé. Une étape validée n'est donc annoncée
/// comme perdue qu'après ce délai.
const GRACE: Duration = Duration::from_secs(8);
/// Le smartphone doit encore répondre après ce délai pour être jugé prêt.
const SETTLE: Duration = Duration::from_secs(1);

/// Étape bloquante de la connexion ; l'ordre est celui de la barre d'étapes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Phone,
    Storage,
    Dcim,
}

/// Rang suivant les étapes ci-dessus : le smartphone est prêt.
const READY: usize = 3;

/// Dossier source : chemin depuis le stockage, ou `None` pour celui par défaut.
pub type Source = Option<Vec<String>>;

pub enum Event {
    Waiting(Stage),
    /// Smartphone prêt : son identifiant Windows et le nom du dossier par défaut.
    Ready { phone: String, source: String },
    /// Le smartphone ne répond plus ; une reconnexion est tentée.
    Lost,
    Scanning { generation: u64, count: usize },
    Scanned { generation: u64, result: Result<Vec<MediaFile>> },
    Progress(Progress),
    Done(Report),
}

pub enum Command {
    Scan { generation: u64, source: Source },
    Copy {
        files: Vec<MediaFile>,
        source: Source,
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
    /// Instant où le smartphone a été jugé prêt ; `None` pendant la connexion.
    pub ready: Mutex<Option<Instant>>,
}

pub fn spawn(commands: Receiver<Command>, shared: Arc<Shared>, send: impl Fn(Event) + Send + 'static) {
    std::thread::spawn(move || {
        if device::init_com().is_err() {
            return;
        }
        let mut rank = 0;
        while let Some((phone, folder)) = connect(&commands, &send, &mut rank) {
            set_ready(&shared, Some(Instant::now()));
            send(Event::Ready { phone: phone.id().to_owned(), source: folder.label.clone() });
            if !serve(&phone, &folder, &commands, &shared, &send) {
                break;
            }
            set_ready(&shared, None);
            send(Event::Lost);
        }
    });
}

/// Attend un smartphone prêt et stable ; `None` quand la fenêtre est fermée.
/// `rank` est la dernière étape annoncée à la fenêtre.
fn connect(
    commands: &Receiver<Command>,
    send: &impl Fn(Event),
    rank: &mut usize,
) -> Option<(Phone, Folder)> {
    let mut behind: Option<Instant> = None;
    loop {
        let stage = match device::probe() {
            Ok(Probe::Ready(phone, folder)) => {
                std::thread::sleep(SETTLE);
                if phone.is_ready() {
                    *rank = READY;
                    while let Ok(command) = commands.try_recv() {
                        discard(command, send);
                    }
                    return Some((phone, folder));
                }
                None // reconnexion en cours : l'affichage ne change pas
            }
            Ok(Probe::NoDcim) => Some(Stage::Dcim),
            Ok(Probe::NoStorage) => Some(Stage::Storage),
            Ok(Probe::NoDevice) | Err(_) => Some(Stage::Phone),
        };
        if let Some(stage) = stage {
            let reached = stage as usize;
            if reached >= *rank || behind.get_or_insert_with(Instant::now).elapsed() > GRACE {
                *rank = reached;
                behind = None;
                send(Event::Waiting(stage));
            }
        }
        match commands.recv_timeout(Duration::from_secs(1)) {
            Ok(command) => discard(command, send),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return None,
        }
    }
}

fn set_ready(shared: &Shared, ready: Option<Instant>) {
    *shared.ready.lock().unwrap_or_else(PoisonError::into_inner) = ready;
}

/// Écarte une commande visant un smartphone débranché entre-temps.
fn discard(command: Command, send: &impl Fn(Event)) {
    if let Command::Copy { .. } = command {
        send(Event::Done(Report { aborted: true, ..Default::default() }));
    }
}

/// Vrai si le smartphone ne répond plus, un raté isolé étant toléré.
fn is_lost(phone: &Phone) -> bool {
    if phone.is_ready() {
        return false;
    }
    std::thread::sleep(Duration::from_millis(500));
    !phone.is_ready()
}

/// Exécute les commandes ; renvoie `false` quand la fenêtre est fermée et
/// `true` quand le smartphone ne répond plus.
fn serve(
    phone: &Phone,
    default: &Folder,
    commands: &Receiver<Command>,
    shared: &Shared,
    send: &impl Fn(Event),
) -> bool {
    let resolve = |source: &Source| match source {
        Some(path) => phone.resolve(path),
        None => Ok(default.clone()),
    };
    loop {
        match commands.recv_timeout(Duration::from_secs(2)) {
            Ok(Command::Scan { generation, source }) => {
                let result = resolve(&source).and_then(|folder| {
                    phone.list(&folder, |count| {
                        send(Event::Scanning { generation, count });
                        shared.generation.load(Ordering::Relaxed) == generation
                    })
                });
                let failed = matches!(&result, Err(e) if !matches!(e, Error::Cancelled));
                if failed && is_lost(phone) {
                    return true;
                }
                send(Event::Scanned { generation, result });
            }
            Ok(Command::Copy { files, source, destination, action, layout }) => {
                let source = match resolve(&source) {
                    Ok(folder) => folder,
                    Err(e) => {
                        let failed = vec![(source.unwrap_or_default().join("\\"), e)];
                        send(Event::Done(Report { failed, aborted: true, ..Default::default() }));
                        continue;
                    }
                };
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
            Err(RecvTimeoutError::Timeout) if is_lost(phone) => return true,
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return false,
        }
    }
}
