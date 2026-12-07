//! The junctions of a comparison as a table: one row a junction, with its reads in every
//! sample, so they can be put in order and stepped through.
//!
//! The rows are the junctions the plot draws: those with at least the asked reads in some
//! sample. Nothing here reads a file; it arranges the counts the comparison already holds.

use super::counts::SpliceCounts;

/// How many of a junction's two ends are exon edges of the gene model shown.
///
/// The model is every transcript's exons merged, so a known splice site inside a longer exon
/// of another transcript is not an edge of it and counts as not known here.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) enum KnownEnds {
    Neither,
    One,
    Both,
}

impl KnownEnds {
    pub(crate) const fn text(self) -> &'static str {
        match self {
            Self::Both => "both ends are exon edges of the gene model",
            Self::One => "one end is an exon edge of the gene model",
            Self::Neither => "neither end is an exon edge of the gene model",
        }
    }
}

/// One junction across the samples compared.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct JunctionRow {
    /// Zero-based, half-open: the intron's first base and the base after its last.
    pub(crate) start: u64,
    pub(crate) end: u64,
    /// Reads in each sample, in the order the samples were given; `None` while a sample's
    /// counts have not arrived.
    pub(crate) reads: Vec<Option<u32>>,
    /// This junction's reads as a share of all the junction reads counted in each sample, so
    /// samples sequenced to different depths compare.
    pub(crate) shares: Vec<Option<f32>>,
    pub(crate) known: KnownEnds,
    /// The exons it joins, numbered along the transcript, when both ends are exon edges.
    pub(crate) exons: Option<(usize, usize)>,
}

impl JunctionRow {
    pub(crate) const fn length(&self) -> u64 {
        self.end - self.start
    }

    /// Reads in every sample together.
    pub(crate) fn total(&self) -> u64 {
        self.reads
            .iter()
            .flatten()
            .map(|reads| u64::from(*reads))
            .sum()
    }

    /// How far apart the samples are on this junction: the greatest share less the least, among
    /// the samples whose counts are in. Zero with fewer than two.
    pub(crate) fn difference(&self) -> f32 {
        let shares = self.shares.iter().flatten().copied();
        let (least, greatest, count) = shares.fold(
            (f32::INFINITY, f32::NEG_INFINITY, 0_usize),
            |(least, greatest, count), share| (least.min(share), greatest.max(share), count + 1),
        );
        if count < 2 { 0.0 } else { greatest - least }
    }

    /// What the junction is called in the table: the exons it joins, or where it starts.
    pub(crate) fn name(&self) -> String {
        match self.exons {
            Some((from, to)) => format!("Exons {from} to {to}"),
            None => format!("From {}", super::scene::grouped(self.start + 1)),
        }
    }
}

/// The orders the table can be put in.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum JunctionOrder {
    /// Along the genome, by where the junction starts.
    #[default]
    Position,
    /// Longest intron first.
    Length,
    /// Most reads in all samples together first.
    Reads,
    /// The junctions the samples differ on most first.
    Difference,
    /// Junctions that join no two known exon edges first.
    Unannotated,
}

impl JunctionOrder {
    pub(crate) const ALL: [Self; 5] = [
        Self::Position,
        Self::Length,
        Self::Reads,
        Self::Difference,
        Self::Unannotated,
    ];

    pub(crate) const fn text(self) -> &'static str {
        match self {
            Self::Position => "Position",
            Self::Length => "Longest first",
            Self::Reads => "Most reads first",
            Self::Difference => "Biggest difference between samples",
            Self::Unannotated => "Not in the gene model first",
        }
    }
}

