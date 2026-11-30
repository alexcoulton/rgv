//! A FASTA or 2bit reference opened on a server: [`rgv_hts::ServedReferenceBackend`].

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use rgv_core::{GenomicInterval, ReferenceDictionary};
use rgv_hts::{
    AlignmentError, RemoteCancellation, RemoteIoStats, RemoteTransferBudget, ServedReferenceBackend,
};
use rgv_model::ReferenceSlice;
use rgv_remote_protocol::message::{ErrorKind, Handle, Request, Response, ServerPath};

use crate::{
    Client,
    alignment::unexpected,
    connection::Connection,
    location::{ServedLocation, Target},
};

struct Link {
    connection: Arc<Connection>,
    handle: Handle,
}

pub struct ServedReference {
    client: Arc<Client>,
    target: Target,
    path: ServerPath,
    dictionary: ReferenceDictionary,
    link: Mutex<Link>,
    cancellation: Mutex<Option<RemoteCancellation>>,
    stats: Mutex<RemoteIoStats>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn open_on(
    connection: &Connection,
    path: &ServerPath,
) -> Result<(Handle, ReferenceDictionary), AlignmentError> {
    match connection.call(&Request::OpenReference(path.clone()), &|| true)? {
        Response::ReferenceOpened { handle, dictionary } => Ok((handle, dictionary)),
        other => Err(unexpected(&other)),
    }
}

impl ServedReference {
    /// Opens `location` on its server, connecting first if needed.
    ///
    /// # Errors
    /// When the server cannot be reached or cannot open the file.
    pub fn open(client: Arc<Client>, location: &ServedLocation) -> Result<Self, AlignmentError> {
        let connection = client.connection(&location.target)?;
        let (handle, dictionary) = open_on(&connection, &location.path)?;
        Ok(Self {
            client,
            target: location.target.clone(),
            path: location.path.clone(),
            dictionary,
            link: Mutex::new(Link { connection, handle }),
            cancellation: Mutex::new(None),
            stats: Mutex::new(RemoteIoStats::default()),
        })
    }
}

impl ServedReferenceBackend for ServedReference {
    fn reference_dictionary(&self) -> &ReferenceDictionary {
        &self.dictionary
    }

    fn fetch_slice(&self, interval: GenomicInterval) -> Result<ReferenceSlice, AlignmentError> {
        let probe = lock(&self.cancellation).clone();
        let keep_going = move || probe.as_ref().is_none_or(|probe| probe());
        let mut link = lock(&self.link);
        let before = link.connection.stats().received_bytes;
        let request = |handle| Request::ReferenceSlice { handle, interval };
        let mut answer = link.connection.call(&request(link.handle), &keep_going);
        if matches!(&answer, Err(error) if error.kind == ErrorKind::ConnectionLost) {
            let connection = self.client.connection(&self.target)?;
            let (handle, dictionary) = open_on(&connection, &self.path)?;
            if dictionary != self.dictionary {
                return Err(AlignmentError::SourceChanged);
            }
            *link = Link { connection, handle };
            answer = link.connection.call(&request(link.handle), &keep_going);
        }
        let mut stats = lock(&self.stats);
        stats.requests += 1;
        stats.response_bytes += link
            .connection
            .stats()
            .received_bytes
            .saturating_sub(before);
        match answer? {
            Response::ReferenceSlice(slice) => Ok(slice),
            other => Err(unexpected(&other)),
        }
    }

    fn io_stats(&self) -> RemoteIoStats {
        *lock(&self.stats)
    }

    fn set_cancellation(&self, cancellation: Option<RemoteCancellation>) {
        *lock(&self.cancellation) = cancellation;
    }

    fn set_transfer_budget(&self, _budget: Option<RemoteTransferBudget>) {}
}

impl Drop for ServedReference {
    fn drop(&mut self) {
        let link = lock(&self.link);
        if link.connection.is_alive() {
            let connection = Arc::clone(&link.connection);
            let handle = link.handle;
            std::thread::spawn(move || {
                let _ = connection.call(&Request::Close(handle), &|| true);
            });
        }
    }
}
