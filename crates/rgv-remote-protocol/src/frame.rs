//! Frames: the unit RGV and `rgv-serve` exchange over the `ssh` process's stdin and stdout.
//!
//! ```text
//! u32  length of the rest of the frame, little-endian (at most MAXIMUM_FRAME_BYTES)
//! u8   flags: bit 0 = payload is zstd-compressed, bit 1 = final frame of this response
//! u8   kind
//! u64  request id, little-endian (0 for connection-level frames)
//! ...  payload
//! ```
//!
//! A reader rejects an oversized or malformed frame before allocating for it, and limits a
//! compressed payload's decompressed size to the same bound, so a peer cannot make the other
//! side allocate without limit.

use std::io::{self, Read, Write};

use thiserror::Error;

/// Largest frame, counted from the flags byte to the end of the payload, and largest
/// decompressed payload.
pub const MAXIMUM_FRAME_BYTES: usize = 64 * 1024 * 1024;

/// Payloads of at least this many bytes are offered to zstd. The compressed form is sent only
/// when it is smaller.
pub const COMPRESSION_THRESHOLD: usize = 4 * 1024;

const COMPRESSION_LEVEL: i32 = 3;
const FLAG_COMPRESSED: u8 = 0b01;
const FLAG_FINAL: u8 = 0b10;
const KNOWN_FLAGS: u8 = FLAG_COMPRESSED | FLAG_FINAL;
/// Flags, kind and request id.
const HEADER_BYTES: usize = 1 + 1 + 8;

/// What a frame is. Requests travel client to server; everything else answers or steers one.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum FrameKind {
    /// A request; the request id is chosen by the client and unique among those in flight.
    Request = 1,
    /// The single answer to a request (always final).
    Response = 2,
    /// One item of a streamed answer; the final item has the final flag.
    StreamItem = 3,
    /// The request failed; final.
    Error = 4,
    /// Client to server: stop working on the request with this id.
    Cancel = 5,
    /// Client to server: the stream with this id may send more items.
    Credit = 6,
}

impl FrameKind {
    fn from_byte(byte: u8) -> Option<Self> {
        Some(match byte {
            1 => Self::Request,
            2 => Self::Response,
            3 => Self::StreamItem,
            4 => Self::Error,
            5 => Self::Cancel,
            6 => Self::Credit,
            _ => return None,
        })
    }
}

/// One decoded frame. The payload is always the uncompressed message bytes; compression is a
/// property of the encoding only.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Frame {
    pub kind: FrameKind,
    /// Last frame of its request's answer.
    pub is_final: bool,
    pub request_id: u64,
    pub payload: Vec<u8>,
}

impl Frame {
    #[must_use]
    pub fn new(kind: FrameKind, request_id: u64, payload: Vec<u8>) -> Self {
        let is_final = matches!(kind, FrameKind::Response | FrameKind::Error);
        Self {
            kind,
            is_final,
            request_id,
            payload,
        }
    }
}

