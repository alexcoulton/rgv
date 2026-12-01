//! Fiber-seq molecular annotations: the nucleosomes and methylation-sensitive patches (MSPs)
//! fibertools calls on a read, lifted to reference coordinates.
//!
//! Two encodings are read. The molecular annotation tags (`Ma:Z` with `Aq:B:C`, or the
//! upper-case `MA` and `AQ` of fibertools 0.10 to 0.12) hold
//! `readLength;type[strand][qualities]:start-length,...` sections with one-based starts, where
//! each quality letter takes one `Aq` value per annotation; `fire` entries repeat the MSPs
//! called as FIRE elements and carry their quality. The legacy tags hold zero-based parallel
//! arrays: `ns`/`nl` (nucleosome starts and lengths) and `as`/`al`/`aq` (MSP starts, lengths
//! and FIRE qualities).
//!
//! In both, coordinates are in the orientation of the original molecule, so on a reverse-strand
//! alignment the interval `[s, s+l)` is `[L-(s+l), L-s)` of the stored read sequence of length
//! `L`.

use crate::alignment::{AuxValue, CigarOp, CigarOpKind};

/// Every tag either encoding uses, for a query that must retain them.
pub const FIBERSEQ_TAGS: [[u8; 2]; 9] = [
    *b"MA", *b"AQ", *b"Ma", *b"Aq", *b"ns", *b"nl", *b"as", *b"al", *b"aq",
];

/// Most annotations read from one record.
pub const MAX_MOLECULAR_ANNOTATIONS_PER_RECORD: usize = 100_000;

/// What a read carries at a position, in the order grouping and sorting rank them. A FIRE is
/// an MSP with a FIRE quality.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum MolecularAnnotationKind {
    Fire,
    Msp,
    Nucleosome,
}

impl MolecularAnnotationKind {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Fire => "FIRE",
            Self::Msp => "MSP",
            Self::Nucleosome => "Nucleosome",
        }
    }
}

/// A zero-based, half-open reference interval. `quality` is the FIRE quality of an MSP (0 for
/// an MSP that is not a FIRE, and for a nucleosome).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MolecularInterval {
    pub start: u64,
    pub end: u64,
    pub quality: u8,
}

impl MolecularInterval {
    #[must_use]
    pub const fn contains(self, position: u64) -> bool {
        self.start <= position && position < self.end
    }

    /// FIRE for an MSP with a quality, MSP otherwise.
    #[must_use]
    pub const fn msp_kind(self) -> MolecularAnnotationKind {
        if self.quality > 0 {
            MolecularAnnotationKind::Fire
        } else {
            MolecularAnnotationKind::Msp
        }
    }
}

/// The annotations of one alignment, in reference coordinates.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct MolecularAnnotations {
    pub nucleosomes: Vec<MolecularInterval>,
    pub msps: Vec<MolecularInterval>,
}

impl MolecularAnnotations {
    /// The annotation covering `position`. Where several do, a FIRE wins over another MSP, the
    /// highest-quality FIRE over the others, and an MSP over a nucleosome.
    #[must_use]
    pub fn annotation_at(
        &self,
        position: u64,
    ) -> Option<(MolecularAnnotationKind, MolecularInterval)> {
        let msp = self
            .msps
            .iter()
            .filter(|interval| interval.contains(position))
            .max_by_key(|interval| interval.quality);
        if let Some(msp) = msp {
            return Some((msp.msp_kind(), *msp));
        }
        self.nucleosomes
            .iter()
            .find(|interval| interval.contains(position))
            .map(|interval| (MolecularAnnotationKind::Nucleosome, *interval))
    }

    /// How many MSPs are FIRE elements.
    #[must_use]
    pub fn fire_count(&self) -> usize {
        self.msps.iter().filter(|msp| msp.quality > 0).count()
    }
}

