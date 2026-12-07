//! Isoforms as the reads show them: reads grouped by the chain of introns each one crosses.
//!
//! A long read crosses every junction of the transcript it came from, so reads with the same
//! chain of introns are copies of one isoform, and counting the groups says which isoforms a
//! sample uses. A short read crosses one junction or two and says nothing about which junctions
//! occur together; a sample of short reads is therefore not grouped, and says so.
//!
//! Two things are judgement, and are kept visible:
//!
//! * Splice sites a base or two apart can be one site misaligned or two real sites (acceptors
//!   three bases apart are common). Sites are taken exactly as aligned unless a tolerance is
//!   asked for; with one, a site within it of a better supported site is counted as that site.
//! * A read that lost its start is a copy of a longer isoform with introns missing from one
//!   end. It is kept as a group of its own, and marked when its chain is a run within a longer
//!   chain, since it cannot be told from a real shorter transcript.

use rgv_model::{CigarOp, CigarOpKind};
use std::collections::HashMap;

/// Reads of a sample here beyond which they are not grouped. The reads are held only while
/// they are grouped; a gene deeper than this is counted but not grouped, since the reads kept
/// would be the first by position and not a fair sample.
pub(crate) const MAXIMUM_GROUPED_READS: usize = 40_000;

/// Reads whose middle length is under this many bases are short reads: not grouped.
pub(crate) const LONG_READ_BASES: u32 = 500;

/// The introns of one read, in genome order; zero-based and half-open.
pub(crate) type Chain = Vec<(u64, u64)>;

/// Every read with one chain of introns.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ChainGroup {
    pub(crate) introns: Chain,
    pub(crate) reads: u32,
    /// The middle of where its reads start and of where they end.
    pub(crate) start: u64,
    pub(crate) end: u64,
}

/// One sample's reads over a gene, by chain of introns.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct ReadChains {
    /// Whether the reads were grouped; they are not when there were more than
    /// [`MAXIMUM_GROUPED_READS`].
    pub(crate) grouped: bool,
    pub(crate) groups: Vec<ChainGroup>,
    /// Reads that cross no junction.
    pub(crate) unspliced: u64,
    /// The middle length of the reads, in bases of read.
    pub(crate) read_length: u32,
}

impl ReadChains {
    /// Whether the reads are long enough for a chain to be most of a transcript.
    pub(crate) const fn long_reads(&self) -> bool {
        self.grouped && self.read_length >= LONG_READ_BASES
    }

    /// Reads that cross a junction.
    pub(crate) fn spliced(&self) -> u64 {
        self.groups.iter().map(|group| u64::from(group.reads)).sum()
    }
}

/// The introns an alignment starting at `start` skips, and the bases of read it accounts for.
pub(crate) fn chain_of(start: u64, cigar: &[CigarOp]) -> (Chain, u32) {
    let mut position = start;
    let mut bases = 0_u32;
    let mut introns = Chain::new();
    for op in cigar {
        let length = u64::from(op.len);
        match op.kind {
            CigarOpKind::ReferenceSkip => {
                introns.push((position, position + length));
                position += length;
            }
            CigarOpKind::Match | CigarOpKind::SequenceMatch | CigarOpKind::SequenceMismatch => {
                position += length;
                bases = bases.saturating_add(op.len);
            }
            CigarOpKind::Deletion => position += length,
            CigarOpKind::Insertion | CigarOpKind::SoftClip => {
                bases = bases.saturating_add(op.len);
            }
            CigarOpKind::HardClip | CigarOpKind::Padding => {}
        }
    }
    (introns, bases)
}

fn middle(values: &mut [u64]) -> u64 {
    if values.is_empty() {
        return 0;
    }
    let at = values.len() / 2;
    *values.select_nth_unstable(at).1
}

/// Gathers reads into [`ReadChains`], one read at a time.
#[derive(Default)]
pub(crate) struct ChainTally {
    groups: HashMap<Chain, (Vec<u64>, Vec<u64>)>,
    unspliced: u64,
    lengths: Vec<u64>,
}

