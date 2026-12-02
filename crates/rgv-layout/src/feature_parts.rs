//! The parts of a feature that can be pointed at on their own.
//!
//! A read is one target with smaller ones on it: each mismatch, insertion and clip. A feature
//! is the same. Its exon blocks and the introns between them are parts; an exon that is partly
//! untranslated divides into its untranslated and coding regions; and at base resolution each
//! codon of the coding sequence is a part. The pointer takes the most specific part under it
//! that is wide enough to aim at, and the whole feature otherwise.
//!
//! Exons and introns are identified by their index in genomic order and numbered, for people,
//! along the transcript: from the left on the forward strand, from the right on the reverse.

use rgv_model::{FeatureRecord, Strand};

use crate::coding_layout::coding_segments;

/// Fewest pixels a part must span to be a target of its own.
pub const MINIMUM_FEATURE_PART_PIXELS: f64 = 4.0;

/// Which stretch of a transcript an exon region belongs to.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum ExonRegion {
    FivePrimeUtr,
    Coding,
    ThreePrimeUtr,
}

impl ExonRegion {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::FivePrimeUtr => "5' UTR",
            Self::Coding => "coding",
            Self::ThreePrimeUtr => "3' UTR",
        }
    }
}

/// One part of a feature.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum FeaturePart {
    /// An exon block, by its index in genomic order.
    Exon(usize),
    /// One region of an exon that holds more than one.
    ExonRegion { exon: usize, region: ExonRegion },
    /// The intron after exon block `0`-based index, in genomic order.
    Intron(usize),
    /// A codon, by its index along the coding sequence from its 5' end.
    Codon(u64),
}

/// The exon blocks of `feature` in genomic order; its whole extent when it has none.
#[must_use]
pub fn feature_blocks(feature: &FeatureRecord) -> Vec<(u64, u64)> {
    let mut blocks = if feature.blocks.is_empty() {
        vec![(feature.start, feature.end)]
    } else {
        feature.blocks.clone()
    };
    blocks.sort_unstable();
    blocks
}

/// The regions of exon block `exon`, in genomic order: untranslated before and after the
/// coding interval and coding within it, as the feature's strand reads them. Empty for a
/// feature without a coding interval.
#[must_use]
pub fn exon_regions(feature: &FeatureRecord, exon: usize) -> Vec<(ExonRegion, (u64, u64))> {
    let Some((coding_start, coding_end)) = feature.coding_interval else {
        return Vec::new();
    };
    let Some(&(start, end)) = feature_blocks(feature).get(exon) else {
        return Vec::new();
    };
    let (before, after) = if feature.strand == Strand::Reverse {
        (ExonRegion::ThreePrimeUtr, ExonRegion::FivePrimeUtr)
    } else {
        (ExonRegion::FivePrimeUtr, ExonRegion::ThreePrimeUtr)
    };
    [
        (before, (start, end.min(coding_start))),
        (
            ExonRegion::Coding,
            (start.max(coding_start), end.min(coding_end)),
        ),
        (after, (start.max(coding_end), end)),
    ]
    .into_iter()
    .filter(|(_, (start, end))| start < end)
    .collect()
}

/// A coding segment (genomic, half-open) and the offset along the coding sequence at which it
/// begins.
type OffsetSegment = ((u64, u64), u64);

/// The coding segments of `feature` in transcript order, each with the offset along the
/// coding sequence at which it begins, and the sequence's length.
fn coding_offsets(feature: &FeatureRecord) -> (Vec<OffsetSegment>, u64) {
    let mut segments = coding_segments(feature);
    if feature.strand == Strand::Reverse {
        segments.reverse();
    }
    let mut length = 0;
    let segments = segments
        .into_iter()
        .map(|segment| {
            let begin = length;
            length += segment.1 - segment.0;
            (segment, begin)
        })
        .collect();
    (segments, length)
}

