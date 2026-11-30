//! One connection to an `rgv-serve`: numbered requests over one link, answered in any order
//! (ADR 0010, "Multiplexing, ordering and cancellation").

use std::{
    collections::HashMap,
    io::{self, Read, Write},
    process::Child,
    sync::{
        Arc, Mutex, MutexGuard, OnceLock, PoisonError,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{self, RecvTimeoutError},
    },
    thread,
    time::{Duration, Instant},
};

use rgv_remote_protocol::{
    CompressedLink, Frame, FrameKind, PROTOCOL_VERSION,
    message::{
        Credit, ErrorKind, Hello, Request, Response, StreamItem, Welcome, WireError, decode, encode,
    },
    read_frame, write_frame_uncompressed,
};
use thiserror::Error;

use crate::{
    location::Target,
    transport::{Connector, Link},
};

/// How often a waiting call checks its cancellation probe.
const CANCELLATION_POLL: Duration = Duration::from_millis(10);
/// How long the server may take to answer the handshake, `ssh` login included.
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(120);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Debug, Error)]
pub enum ConnectError {
    #[error("could not start the connection to {target}: {source}")]
    Transport {
        target: Target,
        #[source]
        source: io::Error,
    },
    #[error("{target} closed the connection before rgv-serve answered{}", diagnostics_suffix(.diagnostics))]
    Closed { target: Target, diagnostics: String },
    #[error("{target} did not answer within {} seconds", HANDSHAKE_TIMEOUT.as_secs())]
    Timeout { target: Target },
    #[error("{0}")]
    Refused(WireError),
}

fn diagnostics_suffix(diagnostics: &str) -> String {
    let diagnostics = diagnostics.trim();
    if diagnostics.is_empty() {
        String::new()
    } else {
        format!(": {diagnostics}")
    }
}

/// Counts the bytes that pass through a reader.
struct Counting<R> {
    inner: R,
    count: Arc<AtomicU64>,
}

impl<R: Read> Read for Counting<R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let read = self.inner.read(buffer)?;
        self.count.fetch_add(read as u64, Ordering::Relaxed);
        Ok(read)
    }
}

/// Requests sent and bytes received on one connection.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ConnectionStats {
    pub requests: u64,
    pub received_bytes: u64,
}

pub struct Connection {
    target: Target,
    writer: Mutex<Box<dyn Write + Send>>,
    pending: Arc<Mutex<HashMap<u64, mpsc::Sender<Frame>>>>,
    next_id: AtomicU64,
    alive: Arc<AtomicBool>,
    welcome: OnceLock<Welcome>,
    child: Mutex<Option<Child>>,
    diagnostics: Arc<Mutex<Vec<u8>>>,
    requests: AtomicU64,
    received_bytes: Arc<AtomicU64>,
}

