//! The reader's single error type.

use std::fmt;

/// What went wrong, in three kinds a caller can act on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    /// The file could not be read.
    Io,
    /// The bytes break a rule of the format: a bad checksum, an offset out of bounds, a broken chain.
    Malformed,
    /// The bytes are well formed but use something this reader does not understand (a compressed or encrypted
    /// backup, a differential or log backup, a database version, a record or column layout). The reader never guesses.
    Unsupported,
    /// A named table or column does not exist.
    NotFound,
    /// The caller's visitor stopped a scan ([`Error::interrupted`]).
    Interrupted,
}

/// A backup feature the reader refuses on purpose, so that a caller can tell the operator what to do instead.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// A database or backup software version this reader does not read.
    Version,
    /// A backup written by SQL Server 2005, whose catalog this reader does not read: restore it on a newer server and
    /// back it up again.
    Sql2005,
    /// Backup compression (the container's or a stream's compression bits, or a software compression algorithm).
    Compressed,
    /// Backup encryption (the container's or a stream's encryption bits).
    Encrypted,
    /// A backup that starts with an `MSSQLBAK` header in place of the tape format, as SQL Server 2022 writes a
    /// compressed or an encrypted backup; which of the two is not told apart.
    CompressedOrEncrypted,
    /// A differential, incremental or daily backup: it does not hold every page.
    Differential,
    /// A backup with no database data stream, such as a transaction log backup.
    Log,
    /// One file of a backup striped over several files, or a continuation file of a backup spanning several.
    Striped,
    /// A table stored with page or row compression (refused per table).
    TableCompression,
    /// A text, ntext or image value stored as a tree of text records that the reader cannot follow: a root whose
    /// layout no source this reader uses publishes, or a tree that does not agree with the published layout. The
    /// value's row is not read (SVD-143, Q-1832, Q-1836).
    TextTree,
}

/// An error with its kind and a message that names the structure and the offset or page involved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    kind: ErrorKind,
    message: String,
    refusal: Option<Refusal>,
}

impl Error {
    pub(crate) fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            refusal: None,
        }
    }

    /// An `Unsupported` error for a feature the reader refuses on purpose.
    pub(crate) fn refused(refusal: Refusal, message: impl Into<String>) -> Self {
        Self {
            refusal: Some(refusal),
            ..Self::new(ErrorKind::Unsupported, message)
        }
    }

    pub(crate) fn malformed(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Malformed, message)
    }

    pub(crate) fn unsupported(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Unsupported, message)
    }

    pub(crate) fn not_found(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::NotFound, message)
    }

    /// The error's kind.
    pub fn kind(&self) -> ErrorKind {
        self.kind
    }

    /// An error a scan's visitor returns to stop the scan; the caller keeps its own reason.
    pub fn interrupted() -> Self {
        Self::new(ErrorKind::Interrupted, "stopped by the caller")
    }

    /// The refused feature, when the error is a deliberate refusal.
    pub fn refusal(&self) -> Option<Refusal> {
        self.refusal
    }

    /// The same error with its message prefixed by `context`.
    pub fn context(mut self, context: impl std::fmt::Display) -> Self {
        self.message = format!("{context}: {}", self.message);
        self
    }

    /// The message without the kind prefix.
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let kind = match self.kind {
            ErrorKind::Io => "read error",
            ErrorKind::Malformed => "malformed backup",
            ErrorKind::Unsupported => "unsupported backup",
            ErrorKind::NotFound => "not found",
            ErrorKind::Interrupted => "interrupted",
        };
        write!(f, "{kind}: {}", self.message)
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(error: std::io::Error) -> Self {
        Self::new(ErrorKind::Io, error.to_string())
    }
}

/// The reader's result type.
pub type Result<T> = std::result::Result<T, Error>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shows_the_kind_and_the_message() {
        assert_eq!(
            Error::malformed("page (1:9): bad").to_string(),
            "malformed backup: page (1:9): bad"
        );
        assert_eq!(
            Error::unsupported("striped").to_string(),
            "unsupported backup: striped"
        );
    }
}
