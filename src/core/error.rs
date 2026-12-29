use crate::i18n::Tr;

#[derive(Debug)]
pub enum Error {
    Windows(windows::core::Error),
    Io(std::io::Error),
    /// La taille reçue ne correspond pas à celle annoncée par le smartphone.
    Size { expected: u64, got: u64 },
    /// Copié, mais le smartphone n'annonce pas de taille : rien n'y est supprimé.
    Unverified,
    /// Copié, mais la suppression ou le déplacement sur le smartphone a échoué.
    AfterCopy(Box<Error>),
    /// Le dossier source choisi n'existe pas sur le smartphone.
    SourceNotFound,
    Cancelled,
}

pub type Result<T> = std::result::Result<T, Error>;

impl From<windows::core::Error> for Error {
    fn from(e: windows::core::Error) -> Self {
        Self::Windows(e)
    }
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}

impl Error {
    pub fn text(&self, tr: &Tr) -> String {
        match self {
            Self::Windows(e) => e.to_string(),
            Self::Io(e) => e.to_string(),
            Self::Size { expected, got } => tr.fmt(
                "err_size",
                &[("expected", &tr.number(*expected)), ("got", &tr.number(*got))],
            ),
            Self::Unverified => tr.get("err_unverified").into(),
            Self::AfterCopy(e) => tr.fmt("err_after_copy", &[("error", &e.text(tr))]),
            Self::SourceNotFound => tr.get("err_source").into(),
            Self::Cancelled => tr.get("err_cancelled").into(),
        }
    }

    pub fn is_disk_full(&self) -> bool {
        matches!(self, Self::Io(e) if e.kind() == std::io::ErrorKind::StorageFull)
    }
}