impl Drop for Connection {
    fn drop(&mut self) {
        if let Some(mut child) = lock(&self.child).take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Connection {
    /// Connects to `target` and completes the handshake.
    ///
    /// # Errors
    /// When the transport cannot start, the server closes or does not answer, or it refuses
    /// the client (a version mismatch).
    pub fn open(
        target: &Target,
        connector: &dyn Connector,
        rgv_version: &str,
    ) -> Result<Arc<Self>, ConnectError> {
        let Link {
            reader,
            writer,
            child,
            diagnostics,
        } = connector
            .connect(target)
            .map_err(|source| ConnectError::Transport {
                target: target.clone(),
                source,
            })?;
        let received_bytes = Arc::new(AtomicU64::new(0));
        let transport_error = |source| ConnectError::Transport {
            target: target.clone(),
            source,
        };
        // Both directions are one compressed stream each (`CompressedLink`).
        let writer: Box<dyn Write + Send> =
            Box::new(CompressedLink::writer(writer).map_err(transport_error)?);
        let connection = Arc::new(Self {
            target: target.clone(),
            writer: Mutex::new(writer),
            pending: Arc::new(Mutex::new(HashMap::new())),
            next_id: AtomicU64::new(1),
            alive: Arc::new(AtomicBool::new(true)),
            welcome: OnceLock::new(),
            child: Mutex::new(child),
            diagnostics,
            requests: AtomicU64::new(0),
            received_bytes: Arc::clone(&received_bytes),
        });
        let pending = Arc::clone(&connection.pending);
        let alive = Arc::clone(&connection.alive);
        // Counted before decompression: what actually crossed the network.
        let mut reader = CompressedLink::reader(Counting {
            inner: reader,
            count: received_bytes,
        })
        .map_err(transport_error)?;
        thread::Builder::new()
            .name(format!("rgv-remote-{}", target.host))
            .spawn(move || {
                loop {
                    let Ok(Some(frame)) = read_frame(&mut reader) else {
                        break;
                    };
                    let mut pending = lock(&pending);
                    if let Some(sender) = pending.get(&frame.request_id) {
                        let id = frame.request_id;
                        let is_final = frame.is_final;
                        if sender.send(frame).is_err() || is_final {
                            pending.remove(&id);
                        }
                    }
                }
                alive.store(false, Ordering::Relaxed);
                // Dropping the senders wakes every waiting call with "disconnected".
                lock(&pending).clear();
            })
            .map_err(|source| ConnectError::Transport {
                target: target.clone(),
                source,
            })?;
        let hello = Request::Hello(Hello {
            protocol: PROTOCOL_VERSION,
            rgv_version: rgv_version.to_owned(),
            build: "unknown".to_owned(),
        });
        let started = Instant::now();
        let keep_going = || started.elapsed() < HANDSHAKE_TIMEOUT;
        match connection.call(&hello, &keep_going) {
            Ok(Response::Welcome(welcome)) => {
                let _ = connection.welcome.set(welcome);
                Ok(connection)
            }
            Ok(other) => Err(ConnectError::Refused(WireError::new(
                ErrorKind::BadRequest,
                format!("the server answered the handshake with {other:?}"),
            ))),
            Err(error) if error.kind == ErrorKind::ConnectionLost => Err(ConnectError::Closed {
                target: target.clone(),
                diagnostics: connection.diagnostics(),
            }),
            Err(error) if error.kind == ErrorKind::Cancelled => Err(ConnectError::Timeout {
                target: target.clone(),
            }),
            Err(error) => Err(ConnectError::Refused(error)),
        }
    }

    #[must_use]
    pub fn target(&self) -> &Target {
        &self.target
    }

    #[must_use]
    pub fn welcome(&self) -> Option<&Welcome> {
        self.welcome.get()
    }

    #[must_use]
    pub fn is_alive(&self) -> bool {
        self.alive.load(Ordering::Relaxed)
    }

    #[must_use]
    pub fn stats(&self) -> ConnectionStats {
        ConnectionStats {
            requests: self.requests.load(Ordering::Relaxed),
            received_bytes: self.received_bytes.load(Ordering::Relaxed),
        }
    }

    /// What the transport printed (`ssh`'s messages), most recent last.
    #[must_use]
    pub fn diagnostics(&self) -> String {
        String::from_utf8_lossy(&lock(&self.diagnostics)).into_owned()
    }

    fn connection_lost(&self) -> WireError {
        let diagnostics = self.diagnostics();
        WireError::new(
            ErrorKind::ConnectionLost,
            format!(
                "the connection to {} was lost{}",
                self.target,
                diagnostics_suffix(&diagnostics)
            ),
        )
    }

    fn write(&self, frame: &Frame) -> Result<(), WireError> {
        let mut writer = lock(&self.writer);
        write_frame_uncompressed(&mut *writer, frame)
            .map_err(|_| self.connection_lost())
            .and_then(|()| writer.flush().map_err(|_| self.connection_lost()))
    }

    fn register(&self) -> Result<(u64, mpsc::Receiver<Frame>), WireError> {
        if !self.is_alive() {
            return Err(self.connection_lost());
        }
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (sender, receiver) = mpsc::channel();
        lock(&self.pending).insert(id, sender);
        Ok((id, receiver))
    }

    fn send_request(&self, id: u64, request: &Request) -> Result<(), WireError> {
        let payload = encode(request)
            .map_err(|error| WireError::new(ErrorKind::BadRequest, error.to_string()))?;
        self.requests.fetch_add(1, Ordering::Relaxed);
        let sent = self.write(&Frame::new(FrameKind::Request, id, payload));
        if sent.is_err() {
            lock(&self.pending).remove(&id);
        }
        sent
    }

    /// Tells the server to stop working on `id` and forgets its answer.
    pub fn cancel(&self, id: u64) {
        lock(&self.pending).remove(&id);
        let _ = self.write(&Frame::new(FrameKind::Cancel, id, Vec::new()));
    }

    /// Lets stream `id` send more items.
    pub fn grant(&self, id: u64, credit: Credit) {
        if let Ok(payload) = encode(&credit) {
            let _ = self.write(&Frame::new(FrameKind::Credit, id, payload));
        }
    }

    /// Waits for the next frame of `id`, polling `keep_going`; cancels the request when it
    /// turns false.
    fn receive(
        &self,
        id: u64,
        receiver: &mpsc::Receiver<Frame>,
        keep_going: &dyn Fn() -> bool,
    ) -> Result<Frame, WireError> {
        loop {
            match receiver.recv_timeout(CANCELLATION_POLL) {
                Ok(frame) => return Ok(frame),
                Err(RecvTimeoutError::Timeout) => {
                    if !keep_going() {
                        self.cancel(id);
                        return Err(WireError::new(ErrorKind::Cancelled, "cancelled"));
                    }
                }
                Err(RecvTimeoutError::Disconnected) => return Err(self.connection_lost()),
            }
        }
    }

    /// Sends `request` and waits for its answer.
    ///
    /// # Errors
    /// The server's error, [`ErrorKind::Cancelled`] when `keep_going` turned false first, or
    /// [`ErrorKind::ConnectionLost`].
    pub fn call(
        &self,
        request: &Request,
        keep_going: &dyn Fn() -> bool,
    ) -> Result<Response, WireError> {
        let (id, receiver) = self.register()?;
        self.send_request(id, request)?;
        let frame = self.receive(id, &receiver, keep_going)?;
        match frame.kind {
            FrameKind::Response => decode(&frame.payload)
                .map_err(|error| WireError::new(ErrorKind::BadRequest, error.to_string())),
            FrameKind::Error => Err(decode_error(&frame)),
            other => Err(WireError::new(
                ErrorKind::BadRequest,
                format!("unexpected {other:?} frame in answer to a request"),
            )),
        }
    }

    /// Sends a request answered by a stream.
    ///
    /// # Errors
    /// [`ErrorKind::ConnectionLost`] when it cannot be sent.
    pub fn start_stream(self: &Arc<Self>, request: &Request) -> Result<Stream, WireError> {
        let (id, receiver) = self.register()?;
        self.send_request(id, request)?;
        Ok(Stream {
            connection: Arc::clone(self),
            id,
            receiver,
            finished: false,
        })
    }
}

fn decode_error(frame: &Frame) -> WireError {
    decode(&frame.payload).unwrap_or_else(|error| {
        WireError::new(
            ErrorKind::Other,
            format!("undecodable error from the server: {error}"),
        )
    })
}

/// The items of one streamed answer, in order. Dropping it cancels the stream on the server.
pub struct Stream {
    connection: Arc<Connection>,
    id: u64,
    receiver: mpsc::Receiver<Frame>,
    finished: bool,
}

impl Stream {
    /// The next item and its encoded size, or `None` once the final item was returned.
    ///
    /// # Errors
    /// The server's error (which ends the stream), cancellation, or a lost connection.
    pub fn next(
        &mut self,
        keep_going: &dyn Fn() -> bool,
    ) -> Result<Option<(StreamItem, usize)>, WireError> {
        self.next_as(keep_going)
    }

    /// [`Self::next`] for a stream whose items are of type `T`, such as a read search's
    /// [`rgv_remote_protocol::message::SearchItem`]s.
    ///
    /// # Errors
    /// As [`Self::next`].
    pub fn next_as<T: serde::de::DeserializeOwned>(
        &mut self,
        keep_going: &dyn Fn() -> bool,
    ) -> Result<Option<(T, usize)>, WireError> {
        if self.finished {
            return Ok(None);
        }
        let frame = match self.connection.receive(self.id, &self.receiver, keep_going) {
            Ok(frame) => frame,
            Err(error) => {
                self.finished = true;
                return Err(error);
            }
        };
        match frame.kind {
            FrameKind::StreamItem => {
                self.finished = frame.is_final;
                let size = frame.payload.len();
                decode(&frame.payload)
                    .map(|item| Some((item, size)))
                    .map_err(|error| WireError::new(ErrorKind::BadRequest, error.to_string()))
            }
            FrameKind::Error => {
                self.finished = true;
                Err(decode_error(&frame))
            }
            other => {
                self.finished = true;
                Err(WireError::new(
                    ErrorKind::BadRequest,
                    format!("unexpected {other:?} frame in a stream"),
                ))
            }
        }
    }

    /// Lets the server send `credit` more.
    pub fn grant(&self, credit: Credit) {
        if !self.finished {
            self.connection.grant(self.id, credit);
        }
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        if !self.finished {
            self.connection.cancel(self.id);
        }
    }
}
