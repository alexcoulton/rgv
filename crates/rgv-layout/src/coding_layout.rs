//! The amino acids of a transcript's coding sequence, placed on the genome.
//!
//! A coding sequence is the transcript's exon blocks cut to its coding interval and read 5' to
//! 3': left to right on the forward strand, right to left on the reverse. Codons are counted
//! along that spliced sequence, so a codon an intron splits is two pieces on the genome, each
//! in its own exon, and both carry the one residue. The coding interval is taken to start in
//! frame; a record whose first coding base is not the first base of a codon (an incomplete 5'
//! end) is read from that base all the same.

use rgv_core::GeneticCode;
use rgv_model::{FeatureRecord, ReferenceSlice, Strand};

/// What reading a coding sequence needs: the reference bases and the genetic code.
#[derive(Clone, Copy, Debug)]
pub struct CodingSequenceContext<'a> {
    pub reference: &'a ReferenceSlice,
    pub genetic_code: GeneticCode,
}

/// One codon's bases within one exon.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CodonPiece {
    /// Genomic extent, half-open.
    pub start: u64,
    pub end: u64,
    /// The codon's index along the coding sequence, from its 5' end.
    pub codon: u64,
    /// The residue, when the reference holds all three bases and the codon is complete.
    pub residue: Option<u8>,
    /// Whether this piece holds the codon's middle base: the piece that is lettered.
    pub holds_middle: bool,
}

/// The coding parts of `feature`'s exon blocks, in genomic order. Empty without a coding
/// interval.
#[must_use]
pub fn coding_segments(feature: &FeatureRecord) -> Vec<(u64, u64)> {
    let Some((coding_start, coding_end)) = feature.coding_interval else {
        return Vec::new();
    };
    let whole = [(feature.start, feature.end)];
    let blocks = if feature.blocks.is_empty() {
        whole.as_slice()
    } else {
        feature.blocks.as_slice()
    };
    let mut segments = blocks
        .iter()
        .map(|&(start, end)| (start.max(coding_start), end.min(coding_end)))
        .filter(|(start, end)| start < end)
        .collect::<Vec<_>>();
    segments.sort_unstable();
    segments
}

/// The codon pieces of `feature` that overlap the half-open genomic `window`, in genomic order
/// within each exon and exon by exon along the transcript.
#[must_use]
pub fn feature_codon_pieces(
    feature: &FeatureRecord,
    context: CodingSequenceContext<'_>,
    window: (u64, u64),
) -> Vec<CodonPiece> {
    let mut segments = coding_segments(feature);
    if segments.is_empty() {
        return Vec::new();
    }
    let reverse = feature.strand == Strand::Reverse;
    if reverse {
        segments.reverse();
    }
    // Offset along the coding sequence at which each segment begins.
    let mut offsets = Vec::with_capacity(segments.len());
    let mut length = 0_u64;
    for &(start, end) in &segments {
        offsets.push(length);
        length += end - start;
    }
    let genomic_at = |offset: u64| {
        let index = offsets.partition_point(|begin| *begin <= offset) - 1;
        let within = offset - offsets[index];
        let (start, end) = segments[index];
        if reverse {
            end - 1 - within
        } else {
            start + within
        }
    };
    let residue_of = |codon: u64| {
        let first = codon * 3;
        if first + 3 > length {
            return None;
        }
        let mut bases = [0_u8; 3];
        for (slot, base) in bases.iter_mut().enumerate() {
            let read = context.reference.base_at(genomic_at(first + slot as u64))?;
            *base = if reverse {
                crate::reference_layout::complement(read)
            } else {
                read
            };
        }
        Some(context.genetic_code.translate(bases))
    };
    let mut pieces = Vec::new();
    for (index, &(start, end)) in segments.iter().enumerate() {
        let low = start.max(window.0);
        let high = end.min(window.1);
        if low >= high {
            continue;
        }
        let begin = offsets[index];
        // The clipped segment as offsets along the coding sequence.
        let (offset_low, offset_high) = if reverse {
            (begin + (end - high), begin + (end - low))
        } else {
            (begin + (low - start), begin + (high - start))
        };
        for codon in offset_low / 3..=(offset_high - 1) / 3 {
            let piece_low = (codon * 3).max(offset_low);
            let piece_high = (codon * 3 + 3).min(offset_high);
            let (piece_start, piece_end) = if reverse {
                (end - (piece_high - begin), end - (piece_low - begin))
            } else {
                (start + (piece_low - begin), start + (piece_high - begin))
            };
            pieces.push(CodonPiece {
                start: piece_start,
                end: piece_end,
                codon,
                residue: residue_of(codon),
                holds_middle: piece_low <= codon * 3 + 1 && codon * 3 + 1 < piece_high,
            });
        }
    }
    pieces
}

