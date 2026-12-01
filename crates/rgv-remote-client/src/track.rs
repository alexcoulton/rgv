//! An annotation track opened on a server (ADR 0010, phase 3): [`rgv_engine::TrackReader`]
//! over a connection. The engine uses it like any local track source, in both pipelines.

use std::sync::Arc;

use rgv_engine::{
    TrackQueryOptions, TrackReader, TrackSearchMatches, TrackSearchQuery, TrackSnapshotData,
    TrackSourceDiagnostics, TrackSpec,
};
use rgv_hts::{FeatureRecord, RemoteCancellation};
use rgv_remote_protocol::message::{ErrorKind, Handle, OpenTrack, Request, Response, WireError};

use crate::{Client, connection::Connection, location::ServedLocation};

pub struct ServedTrack {
    client: Arc<Client>,
    location: ServedLocation,
    open: OpenTrack,
    connection: Arc<Connection>,
    handle: Handle,
    channels: Option<(Vec<String>, usize)>,
    diagnostics: Option<TrackSourceDiagnostics>,
    cancellation: Option<RemoteCancellation>,
}

fn open_on(
    connection: &Connection,
    open: &OpenTrack,
) -> Result<rgv_remote_protocol::message::TrackOpened, String> {
    match connection.call(&Request::OpenTrack(open.clone()), &|| true) {
        Ok(Response::TrackOpened(opened)) => Ok(opened),
        Ok(other) => Err(format!("unexpected answer from the server: {other:?}")),
        Err(error) => Err(error.to_string()),
    }
}

impl ServedTrack {
    /// Opens the track `specification` names (an `rgv+ssh://` location) on its server.
    ///
    /// # Errors
    /// When the server cannot be reached or cannot open the file as that kind of track.
    pub fn open(client: Arc<Client>, specification: &TrackSpec) -> Result<Self, String> {
        let location = ServedLocation::parse(&specification.path.to_string_lossy())
            .map_err(|error| error.to_string())?;
        let open = OpenTrack {
            path: location.path.clone(),
            kind: specification.kind,
        };
        let connection = client
            .connection(&location.target)
            .map_err(|error| error.to_string())?;
        let opened = open_on(&connection, &open)?;
        Ok(Self {
            client,
            location,
            open,
            connection,
            handle: opened.handle,
            channels: opened.channels,
            diagnostics: opened.diagnostics,
            cancellation: None,
        })
    }

    /// Sends a request built for the current handle; after a lost connection, reconnects,
    /// reopens the track and sends it once more. Every request is a read.
    fn call(&mut self, request: impl Fn(Handle) -> Request) -> Result<Response, String> {
        let probe = self.cancellation.clone();
        let keep_going = move || probe.as_ref().is_none_or(|probe| probe());
        match self.connection.call(&request(self.handle), &keep_going) {
            Err(error) if error.kind == ErrorKind::ConnectionLost => {
                let connection = self
                    .client
                    .connection(&self.location.target)
                    .map_err(|error| error.to_string())?;
                let opened = open_on(&connection, &self.open)?;
                self.connection = connection;
                self.handle = opened.handle;
                self.connection
                    .call(&request(self.handle), &keep_going)
                    .map_err(|error| error.to_string())
            }
            other => other.map_err(|error: WireError| error.to_string()),
        }
    }
}

fn unexpected(response: &Response) -> String {
    format!("unexpected answer from the server: {response:?}")
}

impl TrackReader for ServedTrack {
    fn query(
        &mut self,
        contig: &str,
        start: u64,
        end: u64,
        options: &TrackQueryOptions,
    ) -> Result<TrackSnapshotData, String> {
        match self.call(|handle| Request::TrackQuery {
            handle,
            contig: contig.to_owned(),
            start,
            end,
            options: Box::new(options.clone()),
        })? {
            Response::TrackSnapshot(answer) => {
                self.diagnostics = answer.diagnostics;
                Ok(answer.value.into())
            }
            other => Err(unexpected(&other)),
        }
    }

    fn adjacent_feature(
        &mut self,
        contig: &str,
        position: u64,
        forward: bool,
    ) -> Result<Option<FeatureRecord>, String> {
        match self.call(|handle| Request::TrackAdjacentFeature {
            handle,
            contig: contig.to_owned(),
            position,
            forward,
        })? {
            Response::TrackFeature(answer) => {
                self.diagnostics = answer.diagnostics;
                Ok(answer.value)
            }
            other => Err(unexpected(&other)),
        }
    }

    fn search(&mut self, query: &TrackSearchQuery) -> Result<Option<TrackSearchMatches>, String> {
        match self.call(|handle| Request::TrackSearch {
            handle,
            query: query.clone(),
        })? {
            Response::TrackSearch(answer) => {
                self.diagnostics = answer.diagnostics;
                Ok(answer.value)
            }
            other => Err(unexpected(&other)),
        }
    }

    fn channels(&self) -> Option<(Vec<String>, usize)> {
        self.channels.clone()
    }

    fn diagnostics(&self) -> Option<TrackSourceDiagnostics> {
        self.diagnostics.clone()
    }

    fn set_cancellation(&mut self, keep_going: Option<RemoteCancellation>) {
        self.cancellation = keep_going;
    }
}

impl Drop for ServedTrack {
    fn drop(&mut self) {
        if self.connection.is_alive() {
            let connection = Arc::clone(&self.connection);
            let handle = self.handle;
            std::thread::spawn(move || {
                let _ = connection.call(&Request::Close(handle), &|| true);
            });
        }
    }
}
