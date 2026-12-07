//! What the feature and gene tracks hold in the span a comparison shows.
//!
//! The view's own track queries are of the view; a comparison shows another span, the gene
//! and its flanks. One thread with readers of its own answers for it, so it neither waits for
//! nor disturbs the tracks' loading, and a file read once (an unindexed GTF is read whole)
//! stays open for the next span asked of it.

use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, mpsc},
};

use rgv_core::TrackId;
use rgv_engine::{TrackOpenCache, TrackQueryOptions, TrackReader, TrackSnapshotData, TrackSpec};
use rgv_hts::{FeatureRecord, HttpRangeConfig, Strand};

/// Most features of one track drawn; a span holding more says so.
pub(crate) const MAXIMUM_FEATURES: usize = 2_000;

/// One thing drawn in an annotation row: a feature, or a gene with its transcripts merged.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Feature {
    pub(crate) name: Option<String>,
    /// Zero-based, half-open.
    pub(crate) start: u64,
    pub(crate) end: u64,
    /// `Some(true)` forward, `Some(false)` reverse.
    pub(crate) forward: Option<bool>,
    /// Its exons or blocks, sorted and merged; empty when it is one solid interval.
    pub(crate) blocks: Vec<(u64, u64)>,
    /// How many records it stands for: the transcripts of a gene.
    pub(crate) records: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TrackFeatures {
    pub(crate) features: Vec<Feature>,
    /// The span held more than [`MAXIMUM_FEATURES`]; the first of them are kept.
    pub(crate) truncated: bool,
}

/// What is asked, of which track, where. Two requests with the same key are the same work.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(crate) struct FeaturesKey {
    pub(crate) track_id: TrackId,
    pub(crate) path: PathBuf,
    pub(crate) contig: String,
    pub(crate) start: u64,
    pub(crate) end: u64,
}

#[derive(Clone, Debug)]
pub(crate) enum FeaturesState {
    Loading,
    Ready(Arc<TrackFeatures>),
    Failed(Arc<str>),
}

pub(crate) struct FeaturesRequest {
    pub(crate) key: FeaturesKey,
    pub(crate) specification: TrackSpec,
    pub(crate) remote: HttpRangeConfig,
}

type Reply = (FeaturesKey, Result<TrackFeatures, String>);

/// Requests in flight and results held, by key.
pub(crate) struct AnnotationLoader {
    states: HashMap<FeaturesKey, FeaturesState>,
    order: Vec<FeaturesKey>,
    requests: Option<mpsc::Sender<FeaturesRequest>>,
    replies_in: mpsc::Sender<Reply>,
    replies: mpsc::Receiver<Reply>,
}

/// Most results kept before the oldest are dropped.
const MAXIMUM_HELD: usize = 32;

impl Default for AnnotationLoader {
    fn default() -> Self {
        let (replies_in, replies) = mpsc::channel();
        Self {
            states: HashMap::new(),
            order: Vec::new(),
            requests: None,
            replies_in,
            replies,
        }
    }
}

impl AnnotationLoader {
    pub(crate) fn state(&self, key: &FeaturesKey) -> Option<&FeaturesState> {
        self.states.get(key)
    }

    /// Asks for `request` unless it is already held or in flight. The thread that answers is
    /// started with the first request.
    pub(crate) fn ensure(&mut self, request: FeaturesRequest) {
        if self.states.contains_key(&request.key) {
            return;
        }
        let key = request.key.clone();
        self.order.push(key.clone());
        if self.requests.is_none() {
            let (sender, receiver) = mpsc::channel::<FeaturesRequest>();
            let replies = self.replies_in.clone();
            let spawned = std::thread::Builder::new()
                .name("rgv-splice-annotations".to_owned())
                .spawn(move || answer(&receiver, &replies));
            match spawned {
                Ok(_) => self.requests = Some(sender),
                Err(error) => {
                    self.states.insert(
                        key,
                        FeaturesState::Failed(Arc::from(format!(
                            "could not start reading annotations: {error}"
                        ))),
                    );
                    return;
                }
            }
        }
        let sent = self
            .requests
            .as_ref()
            .is_some_and(|requests| requests.send(request).is_ok());
        self.states.insert(
            key,
            if sent {
                FeaturesState::Loading
            } else {
                FeaturesState::Failed(Arc::from("the annotation reader has stopped"))
            },
        );
    }