/// Which bases of a feature a sequence is made of.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum FeatureSequencePart {
    /// The whole genomic extent, introns included.
    Span,
    /// The exon blocks joined.
    Spliced,
    /// The coding parts of the exon blocks joined.
    Coding,
    /// One exon block, by its index in genomic order.
    Exon(usize),
    /// One part of the feature: an exon, a region of one, an intron or a codon.
    Part(crate::FeaturePart),
}

/// The genomic pieces `part` of `feature` is made of, in genomic order. Empty when the feature
/// has no such part.
#[must_use]
pub fn feature_part_segments(
    feature: &FeatureRecord,
    part: FeatureSequencePart,
) -> Vec<(u64, u64)> {
    let mut blocks = if feature.blocks.is_empty() {
        vec![(feature.start, feature.end)]
    } else {
        feature.blocks.clone()
    };
    blocks.sort_unstable();
    match part {
        FeatureSequencePart::Span => vec![(feature.start, feature.end)],
        FeatureSequencePart::Spliced => blocks,
        FeatureSequencePart::Coding => coding_segments(feature),
        FeatureSequencePart::Exon(index) => blocks.get(index).copied().into_iter().collect(),
        FeatureSequencePart::Part(part) => part.segments(feature),
    }
}

/// The sequence of `part` of `feature` as its strand reads it: the pieces joined left to right
/// on the forward strand, and the reverse complement of that on the reverse strand. `None`
/// when the feature has no such part or `base_at` lacks one of its bases.
#[must_use]
pub fn feature_sequence(
    feature: &FeatureRecord,
    part: FeatureSequencePart,
    base_at: impl Fn(u64) -> Option<u8>,
) -> Option<String> {
    let segments = feature_part_segments(feature, part);
    if segments.is_empty() {
        return None;
    }
    let mut bases = Vec::new();
    for (start, end) in segments {
        for position in start..end {
            bases.push(base_at(position)?);
        }
    }
    if feature.strand == Strand::Reverse {
        bases.reverse();
        for base in &mut bases {
            // Soft-masked (lowercase) bases stay lowercase.
            let complement = crate::reference_layout::complement(base.to_ascii_uppercase());
            *base = if base.is_ascii_lowercase() {
                complement.to_ascii_lowercase()
            } else {
                complement
            };
        }
    }
    String::from_utf8(bases).ok()
}

/// The number of exon block `index` (in genomic order) counted along the transcript from 1:
/// from the left on the forward strand, from the right on the reverse.
#[must_use]
pub fn exon_number(feature: &FeatureRecord, index: usize) -> usize {
    let count = feature.blocks.len().max(1);
    if feature.strand == Strand::Reverse {
        count.saturating_sub(index)
    } else {
        index + 1
    }
}

/// The index, in genomic order, of the exon block of `feature` that holds `position`.
#[must_use]
pub fn exon_at(feature: &FeatureRecord, position: u64) -> Option<usize> {
    feature_part_segments(feature, FeatureSequencePart::Spliced)
        .iter()
        .position(|&(start, end)| start <= position && position < end)
}

