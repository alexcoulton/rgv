use std::{collections::HashMap, num::NonZeroU32};

use crate::{AlignmentHandle, fingerprint::StableHasher};

/// Which eligible reads receive rows. Sampling is a presentation decision only: evidence,
/// coverage and every exact summary always use the complete eligible population.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ReadSampling {
    /// Every eligible read receives a row.
    #[default]
    Complete,
    /// At most `maximum_reads` reads whose alignment starts fall in one `window_bases` window
    /// receive rows. The retained reads are those with the smallest stable template priority, so
    /// the choice does not depend on decode order and mates share one priority.
    ///
    /// Sampling is template-consistent: once one alignment of a template has been retained or
    /// declined, every other alignment of that template follows the same decision. A window may
    /// therefore hold a few reads beyond `maximum_reads` (mates of templates retained in an
    /// earlier window), but a pair is never shown with one mate silently missing.
    Downsampled {
        window_bases: NonZeroU32,
        maximum_reads: NonZeroU32,
    },
}

impl ReadSampling {
    /// IGV Desktop's documented default: 100 reads per 50-base window.
    pub const DEFAULT_DOWNSAMPLED: Self = Self::Downsampled {
        window_bases: NonZeroU32::new(50).expect("window is non-zero"),
        maximum_reads: NonZeroU32::new(100).expect("read limit is non-zero"),
    };

    #[must_use]
    pub const fn is_downsampled(self) -> bool {
        matches!(self, Self::Downsampled { .. })
    }

    pub(crate) fn write_fingerprint(self, hash: &mut StableHasher) {
        match self {
            Self::Complete => hash.write(&[0]),
            Self::Downsampled {
                window_bases,
                maximum_reads,
            } => {
                hash.write(&[1]);
                hash.write(&window_bases.get().to_le_bytes());
                hash.write(&maximum_reads.get().to_le_bytes());
            }
        }
    }
}

