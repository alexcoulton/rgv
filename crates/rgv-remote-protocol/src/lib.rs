//! The wire protocol between RGV and `rgv-serve`, described in
//! `docs/architecture/0010-remote-server.md`.
//!
//! This crate does no I/O of its own beyond reading and writing frames on a caller's stream, so
//! it can be tested and fuzzed in isolation. The transport (an `ssh` process) lives in the client
//! crate and the server binary.

pub mod error;
pub mod frame;
pub mod message;

pub use frame::{
    COMPRESSION_THRESHOLD, CompressedLink, Frame, FrameError, FrameKind, MAXIMUM_FRAME_BYTES,
    read_frame, write_frame, write_frame_uncompressed,
};

/// Version of the framing and message set. Client and server must also run the same RGV
/// version (checked in the handshake), so this changes only when the framing itself changes.
/// 2: each direction is one compressed stream ([`CompressedLink`]).
/// 3: lean reads and single-record details (`Request::AlignmentRecord`).
/// 4: read search by name (`Request::FindReads`) and dropping a cancelled request's queued frames.
pub const PROTOCOL_VERSION: u32 = 4;