/// `features` as BED lines: six columns for a plain feature, twelve for one with exon blocks, a
/// coding interval or a colour of its own. A missing name is `.`, a missing score 0.
#[must_use]
pub fn features_bed<'a>(features: impl IntoIterator<Item = &'a FeatureRecord>) -> String {
    use std::fmt::Write as _;
    let mut bed = String::new();
    for feature in features {
        let name = feature
            .name
            .as_deref()
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .map_or_else(
                || ".".to_owned(),
                |name| name.replace(['\t', '\n', ' '], "_"),
            );
        let score = feature
            .score
            .filter(|score| score.is_finite())
            .map_or(0, |score| score.clamp(0.0, 1000.0).round() as u32);
        let strand = match feature.strand {
            Strand::Forward => '+',
            Strand::Reverse => '-',
            Strand::Unstranded => '.',
        };
        let _ = write!(
            bed,
            "{}\t{}\t{}\t{name}\t{score}\t{strand}",
            feature.contig, feature.start, feature.end
        );
        let color = feature.item_color();
        if !feature.blocks.is_empty() || feature.coding_interval.is_some() || color.is_some() {
            // No thick region is written as an empty one at the start.
            let (thick_start, thick_end) = feature
                .coding_interval
                .unwrap_or((feature.start, feature.start));
            let rgb = color.map_or_else(
                || "0".to_owned(),
                |[red, green, blue]| format!("{red},{green},{blue}"),
            );
            let blocks = feature_part_segments(feature, FeatureSequencePart::Spliced);
            let sizes = blocks
                .iter()
                .map(|(start, end)| format!("{},", end - start))
                .collect::<String>();
            let starts = blocks
                .iter()
                .map(|(start, _)| format!("{},", start.saturating_sub(feature.start)))
                .collect::<String>();
            let _ = write!(
                bed,
                "\t{thick_start}\t{thick_end}\t{rgb}\t{}\t{sizes}\t{starts}",
                blocks.len()
            );
        }
        bed.push('\n');
    }
    bed
}

#[cfg(test)]
mod tests {
    use super::*;
    use rgv_core::{ContigId, GenomicInterval};

    fn reference(start: u64, bases: &str) -> ReferenceSlice {
        ReferenceSlice {
            interval: GenomicInterval::new(ContigId::new(0), start, start + bases.len() as u64)
                .unwrap(),
            bases: bases.as_bytes().to_vec(),
        }
    }

    fn transcript(strand: Strand, blocks: &[(u64, u64)], coding: (u64, u64)) -> FeatureRecord {
        FeatureRecord {
            contig: "chr1".to_owned(),
            start: blocks[0].0,
            end: blocks[blocks.len() - 1].1,
            name: Some("tx".to_owned()),
            feature_type: Some("transcript".to_owned()),
            score: None,
            strand,
            blocks: blocks.to_vec(),
            coding_interval: Some(coding),
            peak: None,
            attributes: Vec::new(),
        }
    }

    fn protein(pieces: &[CodonPiece]) -> String {
        pieces
            .iter()
            .filter(|piece| piece.holds_middle)
            .map(|piece| piece.residue.map_or('?', char::from))
            .collect()
    }

    #[test]
    fn a_codon_split_by_an_intron_is_read_across_it() {
        // Exon 1 is bases 100..108, exon 2 is 110..118; the coding sequence starts at 101.
        //            100       110
        //             |         |
        let bases = "cATGGCTAggGATAAaaa";
        let slice = reference(100, bases);
        let record = transcript(Strand::Forward, &[(100, 108), (110, 118)], (101, 115));
        let context = CodingSequenceContext {
            reference: &slice,
            genetic_code: GeneticCode::Standard,
        };
        // ATG GCT | A..GA TAA: M A (R, split one base and two) stop.
        let pieces = feature_codon_pieces(&record, context, (0, 1_000));
        assert_eq!(protein(&pieces), "MAR*");
        let split = pieces
            .iter()
            .filter(|piece| piece.codon == 2)
            .collect::<Vec<_>>();
        assert_eq!(split.len(), 2);
        assert_eq!((split[0].start, split[0].end), (107, 108));
        assert_eq!((split[1].start, split[1].end), (110, 112));
        assert!(!split[0].holds_middle && split[1].holds_middle);
        assert_eq!(split[0].residue, Some(b'R'));
        // A window over the second exon alone still reads the split codon whole.
        let second = feature_codon_pieces(&record, context, (110, 118));
        assert_eq!(protein(&second), "R*");
    }

