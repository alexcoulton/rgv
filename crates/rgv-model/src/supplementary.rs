use crate::{AlignmentRecord, AuxValue, CigarOp, CigarOpKind};

pub const MAX_SUPPLEMENTARY_SEGMENTS: usize = 64;
pub const MAX_SUPPLEMENTARY_CIGAR_OPERATIONS: usize = 10_000;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SupplementarySegment {
    pub reference_name: String,
    pub start: u64,
    pub end: u64,
    pub reverse: bool,
    pub cigar: Vec<CigarOp>,
    pub mapping_quality: Option<u8>,
    pub edit_distance: u32,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct SupplementaryChain {
    pub tag_present: bool,
    pub segments: Vec<SupplementarySegment>,
    pub malformed_entries: usize,
    pub truncated: bool,
    pub invalid_tag_type: bool,
}

/// Parses the SAM `SA` tag without letting a malformed entry hide valid siblings.
pub fn decode_supplementary_chain(record: &AlignmentRecord) -> SupplementaryChain {
    let Some(field) = record
        .auxiliary_fields
        .iter()
        .find(|field| field.tag == *b"SA")
    else {
        return SupplementaryChain::default();
    };
    let AuxValue::String(value) = &field.value else {
        return SupplementaryChain {
            tag_present: true,
            invalid_tag_type: true,
            ..SupplementaryChain::default()
        };
    };
    decode_supplementary_value(value)
}

/// Parses the value of an `SA` tag.
pub fn decode_supplementary_value(value: &str) -> SupplementaryChain {
    let mut chain = SupplementaryChain {
        tag_present: true,
        ..SupplementaryChain::default()
    };
    for raw in value.split(';').filter(|entry| !entry.is_empty()) {
        if chain.segments.len() >= MAX_SUPPLEMENTARY_SEGMENTS {
            chain.truncated = true;
            continue;
        }
        match parse_segment(raw) {
            Some(segment) => chain.segments.push(segment),
            None => chain.malformed_entries = chain.malformed_entries.saturating_add(1),
        }
    }
    chain
}

/// Where an alignment starts in its read, in the read's own orientation: the bases clipped
/// before it (soft or hard), which are the trailing clip of a reverse-strand alignment.
#[must_use]
pub fn split_query_start(cigar: &[CigarOp], reverse: bool) -> u64 {
    let clip = |operation: Option<&CigarOp>| {
        operation
            .filter(|operation| {
                matches!(
                    operation.kind,
                    CigarOpKind::SoftClip | CigarOpKind::HardClip
                )
            })
            .map_or(0, |operation| u64::from(operation.len))
    };
    if reverse {
        clip(cigar.last())
    } else {
        clip(cigar.first())
    }
}

/// The parts of a split read that come just before and just after one alignment in the read.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct SplitNeighbours {
    pub previous: Option<SupplementarySegment>,
    pub next: Option<SupplementarySegment>,
}

impl SplitNeighbours {
    /// The neighbour whose join lies at the alignment's start (left) and at its end (right) on
    /// the reference: the previous part is on the left of a forward alignment and on the right
    /// of a reverse one.
    #[must_use]
    pub fn by_reference_side(self, reverse: bool) -> [Option<SupplementarySegment>; 2] {
        if reverse {
            [self.next, self.previous]
        } else {
            [self.previous, self.next]
        }
    }
}

/// The neighbours, in read order, of the alignment with `cigar` on strand `reverse`, among the
/// other alignments its `SA` tag lists.
#[must_use]
pub fn split_neighbours(cigar: &[CigarOp], reverse: bool, sa: &str) -> SplitNeighbours {
    let own = split_query_start(cigar, reverse);
    let mut neighbours = SplitNeighbours::default();
    let (mut previous_start, mut next_start) = (None::<u64>, None::<u64>);
    for segment in decode_supplementary_value(sa).segments {
        let start = split_query_start(&segment.cigar, segment.reverse);
        if start < own && previous_start.is_none_or(|best| start > best) {
            previous_start = Some(start);
            neighbours.previous = Some(segment);
        } else if start > own && next_start.is_none_or(|best| start < best) {
            next_start = Some(start);
            neighbours.next = Some(segment);
        }
    }
    neighbours
}