impl ChainTally {
    /// Adds the alignment `start..end` with this CIGAR.
    pub(crate) fn add(&mut self, start: u64, end: u64, cigar: &[CigarOp]) {
        let (introns, bases) = chain_of(start, cigar);
        self.lengths.push(u64::from(bases));
        if introns.is_empty() {
            self.unspliced += 1;
            return;
        }
        let (starts, ends) = self.groups.entry(introns).or_default();
        starts.push(start);
        ends.push(end);
    }

    pub(crate) fn finish(mut self) -> ReadChains {
        let mut groups = self
            .groups
            .into_iter()
            .map(|(introns, (mut starts, mut ends))| ChainGroup {
                reads: u32::try_from(starts.len()).unwrap_or(u32::MAX),
                start: middle(&mut starts),
                end: middle(&mut ends),
                introns,
            })
            .collect::<Vec<_>>();
        groups.sort_by(|left, right| {
            right
                .reads
                .cmp(&left.reads)
                .then_with(|| left.introns.cmp(&right.introns))
        });
        ReadChains {
            grouped: true,
            groups,
            unspliced: self.unspliced,
            read_length: u32::try_from(middle(&mut self.lengths)).unwrap_or(u32::MAX),
        }
    }
}

/// One isoform across the samples compared.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct IsoformRow {
    pub(crate) introns: Chain,
    /// Where its reads start and end, in the sample with most of them.
    pub(crate) start: u64,
    pub(crate) end: u64,
    /// Reads in each sample, in the order the samples were given; `None` for a sample whose
    /// reads are not grouped.
    pub(crate) reads: Vec<Option<u32>>,
    /// Its reads as a share of the sample's reads that cross a junction.
    pub(crate) shares: Vec<Option<f32>>,
    /// Every junction joins two exon edges of the gene model.
    pub(crate) known: bool,
    /// Its chain is a run within a longer isoform's chain: it may be that isoform with one
    /// end of the read missing.
    pub(crate) within_longer: bool,
    /// The exons of the gene model it joins, numbered along the transcript, when every
    /// junction joins two of them.
    pub(crate) exon_numbers: Option<Vec<usize>>,
}

impl IsoformRow {
    /// Its exons, in genome order: the ground between its introns, from where its reads
    /// start to where they end.
    pub(crate) fn exons(&self) -> Vec<(u64, u64)> {
        let mut exons = Vec::with_capacity(self.introns.len() + 1);
        let mut from = self
            .start
            .min(self.introns.first().map_or(self.start, |intron| intron.0));
        for &(start, end) in &self.introns {
            exons.push((from, start.max(from)));
            from = end;
        }
        exons.push((from, self.end.max(from)));
        exons
    }

    /// Bases of transcript: its exons' lengths together.
    pub(crate) fn length(&self) -> u64 {
        self.exons().iter().map(|(start, end)| end - start).sum()
    }

    pub(crate) fn total(&self) -> u64 {
        self.reads
            .iter()
            .flatten()
            .map(|reads| u64::from(*reads))
            .sum()
    }

    /// The greatest share less the least, among the samples grouped. Zero with fewer than two.
    pub(crate) fn difference(&self) -> f32 {
        let (least, greatest, count) = self.shares.iter().flatten().fold(
            (f32::INFINITY, f32::NEG_INFINITY, 0_usize),
            |(least, greatest, count), share| (least.min(*share), greatest.max(*share), count + 1),
        );
        if count < 2 { 0.0 } else { greatest - least }
    }