/// The junctions drawn for `samples`, one row each, in genome order.
///
/// `span` is what the comparison shows; a junction is listed when some sample has at least
/// `minimum_reads` of it and it lies in the span or has one end in it, which is what the plot
/// draws. `exons` and `forward` are the gene model's, for naming the exons a junction joins.
pub(crate) fn junction_rows(
    samples: &[Option<&SpliceCounts>],
    span: (u64, u64),
    minimum_reads: u32,
    exons: &[(u64, u64)],
    forward: Option<bool>,
) -> Vec<JunctionRow> {
    let minimum = minimum_reads.max(1);
    let drawn = |start: u64, end: u64| {
        (start >= span.0 && end <= span.1) || super::scene::reach_beyond(span, start, end).is_some()
    };
    let mut keys = samples
        .iter()
        .flatten()
        .flat_map(|counts| counts.junctions.iter())
        .filter(|junction| junction.depth >= minimum && drawn(junction.start, junction.end))
        .map(|junction| (junction.start, junction.end))
        .collect::<Vec<_>>();
    keys.sort_unstable();
    keys.dedup();
    // A sample's junction reads, for the share each junction has of them.
    let totals = samples
        .iter()
        .map(|counts| {
            counts.map(|counts| {
                counts
                    .junctions
                    .iter()
                    .filter(|junction| drawn(junction.start, junction.end))
                    .map(|junction| u64::from(junction.depth))
                    .sum::<u64>()
            })
        })
        .collect::<Vec<_>>();
    let merged = super::axis::merged_exons(span, exons);
    let number = |index: usize| {
        if forward == Some(false) {
            merged.len() - index
        } else {
            index + 1
        }
    };
    keys.into_iter()
        .map(|(start, end)| {
            let reads = samples
                .iter()
                .map(|counts| {
                    counts.map(|counts| {
                        counts
                            .junctions
                            .iter()
                            .find(|junction| junction.start == start && junction.end == end)
                            .map_or(0, |junction| junction.depth)
                    })
                })
                .collect::<Vec<_>>();
            let shares = reads
                .iter()
                .zip(&totals)
                .map(|(reads, total)| match (reads, total) {
                    (Some(reads), Some(total)) if *total > 0 => Some(*reads as f32 / *total as f32),
                    (Some(_), Some(_)) => Some(0.0),
                    _ => None,
                })
                .collect();
            let left = merged.iter().position(|exon| exon.1 == start);
            let right = merged.iter().position(|exon| exon.0 == end);
            let known = match (left, right) {
                (Some(_), Some(_)) => KnownEnds::Both,
                (None, None) => KnownEnds::Neither,
                _ => KnownEnds::One,
            };
            let exons = left.zip(right).map(|(left, right)| {
                if forward == Some(false) {
                    (number(right), number(left))
                } else {
                    (number(left), number(right))
                }
            });
            JunctionRow {
                start,
                end,
                reads,
                shares,
                known,
                exons,
            }
        })
        .collect()
}

/// Puts `rows` in `order`. Rows that tie stay in genome order.
pub(crate) fn sort_junction_rows(rows: &mut [JunctionRow], order: JunctionOrder) {
    rows.sort_by_key(|row| (row.start, row.end));
    match order {
        JunctionOrder::Position => {}
        JunctionOrder::Length => rows.sort_by_key(|row| std::cmp::Reverse(row.length())),
        JunctionOrder::Reads => rows.sort_by_key(|row| std::cmp::Reverse(row.total())),
        JunctionOrder::Difference => {
            rows.sort_by(|left, right| right.difference().total_cmp(&left.difference()));
        }
        JunctionOrder::Unannotated => rows.sort_by_key(|row| row.known),
    }
}