fn parse_segment(raw: &str) -> Option<SupplementarySegment> {
    let fields = raw.split(',').collect::<Vec<_>>();
    let [
        reference_name,
        position,
        strand,
        cigar,
        mapping_quality,
        edit_distance,
    ] = fields.as_slice()
    else {
        return None;
    };
    if reference_name.is_empty() {
        return None;
    }
    let one_based_start = position.parse::<u64>().ok()?;
    if one_based_start == 0 {
        return None;
    }
    let reverse = match *strand {
        "+" => false,
        "-" => true,
        _ => return None,
    };
    let cigar = parse_cigar(cigar)?;
    let reference_length = cigar.iter().fold(0_u64, |length, operation| {
        if matches!(
            operation.kind,
            CigarOpKind::Match
                | CigarOpKind::Deletion
                | CigarOpKind::ReferenceSkip
                | CigarOpKind::SequenceMatch
                | CigarOpKind::SequenceMismatch
        ) {
            length.saturating_add(u64::from(operation.len))
        } else {
            length
        }
    });
    let mapping_quality = mapping_quality
        .parse::<u8>()
        .ok()
        .and_then(|value| (value != u8::MAX).then_some(value));
    Some(SupplementarySegment {
        reference_name: (*reference_name).to_owned(),
        start: one_based_start - 1,
        end: (one_based_start - 1)
            .saturating_add(reference_length)
            .max(one_based_start),
        reverse,
        cigar,
        mapping_quality,
        edit_distance: edit_distance.parse().ok()?,
    })
}

fn parse_cigar(raw: &str) -> Option<Vec<CigarOp>> {
    if raw.is_empty() || raw == "*" {
        return None;
    }
    let mut operations = Vec::new();
    let mut length = 0_u64;
    for byte in raw.bytes() {
        if byte.is_ascii_digit() {
            length = length
                .checked_mul(10)?
                .checked_add(u64::from(byte - b'0'))?;
            continue;
        }
        if length == 0 || operations.len() >= MAX_SUPPLEMENTARY_CIGAR_OPERATIONS {
            return None;
        }
        let kind = match byte {
            b'M' => CigarOpKind::Match,
            b'I' => CigarOpKind::Insertion,
            b'D' => CigarOpKind::Deletion,
            b'N' => CigarOpKind::ReferenceSkip,
            b'S' => CigarOpKind::SoftClip,
            b'H' => CigarOpKind::HardClip,
            b'P' => CigarOpKind::Padding,
            b'=' => CigarOpKind::SequenceMatch,
            b'X' => CigarOpKind::SequenceMismatch,
            _ => return None,
        };
        operations.push(CigarOp {
            kind,
            len: u32::try_from(length).ok()?,
        });
        length = 0;
    }
    (length == 0 && !operations.is_empty()).then_some(operations)
}

#[cfg(test)]
mod tests {
    use rgv_core::ContigId;

    use super::*;
    use crate::{AlignmentFlags, AuxField, SequenceData};

    fn record(value: AuxValue) -> AlignmentRecord {
        AlignmentRecord {
            contig: ContigId::new(0),
            start: 100,
            end: 200,
            flags: AlignmentFlags::from_bits(0),
            mapping_quality: Some(60),
            mate_contig: None,
            mate_start: None,
            template_length: 0,
            read_name: b"split".to_vec(),
            cigar: vec![CigarOp {
                kind: CigarOpKind::Match,
                len: 100,
            }],
            sequence: SequenceData::NotLoaded,
            auxiliary_fields: vec![AuxField { tag: *b"SA", value }],
        }
    }

