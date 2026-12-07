//! Coverage and junction counts for one gene of one alignment track, with no read kept.
//!
//! A region query already counts every eligible read into its coverage and junction
//! summaries and stops keeping reads at its limit. The reads it does keep, up to that limit,
//! are grouped by the introns they cross and let go; what is held afterwards is the counts
//! and the groups, however deep the gene. Each request runs on a
//! thread of its own with its own handle on the file, so it neither waits for nor disturbs the
//! track's read loading.

use std::{
    collections::HashMap,
    num::NonZeroUsize,
    path::PathBuf,
    sync::{Arc, mpsc},
};

use rgv_core::{ContigId, GenomicInterval, TrackId};
use rgv_hts::{
    AlignmentOpenOptions, AlignmentSource as _, ProductionAlignmentSource, QueryOptions,
};
use rgv_model::junction::JunctionEvidence;

/// Most coverage bins asked for across a gene; a bin holds the greatest depth within it.
const MAXIMUM_COVERAGE_BINS: usize = 8_192;

/// What is counted, of which file, where. Two requests with the same key are the same work.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(crate) struct CountsKey {
    pub(crate) track_id: TrackId,
    pub(crate) contig: ContigId,
    pub(crate) start: u64,
    pub(crate) end: u64,
    /// Fingerprint of the track's filter settings; a change of filter is other counts.
    pub(crate) filters: u64,
}

/// One track's counts over one gene.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SpliceCounts {
    pub(crate) start: u64,
    pub(crate) end: u64,
    /// Greatest depth in each of equal bins across `start..end`.
    pub(crate) depths: Vec<u32>,
    pub(crate) junctions: Vec<JunctionEvidence>,
    /// Reads counted.
    pub(crate) reads: u64,
    /// The reads by the chain of introns each crosses, for telling isoforms apart; not
    /// grouped when there were too many to hold at once.
    pub(crate) chains: super::isoforms::ReadChains,
}

impl SpliceCounts {
    /// The greatest depth over the half-open span, 0 where it lies outside the counts.
    pub(crate) fn depth_over(&self, start: u64, end: u64) -> u32 {
        if self.depths.is_empty() || end <= self.start || start >= self.end || start >= end {
            return 0;
        }
        let span = (self.end - self.start) as f64;
        let bins = self.depths.len() as f64;
        let first = (((start.max(self.start) - self.start) as f64 / span) * bins).floor() as usize;
        let last = ((((end.min(self.end) - self.start) as f64 / span) * bins).ceil() as usize)
            .clamp(first + 1, self.depths.len());
        self.depths[first.min(self.depths.len() - 1)..last]
            .iter()
            .copied()
            .max()
            .unwrap_or(0)
    }

    pub(crate) fn maximum_depth(&self) -> u32 {
        self.depths.iter().copied().max().unwrap_or(0)
    }
}

#[derive(Clone, Debug)]
pub(crate) enum CountsState {
    Loading,
    Ready(Arc<SpliceCounts>),
    Failed(Arc<str>),
}

/// Everything a counting thread needs; nothing of the window.
pub(crate) struct CountsRequest {
    pub(crate) key: CountsKey,
    pub(crate) path: PathBuf,
    pub(crate) open_options: AlignmentOpenOptions,
    /// The track's eligibility as a query: flags, mapping quality, auxiliary predicates.
    pub(crate) options: QueryOptions,
}

/// Counts in flight and counts held, by key. Held counts are small; a few dozen are kept.
pub(crate) struct SpliceCountsLoader {
    states: HashMap<CountsKey, CountsState>,
    order: Vec<CountsKey>,
    sender: mpsc::Sender<(CountsKey, Result<SpliceCounts, String>)>,
    receiver: mpsc::Receiver<(CountsKey, Result<SpliceCounts, String>)>,
}

/// Most results kept before the oldest are dropped.
const MAXIMUM_HELD_COUNTS: usize = 48;

impl Default for SpliceCountsLoader {
    fn default() -> Self {
        let (sender, receiver) = mpsc::channel();
        Self {
            states: HashMap::new(),
            order: Vec::new(),
            sender,
            receiver,
        }
    }
}

impl SpliceCountsLoader {
    pub(crate) fn state(&self, key: &CountsKey) -> Option<&CountsState> {
        self.states.get(key)
    }

    /// Starts counting for `request` unless it is already held or in flight.
    pub(crate) fn ensure(&mut self, request: CountsRequest) {
        if self.states.contains_key(&request.key) {
            return;
        }
        let key = request.key.clone();
        self.states.insert(key.clone(), CountsState::Loading);
        self.order.push(key.clone());
        let sender = self.sender.clone();
        let spawned = std::thread::Builder::new()
            .name("rgv-splice-counts".to_owned())
            .spawn(move || {
                let result = count(&request);
                // The window may have gone; there is then nobody to tell.
                let _ = sender.send((request.key, result));
            });
        if let Err(error) = spawned {
            self.states.insert(
                key,
                CountsState::Failed(Arc::from(format!("could not start counting: {error}"))),
            );
        }
    }