    #[test]
    fn a_reverse_strand_transcript_is_read_from_its_right_end() {
        // The reverse complement of the forward example, on the reverse strand.
        //   forward coding sequence: ATG GCT AGA TAA
        //   exon blocks hold it reversed and complemented, split after the eighth base.
        // Reverse complement of ATGGCTAGATAA is TTATCTAGCCAT.
        let slice = reference(200, "aTTATCTAggGCCATc");
        // Coding bases: 201..208 (TTATCTA) and 210..215 (GCCAT).
        let record = transcript(Strand::Reverse, &[(200, 208), (210, 216)], (201, 215));
        let context = CodingSequenceContext {
            reference: &slice,
            genetic_code: GeneticCode::Standard,
        };
        let mut pieces = feature_codon_pieces(&record, context, (0, 1_000));
        pieces.sort_by_key(|piece| piece.codon);
        assert_eq!(protein(&pieces), "MAR*");
        // The first codon lies at the right end of the last exon.
        let first = pieces.iter().find(|piece| piece.codon == 0).unwrap();
        assert_eq!((first.start, first.end), (212, 215));
    }

    #[test]
    fn a_codon_without_all_its_bases_has_no_residue() {
        let slice = reference(100, "ATGGC");
        let record = transcript(Strand::Forward, &[(100, 108)], (100, 108));
        let context = CodingSequenceContext {
            reference: &slice,
            genetic_code: GeneticCode::Standard,
        };
        let pieces = feature_codon_pieces(&record, context, (100, 108));
        // The second codon runs past the slice; the third is two bases, never a codon.
        assert_eq!(
            pieces.iter().map(|piece| piece.residue).collect::<Vec<_>>(),
            [Some(b'M'), None, None]
        );
        // Nothing without a coding interval.
        let mut plain = record;
        plain.coding_interval = None;
        assert!(feature_codon_pieces(&plain, context, (100, 108)).is_empty());
    }

    #[test]
    fn a_feature_sequence_follows_its_strand_and_its_part() {
        let slice = reference(100, "cATGGCTAggGATAAaaa");
        let base_at = |position| slice.base_at(position);
        let forward = transcript(Strand::Forward, &[(100, 108), (110, 118)], (101, 115));
        assert_eq!(
            feature_sequence(&forward, FeatureSequencePart::Span, base_at).unwrap(),
            "cATGGCTAggGATAAaaa"
        );
        assert_eq!(
            feature_sequence(&forward, FeatureSequencePart::Spliced, base_at).unwrap(),
            "cATGGCTAGATAAaaa"
        );
        assert_eq!(
            feature_sequence(&forward, FeatureSequencePart::Coding, base_at).unwrap(),
            "ATGGCTAGATAA"
        );
        assert_eq!(
            feature_sequence(&forward, FeatureSequencePart::Exon(1), base_at).unwrap(),
            "GATAAaaa"
        );
        assert!(feature_sequence(&forward, FeatureSequencePart::Exon(2), base_at).is_none());
        // The reverse strand reads the reverse complement, and counts exons from the right.
        let reverse = transcript(Strand::Reverse, &[(100, 108), (110, 118)], (101, 115));
        assert_eq!(
            feature_sequence(&reverse, FeatureSequencePart::Exon(1), base_at).unwrap(),
            "tttTTATC"
        );
        assert_eq!(exon_number(&reverse, 1), 1);
        assert_eq!(exon_number(&reverse, 0), 2);
        assert_eq!(exon_number(&forward, 0), 1);
        assert_eq!(exon_at(&forward, 112), Some(1));
        assert_eq!(exon_at(&forward, 109), None);
        // A base the reference lacks leaves no sequence.
        let short = reference(100, "cATG");
        assert!(
            feature_sequence(&forward, FeatureSequencePart::Span, |position| short
                .base_at(position))
            .is_none()
        );
    }

    #[test]
    fn features_are_written_as_bed_six_or_twelve() {
        let mut gene = transcript(Strand::Reverse, &[(100, 108), (110, 118)], (101, 115));
        gene.name = Some("my gene".to_owned());
        gene.score = Some(1500.0);
        let mut plain = transcript(Strand::Unstranded, &[(5, 9)], (5, 9));
        plain.blocks.clear();
        plain.coding_interval = None;
        plain.name = None;
        assert_eq!(
            features_bed([&gene, &plain]),
            "chr1\t100\t118\tmy_gene\t1000\t-\t101\t115\t0\t2\t8,8,\t0,10,\n\
             chr1\t5\t9\t.\t0\t.\n"
        );
    }
}