    #[test]
    fn parses_all_cigar_kinds_and_sam_coordinates() {
        let chain = decode_supplementary_chain(&record(AuxValue::String(
            "chr2,101,-,5S10M2I3D4N6=7X8H9P,42,5;".to_owned(),
        )));
        assert!(chain.tag_present);
        assert_eq!(chain.segments.len(), 1);
        let segment = &chain.segments[0];
        assert_eq!(segment.reference_name, "chr2");
        assert_eq!((segment.start, segment.end), (100, 130));
        assert!(segment.reverse);
        assert_eq!(segment.mapping_quality, Some(42));
        assert_eq!(segment.edit_distance, 5);
        assert_eq!(segment.cigar.len(), 9);
    }

    #[test]
    fn malformed_entries_do_not_hide_valid_siblings() {
        let chain = decode_supplementary_chain(&record(AuxValue::String(
            "broken;chr2,101,+,100M,60,1;chr3,0,-,5M,20,0;".to_owned(),
        )));
        assert_eq!(chain.segments.len(), 1);
        assert_eq!(chain.malformed_entries, 2);
        assert!(!chain.truncated);
    }

    #[test]
    fn segment_count_is_bounded_and_reports_truncation() {
        let value = (0..MAX_SUPPLEMENTARY_SEGMENTS + 3).fold(String::new(), |mut value, index| {
            use std::fmt::Write as _;
            write!(value, "chr2,{},+,10M,60,0;", index + 1).unwrap();
            value
        });
        let chain = decode_supplementary_chain(&record(AuxValue::String(value)));
        assert_eq!(chain.segments.len(), MAX_SUPPLEMENTARY_SEGMENTS);
        assert!(chain.truncated);
    }

    #[test]
    fn invalid_type_is_explicit() {
        let chain = decode_supplementary_chain(&record(AuxValue::Unsigned(1)));
        assert!(chain.tag_present);
        assert!(chain.invalid_tag_type);
        assert!(chain.segments.is_empty());
    }
}

#[cfg(test)]
mod split_neighbour_tests {
    use super::*;

    fn cigar(text: &str) -> Vec<CigarOp> {
        parse_cigar(text).unwrap()
    }

    #[test]
    fn neighbours_follow_read_order_and_sides_follow_the_strand() {
        // A 300-base read in three parts: bases 0-100 on chr1, 100-200 on chr5, 200-300 on chr9.
        let sa = "chr1,1000,+,100M200S,60,0;chr9,5000,+,200S100M,60,0;";
        let middle = split_neighbours(&cigar("100S100M100S"), false, sa);
        assert_eq!(middle.previous.as_ref().unwrap().reference_name, "chr1");
        assert_eq!(middle.next.as_ref().unwrap().reference_name, "chr9");
        let [left, right] = middle.clone().by_reference_side(false);
        assert_eq!(left.unwrap().reference_name, "chr1");
        assert_eq!(right.unwrap().reference_name, "chr9");

        // The first part has no previous neighbour; its next is the middle, not the last.
        let first = split_neighbours(
            &cigar("100M200S"),
            false,
            "chr5,2000,+,100S100M100S,60,0;chr9,5000,+,200S100M,60,0;",
        );
        assert_eq!(first.previous, None);
        assert_eq!(first.next.unwrap().reference_name, "chr5");

        // The middle part aligned on the reverse strand stores its clips the other way round
        // (`100S100M100S` either way here), and the earlier part joins at its right end.
        let [left, right] = middle.by_reference_side(true);
        assert_eq!(left.unwrap().reference_name, "chr9");
        assert_eq!(right.unwrap().reference_name, "chr1");
        // A reverse-strand part's start in the read is its trailing clip.
        assert_eq!(split_query_start(&cigar("30S70M200H"), true), 200);
        assert_eq!(split_query_start(&cigar("30S70M200H"), false), 30);
        assert_eq!(
            split_neighbours(&cigar("100M"), false, ""),
            SplitNeighbours::default()
        );
    }
}