/// The row after (or before) the one at `start..end` in `rows`, stopping at the ends; the first
/// row (or the last) when none is chosen. `None` when there are no rows.
pub(crate) fn step(
    rows: &[JunctionRow],
    chosen: Option<(u64, u64)>,
    forward: bool,
) -> Option<(u64, u64)> {
    let last = rows.len().checked_sub(1)?;
    let at = chosen.and_then(|chosen| rows.iter().position(|row| (row.start, row.end) == chosen));
    let next = match (at, forward) {
        (Some(at), true) => (at + 1).min(last),
        (Some(at), false) => at.saturating_sub(1),
        (None, true) => 0,
        (None, false) => last,
    };
    Some((rows[next].start, rows[next].end))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rgv_model::junction::JunctionEvidence;

    fn counts(junctions: &[(u64, u64, u32)]) -> SpliceCounts {
        SpliceCounts {
            start: 0,
            end: 10_000,
            depths: Vec::new(),
            junctions: junctions
                .iter()
                .map(|&(start, end, depth)| JunctionEvidence {
                    start,
                    end,
                    depth,
                    ..JunctionEvidence::default()
                })
                .collect(),
            reads: 0,
            chains: crate::splicing::isoforms::ReadChains::default(),
        }
    }

    /// Three exons: 1000-1100, 2000-2100, 3000-3100.
    const EXONS: [(u64, u64); 3] = [(1_000, 1_100), (2_000, 2_100), (3_000, 3_100)];

    #[test]
    fn a_junction_is_listed_once_with_its_reads_in_every_sample() {
        let first = counts(&[(1_100, 2_000, 40), (2_100, 3_000, 4)]);
        let second = counts(&[(1_100, 2_000, 2), (1_100, 3_000, 30)]);
        let rows = junction_rows(
            &[Some(&first), Some(&second), None],
            (0, 10_000),
            10,
            &EXONS,
            Some(true),
        );
        // 2100-3000 has 4 reads at most, under the minimum, and is not listed.
        assert_eq!(
            rows.iter()
                .map(|row| (row.start, row.end))
                .collect::<Vec<_>>(),
            vec![(1_100, 2_000), (1_100, 3_000)]
        );
        // A sample that has too few of a junction listed for another still shows its count.
        assert_eq!(rows[0].reads, vec![Some(40), Some(2), None]);
        assert_eq!(rows[1].reads, vec![Some(0), Some(30), None]);
        assert_eq!(rows[0].total(), 42);
    }

    #[test]
    fn a_junction_is_named_by_the_exons_it_joins_along_the_transcript() {
        let sample = counts(&[(1_100, 2_000, 20), (1_100, 3_000, 20), (1_150, 2_000, 20)]);
        let forward = junction_rows(&[Some(&sample)], (0, 10_000), 10, &EXONS, Some(true));
        assert_eq!(forward[0].name(), "Exons 1 to 2");
        assert_eq!(forward[1].name(), "Exons 1 to 3");
        assert_eq!(forward[0].known, KnownEnds::Both);
        // One end inside the first intron: not an exon edge, so it is named by its place.
        assert_eq!(forward[2].known, KnownEnds::One);
        assert_eq!(forward[2].name(), "From 1,151");
        // On the reverse strand the exons are numbered from the other end.
        let reverse = junction_rows(&[Some(&sample)], (0, 10_000), 10, &EXONS, Some(false));
        assert_eq!(reverse[0].name(), "Exons 2 to 3");
        assert_eq!(reverse[1].name(), "Exons 1 to 3");
    }

    #[test]
    fn a_share_is_of_the_samples_own_junction_reads_and_the_difference_is_between_shares() {
        // The second sample is ten times as deep and uses the junctions in the same
        // proportion, so the samples do not differ.
        let shallow = counts(&[(1_100, 2_000, 30), (2_100, 3_000, 10)]);
        let deep = counts(&[(1_100, 2_000, 300), (2_100, 3_000, 100)]);
        let same = junction_rows(
            &[Some(&shallow), Some(&deep)],
            (0, 10_000),
            10,
            &EXONS,
            None,
        );
        assert_eq!(same[0].shares, vec![Some(0.75), Some(0.75)]);
        assert!(same[0].difference().abs() < 1.0e-6);
        // A sample that skips the middle exon instead does differ.
        let skipping = counts(&[(1_100, 3_000, 40)]);
        let differing = junction_rows(
            &[Some(&shallow), Some(&skipping)],
            (0, 10_000),
            10,
            &EXONS,
            None,
        );
        let skip = differing
            .iter()
            .find(|row| (row.start, row.end) == (1_100, 3_000))
            .expect("the skipping junction is listed");
        assert!((skip.difference() - 1.0).abs() < 1.0e-6);
        // One sample alone has nothing to differ from.
        let alone = junction_rows(&[Some(&shallow), None], (0, 10_000), 10, &EXONS, None);
        assert!(alone[0].difference().abs() < 1.0e-6);
    }

    #[test]
    fn each_order_puts_the_rows_as_it_says() {
        let first = counts(&[(1_100, 2_000, 50), (1_100, 3_000, 10), (1_150, 2_000, 20)]);
        let second = counts(&[(1_100, 2_000, 50), (1_100, 3_000, 90)]);
        let rows = junction_rows(
            &[Some(&first), Some(&second)],
            (0, 10_000),
            10,
            &EXONS,
            Some(true),
        );
        let ordered = |order| {
            let mut rows = rows.clone();
            sort_junction_rows(&mut rows, order);
            rows.iter()
                .map(|row| (row.start, row.end))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            ordered(JunctionOrder::Position),
            vec![(1_100, 2_000), (1_100, 3_000), (1_150, 2_000)]
        );
        assert_eq!(ordered(JunctionOrder::Length)[0], (1_100, 3_000));
        assert_eq!(ordered(JunctionOrder::Reads)[0], (1_100, 2_000));
        assert_eq!(ordered(JunctionOrder::Difference)[0], (1_100, 3_000));
        assert_eq!(ordered(JunctionOrder::Unannotated)[0], (1_150, 2_000));
    }

    #[test]
    fn stepping_goes_through_the_rows_in_their_order_and_stops_at_the_ends() {
        let sample = counts(&[(1_100, 2_000, 20), (1_100, 3_000, 20), (2_100, 3_000, 20)]);
        let rows = junction_rows(&[Some(&sample)], (0, 10_000), 10, &EXONS, Some(true));
        assert_eq!(step(&rows, None, true), Some((1_100, 2_000)));
        assert_eq!(step(&rows, None, false), Some((2_100, 3_000)));
        assert_eq!(
            step(&rows, Some((1_100, 2_000)), true),
            Some((1_100, 3_000))
        );
        assert_eq!(
            step(&rows, Some((2_100, 3_000)), true),
            Some((2_100, 3_000))
        );
        assert_eq!(
            step(&rows, Some((1_100, 2_000)), false),
            Some((1_100, 2_000))
        );
        // A junction no longer listed starts again from the first.
        assert_eq!(step(&rows, Some((5, 6)), true), Some((1_100, 2_000)));
        assert_eq!(step(&[], None, true), None);
    }
}