/// Reads the annotations of one alignment from its tags; `None` when it has none, or when they
/// are malformed or stale (an `Ma` read length that disagrees with the stored sequence: the
/// read was rewritten after tagging). The molecular annotation tags take precedence over the
/// legacy ones, and the upper-case spelling over the mixed-case one, each with its own
/// quality tag, as fibertools reads them.
///
/// `sequence_length` is the length of the stored read sequence, soft clips included, or 0
/// when the sequence is absent (the `Ma` tag's own length is then used).
pub fn decode_molecular_annotations<'a>(
    tag: impl Fn([u8; 2]) -> Option<&'a AuxValue>,
    sequence_length: usize,
    reverse: bool,
    start: u64,
    cigar: &[CigarOp],
) -> Option<MolecularAnnotations> {
    let raw = if let Some(AuxValue::String(ma)) = tag(*b"MA") {
        parse_ma(ma, tag(*b"AQ"), sequence_length)?
    } else if let Some(AuxValue::String(ma)) = tag(*b"Ma") {
        parse_ma(ma, tag(*b"Aq"), sequence_length)?
    } else {
        let array = |name: &[u8; 2]| tag(*name).and_then(unsigned_array);
        let pairs = |starts: Option<Vec<u64>>, lengths: Option<Vec<u64>>| match (starts, lengths) {
            (Some(starts), Some(lengths)) if starts.len() == lengths.len() => {
                starts.into_iter().zip(lengths).collect::<Vec<_>>()
            }
            _ => Vec::new(),
        };
        let qualities = array(b"aq").unwrap_or_default();
        RawAnnotations {
            read_length: sequence_length as u64,
            nucleosomes: pairs(array(b"ns"), array(b"nl")),
            msps: pairs(array(b"as"), array(b"al"))
                .into_iter()
                .enumerate()
                .map(|(index, (start, length))| {
                    let quality = qualities.get(index).copied().unwrap_or(0);
                    (start, length, quality.min(255) as u8)
                })
                .collect(),
        }
    };
    if raw.read_length == 0 {
        return None;
    }
    let segments = aligned_read_segments(start, cigar);
    let lift = |read_start: u64, length: u64, quality: u8| {
        let read_end = read_start.checked_add(length)?;
        let (read_start, read_end) = if reverse {
            (
                raw.read_length.checked_sub(read_end)?,
                raw.read_length.checked_sub(read_start)?,
            )
        } else {
            (read_start, read_end)
        };
        if read_end > raw.read_length || read_start >= read_end {
            return None;
        }
        let (start, end) = lift_to_reference(&segments, read_start, read_end)?;
        Some(MolecularInterval {
            start,
            end,
            quality,
        })
    };
    let annotations = MolecularAnnotations {
        nucleosomes: raw
            .nucleosomes
            .iter()
            .filter_map(|(start, length)| lift(*start, *length, 0))
            .collect(),
        msps: raw
            .msps
            .iter()
            .filter_map(|(start, length, quality)| lift(*start, *length, *quality))
            .collect(),
    };
    (!annotations.nucleosomes.is_empty() || !annotations.msps.is_empty()).then_some(annotations)
}

/// Annotations in read coordinates (zero-based start, length), molecule orientation.
struct RawAnnotations {
    read_length: u64,
    nucleosomes: Vec<(u64, u64)>,
    msps: Vec<(u64, u64, u8)>,
}

fn unsigned_array(value: &AuxValue) -> Option<Vec<u64>> {
    match value {
        AuxValue::UnsignedArray(values) => Some(values.clone()),
        AuxValue::SignedArray(values) => values
            .iter()
            .map(|value| u64::try_from(*value).ok())
            .collect(),
        _ => None,
    }
}

fn parse_ma(
    ma: &str,
    qualities: Option<&AuxValue>,
    sequence_length: usize,
) -> Option<RawAnnotations> {
    let qualities = qualities.and_then(unsigned_array);
    let mut sections = ma.split(';');
    let read_length = sections.next()?.parse::<u64>().ok()?;
    if sequence_length > 0 && sequence_length as u64 != read_length {
        return None;
    }
    let mut nucleosomes = Vec::new();
    let mut msps = Vec::new();
    let mut fires = Vec::<(u64, u64, u8)>::new();
    let mut next_quality = 0_usize;
    let mut total = 0_usize;
    for section in sections.filter(|section| !section.is_empty()) {
        let (header, positions) = section.split_once(':')?;
        let strand = header.find(['+', '-', '.']).filter(|index| *index > 0)?;
        let kind = &header[..strand];
        let quality_letters = &header[strand + 1..];
        if !quality_letters
            .bytes()
            .all(|letter| matches!(letter, b'P' | b'Q'))
        {
            return None;
        }
        for position in positions.split(',').filter(|position| !position.is_empty()) {
            let (start, length) = position.split_once('-')?;
            // Starts are one-based.
            let start = start.parse::<u64>().ok()?.checked_sub(1)?;
            let length = length.parse::<u64>().ok()?;
            let quality = if quality_letters.is_empty() {
                0
            } else {
                // fibertools types carry one quality; the first is used.
                let quality = *qualities.as_ref()?.get(next_quality)?;
                next_quality += quality_letters.len();
                quality.min(255) as u8
            };
            total += 1;
            if total > MAX_MOLECULAR_ANNOTATIONS_PER_RECORD {
                return None;
            }
            match kind {
                "nuc" => nucleosomes.push((start, length)),
                "msp" => msps.push((start, length, quality)),
                "fire" => fires.push((start, length, quality)),
                _ => {}
            }
        }
    }
    // A FIRE entry is an exact copy of the MSP called as a FIRE; other MSPs keep their own
    // quality.
    fires.sort_unstable();
    for msp in &mut msps {
        if let Ok(index) = fires.binary_search_by_key(&(msp.0, msp.1), |fire| (fire.0, fire.1)) {
            msp.2 = fires[index].2;
        }
    }
    Some(RawAnnotations {
        read_length,
        nucleosomes,
        msps,
    })
}

