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
}
