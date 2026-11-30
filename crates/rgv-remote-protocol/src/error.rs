//! Converting `rgv-hts` errors to [`WireError`]s on the server and back on the client.
//!
//! An `AlignmentError` can wrap `io::Error`, `HTSlib` and HTTP errors, none of which serialise.
//! The wire keeps what callers act on (the kind, and the contig of an unknown-contig error) and
//! the message for people.

use std::io;

use rgv_hts::{AlignmentError, RemoteError};

use crate::message::{ErrorKind, WireError};

impl From<&AlignmentError> for WireError {
    fn from(error: &AlignmentError) -> Self {
        let kind = match error {
            AlignmentError::Io(io) | AlignmentError::Remote(RemoteError::Io(io)) => {
                io_kind(io.kind())
            }
            AlignmentError::Remote(RemoteError::Cancelled) => ErrorKind::Cancelled,
            AlignmentError::SourceChanged => ErrorKind::SourceChanged,
            AlignmentError::UnknownContig(contig) => {
                return Self {
                    kind: ErrorKind::UnknownContig,
                    message: error.to_string(),
                    contig: Some(*contig),
                };
            }
            AlignmentError::PositionedStreamUnsupported
            | AlignmentError::RemoteIndexOverrideUnsupported => ErrorKind::Unsupported,
            _ => ErrorKind::Other,
        };
        Self::new(kind, error.to_string())
    }
}

fn io_kind(kind: io::ErrorKind) -> ErrorKind {
    match kind {
        io::ErrorKind::NotFound => ErrorKind::NotFound,
        io::ErrorKind::PermissionDenied => ErrorKind::PermissionDenied,
        io::ErrorKind::Unsupported => ErrorKind::Unsupported,
        _ => ErrorKind::Other,
    }
}

impl From<WireError> for AlignmentError {
    fn from(error: WireError) -> Self {
        let io = |kind: io::ErrorKind| Self::Io(io::Error::new(kind, error.message.clone()));
        match error.kind {
            ErrorKind::SourceChanged => Self::SourceChanged,
            ErrorKind::UnknownContig => match error.contig {
                Some(contig) => Self::UnknownContig(contig),
                None => io(io::ErrorKind::InvalidInput),
            },
            ErrorKind::Cancelled => Self::Remote(RemoteError::Cancelled),
            ErrorKind::NotFound => io(io::ErrorKind::NotFound),
            ErrorKind::PermissionDenied => io(io::ErrorKind::PermissionDenied),
            ErrorKind::Unsupported => io(io::ErrorKind::Unsupported),
            ErrorKind::BadRequest => io(io::ErrorKind::InvalidInput),
            ErrorKind::ConnectionLost => io(io::ErrorKind::ConnectionAborted),
            ErrorKind::VersionMismatch
            | ErrorKind::UnknownHandle
            | ErrorKind::Limit
            | ErrorKind::Other => io(io::ErrorKind::Other),
        }
    }
}