    /// Takes in what the counting threads have finished. Returns whether anything arrived.
    pub(crate) fn poll(&mut self) -> bool {
        let mut arrived = false;
        while let Ok((key, result)) = self.receiver.try_recv() {
            arrived = true;
            // A result for a key dropped meanwhile is not put back.
            if let Some(state) = self.states.get_mut(&key) {
                *state = match result {
                    Ok(counts) => CountsState::Ready(Arc::new(counts)),
                    Err(error) => CountsState::Failed(Arc::from(error)),
                };
            }
        }
        while self.order.len() > MAXIMUM_HELD_COUNTS {
            let oldest = self.order.remove(0);
            self.states.remove(&oldest);
        }
        arrived
    }

    pub(crate) fn any_loading(&self) -> bool {
        self.states
            .values()
            .any(|state| matches!(state, CountsState::Loading))
    }

    /// Forgets a failure so the next `ensure` tries again.
    pub(crate) fn forget_failures(&mut self) {
        self.states
            .retain(|_, state| !matches!(state, CountsState::Failed(_)));
        self.order.retain(|key| self.states.contains_key(key));
    }
}

fn count(request: &CountsRequest) -> Result<SpliceCounts, String> {
    let key = &request.key;
    let interval =
        GenomicInterval::new(key.contig, key.start, key.end).map_err(|error| error.to_string())?;
    let mut source = ProductionAlignmentSource::open(&request.path, &request.open_options)
        .map_err(|error| error.to_string())?;
    let bins = usize::try_from(key.end - key.start)
        .unwrap_or(usize::MAX)
        .clamp(1, MAXIMUM_COVERAGE_BINS);
    let options = QueryOptions {
        // The query keeps the reads up to this limit, for grouping them by their introns,
        // and past it keeps none and goes on counting. Kept reads are their places and
        // CIGARs only, and are let go once grouped.
        max_records: NonZeroUsize::new(super::isoforms::MAXIMUM_GROUPED_READS)
            .unwrap_or(NonZeroUsize::MIN),
        coverage_bins: NonZeroUsize::new(bins).unwrap_or(NonZeroUsize::MIN),
        collect_alleles: false,
        collect_modifications: false,
        include_reference: false,
        ..request.options.clone()
    };
    let query = source
        .query(interval, options, &|| true)
        .map_err(|error| error.to_string())?;
    if !query.pileup.provenance.all_eligible_records
        || !query.junctions.provenance.all_eligible_records
    {
        return Err("the counts did not cover every read of the gene".to_owned());
    }
    // Every eligible read was kept, or none was: a part of them would be the first by
    // position, which is not a fair sample of the gene's isoforms.
    let chains = if query.batch.len() == query.stats.records_eligible {
        let mut tally = super::isoforms::ChainTally::default();
        for record in query.batch.records() {
            let flags = record.flags();
            // A read's other alignments are parts of it, not transcripts of their own.
            if flags.is_secondary() || flags.is_supplementary() {
                continue;
            }
            tally.add(record.start(), record.end(), record.cigar());
        }
        tally.finish()
    } else {
        super::isoforms::ReadChains::default()
    };
    Ok(SpliceCounts {
        chains,
        start: key.start,
        end: key.end,
        depths: query.pileup.bins.iter().map(|bin| bin.depth).collect(),
        junctions: query.junctions.junctions,
        reads: query.stats.records_eligible as u64,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn counts(depths: &[u32]) -> SpliceCounts {
        SpliceCounts {
            start: 1_000,
            end: 1_000 + depths.len() as u64 * 10,
            depths: depths.to_vec(),
            junctions: Vec::new(),
            reads: 0,
            chains: crate::splicing::isoforms::ReadChains::default(),
        }
    }

    #[test]
    fn depth_over_a_span_is_the_greatest_of_the_bins_it_touches() {
        // Four bins of ten bases: 1000-1010, 1010-1020, 1020-1030, 1030-1040.
        let counts = counts(&[5, 9, 2, 7]);
        assert_eq!(counts.depth_over(1_000, 1_010), 5);
        assert_eq!(counts.depth_over(1_005, 1_015), 9);
        assert_eq!(counts.depth_over(1_020, 1_040), 7);
        assert_eq!(counts.depth_over(1_021, 1_022), 2);
        assert_eq!(counts.depth_over(0, 5_000), 9);
        assert_eq!(counts.depth_over(0, 1_000), 0);
        assert_eq!(counts.depth_over(1_040, 2_000), 0);
        assert_eq!(counts.maximum_depth(), 9);
    }

    #[test]
    fn a_failure_can_be_forgotten_and_asked_again() {
        let mut loader = SpliceCountsLoader::default();
        let key = CountsKey {
            track_id: TrackId::new(1),
            contig: ContigId::new(0),
            start: 0,
            end: 100,
            filters: 0,
        };
        loader
            .states
            .insert(key.clone(), CountsState::Failed(Arc::from("no file")));
        loader.order.push(key.clone());
        assert!(loader.state(&key).is_some());
        loader.forget_failures();
        assert!(loader.state(&key).is_none());
        assert!(!loader.any_loading());
    }
}