    /// What the isoform is called: the exons of the gene model it has, as runs, or how many
    /// exons it has when some junction joins none.
    pub(crate) fn name(&self) -> String {
        let Some(numbers) = &self.exon_numbers else {
            return format!("{} exons", self.introns.len() + 1);
        };
        let mut sorted = numbers.clone();
        sorted.sort_unstable();
        let mut runs: Vec<(usize, usize)> = Vec::new();
        for number in sorted {
            match runs.last_mut() {
                Some(run) if number == run.1 + 1 => run.1 = number,
                _ => runs.push((number, number)),
            }
        }
        let runs = runs
            .iter()
            .map(|&(from, to)| {
                if from == to {
                    from.to_string()
                } else {
                    format!("{from}\u{2013}{to}")
                }
            })
            .collect::<Vec<_>>();
        format!("Exons {}", runs.join(", "))
    }
}

/// The orders the list of isoforms can be put in.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum IsoformOrder {
    /// Most reads in all samples together first.
    #[default]
    Reads,
    /// Longest transcript first.
    Length,
    /// By where the transcript starts along the genome.
    Start,
    /// By where it ends.
    End,
    /// Most exons first.
    Exons,
    /// The isoforms the samples differ on most first.
    Difference,
    /// Isoforms with a junction that joins no two known exon edges first.
    Unannotated,
}

impl IsoformOrder {
    pub(crate) const ALL: [Self; 7] = [
        Self::Reads,
        Self::Length,
        Self::Start,
        Self::End,
        Self::Exons,
        Self::Difference,
        Self::Unannotated,
    ];

    pub(crate) const fn text(self) -> &'static str {
        match self {
            Self::Reads => "Most reads first",
            Self::Length => "Longest transcript first",
            Self::Start => "Start position",
            Self::End => "End position",
            Self::Exons => "Most exons first",
            Self::Difference => "Biggest difference between samples",
            Self::Unannotated => "Not in the gene model first",
        }
    }
}

/// Where each splice site is counted, when sites within `tolerance` bases of a better
/// supported one are counted as it. Left and right ends of introns are kept apart.
fn site_map(support: &HashMap<u64, u64>, tolerance: u64) -> HashMap<u64, u64> {
    let mut sites = support
        .iter()
        .map(|(site, reads)| (*site, *reads))
        .collect::<Vec<_>>();
    // Best supported first; a tie goes to the lower position, so the result is the same
    // whatever order the sites were met in.
    sites.sort_by(|left, right| right.1.cmp(&left.1).then(left.0.cmp(&right.0)));
    let mut kept: Vec<u64> = Vec::new();
    let mut map = HashMap::with_capacity(sites.len());
    for (site, _) in sites {
        let near = kept
            .iter()
            .copied()
            .filter(|other| other.abs_diff(site) <= tolerance)
            .min_by_key(|other| other.abs_diff(site));
        match near {
            Some(other) => {
                map.insert(site, other);
            }
            None => {
                kept.push(site);
                map.insert(site, site);
            }
        }
    }
    map
}

/// Whether `inner` is a run of consecutive introns within `outer`, and shorter.
fn run_within(inner: &[(u64, u64)], outer: &[(u64, u64)]) -> bool {
    inner.len() < outer.len() && outer.windows(inner.len()).any(|window| window == inner)
}

/// Rows checked against as the longer isoform when marking those that may be partial copies:
/// the best supported, which is where a partial copy's whole isoform is.
const LONGER_ISOFORMS_CHECKED: usize = 300;

