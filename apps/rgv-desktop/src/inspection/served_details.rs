//! Complete tags for reads from a server (ADR 0010, phase 3).
//!
//! A served source sends reads lean: bases, qualities and the tags RGV draws from. When a read
//! is selected, the Properties panel asks here for its complete record. The first request for a
//! read starts a background fetch and reports it as loading; the window is woken when it
//! arrives, and later requests for that read answer from a small cache.

use std::{
    collections::{HashMap, VecDeque},
    path::PathBuf,
    sync::{Arc, Mutex, PoisonError, mpsc},
};

use rgv_core::{GenomicInterval, TrackId};
use rgv_hts::{AlignmentOpenOptions, AlignmentRecord, AuxField};
use rgv_remote_client::{ServedAlignmentSource, ServedLocation};

/// Reads whose tags are kept after they arrive.
const CACHED_READS: usize = 64;

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
struct ReadKey {
    track: TrackId,
    name: Vec<u8>,
    flags: u16,
    start: u64,
}

/// What the Properties panel shows for a served read's tags.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum ServedTags {
    Loading,
    Ready(Vec<AuxField>),
    Failed(String),
}

type Sources = Arc<Mutex<HashMap<String, ServedAlignmentSource>>>;

pub(crate) struct ServedDetails {
    states: HashMap<ReadKey, ServedTags>,
    order: VecDeque<ReadKey>,
    sender: mpsc::Sender<(ReadKey, ServedTags)>,
    receiver: mpsc::Receiver<(ReadKey, ServedTags)>,
    /// One extra handle per served file, opened on first use, for detail requests only.
    sources: Sources,
}

impl Default for ServedDetails {
    fn default() -> Self {
        let (sender, receiver) = mpsc::channel();
        Self {
            states: HashMap::new(),
            order: VecDeque::new(),
            sender,
            receiver,
            sources: Arc::default(),
        }
    }
}

impl ServedDetails {
    /// The tags of `record`, a read from the served file at `location`; `reference` is the
    /// session's reference location, which a CRAM needs to be decoded.
    pub(crate) fn tags(
        &mut self,
        track: TrackId,
        location: &str,
        reference: Option<&str>,
        record: &AlignmentRecord,
    ) -> ServedTags {
        while let Ok((key, state)) = self.receiver.try_recv() {
            self.remember(key, state);
        }
        let key = ReadKey {
            track,
            name: record.read_name.clone(),
            flags: record.flags.bits(),
            start: record.start,
        };
        if let Some(state) = self.states.get(&key) {
            return state.clone();
        }
        self.remember(key.clone(), ServedTags::Loading);
        let Some(client) = crate::served_client() else {
            return ServedTags::Failed("remote files are not available".to_owned());
        };
        let location = location.to_owned();
        let reference = reference.map(str::to_owned);
        let record = record.clone();
        let sender = self.sender.clone();
        let sources = Arc::clone(&self.sources);
        std::thread::spawn(move || {
            let state = fetch(&client, &sources, &location, reference, &record)
                .map_or_else(ServedTags::Failed, |fields| ServedTags::Ready(fields));
            let _ = sender.send((key, state));
            crate::wake_ui();
        });
        ServedTags::Loading
    }

    fn remember(&mut self, key: ReadKey, state: ServedTags) {
        if self.states.insert(key.clone(), state).is_none() {
            self.order.push_back(key);
        }
        while self.order.len() > CACHED_READS {
            if let Some(oldest) = self.order.pop_front() {
                self.states.remove(&oldest);
            }
        }
    }
}

fn fetch(
    client: &Arc<rgv_remote_client::Client>,
    sources: &Sources,
    location: &str,
    reference: Option<String>,
    record: &AlignmentRecord,
) -> Result<Vec<AuxField>, String> {
    let mut sources = sources.lock().unwrap_or_else(PoisonError::into_inner);
    if !sources.contains_key(location) {
        let parsed = ServedLocation::parse(location).map_err(|error| error.to_string())?;
        let options = AlignmentOpenOptions {
            reference_path: reference.map(PathBuf::from),
            ..AlignmentOpenOptions::default()
        };
        let source = ServedAlignmentSource::open(Arc::clone(client), &parsed, &options)
            .map_err(|error| error.to_string())?;
        sources.insert(location.to_owned(), source);
    }
    let source = sources.get_mut(location).expect("inserted above");
    let interval = GenomicInterval::new(record.contig, record.start, record.start + 1)
        .map_err(|error| error.to_string())?;
    match source.record_details(interval, None, record) {
        Ok(Some(complete)) => Ok(complete.auxiliary_fields),
        Ok(None) => Err("the read was not found on the server".to_owned()),
        Err(error) => Err(error.to_string()),
    }
}
