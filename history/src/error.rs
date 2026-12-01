//! The one error type of the crate. Messages are written for a person reading them in the app.

use std::fmt;

use crate::ObjectId;

/// Everything that can go wrong while reading or writing a history.
#[derive(Debug)]
pub enum Error {
    /// The file system refused a read or a write.
    Io(std::io::Error),
    /// The history or pack was written by a newer ViaForm. Nothing is read from it.
    NewerFormat {
        /// The format tag found, for example `viaform.history/2`.
        found: String,
    },
    /// The folder or bytes are not a ViaForm history at all.
    NotAHistory(String),
    /// An object does not match its id, or does not parse.
    Corrupt {
        /// The id the object is stored or announced under.
        id: String,
        /// What is wrong with it.
        reason: String,
    },
    /// An object the history needs is not in the store.
    MissingObject(ObjectId),
    /// A branch, tag, commit or revision that does not exist.
    NotFound(String),
    /// A branch, tag or file name that is not allowed.
    InvalidName(String),
    /// A branch, tag or history that already exists.
    AlreadyExists(String),
    /// A request that does not make sense in the current state.
    Invalid(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Io(e) => write!(f, "history storage error: {e}"),
            Error::NewerFormat { found } => write!(
                f,
                "this history was written by a newer ViaForm ({found}); update ViaForm to read it"
            ),
            Error::NotAHistory(why) => write!(f, "not a ViaForm history: {why}"),
            Error::Corrupt { id, reason } => write!(f, "history object {id} is corrupt: {reason}"),
            Error::MissingObject(id) => write!(f, "history object {id} is missing"),
            Error::NotFound(what) => write!(f, "{what} not found"),
            Error::InvalidName(why) => write!(f, "invalid name: {why}"),
            Error::AlreadyExists(what) => write!(f, "{what} already exists"),
            Error::Invalid(why) => write!(f, "{why}"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::Io(e) => Some(e),
            _ => None,
        }
    }
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e)
    }
}

/// The crate's result type.
pub type Result<T> = std::result::Result<T, Error>;