#[derive(Debug, Error)]
pub enum FrameError {
    #[error("connection error: {0}")]
    Io(#[from] io::Error),
    #[error("the connection ended in the middle of a frame")]
    Truncated,
    #[error("frame of {0} bytes is larger than the {MAXIMUM_FRAME_BYTES}-byte limit")]
    TooLarge(usize),
    #[error("frame of {0} bytes is shorter than its header")]
    TooShort(usize),
    #[error("unknown frame kind {0}")]
    UnknownKind(u8),
    #[error("unknown frame flags {0:#04b}")]
    UnknownFlags(u8),
    #[error("compressed payload is invalid or decompresses past the frame limit")]
    BadCompression,
}

/// Writes `frame`, compressing its payload when that makes it smaller. Does not flush.
///
/// # Errors
/// [`FrameError::TooLarge`] when the encoded frame would exceed [`MAXIMUM_FRAME_BYTES`]
/// (nothing is written), otherwise any error of `writer`.
pub fn write_frame(writer: &mut impl Write, frame: &Frame) -> Result<(), FrameError> {
    write_frame_with(writer, frame, true)
}

/// Writes `frame` without compressing its payload: for a link that is itself one compressed
/// stream ([`CompressedLink`]), where compressing each frame again would only cost time and
/// lose the context earlier frames give.
///
/// # Errors
/// As [`write_frame`].
pub fn write_frame_uncompressed(writer: &mut impl Write, frame: &Frame) -> Result<(), FrameError> {
    write_frame_with(writer, frame, false)
}

fn write_frame_with(
    writer: &mut impl Write,
    frame: &Frame,
    compress: bool,
) -> Result<(), FrameError> {
    if frame.payload.len() > MAXIMUM_FRAME_BYTES {
        return Err(FrameError::TooLarge(frame.payload.len()));
    }
    let compressed = (compress && frame.payload.len() >= COMPRESSION_THRESHOLD)
        .then(|| zstd::bulk::compress(&frame.payload, COMPRESSION_LEVEL))
        .transpose()?
        .filter(|compressed| compressed.len() < frame.payload.len());
    let payload = compressed.as_deref().unwrap_or(&frame.payload);
    let length = HEADER_BYTES + payload.len();
    if length > MAXIMUM_FRAME_BYTES {
        return Err(FrameError::TooLarge(length));
    }
    let mut flags = 0;
    if compressed.is_some() {
        flags |= FLAG_COMPRESSED;
    }
    if frame.is_final {
        flags |= FLAG_FINAL;
    }
    let length = u32::try_from(length).expect("bounded by MAXIMUM_FRAME_BYTES");
    let mut header = [0_u8; 4 + HEADER_BYTES];
    header[..4].copy_from_slice(&length.to_le_bytes());
    header[4] = flags;
    header[5] = frame.kind as u8;
    header[6..].copy_from_slice(&frame.request_id.to_le_bytes());
    writer.write_all(&header)?;
    writer.write_all(payload)?;
    Ok(())
}

/// Reads the next frame. `Ok(None)` means the peer closed the connection cleanly, between
/// frames.
///
/// # Errors
/// [`FrameError::Truncated`] when the stream ends inside a frame, a validation error for a
/// malformed frame (nothing past its header is read or allocated), or any error of `reader`.
pub fn read_frame(reader: &mut impl Read) -> Result<Option<Frame>, FrameError> {
    let mut length = [0_u8; 4];
    match read_exact_or_eof(reader, &mut length)? {
        ReadOutcome::Eof => return Ok(None),
        ReadOutcome::Partial => return Err(FrameError::Truncated),
        ReadOutcome::Complete => {}
    }
    let length = u32::from_le_bytes(length) as usize;
    if length > MAXIMUM_FRAME_BYTES {
        return Err(FrameError::TooLarge(length));
    }
    if length < HEADER_BYTES {
        return Err(FrameError::TooShort(length));
    }
    let mut header = [0_u8; HEADER_BYTES];
    reader.read_exact(&mut header).map_err(truncated)?;
    let flags = header[0];
    if flags & !KNOWN_FLAGS != 0 {
        return Err(FrameError::UnknownFlags(flags));
    }
    let kind = FrameKind::from_byte(header[1]).ok_or(FrameError::UnknownKind(header[1]))?;
    let request_id = u64::from_le_bytes(header[2..].try_into().expect("eight bytes"));
    let mut payload = vec![0_u8; length - HEADER_BYTES];
    reader.read_exact(&mut payload).map_err(truncated)?;
    if flags & FLAG_COMPRESSED != 0 {
        payload = decompress_bounded(&payload)?;
    }
    Ok(Some(Frame {
        kind,
        is_final: flags & FLAG_FINAL != 0,
        request_id,
        payload,
    }))
}

/// One direction of a connection carried as a single continuous zstd stream, flushed whenever
/// the writer flushes (ADR 0010, "First measurements"). Compressing frames one by one gave
/// each frame no context from the ones before it, so a stream of full-detail read blocks came
/// out larger than the BAM they were read from; one stream lets later frames reuse what earlier
/// ones taught the compressor. Frame limits still apply to the decompressed bytes.
pub struct CompressedLink;

impl CompressedLink {
    /// The compressing side. Every `flush` ends a zstd block, so the peer can decode everything
    /// written so far without waiting for more.
    ///
    /// # Errors
    /// When the compressor cannot be created.
    pub fn writer<W: Write>(writer: W) -> io::Result<impl Write> {
        zstd::stream::write::Encoder::new(writer, COMPRESSION_LEVEL)
    }

