use std::fmt;

/// Why a file cannot be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// A native DLL, or no DLL at all.
    NotManaged,
    /// Valid, but uses something this crate deliberately does not read.
    Unsupported(String),
    /// Breaks the rules of the format. The text names the part that is wrong.
    Malformed(String),
}

pub type Result<T> = std::result::Result<T, Error>;

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotManaged => write!(f, "the file is not a .NET assembly"),
            Self::Unsupported(what) => write!(f, "the file uses {what}, which is not supported"),
            Self::Malformed(what) => write!(f, "the file is damaged: {what}"),
        }
    }
}

impl std::error::Error for Error {}

pub(crate) fn malformed(what: impl Into<String>) -> Error {
    Error::Malformed(what.into())
}

pub(crate) fn unsupported(what: impl Into<String>) -> Error {
    Error::Unsupported(what.into())
}