/// Stable, well-mixed sampling priority for one template name. Lower values are retained first.
#[must_use]
pub(crate) fn sampling_priority(read_name: &[u8]) -> u64 {
    let mut value = rgv_model::template_id(read_name).get();
    // SplitMix64 finaliser: FNV alone leaves trailing name characters weakly mixed.
    value = (value ^ (value >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    value = (value ^ (value >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    value ^ (value >> 31)
}

/// The tags a read let go still answers for: those that counts over every read need. They are
/// the strand of a spliced read as aligners write it, which junction counts read.
pub const LIGHT_TAGS_OF_READS_LET_GO: [[u8; 2]; 3] = [*b"XS", *b"TS", *b"ts"];

/// Decides, as reads come off a file, which keep their payload under
/// [`crate::PayloadScope::DrawnReads`].
///
/// A read keeps it if, when met, it is among the `maximum_reads` reads of lowest priority met
/// so far in its window. That is more than sampling will draw, and always includes what it
/// draws: a read among the lowest of the whole window is among the lowest of any part of it,
/// so it was among the lowest met so far whenever it came by, in whatever order and in however
/// many pieces the window was loaded. A deep window keeps a few hundred payloads this way, not
/// its tens of thousands.
///
/// A read sought by name keeps its payload, and so does any read carrying base-modification
/// tags, so that modification counts never meet a read let go.
#[derive(Debug)]
pub struct DrawnReadsThinner {
    rule: crate::DrawnReadsRule,
    /// Per window, the keys of the lowest reads met so far, greatest on top.
    windows: HashMap<u64, std::collections::BinaryHeap<(u64, AlignmentHandle)>>,
    /// Where templates are kept whole: the sampler's own decisions, followed as it makes them.
    whole: WholeTemplates,
}

/// The sampler's whole-template rule, followed as a coordinate-ordered load goes by.
///
/// Sampling visits windows left to right. In each, templates already decided follow that
/// decision and the kept ones take their places first; what is left goes to the templates
/// first met there, lowest priority first. A window is settled once the load has passed it,
/// so the decision for every template first met in it is then known exactly, and a later
/// alignment of that template keeps or loses its payload with certainty. Inside the window
/// still open the answer is not yet known, and a read keeps its payload if its template is
/// among the lowest met there so far, which includes every one that will be kept.
#[derive(Debug, Default)]
struct WholeTemplates {
    /// Settled decisions, by template priority.
    decisions: HashMap<u64, bool>,
    window: Option<u64>,
    /// Alignments in the open window whose template was already kept.
    inherited: u32,
    /// Templates first met in the open window.
    met: std::collections::HashSet<u64>,
    /// The lowest of them so far, greatest on top.
    lowest: std::collections::BinaryHeap<u64>,
}

impl WholeTemplates {
    fn settle(&mut self, maximum: usize) {
        let remaining = maximum.saturating_sub(self.inherited as usize);
        let mut lowest = std::mem::take(&mut self.lowest).into_sorted_vec();
        lowest.truncate(remaining);
        for priority in self.met.drain() {
            self.decisions
                .insert(priority, lowest.binary_search(&priority).is_ok());
        }
        self.inherited = 0;
    }

    /// Whether sampling may draw a read of this template starting in `window`.
    fn may_draw(&mut self, priority: u64, window: u64, maximum: usize) -> bool {
        if self.window.is_some_and(|open| open < window) {
            self.settle(maximum);
        }
        // A window before the open one would mean the load is not in coordinate order; the
        // read is then judged with the open window, which only keeps more.
        self.window = Some(self.window.map_or(window, |open| open.max(window)));
        match self.decisions.get(&priority) {
            Some(true) => {
                self.inherited = self.inherited.saturating_add(1);
                true
            }
            Some(false) => false,
            None if !self.met.insert(priority) => {
                // Another alignment of a template first met in this window.
                self.lowest.len() < maximum
                    || self
                        .lowest
                        .peek()
                        .is_some_and(|greatest| priority <= *greatest)
            }
            None if self.lowest.len() < maximum => {
                self.lowest.push(priority);
                true
            }
            None if self
                .lowest
                .peek()
                .is_some_and(|greatest| priority < *greatest) =>
            {
                self.lowest.pop();
                self.lowest.push(priority);
                true
            }
            None => false,
        }
    }
}

impl DrawnReadsThinner {
    #[must_use]
    pub fn new(rule: crate::DrawnReadsRule) -> Self {
        Self {
            rule,
            windows: HashMap::new(),
            whole: WholeTemplates::default(),
        }
    }

    #[must_use]
    pub const fn rule(&self) -> &crate::DrawnReadsRule {
        &self.rule
    }

    /// Whether the read keeps its payload. Each read is offered once, in the order met.
    /// `passes_filter`: whether it passes the rule's view filter. One that does not is never
    /// drawn, so it keeps nothing and takes no place in its window.
    pub fn keeps(
        &mut self,
        read_name: &[u8],
        start: u64,
        handle: AlignmentHandle,
        carries_modifications: bool,
        passes_filter: bool,
    ) -> bool {
        if !passes_filter {
            return false;
        }
        let limit = self.rule.maximum_reads.get() as usize;
        let sought = self
            .rule
            .sought_template
            .is_some_and(|sought| rgv_model::template_id(read_name).get() == sought);
        if self.rule.keep_templates_whole {
            let priority = sampling_priority(read_name);
            if sought {
                self.whole.decisions.insert(priority, true);
            }
            let window = start / u64::from(self.rule.window_bases.get());
            return self.whole.may_draw(priority, window, limit) || carries_modifications;
        }
        // Counted in its window whatever else keeps it, so the window's lowest stay the lowest.
        let lowest = self
            .windows
            .entry(start / u64::from(self.rule.window_bases.get()))
            .or_default();
        let key = (sampling_priority(read_name), handle);
        let among_lowest = if lowest.len() < limit {
            lowest.push(key);
            true
        } else if lowest.peek().is_some_and(|greatest| key < *greatest) {
            lowest.pop();
            lowest.push(key);
            true
        } else {
            false
        };
        among_lowest || carries_modifications || sought
    }

    /// Forgets windows wholly before `start`: a coordinate-ordered stream will not return.
    pub fn forget_before(&mut self, start: u64) {
        let window = start / u64::from(self.rule.window_bases.get());
        self.windows.retain(|known, _| *known >= window);
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct SamplingCandidate {
    pub handle: AlignmentHandle,
    pub start: u64,
    /// Template priority; every alignment of one template carries the same value.
    pub priority: u64,
    /// A decision already made for this candidate's template outside this call (its mate holds,
    /// or was declined, a row in an incumbent atlas). It overrides the window capacity.
    pub decided: Option<bool>,
}

/// Returns one retain flag per candidate. `occupied` reports reads already holding rows in a
/// window (incumbent rows are never withdrawn by a later extension).
///
/// Windows are visited left to right. Within a window, candidates whose template was already
/// decided (by `decided`, or in an earlier window) follow that decision first; the remaining
/// capacity then goes to undecided templates in priority order, and each such decision is
/// remembered for the template's other alignments.
///
/// `keep_templates_whole`: a template's first decision is followed by its other alignments,
/// so a pair is never drawn with one mate missing. That depends on which alignment is met
/// first, so it is used only where reads are drawn joined (as pairs, or linked), which is
/// where it shows. Otherwise each read is decided in its own window, by its own priority,
/// and the answer is the same however the window was reached.
pub(crate) fn retained_by_sampling(
    sampling: ReadSampling,
    candidates: &[SamplingCandidate],
    occupied: &HashMap<u64, u32>,
    keep_templates_whole: bool,
) -> Vec<bool> {
    let ReadSampling::Downsampled {
        window_bases,
        maximum_reads,
    } = sampling
    else {
        return vec![true; candidates.len()];
    };
    let window = u64::from(window_bases.get());
    let mut order = (0..candidates.len()).collect::<Vec<_>>();
    order.sort_unstable_by_key(|index| {
        let candidate = candidates[*index];
        (
            candidate.start / window,
            candidate.priority,
            candidate.handle,
        )
    });
    // Template decisions, keyed by the shared template priority.
    let mut decisions = candidates
        .iter()
        .filter_map(|candidate| candidate.decided.map(|kept| (candidate.priority, kept)))
        .collect::<HashMap<u64, bool>>();
    let mut retained = vec![false; candidates.len()];
    if !keep_templates_whole {
        for members in order.chunk_by(|left, right| {
            candidates[*left].start / window == candidates[*right].start / window
        }) {
            let candidate_window = candidates[members[0]].start / window;
            let mut remaining = maximum_reads
                .get()
                .saturating_sub(occupied.get(&candidate_window).copied().unwrap_or(0));
            // A read already decided for (one sought by name) takes its place first.
            for index in members.iter().copied() {
                if candidates[index].decided == Some(true) {
                    retained[index] = true;
                    remaining = remaining.saturating_sub(1);
                }
            }
            // `members` is in priority order: the lowest undecided take what is left.
            for index in members.iter().copied() {
                if candidates[index].decided.is_none() && remaining > 0 {
                    retained[index] = true;
                    remaining -= 1;
                }
            }
        }
        return retained;
    }
    for members in order.chunk_by(|left, right| {
        candidates[*left].start / window == candidates[*right].start / window
    }) {
        let candidate_window = candidates[members[0]].start / window;
        let mut remaining = maximum_reads
            .get()
            .saturating_sub(occupied.get(&candidate_window).copied().unwrap_or(0));
        // Templates decided elsewhere claim their place before any new template competes.
        for index in members.iter().copied() {
            if decisions.get(&candidates[index].priority) == Some(&true) {
                retained[index] = true;
                remaining = remaining.saturating_sub(1);
            }
        }
        for index in members.iter().copied() {
            let priority = candidates[index].priority;
            match decisions.get(&priority) {
                // Retained above, or a second alignment of a template retained in this window.
                Some(true) => retained[index] = true,
                Some(false) => {}
                None => {
                    let kept = remaining > 0;
                    remaining = remaining.saturating_sub(u32::from(kept));
                    decisions.insert(priority, kept);
                    retained[index] = kept;
                }
            }
        }
    }
    retained
}

#[must_use]
pub(crate) fn sampling_window(sampling: ReadSampling, start: u64) -> Option<u64> {
    match sampling {
        ReadSampling::Complete => None,
        ReadSampling::Downsampled { window_bases, .. } => {
            Some(start / u64::from(window_bases.get()))
        }
    }
}

/// Alignment starts belonging to one sampling window.
#[must_use]
pub(crate) fn sampling_window_starts(
    sampling: ReadSampling,
    window: u64,
) -> Option<std::ops::Range<u64>> {
    match sampling {
        ReadSampling::Complete => None,
        ReadSampling::Downsampled { window_bases, .. } => {
            let width = u64::from(window_bases.get());
            let start = window.checked_mul(width)?;
            Some(start..start.saturating_add(width))
        }
    }
}

#[cfg(test)]
mod thinner_tests {
    use std::num::NonZeroU32;

    use super::*;

    fn handle(index: u64) -> AlignmentHandle {
        AlignmentHandle::new(
            crate::AlignmentSourceRevision::new(
                crate::SourceFingerprint::new(crate::RevisionFingerprint::new(1, 2)),
                crate::RevisionFingerprint::new(3, 4),
            ),
            rgv_model::AlignmentSourcePosition::bam_virtual_offset(index),
        )
    }

    /// Where templates are kept whole, the loader follows the sampler's decisions as it goes.
    /// Letting go the reads it lets go must leave what sampling draws exactly as it would be
    /// with every read held: pairs spread over windows, mates sharing a window, deep windows
    /// whose places are taken by mates of pairs met earlier, and a read asked for by name.
    #[test]
    fn whole_template_thinning_never_changes_what_sampling_draws() {
        let mut state = 0x9e37_79b9_7f4a_7c15_u64;
        let mut below = |bound: u64| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (state >> 33) % bound
        };
        let (mut let_go, mut drawn_reads) = (0_usize, 0_usize);
        for case in 0..80_u64 {
            let maximum = 2 + below(6) as u32;
            let sampling = ReadSampling::Downsampled {
                window_bases: NonZeroU32::new(50).unwrap(),
                maximum_reads: NonZeroU32::new(maximum).unwrap(),
            };
            // Alignments as (name, start), one to three per template, a few windows apart.
            let mut reads = Vec::<(Vec<u8>, u64)>::new();
            for template in 0..(20 + below(120)) {
                let name = format!("case{case}-t{template}").into_bytes();
                let start = below(400);
                reads.push((name.clone(), start));
                for _ in 0..below(3) {
                    reads.push((name.clone(), start + below(130)));
                }
            }
            reads.sort_by_key(|(_, start)| *start);
            let sought =
                (below(3) == 0).then(|| reads[below(reads.len() as u64) as usize].0.clone());
            let rule = crate::DrawnReadsRule {
                window_bases: NonZeroU32::new(50).unwrap(),
                maximum_reads: NonZeroU32::new(maximum).unwrap(),
                sought_template: sought
                    .as_ref()
                    .map(|name| rgv_model::template_id(name).get()),
                view_filter: crate::AlignmentViewFilterContract::default(),
                allele_tally: None,
                keep_templates_whole: true,
                kept_tags: std::sync::Arc::from([]),
            };
            let candidates = |holds: &dyn Fn(usize) -> bool| {
                reads
                    .iter()
                    .enumerate()
                    .map(|(index, (name, start))| SamplingCandidate {
                        handle: handle(index as u64),
                        start: *start,
                        priority: sampling_priority(name),
                        // As the layout marks them: a sought read is drawn, and a read whose
                        // payload was let go is not.
                        decided: if sought.as_ref() == Some(name) {
                            Some(true)
                        } else if !holds(index) {
                            Some(false)
                        } else {
                            None
                        },
                    })
                    .collect::<Vec<_>>()
            };
            let every_read_held =
                retained_by_sampling(sampling, &candidates(&|_| true), &HashMap::new(), true);
            let mut thinner = DrawnReadsThinner::new(rule);
            let kept = reads
                .iter()
                .enumerate()
                .map(|(index, (name, start))| {
                    thinner.keeps(name, *start, handle(index as u64), false, true)
                })
                .collect::<Vec<_>>();
            let thinned = retained_by_sampling(
                sampling,
                &candidates(&|index| kept[index]),
                &HashMap::new(),
                true,
            );
            assert_eq!(thinned, every_read_held, "case {case}");
            for (index, drawn) in every_read_held.iter().enumerate() {
                assert!(
                    !drawn || kept[index],
                    "case {case}: a drawn read was let go"
                );
            }
            let_go += kept.iter().filter(|kept| !**kept).count();
            drawn_reads += every_read_held.iter().filter(|drawn| **drawn).count();
        }
        // Vacuous unless reads were both drawn and let go.
        assert!(
            let_go > 1000 && drawn_reads > 1000,
            "{let_go} {drawn_reads}"
        );
    }

    #[test]
    fn what_sampling_draws_always_kept_its_payload_however_the_window_was_loaded() {
        let rule = crate::DrawnReadsRule {
            window_bases: NonZeroU32::new(50).unwrap(),
            maximum_reads: NonZeroU32::new(10).unwrap(),
            sought_template: None,
            view_filter: crate::AlignmentViewFilterContract::default(),
            allele_tally: None,
            keep_templates_whole: false,
            kept_tags: std::sync::Arc::from([]),
        };
        let reads = (0..500_u64)
            .map(|index| {
                (
                    format!("read-{index}").into_bytes(),
                    100 + index % 40,
                    handle(index),
                )
            })
            .collect::<Vec<_>>();
        // What sampling draws: the ten of lowest key in the one window.
        let mut keys = reads
            .iter()
            .map(|(name, _, handle)| (sampling_priority(name), *handle))
            .collect::<Vec<_>>();
        keys.sort_unstable();
        let drawn = keys[..10]
            .iter()
            .map(|(_, handle)| *handle)
            .collect::<Vec<_>>();
        // Met forwards, backwards, and in two pieces by different loaders.
        let orders: [Vec<usize>; 3] = [
            (0..500).collect(),
            (0..500).rev().collect(),
            (250..500).chain(0..250).collect(),
        ];
        for (case, order) in orders.iter().enumerate() {
            let mut thinner = DrawnReadsThinner::new(rule.clone());
            let mut kept = Vec::new();
            for (step, index) in order.iter().enumerate() {
                if case == 2 && step == 250 {
                    // A second loader, which met none of the first's reads.
                    thinner = DrawnReadsThinner::new(rule.clone());
                }
                let (name, start, handle) = &reads[*index];
                if thinner.keeps(name, *start, *handle, false, true) {
                    kept.push(*handle);
                }
            }
            assert!(
                drawn.iter().all(|handle| kept.contains(handle)),
                "case {case}"
            );
            // And far fewer than the window holds.
            assert!(kept.len() < 120, "case {case} kept {}", kept.len());
        }
    }

    #[test]
    fn a_sought_read_and_a_read_with_modifications_keep_their_payload() {
        let rule = crate::DrawnReadsRule {
            window_bases: NonZeroU32::new(50).unwrap(),
            maximum_reads: NonZeroU32::new(1).unwrap(),
            sought_template: Some(rgv_model::template_id(b"wanted").get()),
            view_filter: crate::AlignmentViewFilterContract::default(),
            allele_tally: None,
            keep_templates_whole: false,
            kept_tags: std::sync::Arc::from([]),
        };
        let mut thinner = DrawnReadsThinner::new(rule.clone());
        // The window's one place goes to the lowest key; later reads of higher key lose it.
        let mut names = (0..50)
            .map(|index| format!("r{index}").into_bytes())
            .collect::<Vec<_>>();
        names.sort_by_key(|name| sampling_priority(name));
        assert!(thinner.keeps(&names[0], 10, handle(0), false, true));
        assert!(!thinner.keeps(&names[40], 11, handle(1), false, true));
        assert!(thinner.keeps(&names[41], 12, handle(2), true, true));
        assert!(thinner.keeps(b"wanted", 13, handle(3), false, true));
        // A read the filter hides keeps nothing and takes no place: the next of low key
        // still gets the window's place.
        let mut filtered = DrawnReadsThinner::new(rule.clone());
        assert!(!filtered.keeps(&names[0], 10, handle(0), true, false));
        assert!(filtered.keeps(&names[1], 10, handle(1), false, true));
    }
}

#[cfg(test)]
mod tests {
    use rgv_model::AlignmentSourcePosition;

    use super::*;
    use crate::{AlignmentSourceRevision, RevisionFingerprint, SourceFingerprint};

    fn candidate(offset: u64, start: u64, name: &str) -> SamplingCandidate {
        SamplingCandidate {
            handle: AlignmentHandle::new(
                AlignmentSourceRevision::new(
                    SourceFingerprint::new(RevisionFingerprint::new(1, 2)),
                    RevisionFingerprint::new(3, 4),
                ),
                AlignmentSourcePosition::bam_virtual_offset(offset),
            ),
            start,
            priority: sampling_priority(name.as_bytes()),
            decided: None,
        }
    }

    fn sampling(window: u32, maximum: u32) -> ReadSampling {
        ReadSampling::Downsampled {
            window_bases: NonZeroU32::new(window).unwrap(),
            maximum_reads: NonZeroU32::new(maximum).unwrap(),
        }
    }

    #[test]
    fn complete_retains_everything() {
        let candidates = (0..10)
            .map(|index| candidate(index, 5, &format!("r{index}")))
            .collect::<Vec<_>>();
        assert!(
            retained_by_sampling(ReadSampling::Complete, &candidates, &HashMap::new(), true)
                .into_iter()
                .all(|kept| kept)
        );
    }

    #[test]
    fn each_window_is_capped_independently_of_input_order() {
        let mut candidates = (0..40)
            .map(|index| candidate(index, index % 2 * 50 + index % 7, &format!("read-{index}")))
            .collect::<Vec<_>>();
        let forward = retained_by_sampling(sampling(50, 3), &candidates, &HashMap::new(), true);
        let kept = |flags: &[bool], candidates: &[SamplingCandidate]| {
            let mut handles = candidates
                .iter()
                .zip(flags)
                .filter_map(|(candidate, kept)| kept.then_some(candidate.handle))
                .collect::<Vec<_>>();
            handles.sort_unstable();
            handles
        };
        let expected = kept(&forward, &candidates);
        assert_eq!(expected.len(), 6);
        candidates.reverse();
        let reversed = retained_by_sampling(sampling(50, 3), &candidates, &HashMap::new(), true);
        assert_eq!(kept(&reversed, &candidates), expected);
    }

    #[test]
    fn incumbent_rows_consume_window_capacity() {
        let candidates = (0..5)
            .map(|index| candidate(index, 120, &format!("n{index}")))
            .collect::<Vec<_>>();
        let occupied = HashMap::from([(2_u64, 2_u32)]);
        let retained = retained_by_sampling(sampling(50, 3), &candidates, &occupied, true);
        assert_eq!(retained.into_iter().filter(|kept| *kept).count(), 1);
    }

    #[test]
    fn mates_are_retained_or_declined_together_across_windows() {
        // Window 0 is crowded (cap 2), window 3 is nearly empty. Every template has its left
        // mate in window 0 and its right mate in window 3.
        let templates = (0..12)
            .map(|index| format!("pair-{index}"))
            .collect::<Vec<_>>();
        let mut candidates = Vec::new();
        for (index, name) in templates.iter().enumerate() {
            let index = index as u64;
            candidates.push(candidate(index * 2, 10 + index, name));
            candidates.push(candidate(index * 2 + 1, 160 + index, name));
        }
        let retained = retained_by_sampling(sampling(50, 2), &candidates, &HashMap::new(), true);
        for pair in retained.chunks(2) {
            assert_eq!(pair[0], pair[1], "mates must share one sampling decision");
        }
        // The crowded window decides: exactly its cap of templates survive, with both mates.
        assert_eq!(retained.iter().filter(|kept| **kept).count(), 4);
    }

    #[test]
    fn an_incumbent_template_decision_overrides_window_capacity() {
        let mut candidates = (0..6)
            .map(|index| candidate(index, 120 + index, &format!("n{index}")))
            .collect::<Vec<_>>();
        // The window is already full, yet the mate of a displayed read must join it, and the
        // mate of a declined read must stay out even though it has the best priority left.
        let occupied = HashMap::from([(2_u64, 3_u32)]);
        candidates[4].decided = Some(true);
        let best = (0..6)
            .filter(|index| *index != 4)
            .min_by_key(|index| candidates[*index].priority)
            .unwrap();
        candidates[best].decided = Some(false);
        let retained = retained_by_sampling(sampling(50, 3), &candidates, &occupied, true);
        assert_eq!(retained, (0..6).map(|index| index == 4).collect::<Vec<_>>());

        let roomy = retained_by_sampling(sampling(50, 4), &candidates, &HashMap::new(), true);
        assert!(roomy[4]);
        assert!(!roomy[best]);
        assert_eq!(roomy.iter().filter(|kept| **kept).count(), 4);
    }

    #[test]
    fn mates_share_one_priority() {
        assert_eq!(
            sampling_priority(b"template"),
            sampling_priority(b"template")
        );
        assert_ne!(
            sampling_priority(b"template1"),
            sampling_priority(b"template2")
        );
    }
}
