//! RGV's side of `rgv-serve` (ADR 0010): connections over `ssh`, and the served alignment and
//! reference sources that `rgv-hts` opens for `rgv+ssh://` locations once [`install`] has
//! registered them.

mod alignment;
mod connection;
mod location;
mod reference;
mod search;
mod track;
mod transport;

use std::{
    collections::HashMap,
    sync::{Arc, Mutex, PoisonError},
};

use rgv_hts::{AlignmentError, ServedOpeners, register_served_openers};

pub use alignment::{SERVED_MAXIMUM_READS, ServedAlignmentSource, lean as lean_query_options};
pub use connection::{ConnectError, Connection, ConnectionStats, Stream};
pub use location::{LocationError, ServedLocation, Target};
pub use reference::ServedReference;
pub use search::find_reads;
pub use track::ServedTrack;
pub use transport::{
    ASKPASS_MARKER, Connector, Link, ProcessConnector, ServerCommand, SshConnector,
};

/// The connections of this process, one per server, opened on first use and reopened after
/// they are lost.
pub struct Client {
    connector: Arc<dyn Connector>,
    rgv_version: String,
    connections: Mutex<HashMap<Target, Arc<Connection>>>,
}

impl Client {
    #[must_use]
    pub fn new(connector: Arc<dyn Connector>, rgv_version: impl Into<String>) -> Arc<Self> {
        Arc::new(Self {
            connector,
            rgv_version: rgv_version.into(),
            connections: Mutex::new(HashMap::new()),
        })
    }

    /// The live connection to `target`, connecting when there is none.
    ///
    /// # Errors
    /// When connecting fails; see [`ConnectError`].
    pub fn connection(&self, target: &Target) -> Result<Arc<Connection>, ConnectError> {
        let live = |connections: &HashMap<Target, Arc<Connection>>| {
            connections
                .get(target)
                .filter(|connection| connection.is_alive())
                .map(Arc::clone)
        };
        if let Some(connection) = live(&self.lock()) {
            return Ok(connection);
        }
        // Connect without holding the map: logging in can take seconds (or wait for the user
        // to answer a password prompt), and the interface reads the map every frame for the
        // status bar. Two threads may race to connect to one server; the first to finish is
        // kept and the other connection is dropped.
        let connection = Connection::open(target, self.connector.as_ref(), &self.rgv_version)?;
        let mut connections = self.lock();
        if let Some(existing) = live(&connections) {
            return Ok(existing);
        }
        connections.insert(target.clone(), Arc::clone(&connection));
        Ok(connection)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<Target, Arc<Connection>>> {
        self.connections
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// The connections opened so far, live or not.
    #[must_use]
    pub fn connections(&self) -> Vec<Arc<Connection>> {
        self.lock().values().cloned().collect()
    }
}

impl From<ConnectError> for AlignmentError {
    fn from(error: ConnectError) -> Self {
        let kind = match &error {
            ConnectError::Transport { source, .. } => source.kind(),
            ConnectError::Closed { .. } => std::io::ErrorKind::ConnectionRefused,
            ConnectError::Timeout { .. } => std::io::ErrorKind::TimedOut,
            ConnectError::Refused(_) => std::io::ErrorKind::Other,
        };
        Self::Io(std::io::Error::new(kind, error.to_string()))
    }
}

fn location(location: &str) -> Result<ServedLocation, AlignmentError> {
    ServedLocation::parse(location).map_err(|error| {
        AlignmentError::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            error.to_string(),
        ))
    })
}

/// Lets `rgv-hts` open `rgv+ssh://` locations in this process through `client`. Returns false
/// when openers were already installed.
pub fn install(client: &Arc<Client>) -> bool {
    let alignment_client = Arc::clone(client);
    let reference_client = Arc::clone(client);
    let track_client = Arc::clone(client);
    rgv_engine::register_served_track_opener(move |specification| {
        ServedTrack::open(Arc::clone(&track_client), specification)
            .map(|track| Box::new(track) as Box<dyn rgv_engine::TrackReader>)
    });
    register_served_openers(ServedOpeners {
        alignment: Box::new(move |raw, options| {
            let location = location(raw)?;
            ServedAlignmentSource::open(Arc::clone(&alignment_client), &location, options)
                .map(|source| Box::new(source) as Box<dyn rgv_hts::ServedAlignmentBackend>)
        }),
        reference: Box::new(move |raw| {
            let location = location(raw)?;
            ServedReference::open(Arc::clone(&reference_client), &location)
                .map(|source| Box::new(source) as Box<dyn rgv_hts::ServedReferenceBackend>)
        }),
    })
}