/// The isoforms of `samples`, one row each, most reads first.
///
/// A sample is `None` when its reads are not grouped (short reads, too many, or not counted
/// yet). `tolerance` is the bases within which a splice site is counted as a better supported
/// one. `span`, `exons` and `forward` are the gene model's, for saying which exons an isoform
/// has. Isoforms with fewer than `minimum_reads` in every sample are left out.
pub(crate) fn isoform_rows(
    samples: &[Option<&ReadChains>],
    tolerance: u64,
    minimum_reads: u32,
    span: (u64, u64),
    exons: &[(u64, u64)],
    forward: Option<bool>,
) -> Vec<IsoformRow> {
    // Splice sites, and how many reads use each, across the samples together.
    let mut left_support: HashMap<u64, u64> = HashMap::new();
    let mut right_support: HashMap<u64, u64> = HashMap::new();
    for group in samples.iter().flatten().flat_map(|chains| &chains.groups) {
        for &(start, end) in &group.introns {
            *left_support.entry(start).or_default() += u64::from(group.reads);
            *right_support.entry(end).or_default() += u64::from(group.reads);
        }
    }
    let (left_sites, right_sites) = if tolerance == 0 {
        (None, None)
    } else {
        (
            Some(site_map(&left_support, tolerance)),
            Some(site_map(&right_support, tolerance)),
        )
    };
    let settled = |introns: &Chain| -> Chain {
        match (&left_sites, &right_sites) {
            (Some(left), Some(right)) => introns
                .iter()
                .map(|(start, end)| {
                    (
                        left.get(start).copied().unwrap_or(*start),
                        right.get(end).copied().unwrap_or(*end),
                    )
                })
                // Two sites counted as one can leave an intron with nothing in it.
                .filter(|(start, end)| start < end)
                .collect(),
            _ => introns.clone(),
        }
    };
    // Each isoform: its reads in every sample, and its span in the sample with most.
    struct Gathered {
        reads: Vec<u32>,
        span: (u64, u64),
        most: u32,
    }
    let mut gathered: HashMap<Chain, Gathered> = HashMap::new();
    for (place, chains) in samples.iter().enumerate() {
        let Some(chains) = chains else { continue };
        for group in &chains.groups {
            let introns = settled(&group.introns);
            if introns.is_empty() {
                continue;
            }
            let entry = gathered.entry(introns).or_insert_with(|| Gathered {
                reads: vec![0; samples.len()],
                span: (group.start, group.end),
                most: 0,
            });
            entry.reads[place] += group.reads;
            if group.reads > entry.most {
                entry.most = group.reads;
                entry.span = (group.start, group.end);
            }
        }
    }
    let totals = samples
        .iter()
        .map(|chains| chains.map(ReadChains::spliced))
        .collect::<Vec<_>>();
    let merged = super::axis::merged_exons(span, exons);
    let number = |index: usize| {
        if forward == Some(false) {
            merged.len() - index
        } else {
            index + 1
        }
    };
    let mut rows = gathered
        .into_iter()
        .filter(|(_, gathered)| {
            gathered
                .reads
                .iter()
                .any(|reads| *reads >= minimum_reads.max(1))
        })
        .map(|(introns, gathered)| {
            // The exons of the model it joins: each junction leaves one and enters the next.
            let joined = introns
                .iter()
                .map(|&(start, end)| {
                    Some((
                        merged.iter().position(|exon| exon.1 == start)?,
                        merged.iter().position(|exon| exon.0 == end)?,
                    ))
                })
                .collect::<Option<Vec<_>>>();
            let exon_numbers = joined.as_ref().and_then(|joined| {
                let consecutive = joined.windows(2).all(|pair| pair[0].1 == pair[1].0);
                consecutive.then(|| {
                    let mut numbers = joined.iter().map(|pair| number(pair.0)).collect::<Vec<_>>();
                    numbers.extend(joined.last().map(|pair| number(pair.1)));
                    numbers
                })
            });
            IsoformRow {
                start: gathered.span.0,
                end: gathered.span.1,
                reads: samples
                    .iter()
                    .zip(&gathered.reads)
                    .map(|(chains, reads)| chains.map(|_| *reads))
                    .collect(),
                shares: samples
                    .iter()
                    .zip(&gathered.reads)
                    .zip(&totals)
                    .map(|((chains, reads), total)| {
                        chains.map(|_| match total {
                            Some(total) if *total > 0 => *reads as f32 / *total as f32,
                            _ => 0.0,
                        })
                    })
                    .collect(),
                known: joined.is_some(),
                within_longer: false,
                exon_numbers,
                introns,
            }
        })
        .collect::<Vec<_>>();
    sort_isoform_rows(&mut rows, IsoformOrder::Reads);
    let longer = rows
        .iter()
        .take(LONGER_ISOFORMS_CHECKED)
        .map(|row| row.introns.clone())
        .collect::<Vec<_>>();
    for row in &mut rows {
        row.within_longer = longer.iter().any(|outer| run_within(&row.introns, outer));
    }
    rows
}