/// The codon of `feature`'s coding sequence that holds genomic `position`. `None` outside the
/// coding sequence and in the bases left over after its last whole codon.
#[must_use]
pub fn codon_at(feature: &FeatureRecord, position: u64) -> Option<u64> {
    let (segments, length) = coding_offsets(feature);
    let reverse = feature.strand == Strand::Reverse;
    segments
        .iter()
        .find_map(|&((start, end), begin)| {
            (start <= position && position < end).then(|| {
                let within = if reverse {
                    end - 1 - position
                } else {
                    position - start
                };
                (begin + within) / 3
            })
        })
        .filter(|codon| codon * 3 + 3 <= length)
}

/// The genomic pieces of codon `codon`, in genomic order: one, or two where an intron splits it.
#[must_use]
pub fn codon_segments(feature: &FeatureRecord, codon: u64) -> Vec<(u64, u64)> {
    let (segments, length) = coding_offsets(feature);
    let (low, high) = (codon * 3, codon * 3 + 3);
    if high > length {
        return Vec::new();
    }
    let reverse = feature.strand == Strand::Reverse;
    let mut pieces = segments
        .into_iter()
        .filter_map(|((start, end), begin)| {
            let piece_low = low.max(begin);
            let piece_high = high.min(begin + (end - start));
            (piece_low < piece_high).then(|| {
                if reverse {
                    (end - (piece_high - begin), end - (piece_low - begin))
                } else {
                    (start + (piece_low - begin), start + (piece_high - begin))
                }
            })
        })
        .collect::<Vec<_>>();
    pieces.sort_unstable();
    pieces
}

impl FeaturePart {
    /// The genomic pieces of this part of `feature`, in genomic order. Empty when the feature
    /// has no such part.
    #[must_use]
    pub fn segments(self, feature: &FeatureRecord) -> Vec<(u64, u64)> {
        let blocks = feature_blocks(feature);
        match self {
            Self::Exon(exon) => blocks.get(exon).copied().into_iter().collect(),
            Self::ExonRegion { exon, region } => exon_regions(feature, exon)
                .into_iter()
                .filter(|(candidate, _)| *candidate == region)
                .map(|(_, segment)| segment)
                .collect(),
            Self::Intron(intron) => blocks
                .get(intron)
                .zip(blocks.get(intron + 1))
                .map(|(left, right)| (left.1, right.0))
                .filter(|(start, end)| start < end)
                .into_iter()
                .collect(),
            Self::Codon(codon) => codon_segments(feature, codon),
        }
    }

    /// How many bases this part of `feature` holds.
    #[must_use]
    pub fn length(self, feature: &FeatureRecord) -> u64 {
        self.segments(feature)
            .iter()
            .map(|(start, end)| end - start)
            .sum()
    }

    /// This part's name in a few words, for a button: `exon 3`, `intron 2`, `exon 1 5' UTR`,
    /// `codon 27`.
    #[must_use]
    pub fn short_name(self, feature: &FeatureRecord) -> String {
        let exons = feature_blocks(feature).len();
        let along = |index: usize, count: usize| {
            if feature.strand == Strand::Reverse {
                count.saturating_sub(index)
            } else {
                index + 1
            }
        };
        match self {
            Self::Exon(exon) => format!("exon {}", along(exon, exons)),
            Self::ExonRegion { exon, region } => {
                format!("exon {} {}", along(exon, exons), region.label())
            }
            Self::Intron(intron) => {
                format!("intron {}", along(intron, exons.saturating_sub(1)))
            }
            Self::Codon(codon) => format!("codon {}", codon + 1),
        }
    }

    /// What this part of `feature` is called: `Exon 3 of 11`, `Intron 2 of 10`,
    /// `Exon 1 of 4 · 5' UTR`, `Codon 27`.
    #[must_use]
    pub fn describe(self, feature: &FeatureRecord) -> String {
        let exons = feature_blocks(feature).len();
        let along = |index: usize, count: usize| {
            if feature.strand == Strand::Reverse {
                count.saturating_sub(index)
            } else {
                index + 1
            }
        };
        match self {
            Self::Exon(exon) => format!("Exon {} of {exons}", along(exon, exons)),
            Self::ExonRegion { exon, region } => {
                format!(
                    "Exon {} of {exons} · {}",
                    along(exon, exons),
                    region.label()
                )
            }
            Self::Intron(intron) => {
                let introns = exons.saturating_sub(1);
                format!("Intron {} of {introns}", along(intron, introns))
            }
            Self::Codon(codon) => format!("Codon {}", codon + 1),
        }
    }
}