    /// The decompressing side.
    ///
    /// # Errors
    /// When the decompressor cannot be created.
    pub fn reader<R: Read>(reader: R) -> io::Result<impl Read> {
        zstd::stream::read::Decoder::new(reader)
    }
}

fn decompress_bounded(compressed: &[u8]) -> Result<Vec<u8>, FrameError> {
    let decoder =
        zstd::stream::read::Decoder::new(compressed).map_err(|_| FrameError::BadCompression)?;
    let mut payload = Vec::new();
    decoder
        .take(MAXIMUM_FRAME_BYTES as u64 + 1)
        .read_to_end(&mut payload)
        .map_err(|_| FrameError::BadCompression)?;
    if payload.len() > MAXIMUM_FRAME_BYTES {
        return Err(FrameError::BadCompression);
    }
    Ok(payload)
}

enum ReadOutcome {
    Complete,
    Partial,
    Eof,
}

fn read_exact_or_eof(reader: &mut impl Read, buffer: &mut [u8]) -> io::Result<ReadOutcome> {
    let mut filled = 0;
    while filled < buffer.len() {
        match reader.read(&mut buffer[filled..]) {
            Ok(0) => {
                return Ok(if filled == 0 {
                    ReadOutcome::Eof
                } else {
                    ReadOutcome::Partial
                });
            }
            Ok(read) => filled += read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    Ok(ReadOutcome::Complete)
}

fn truncated(error: io::Error) -> FrameError {
    if error.kind() == io::ErrorKind::UnexpectedEof {
        FrameError::Truncated
    } else {
        FrameError::Io(error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encode(frame: &Frame) -> Vec<u8> {
        let mut bytes = Vec::new();
        write_frame(&mut bytes, frame).unwrap();
        bytes
    }

    fn decode(bytes: &[u8]) -> Result<Option<Frame>, FrameError> {
        read_frame(&mut &bytes[..])
    }

    #[test]
    fn frames_round_trip_with_and_without_compression() {
        let small = Frame::new(FrameKind::Request, 7, b"hello".to_vec());
        let large = Frame::new(FrameKind::Response, u64::MAX, vec![b'A'; 100_000]);
        let mut stream = Frame::new(FrameKind::StreamItem, 3, vec![1, 2, 3]);
        stream.is_final = true;
        for frame in [&small, &large, &stream] {
            assert_eq!(decode(&encode(frame)).unwrap().as_ref(), Some(frame));
        }
        // Compressible payloads travel compressed, small ones as they are.
        assert!(encode(&large).len() < 1_000);
        assert_eq!(encode(&small).len(), 4 + HEADER_BYTES + 5);
    }

    #[test]
    fn incompressible_payloads_are_sent_uncompressed() {
        let mut state = 0x9e37_79b9_7f4a_7c15_u64;
        let noise = (0..10_000)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                state.to_le_bytes()[0]
            })
            .collect::<Vec<_>>();
        let frame = Frame::new(FrameKind::Response, 1, noise);
        let bytes = encode(&frame);
        assert_eq!(bytes[4] & FLAG_COMPRESSED, 0);
        assert_eq!(decode(&bytes).unwrap(), Some(frame));
    }

    #[test]
    fn consecutive_frames_and_a_clean_close() {
        let first = Frame::new(FrameKind::Request, 1, vec![1]);
        let second = Frame::new(FrameKind::Cancel, 1, Vec::new());
        let mut bytes = encode(&first);
        bytes.extend(encode(&second));
        let mut reader = &bytes[..];
        assert_eq!(read_frame(&mut reader).unwrap(), Some(first));
        assert_eq!(read_frame(&mut reader).unwrap(), Some(second));
        assert_eq!(read_frame(&mut reader).unwrap(), None);
    }

    #[test]
    fn a_connection_ending_inside_a_frame_is_truncation() {
        let bytes = encode(&Frame::new(FrameKind::Request, 1, vec![9; 40]));
        for cut in [1, 3, 4, 8, bytes.len() - 1] {
            assert!(
                matches!(decode(&bytes[..cut]), Err(FrameError::Truncated)),
                "cut at {cut}"
            );
        }
    }

    #[test]
    fn oversized_and_malformed_headers_are_rejected_before_allocation() {
        let mut huge = u32::try_from(MAXIMUM_FRAME_BYTES + 1)
            .unwrap()
            .to_le_bytes()
            .to_vec();
        huge.extend([0; HEADER_BYTES]);
        assert!(matches!(decode(&huge), Err(FrameError::TooLarge(_))));

        let mut short = 3_u32.to_le_bytes().to_vec();
        short.extend([0; 3]);
        assert!(matches!(decode(&short), Err(FrameError::TooShort(3))));

        let mut bytes = encode(&Frame::new(FrameKind::Request, 1, vec![1]));
        bytes[5] = 99;
        assert!(matches!(decode(&bytes), Err(FrameError::UnknownKind(99))));

        let mut bytes = encode(&Frame::new(FrameKind::Request, 1, vec![1]));
        bytes[4] = 0b100;
        assert!(matches!(decode(&bytes), Err(FrameError::UnknownFlags(_))));
    }

    #[test]
    fn a_decompression_bomb_is_refused() {
        let bomb = zstd::bulk::compress(&vec![0_u8; MAXIMUM_FRAME_BYTES + 1], 19).unwrap();
        let length = u32::try_from(HEADER_BYTES + bomb.len()).unwrap();
        let mut bytes = length.to_le_bytes().to_vec();
        bytes.push(FLAG_COMPRESSED | FLAG_FINAL);
        bytes.push(FrameKind::Response as u8);
        bytes.extend(1_u64.to_le_bytes());
        bytes.extend(bomb);
        assert!(matches!(decode(&bytes), Err(FrameError::BadCompression)));

        let mut garbage = encode(&Frame::new(FrameKind::Response, 1, vec![b'x'; 10_000]));
        let last = garbage.len() - 1;
        garbage[last] ^= 0xff;
        garbage[20] ^= 0xff;
        assert!(decode(&garbage).is_err());
    }

    #[test]
    fn frames_cross_a_compressed_link_as_soon_as_they_are_flushed() {
        let (reader, writer) = std::io::pipe().unwrap();
        let mut writer = CompressedLink::writer(writer).unwrap();
        let mut reader = CompressedLink::reader(reader).unwrap();
        let first = Frame::new(FrameKind::Request, 1, b"ACGT".repeat(5_000));
        write_frame_uncompressed(&mut writer, &first).unwrap();
        writer.flush().unwrap();
        // Readable after the flush, before anything else is written or the link closes.
        assert_eq!(read_frame(&mut reader).unwrap(), Some(first));
        let second = Frame::new(FrameKind::Cancel, 1, Vec::new());
        write_frame_uncompressed(&mut writer, &second).unwrap();
        writer.flush().unwrap();
        assert_eq!(read_frame(&mut reader).unwrap(), Some(second));
    }

    #[test]
    fn writing_an_oversized_payload_writes_nothing() {
        let frame = Frame::new(FrameKind::Response, 1, vec![0; MAXIMUM_FRAME_BYTES + 1]);
        let mut bytes = Vec::new();
        assert!(matches!(
            write_frame(&mut bytes, &frame),
            Err(FrameError::TooLarge(_))
        ));
        assert!(bytes.is_empty());
    }
}