/// Puts `rows` in `order`. Rows that tie go most reads first, then by their introns.
pub(crate) fn sort_isoform_rows(rows: &mut [IsoformRow], order: IsoformOrder) {
    rows.sort_by(|left, right| {
        right
            .total()
            .cmp(&left.total())
            .then_with(|| left.introns.cmp(&right.introns))
    });
    match order {
        IsoformOrder::Reads => {}
        IsoformOrder::Length => rows.sort_by_key(|row| std::cmp::Reverse(row.length())),
        IsoformOrder::Start => rows.sort_by_key(|row| row.start),
        IsoformOrder::End => rows.sort_by_key(|row| row.end),
        IsoformOrder::Exons => rows.sort_by_key(|row| std::cmp::Reverse(row.introns.len())),
        IsoformOrder::Difference => {
            rows.sort_by(|left, right| right.difference().total_cmp(&left.difference()));
        }
        IsoformOrder::Unannotated => rows.sort_by_key(|row| row.known),
    }
}

/// The row after (or before) the one with `chosen` introns, stopping at the ends; the first
/// (or the last) when none is chosen.
pub(crate) fn step_isoform(
    rows: &[IsoformRow],
    chosen: Option<&Chain>,
    forward: bool,
) -> Option<Chain> {
    let last = rows.len().checked_sub(1)?;
    let at = chosen.and_then(|chosen| rows.iter().position(|row| &row.introns == chosen));
    let next = match (at, forward) {
        (Some(at), true) => (at + 1).min(last),
        (Some(at), false) => at.saturating_sub(1),
        (None, true) => 0,
        (None, false) => last,
    };
    Some(rows[next].introns.clone())
}

/// A small axis for drawing isoforms one under another: the exons of the gene model to one
/// scale, and every stretch between them the same short width, so a transcript with long
/// introns fits a narrow column and its exons can still be told apart.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SmallAxis {
    /// Genome span and extent in points of each piece, in order.
    pieces: Vec<((u64, u64), (f32, f32))>,
}

impl SmallAxis {
    /// Points given to each stretch between exons.
    const GAP: f32 = 5.0;

    pub(crate) fn new(span: (u64, u64), exons: &[(u64, u64)], width: f32) -> Self {
        let merged = super::axis::merged_exons(span, exons);
        let mut stretches: Vec<((u64, u64), bool)> = Vec::new();
        let mut at = span.0;
        for &(start, end) in &merged {
            if start > at {
                stretches.push(((at, start), false));
            }
            stretches.push(((start, end), true));
            at = end;
        }
        if span.1 > at {
            stretches.push(((at, span.1), false));
        }
        let gaps = stretches.iter().filter(|(_, exon)| !exon).count() as f32;
        let exon_bases = merged.iter().map(|(start, end)| end - start).sum::<u64>() as f32;
        // With no exon known the whole span is one stretch to scale.
        let gap = if exon_bases > 0.0 {
            Self::GAP.min(width / (2.0 * gaps.max(1.0)))
        } else {
            width / gaps.max(1.0)
        };
        let per_base = ((width - gap * gaps).max(0.0)) / exon_bases.max(1.0);
        let mut left = 0.0_f32;
        let pieces = stretches
            .into_iter()
            .map(|((start, end), exon)| {
                let extent = if exon {
                    (end - start) as f32 * per_base
                } else {
                    gap
                };
                let piece = ((start, end), (left, left + extent));
                left += extent;
                piece
            })
            .collect();
        Self { pieces }
    }