/// The aligned blocks of a read as (read start, reference start, length), soft clips counted in
/// the read offsets.
fn aligned_read_segments(start: u64, cigar: &[CigarOp]) -> Vec<(u64, u64, u64)> {
    let mut segments = Vec::new();
    let (mut read, mut reference) = (0_u64, start);
    for operation in cigar {
        let length = u64::from(operation.len);
        match operation.kind {
            CigarOpKind::Match | CigarOpKind::SequenceMatch | CigarOpKind::SequenceMismatch => {
                segments.push((read, reference, length));
                read += length;
                reference += length;
            }
            CigarOpKind::Insertion | CigarOpKind::SoftClip => read += length,
            CigarOpKind::Deletion | CigarOpKind::ReferenceSkip => reference += length,
            CigarOpKind::HardClip | CigarOpKind::Padding => {}
        }
    }
    segments
}

/// Lifts the read interval `[read_start, read_end)` to the reference, spanning any deletion or
/// insertion inside it. `None` when no aligned base falls in it.
fn lift_to_reference(
    segments: &[(u64, u64, u64)],
    read_start: u64,
    read_end: u64,
) -> Option<(u64, u64)> {
    let mut lifted: Option<(u64, u64)> = None;
    for (segment_read, segment_reference, length) in segments {
        let segment_end = segment_read + length;
        if segment_end <= read_start || *segment_read >= read_end {
            continue;
        }
        let start = segment_reference + read_start.max(*segment_read) - segment_read;
        let end = segment_reference + read_end.min(segment_end) - segment_read;
        lifted = Some((lifted.map_or(start, |(first, _)| first), end));
    }
    lifted
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn cigar(operations: &[(CigarOpKind, u32)]) -> Vec<CigarOp> {
        operations
            .iter()
            .map(|(kind, len)| CigarOp {
                kind: *kind,
                len: *len,
            })
            .collect()
    }

    fn decode(
        tags: &[(&[u8; 2], AuxValue)],
        sequence_length: usize,
        reverse: bool,
        cigar: &[CigarOp],
    ) -> Option<MolecularAnnotations> {
        let tags = tags
            .iter()
            .map(|(tag, value)| (**tag, value.clone()))
            .collect::<HashMap<_, _>>();
        decode_molecular_annotations(|tag| tags.get(&tag), sequence_length, reverse, 1_000, cigar)
    }

    fn interval(start: u64, end: u64, quality: u8) -> MolecularInterval {
        MolecularInterval {
            start,
            end,
            quality,
        }
    }

    #[test]
    fn ma_tags_give_nucleosomes_msps_and_fire_qualities() {
        let ma = AuxValue::String("100;nuc+:1-10,31-20;msp+:11-20,61-30;fire+Q:11-20".to_owned());
        let aq = AuxValue::UnsignedArray(vec![200]);
        let annotations = decode(
            &[(b"Ma", ma), (b"Aq", aq)],
            100,
            false,
            &cigar(&[(CigarOpKind::Match, 100)]),
        )
        .unwrap();
        assert_eq!(
            annotations.nucleosomes,
            [interval(1_000, 1_010, 0), interval(1_030, 1_050, 0)]
        );
        // The first MSP is the FIRE; the second is a plain MSP.
        assert_eq!(
            annotations.msps,
            [interval(1_010, 1_030, 200), interval(1_060, 1_090, 0)]
        );
        assert_eq!(annotations.fire_count(), 1);
        assert_eq!(
            annotations.annotation_at(1_015).unwrap().0,
            MolecularAnnotationKind::Fire
        );
        assert_eq!(
            annotations.annotation_at(1_070).unwrap().0,
            MolecularAnnotationKind::Msp
        );
        assert_eq!(
            annotations.annotation_at(1_005).unwrap().0,
            MolecularAnnotationKind::Nucleosome
        );
        assert_eq!(annotations.annotation_at(1_055), None);
    }

    #[test]
    fn legacy_tags_are_zero_based_parallel_arrays() {
        let annotations = decode(
            &[
                (b"ns", AuxValue::UnsignedArray(vec![0, 30])),
                (b"nl", AuxValue::UnsignedArray(vec![10, 20])),
                (b"as", AuxValue::UnsignedArray(vec![10, 60])),
                (b"al", AuxValue::UnsignedArray(vec![20, 30])),
                (b"aq", AuxValue::UnsignedArray(vec![0, 180])),
            ],
            100,
            false,
            &cigar(&[(CigarOpKind::Match, 100)]),
        )
        .unwrap();
        assert_eq!(
            annotations.nucleosomes,
            [interval(1_000, 1_010, 0), interval(1_030, 1_050, 0)]
        );
        assert_eq!(
            annotations.msps,
            [interval(1_010, 1_030, 0), interval(1_060, 1_090, 180)]
        );
    }

    #[test]
    fn reverse_reads_are_flipped_and_clips_and_indels_are_lifted() {
        // Molecule interval [0, 10) of a 100-base reverse read is read bases [90, 100).
        let legacy = [
            (b"ns", AuxValue::UnsignedArray(vec![0])),
            (b"nl", AuxValue::UnsignedArray(vec![10])),
        ];
        let reverse = decode(&legacy, 100, true, &cigar(&[(CigarOpKind::Match, 100)])).unwrap();
        assert_eq!(reverse.nucleosomes, [interval(1_090, 1_100, 0)]);

        // 5 soft-clipped bases, 20 aligned, a 10-base deletion, 75 aligned. Read [0, 10) has
        // five clipped bases, so only reference [1000, 1005) carries it; read [20, 40) spans
        // the deletion, which the interval covers.
        let clipped = cigar(&[
            (CigarOpKind::SoftClip, 5),
            (CigarOpKind::Match, 20),
            (CigarOpKind::Deletion, 10),
            (CigarOpKind::Match, 75),
        ]);
        let annotations = decode(
            &[
                (b"ns", AuxValue::UnsignedArray(vec![0, 20])),
                (b"nl", AuxValue::UnsignedArray(vec![10, 20])),
            ],
            100,
            false,
            &clipped,
        )
        .unwrap();
        assert_eq!(
            annotations.nucleosomes,
            [interval(1_000, 1_005, 0), interval(1_015, 1_045, 0)]
        );
        // Entirely inside the soft clip: nothing to lift.
        assert_eq!(
            decode(
                &[
                    (b"ns", AuxValue::UnsignedArray(vec![0])),
                    (b"nl", AuxValue::UnsignedArray(vec![4])),
                ],
                100,
                false,
                &clipped,
            ),
            None
        );
    }

    #[test]
    fn malformed_and_stale_tags_give_nothing() {
        let matched = cigar(&[(CigarOpKind::Match, 100)]);
        let ma = |text: &str| [(b"Ma", AuxValue::String(text.to_owned()))];
        // The read was rewritten after tagging.
        assert_eq!(decode(&ma("90;nuc+:1-10"), 100, false, &matched), None);
        // No sequence stored: the tag's own length is used.
        assert!(decode(&ma("100;nuc+:1-10"), 0, false, &matched).is_some());
        for bad in [
            "x;nuc+:1-10",
            "100;nuc:1-10",
            "100;nuc+:1",
            "100;nuc+:0-10",
            "100;msp+Z:1-10",
            // A quality letter without an Aq value.
            "100;msp+Q:1-10",
        ] {
            assert_eq!(decode(&ma(bad), 100, false, &matched), None, "{bad}");
        }
        assert_eq!(decode(&[], 100, false, &matched), None);
        // Upper-case tags win, with their own quality tag.
        let both = decode(
            &[
                (b"MA", AuxValue::String("100;msp+Q:1-10".to_owned())),
                (b"AQ", AuxValue::UnsignedArray(vec![9])),
                (b"Ma", AuxValue::String("100;nuc+:1-10".to_owned())),
            ],
            100,
            false,
            &matched,
        )
        .unwrap();
        assert_eq!(both.msps, [interval(1_000, 1_010, 9)]);
        assert!(both.nucleosomes.is_empty());
    }
}