    /// Takes in what has been answered. Returns whether anything arrived.
    pub(crate) fn poll(&mut self) -> bool {
        let mut arrived = false;
        while let Ok((key, result)) = self.replies.try_recv() {
            arrived = true;
            if let Some(state) = self.states.get_mut(&key) {
                *state = match result {
                    Ok(features) => FeaturesState::Ready(Arc::new(features)),
                    Err(error) => FeaturesState::Failed(Arc::from(error)),
                };
            }
        }
        while self.order.len() > MAXIMUM_HELD {
            let oldest = self.order.remove(0);
            self.states.remove(&oldest);
        }
        arrived
    }

    pub(crate) fn any_loading(&self) -> bool {
        self.states
            .values()
            .any(|state| matches!(state, FeaturesState::Loading))
    }

    /// Forgets a failure so the next `ensure` tries again.
    pub(crate) fn forget_failures(&mut self) {
        self.states
            .retain(|_, state| !matches!(state, FeaturesState::Failed(_)));
        self.order.retain(|key| self.states.contains_key(key));
    }
}

/// Answers requests until the window that asks is gone, keeping each track's reader open.
fn answer(requests: &mpsc::Receiver<FeaturesRequest>, replies: &mpsc::Sender<Reply>) {
    let mut cache = TrackOpenCache::default();
    let mut readers: HashMap<TrackId, (PathBuf, Box<dyn TrackReader>)> = HashMap::new();
    while let Ok(request) = requests.recv() {
        let key = request.key.clone();
        let result = (|| {
            if readers
                .get(&key.track_id)
                .is_none_or(|(path, _)| *path != key.path)
            {
                let reader = rgv_engine::open_track_reader(
                    &request.specification,
                    &mut cache,
                    &request.remote,
                )?;
                readers.insert(key.track_id, (key.path.clone(), reader));
            }
            let (_, reader) = readers
                .get_mut(&key.track_id)
                .ok_or_else(|| "the track could not be opened".to_owned())?;
            // The track may spell the sequence's name its own way: the first spelling that
            // holds anything is the one it uses.
            let mut records = Vec::new();
            for spelling in rgv_core::contig_spellings(&key.contig) {
                match reader.query(&spelling, key.start, key.end, &TrackQueryOptions::default())? {
                    TrackSnapshotData::Features(found) if !found.is_empty() => {
                        records = found;
                        break;
                    }
                    TrackSnapshotData::Features(_) => {}
                    _ => return Err("this track holds no features".to_owned()),
                }
            }
            Ok(features_of(&records))
        })();
        if replies.send((key, result)).is_err() {
            return;
        }
    }
}