    /// Where `position` stands, in points from the axis's left end.
    pub(crate) fn x(&self, position: u64) -> f32 {
        for ((start, end), (left, right)) in &self.pieces {
            if position < *end {
                if position <= *start {
                    return *left;
                }
                let along = (position - start) as f32 / (end - start).max(1) as f32;
                return left + (right - left) * along;
            }
        }
        self.pieces.last().map_or(0.0, |(_, (_, right))| *right)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn op(kind: CigarOpKind, len: u32) -> CigarOp {
        CigarOp { kind, len }
    }

    /// A read of `blocks` aligned bases with `gaps` skipped between them.
    fn spliced(blocks: &[u32], gaps: &[u32]) -> Vec<CigarOp> {
        let mut cigar = Vec::new();
        for (index, block) in blocks.iter().enumerate() {
            cigar.push(op(CigarOpKind::Match, *block));
            if let Some(gap) = gaps.get(index) {
                cigar.push(op(CigarOpKind::ReferenceSkip, *gap));
            }
        }
        cigar
    }

    /// Three exons: 1000-1100, 2000-2100, 3000-3100.
    const EXONS: [(u64, u64); 3] = [(1_000, 1_100), (2_000, 2_100), (3_000, 3_100)];

    fn chains(groups: &[(&[(u64, u64)], u32)]) -> ReadChains {
        ReadChains {
            grouped: true,
            groups: groups
                .iter()
                .map(|(introns, reads)| ChainGroup {
                    introns: introns.to_vec(),
                    reads: *reads,
                    start: introns[0].0 - 100,
                    end: introns[introns.len() - 1].1 + 100,
                })
                .collect(),
            unspliced: 0,
            read_length: 2_000,
        }
    }

    #[test]
    fn a_reads_introns_are_its_skips_and_its_length_is_its_bases_of_read() {
        let cigar = vec![
            op(CigarOpKind::SoftClip, 5),
            op(CigarOpKind::Match, 100),
            op(CigarOpKind::ReferenceSkip, 900),
            op(CigarOpKind::Match, 40),
            op(CigarOpKind::Deletion, 3),
            op(CigarOpKind::Insertion, 2),
            op(CigarOpKind::Match, 57),
            op(CigarOpKind::ReferenceSkip, 900),
            op(CigarOpKind::SequenceMatch, 100),
            op(CigarOpKind::HardClip, 9),
        ];
        let (introns, bases) = chain_of(1_000, &cigar);
        // 1000 + 100 = 1100; + 900 = 2000; + 40 + 3 + 57 = 2100; + 900 = 3000.
        assert_eq!(introns, vec![(1_100, 2_000), (2_100, 3_000)]);
        assert_eq!(bases, 5 + 100 + 40 + 2 + 57 + 100);
    }

    #[test]
    fn reads_with_one_chain_are_one_group_and_unspliced_reads_are_counted_apart() {
        let mut tally = ChainTally::default();
        let full = spliced(&[100, 100, 100], &[900, 900]);
        for start in [1_000, 1_000, 1_002] {
            tally.add(start, start + 2_100, &full);
        }
        tally.add(1_000, 2_100, &spliced(&[100, 100], &[900]));
        tally.add(1_000, 1_100, &spliced(&[100], &[]));
        let chains = tally.finish();
        assert!(chains.grouped);
        assert_eq!(chains.unspliced, 1);
        assert_eq!(chains.spliced(), 4);
        // The two reads from 1000 and the one from 1002 differ in where their introns are.
        assert_eq!(chains.groups[0].reads, 2);
        assert_eq!(
            chains.groups[0].introns,
            vec![(1_100, 2_000), (2_100, 3_000)]
        );
        assert_eq!(
            (chains.groups[0].start, chains.groups[0].end),
            (1_000, 3_100)
        );
        assert_eq!(chains.read_length, 300);
        assert!(!chains.long_reads());
    }

    #[test]
    fn an_isoform_is_named_by_its_exons_and_counted_in_every_sample() {
        let full: &[(u64, u64)] = &[(1_100, 2_000), (2_100, 3_000)];
        let skipping: &[(u64, u64)] = &[(1_100, 3_000)];
        let first = chains(&[(full, 30), (skipping, 10)]);
        let second = chains(&[(skipping, 50)]);
        let rows = isoform_rows(
            &[Some(&first), Some(&second), None],
            0,
            1,
            (0, 10_000),
            &EXONS,
            Some(true),
        );
        assert_eq!(rows.len(), 2);
        // Most reads first: the skipping isoform has 60 in all.
        assert_eq!(rows[0].name(), "Exons 1, 3");
        assert_eq!(rows[0].reads, vec![Some(10), Some(50), None]);
        assert_eq!(rows[0].shares, vec![Some(0.25), Some(1.0), None]);
        assert!((rows[0].difference() - 0.75).abs() < 1.0e-6);
        assert_eq!(rows[1].name(), "Exons 1\u{2013}3");
        assert_eq!(rows[1].reads, vec![Some(30), Some(0), None]);
        // 100 before the first intron, the middle exon, 100 after the last.
        assert_eq!(
            rows[1].exons(),
            vec![(1_000, 1_100), (2_000, 2_100), (3_000, 3_100)]
        );
        assert_eq!(rows[1].length(), 300);
        assert!(rows.iter().all(|row| row.known));
        // On the reverse strand the exons are numbered from the other end.
        let reverse = isoform_rows(&[Some(&second)], 0, 1, (0, 10_000), &EXONS, Some(false));
        assert_eq!(reverse[0].name(), "Exons 1, 3");
    }

    #[test]
    fn an_isoform_with_a_junction_off_the_model_is_named_by_its_exon_count() {
        let novel: &[(u64, u64)] = &[(1_100, 2_000), (2_100, 2_500), (2_600, 3_000)];
        let sample = chains(&[(novel, 5)]);
        let rows = isoform_rows(&[Some(&sample)], 0, 1, (0, 10_000), &EXONS, Some(true));
        assert!(!rows[0].known);
        assert_eq!(rows[0].name(), "4 exons");
    }

    #[test]
    fn a_chain_that_is_a_run_within_a_longer_one_is_marked() {
        let full: &[(u64, u64)] = &[(1_100, 2_000), (2_100, 3_000)];
        let tail: &[(u64, u64)] = &[(2_100, 3_000)];
        let skipping: &[(u64, u64)] = &[(1_100, 3_000)];
        let sample = chains(&[(full, 30), (tail, 8), (skipping, 4)]);
        let rows = isoform_rows(&[Some(&sample)], 0, 1, (0, 10_000), &EXONS, Some(true));
        let marked = |introns: &[(u64, u64)]| {
            rows.iter()
                .find(|row| row.introns == introns)
                .expect("the isoform is listed")
                .within_longer
        };
        assert!(!marked(full));
        assert!(marked(tail));
        // Skipping the middle exon is not a run of the full chain's introns.
        assert!(!marked(skipping));
    }

    #[test]
    fn sites_are_exact_unless_a_tolerance_counts_near_ones_as_the_better_supported() {
        let exact: &[(u64, u64)] = &[(1_100, 2_000), (2_100, 3_000)];
        let shifted: &[(u64, u64)] = &[(1_102, 2_000), (2_100, 2_997)];
        let sample = chains(&[(exact, 40), (shifted, 3)]);
        let apart = isoform_rows(&[Some(&sample)], 0, 1, (0, 10_000), &EXONS, None);
        assert_eq!(apart.len(), 2);
        let together = isoform_rows(&[Some(&sample)], 3, 1, (0, 10_000), &EXONS, None);
        assert_eq!(together.len(), 1);
        assert_eq!(together[0].introns, exact);
        assert_eq!(together[0].reads, vec![Some(43)]);
        // A site further off than the tolerance stays its own.
        let narrow = isoform_rows(&[Some(&sample)], 2, 1, (0, 10_000), &EXONS, None);
        assert_eq!(narrow.len(), 2);
    }

    #[test]
    fn isoforms_under_the_minimum_in_every_sample_are_left_out() {
        let full: &[(u64, u64)] = &[(1_100, 2_000), (2_100, 3_000)];
        let rare: &[(u64, u64)] = &[(1_100, 3_000)];
        let sample = chains(&[(full, 30), (rare, 1)]);
        assert_eq!(
            isoform_rows(&[Some(&sample)], 0, 2, (0, 10_000), &EXONS, None).len(),
            1
        );
        assert_eq!(
            isoform_rows(&[Some(&sample)], 0, 1, (0, 10_000), &EXONS, None).len(),
            2
        );
    }

    #[test]
    fn each_order_puts_the_isoforms_as_it_says() {
        let full: &[(u64, u64)] = &[(1_100, 2_000), (2_100, 3_000)];
        let skipping: &[(u64, u64)] = &[(1_100, 3_000)];
        let novel: &[(u64, u64)] = &[(2_150, 3_000)];
        let first = chains(&[(full, 30), (skipping, 20), (novel, 10)]);
        let second = chains(&[(full, 30), (skipping, 60)]);
        let rows = isoform_rows(
            &[Some(&first), Some(&second)],
            0,
            1,
            (0, 10_000),
            &EXONS,
            Some(true),
        );
        let first_of = |order| {
            let mut rows = rows.clone();
            sort_isoform_rows(&mut rows, order);
            rows[0].introns.clone()
        };
        assert_eq!(first_of(IsoformOrder::Reads), skipping);
        assert_eq!(first_of(IsoformOrder::Length), full);
        assert_eq!(first_of(IsoformOrder::Exons), full);
        assert_eq!(first_of(IsoformOrder::Unannotated), novel);
        assert_eq!(first_of(IsoformOrder::Difference), skipping);
        // The novel isoform's reads start 100 before its intron, at 2050; the others at 1000.
        let mut by_start = rows.clone();
        sort_isoform_rows(&mut by_start, IsoformOrder::Start);
        assert_eq!(
            by_start.last().map(|row| row.introns.clone()),
            Some(novel.to_vec())
        );
    }

    #[test]
    fn stepping_goes_through_the_isoforms_and_stops_at_the_ends() {
        let full: &[(u64, u64)] = &[(1_100, 2_000), (2_100, 3_000)];
        let skipping: &[(u64, u64)] = &[(1_100, 3_000)];
        let sample = chains(&[(full, 30), (skipping, 20)]);
        let rows = isoform_rows(&[Some(&sample)], 0, 1, (0, 10_000), &EXONS, None);
        assert_eq!(step_isoform(&rows, None, true), Some(full.to_vec()));
        assert_eq!(
            step_isoform(&rows, Some(&full.to_vec()), true),
            Some(skipping.to_vec())
        );
        assert_eq!(
            step_isoform(&rows, Some(&skipping.to_vec()), true),
            Some(skipping.to_vec())
        );
        assert_eq!(
            step_isoform(&rows, Some(&full.to_vec()), false),
            Some(full.to_vec())
        );
        assert_eq!(step_isoform(&[], None, true), None);
    }

    #[test]
    fn the_small_axis_draws_exons_to_one_scale_and_the_ground_between_them_short() {
        let axis = SmallAxis::new((0, 10_000), &EXONS, 160.0);
        // Four stretches between and beside the exons, five points each; 140 points for the
        // 300 bases of exon.
        let per_base = 140.0 / 300.0;
        assert!((axis.x(0) - 0.0).abs() < 1.0e-3);
        assert!((axis.x(1_000) - 5.0).abs() < 1.0e-3);
        assert!((axis.x(1_100) - (5.0 + 100.0 * per_base)).abs() < 1.0e-3);
        assert!((axis.x(2_000) - (10.0 + 100.0 * per_base)).abs() < 1.0e-3);
        assert!((axis.x(10_000) - 160.0).abs() < 1.0e-2);
        // Positions run left to right, and one inside an intron is within its short stretch.
        assert!(axis.x(1_500) > axis.x(1_100) && axis.x(1_500) < axis.x(2_000));
    }
}