/// The part of `feature` under genomic `position` that is wide enough to aim at when each
/// pixel covers `bases_per_pixel` bases: the codon when `codons` are drawn there, else the
/// region of an exon that holds several, else the exon or intron. `None` where the pointer is
/// simply on the feature: outside it, on a part too narrow to aim at, or on a feature that is
/// a single undivided block.
#[must_use]
pub fn feature_part_at(
    feature: &FeatureRecord,
    position: u64,
    bases_per_pixel: f64,
    codons: bool,
) -> Option<FeaturePart> {
    let wide_enough = |(start, end): (u64, u64)| {
        (end - start) as f64 >= MINIMUM_FEATURE_PART_PIXELS * bases_per_pixel.max(f64::MIN_POSITIVE)
    };
    let blocks = feature_blocks(feature);
    if let Some(exon) = blocks
        .iter()
        .position(|&(start, end)| start <= position && position < end)
    {
        if codons && let Some(codon) = codon_at(feature, position) {
            return Some(FeaturePart::Codon(codon));
        }
        let regions = exon_regions(feature, exon);
        if regions.len() > 1
            && let Some(&(region, segment)) = regions
                .iter()
                .find(|(_, (start, end))| *start <= position && position < *end)
            && wide_enough(segment)
        {
            return Some(FeaturePart::ExonRegion { exon, region });
        }
        // A feature that is one block is not divided into "exon 1 of 1".
        return (blocks.len() > 1 && wide_enough(blocks[exon])).then_some(FeaturePart::Exon(exon));
    }
    blocks
        .windows(2)
        .position(|pair| pair[0].1 <= position && position < pair[1].0)
        .filter(|intron| wide_enough((blocks[*intron].1, blocks[*intron + 1].0)))
        .map(FeaturePart::Intron)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn transcript(
        strand: Strand,
        blocks: &[(u64, u64)],
        coding: Option<(u64, u64)>,
    ) -> FeatureRecord {
        FeatureRecord {
            contig: "chr1".to_owned(),
            start: blocks[0].0,
            end: blocks[blocks.len() - 1].1,
            name: Some("tx".to_owned()),
            feature_type: Some("transcript".to_owned()),
            score: None,
            strand,
            blocks: blocks.to_vec(),
            coding_interval: coding,
            peak: None,
            attributes: Vec::new(),
        }
    }

    #[test]
    fn the_pointer_takes_the_most_specific_part_wide_enough_to_aim_at() {
        // Three exons; the coding sequence starts inside the first and ends inside the third.
        let forward = transcript(
            Strand::Forward,
            &[(100, 200), (300, 400), (500, 600)],
            Some((150, 560)),
        );
        // One base per pixel: every part here is wide enough.
        let at = |position| feature_part_at(&forward, position, 1.0, false);
        assert_eq!(
            at(120),
            Some(FeaturePart::ExonRegion {
                exon: 0,
                region: ExonRegion::FivePrimeUtr
            })
        );
        assert_eq!(
            at(180),
            Some(FeaturePart::ExonRegion {
                exon: 0,
                region: ExonRegion::Coding
            })
        );
        // The middle exon is all coding: it is one part.
        assert_eq!(at(350), Some(FeaturePart::Exon(1)));
        assert_eq!(at(250), Some(FeaturePart::Intron(0)));
        assert_eq!(
            at(580),
            Some(FeaturePart::ExonRegion {
                exon: 2,
                region: ExonRegion::ThreePrimeUtr
            })
        );
        assert_eq!(at(50), None);
        assert_eq!(at(700), None);

        // Zoomed out to fifty bases a pixel the regions and exons are under four pixels wide:
        // the pointer is on the feature.
        assert_eq!(feature_part_at(&forward, 180, 50.0, false), None);
        assert_eq!(feature_part_at(&forward, 250, 50.0, false), None);
        // At twenty, the 100-base exon is five pixels: the exon, though not its 50-base regions.
        assert_eq!(
            feature_part_at(&forward, 180, 20.0, false),
            Some(FeaturePart::Exon(0))
        );

        // Where codons are drawn, the codon is the part. The coding sequence starts at 150.
        assert_eq!(
            feature_part_at(&forward, 150, 0.1, true),
            Some(FeaturePart::Codon(0))
        );
        assert_eq!(
            feature_part_at(&forward, 156, 0.1, true),
            Some(FeaturePart::Codon(2))
        );
        // In the untranslated part there is no codon.
        assert!(matches!(
            feature_part_at(&forward, 120, 0.1, true),
            Some(FeaturePart::ExonRegion { .. })
        ));

        // A feature of one block with no coding interval has no parts.
        let plain = transcript(Strand::Forward, &[(100, 200)], None);
        assert_eq!(feature_part_at(&plain, 150, 1.0, false), None);
    }

    #[test]
    fn parts_are_numbered_along_the_transcript_and_know_their_bases() {
        let blocks = [(100, 200), (300, 400), (500, 600)];
        let forward = transcript(Strand::Forward, &blocks, Some((150, 560)));
        let reverse = transcript(Strand::Reverse, &blocks, Some((150, 560)));
        assert_eq!(FeaturePart::Exon(0).describe(&forward), "Exon 1 of 3");
        assert_eq!(FeaturePart::Exon(0).describe(&reverse), "Exon 3 of 3");
        assert_eq!(FeaturePart::Intron(0).describe(&forward), "Intron 1 of 2");
        assert_eq!(FeaturePart::Intron(0).describe(&reverse), "Intron 2 of 2");
        assert_eq!(FeaturePart::Codon(26).describe(&forward), "Codon 27");
        // On the reverse strand the left end of the first block is the 3' UTR.
        assert_eq!(
            exon_regions(&reverse, 0),
            [
                (ExonRegion::ThreePrimeUtr, (100, 150)),
                (ExonRegion::Coding, (150, 200))
            ]
        );
        assert_eq!(
            FeaturePart::ExonRegion {
                exon: 0,
                region: ExonRegion::ThreePrimeUtr
            }
            .describe(&reverse),
            "Exon 3 of 3 · 3' UTR"
        );
        assert_eq!(FeaturePart::Exon(1).segments(&forward), [(300, 400)]);
        assert_eq!(FeaturePart::Intron(1).segments(&forward), [(400, 500)]);
        assert_eq!(FeaturePart::Intron(2).segments(&forward), []);
        assert_eq!(FeaturePart::Intron(0).length(&forward), 100);
    }

    #[test]
    fn a_codon_split_by_an_intron_is_two_pieces_on_either_strand() {
        // Coding bases: 150..200 (50) then 300..400. Codon 16 covers offsets 48, 49 and 50:
        // two bases at the end of the first exon and one at the start of the second.
        let forward = transcript(
            Strand::Forward,
            &[(100, 200), (300, 400), (500, 600)],
            Some((150, 560)),
        );
        assert_eq!(codon_segments(&forward, 16), [(198, 200), (300, 301)]);
        assert_eq!(codon_at(&forward, 199), Some(16));
        assert_eq!(codon_at(&forward, 300), Some(16));
        assert_eq!(codon_at(&forward, 301), Some(17));
        assert_eq!(codon_at(&forward, 120), None);
        assert_eq!(FeaturePart::Codon(16).length(&forward), 3);
        // Read from the right on the reverse strand: the first codon is the last three
        // coding bases, 557..560.
        let reverse = transcript(
            Strand::Reverse,
            &[(100, 200), (300, 400), (500, 600)],
            Some((150, 560)),
        );
        assert_eq!(codon_segments(&reverse, 0), [(557, 560)]);
        assert_eq!(codon_at(&reverse, 559), Some(0));
        assert_eq!(codon_at(&reverse, 556), Some(1));
        // 60 coding bases in the last exon (500..560): codon 20 starts the middle exon.
        assert_eq!(codon_segments(&reverse, 20), [(397, 400)]);
        // The coding sequence is 50 + 100 + 60 = 210 bases: 70 whole codons, none left over.
        assert_eq!(codon_segments(&forward, 69).len(), 1);
        assert!(codon_segments(&forward, 70).is_empty());
    }
}