/// The records as drawn: the transcripts of one gene become one feature with their exons
/// merged; a record that names no gene stays a feature of its own.
pub(crate) fn features_of(records: &[FeatureRecord]) -> TrackFeatures {
    let mut features: Vec<Feature> = Vec::new();
    let mut genes: HashMap<(String, Option<bool>), usize> = HashMap::new();
    for record in records {
        let forward = match record.strand {
            Strand::Forward => Some(true),
            Strand::Reverse => Some(false),
            Strand::Unstranded => None,
        };
        let identity = record.presentation_identity();
        let gene = identity.gene_id.or(identity.display_symbol);
        let name = identity
            .display_symbol
            .or(identity.gene_id)
            .or(identity.record_name)
            .map(str::to_owned);
        let blocks = if record.blocks.len() > 1 {
            record.blocks.clone()
        } else {
            Vec::new()
        };
        if let Some(gene) = gene
            && let Some(&index) = genes.get(&(gene.to_owned(), forward))
            && features[index].start < record.end
            && record.start < features[index].end
        {
            let feature = &mut features[index];
            // A gene of one-block transcripts and of spliced ones keeps every stretch.
            if feature.blocks.is_empty() {
                feature.blocks.push((feature.start, feature.end));
            }
            if blocks.is_empty() {
                feature.blocks.push((record.start, record.end));
            } else {
                feature.blocks.extend(blocks);
            }
            feature.start = feature.start.min(record.start);
            feature.end = feature.end.max(record.end);
            feature.records += 1;
            continue;
        }
        if let Some(gene) = gene {
            genes.insert((gene.to_owned(), forward), features.len());
        }
        features.push(Feature {
            name,
            start: record.start,
            end: record.end,
            forward,
            blocks,
            records: 1,
        });
    }
    for feature in &mut features {
        let span = (feature.start, feature.end);
        feature.blocks = super::axis::merged_exons(span, &feature.blocks);
        if feature.blocks.len() == 1 && feature.blocks[0] == span {
            feature.blocks.clear();
        }
    }
    features.sort_by_key(|feature| (feature.start, feature.end));
    let truncated = features.len() > MAXIMUM_FEATURES;
    features.truncate(MAXIMUM_FEATURES);
    TrackFeatures {
        features,
        truncated,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(
        name: &str,
        gene: Option<&str>,
        start: u64,
        end: u64,
        blocks: &[(u64, u64)],
    ) -> FeatureRecord {
        FeatureRecord {
            contig: "chr1".to_owned(),
            start,
            end,
            name: Some(name.to_owned()),
            feature_type: None,
            score: None,
            strand: Strand::Forward,
            blocks: blocks.to_vec(),
            coding_interval: None,
            peak: None,
            attributes: gene
                .map(|gene| vec![("gene_name".to_owned(), gene.to_owned())])
                .unwrap_or_default(),
        }
    }

    #[test]
    fn a_genes_transcripts_become_one_feature_and_other_records_stay_their_own() {
        let found = features_of(&[
            record("tx2", Some("GENE"), 150, 900, &[(150, 300), (700, 900)]),
            record("tx1", Some("GENE"), 100, 800, &[(100, 300), (600, 800)]),
            record("LTR5", None, 2_000, 2_400, &[]),
            record("LTR5", None, 2_100, 2_300, &[]),
            // The same name far away is another gene, not a part of the first.
            record("tx9", Some("GENE"), 50_000, 51_000, &[]),
        ]);
        assert!(!found.truncated);
        assert_eq!(
            found
                .features
                .iter()
                .map(|feature| (
                    feature.name.as_deref(),
                    feature.start,
                    feature.end,
                    feature.records
                ))
                .collect::<Vec<_>>(),
            vec![
                (Some("GENE"), 100, 900, 2),
                (Some("LTR5"), 2_000, 2_400, 1),
                (Some("LTR5"), 2_100, 2_300, 1),
                (Some("GENE"), 50_000, 51_000, 1),
            ]
        );
        assert_eq!(found.features[0].blocks, vec![(100, 300), (600, 900)]);
        assert!(found.features[1].blocks.is_empty());
        assert_eq!(found.features[0].forward, Some(true));
    }

    #[test]
    fn a_failure_can_be_forgotten_and_asked_again() {
        let mut loader = AnnotationLoader::default();
        let key = FeaturesKey {
            track_id: TrackId::new(1),
            path: PathBuf::from("genes.gtf"),
            contig: "chr1".to_owned(),
            start: 0,
            end: 100,
        };
        loader
            .states
            .insert(key.clone(), FeaturesState::Failed(Arc::from("no file")));
        loader.order.push(key.clone());
        loader.forget_failures();
        assert!(loader.state(&key).is_none());
        assert!(!loader.any_loading());
    }
}
