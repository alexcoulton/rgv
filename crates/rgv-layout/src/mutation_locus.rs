//! Finding a mutation named against a gene: `BRAF:V600E`, `BRAF:p.Val600Glu`,
//! `BRAF:c.1799T>A`, `BRAF:1799T>A`, and against a contig, `chr7:g.140753336A>T`.
//!
//! The name before the colon is searched for as any gene name is; the place after it is then
//! found along the coding sequence of the transcript that answers. Nothing leaves the machine:
//! the transcript comes from the loaded annotation and the bases from the loaded reference.
//!
//! What is understood is the place, not the consequence. `p.V600E` goes to codon 600; whether
//! that codon reads V in the reference is checked and said, but the change itself (and any
//! deletion, duplication or frameshift written after the position) is only carried along.

use rgv_model::{FeatureRecord, Strand};

use crate::coding_layout::{CodingSequenceContext, coding_segments};

/// Where along a gene, or on a contig, a mutation lies.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MutationPlace {
    /// A codon, counted from 1, with the residues written either side of it.
    Protein {
        codon: u64,
        reference: Option<u8>,
        alternate: Option<u8>,
    },
    /// A base of the coding sequence, counted from 1, and how far into the intron beside it
    /// (`c.123+5`, `c.124-2`), with the bases written for it.
    Coding {
        position: u64,
        offset: i64,
        reference: Option<u8>,
        alternate: Option<u8>,
    },
    /// A base of the contig, counted from 1.
    Genomic { position: u64 },
}

/// A mutation as typed: the gene (or, for a genomic place, the contig) and the place.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MutationQuery {
    pub name: String,
    pub place: MutationPlace,
}

const THREE_LETTER_RESIDUES: [(&str, u8); 23] = [
    ("ala", b'A'),
    ("arg", b'R'),
    ("asn", b'N'),
    ("asp", b'D'),
    ("cys", b'C'),
    ("gln", b'Q'),
    ("glu", b'E'),
    ("gly", b'G'),
    ("his", b'H'),
    ("ile", b'I'),
    ("leu", b'L'),
    ("lys", b'K'),
    ("met", b'M'),
    ("phe", b'F'),
    ("pro", b'P'),
    ("ser", b'S'),
    ("thr", b'T'),
    ("trp", b'W'),
    ("tyr", b'Y'),
    ("val", b'V'),
    ("sec", b'U'),
    ("ter", b'*'),
    ("stop", b'*'),
];

const ONE_LETTER_RESIDUES: &[u8] = b"ACDEFGHIKLMNPQRSTUVWY*";

/// A residue at the start of `text`, three-letter or one-letter, and what follows it.
fn leading_residue(text: &str) -> Option<(u8, &str)> {
    let lower = text.to_ascii_lowercase();
    for (name, residue) in THREE_LETTER_RESIDUES {
        if lower.starts_with(name) {
            return Some((residue, &text[name.len()..]));
        }
    }
    let first = text.bytes().next()?.to_ascii_uppercase();
    ONE_LETTER_RESIDUES
        .contains(&first)
        .then(|| (first, &text[1..]))
}

/// The digits at the start of `text` as a number from 1, and what follows them.
fn leading_number(text: &str) -> Option<(u64, &str)> {
    let digits = text.bytes().take_while(u8::is_ascii_digit).count();
    let number = text[..digits].parse::<u64>().ok().filter(|n| *n > 0)?;
    Some((number, &text[digits..]))
}

fn base(byte: u8) -> Option<u8> {
    let upper = byte.to_ascii_uppercase();
    b"ACGT".contains(&upper).then_some(upper)
}

/// `A>T` at the start of `text`.
fn substitution(text: &str) -> Option<(u8, u8)> {
    match text.as_bytes() {
        [reference, b'>', alternate] => Some((base(*reference)?, base(*alternate)?)),
        _ => None,
    }
}

/// A protein place: a residue, a codon number, and anything after it. `strict` is the form
/// without `p.`, which must be exactly one-letter `V600E`, `V600` or `V600*` so that no gene
/// or contig name is mistaken for one.
fn protein_place(text: &str, strict: bool) -> Option<MutationPlace> {
    let text = text
        .strip_prefix('(')
        .and_then(|inner| inner.strip_suffix(')'))
        .unwrap_or(text);
    let (reference, rest) = if strict {
        let first = text.bytes().next()?;
        (first.is_ascii_uppercase() && ONE_LETTER_RESIDUES.contains(&first))
            .then(|| (first, &text[1..]))?
    } else {
        leading_residue(text)?
    };
    let (codon, rest) = leading_number(rest)?;
    let alternate = if rest.is_empty() || rest == "=" {
        None
    } else if strict {
        match rest.as_bytes() {
            [one] if ONE_LETTER_RESIDUES.contains(one) => Some(*one),
            _ => return None,
        }
    } else {
        // A residue and nothing more is the change; anything else (`fs`, `del`, a range) is
        // a consequence this does not read.
        leading_residue(rest)
            .filter(|(_, after)| after.is_empty())
            .map(|(residue, _)| residue)
    };
    Some(MutationPlace::Protein {
        codon,
        reference: Some(reference),
        alternate,
    })
}

/// A coding place: a base number, an optional intron offset, and a substitution. `strict` is
/// the form without `c.`, which must carry the substitution (`123G>C`), so that a plain
/// coordinate is never read as one.
fn coding_place(text: &str, strict: bool) -> Option<MutationPlace> {
    let (position, rest) = leading_number(text)?;
    let (offset, rest) = match rest.as_bytes().first() {
        Some(sign @ (b'+' | b'-')) => {
            let (distance, after) = leading_number(&rest[1..])?;
            let distance = i64::try_from(distance).ok()?;
            (if *sign == b'+' { distance } else { -distance }, after)
        }
        _ => (0, rest),
    };
    let change = substitution(rest);
    if strict && change.is_none() {
        return None;
    }
    Some(MutationPlace::Coding {
        position,
        offset,
        reference: change.map(|(reference, _)| reference),
        alternate: change.map(|(_, alternate)| alternate),
    })
}

/// Reads `text` as a mutation named against a gene or contig. `None` for anything else: a
/// locus, a gene name, several loci.
#[must_use]
pub fn parse_mutation_query(text: &str) -> Option<MutationQuery> {
    let text = text.trim();
    if text.is_empty() || text.contains(char::is_whitespace) {
        return None;
    }
    let (name, place) = text.rsplit_once(':')?;
    if name.is_empty() || place.is_empty() {
        return None;
    }
    let place = if let Some(protein) = place.strip_prefix("p.") {
        protein_place(protein, false)?
    } else if let Some(coding) = place.strip_prefix("c.") {
        coding_place(coding, false)?
    } else if let Some(genomic) = place.strip_prefix("g.") {
        MutationPlace::Genomic {
            position: leading_number(genomic)?.0,
        }
    } else {
        protein_place(place, true).or_else(|| coding_place(place, true))?
    };
    Some(MutationQuery {
        name: name.to_owned(),
        place,
    })
}

impl MutationPlace {
    /// The place as HGVS writes it: `p.V600E`, `c.1799T>A`, `c.123+5`, `g.140753336`.
    #[must_use]
    pub fn describe(&self) -> String {
        let letter = |residue: Option<u8>| residue.map(char::from).map(String::from);
        match *self {
            Self::Protein {
                codon,
                reference,
                alternate,
            } => format!(
                "p.{}{codon}{}",
                letter(reference).unwrap_or_default(),
                letter(alternate).unwrap_or_default()
            ),
            Self::Coding {
                position,
                offset,
                reference,
                alternate,
            } => {
                let offset = match offset {
                    0 => String::new(),
                    offset => format!("{offset:+}"),
                };
                let change = match (letter(reference), letter(alternate)) {
                    (Some(reference), Some(alternate)) => format!("{reference}>{alternate}"),
                    _ => String::new(),
                };
                format!("c.{position}{offset}{change}")
            }
            Self::Genomic { position } => format!("g.{position}"),
        }
    }
}

/// The length of `feature`'s coding sequence in bases.
#[must_use]
pub fn coding_length(feature: &FeatureRecord) -> u64 {
    coding_segments(feature)
        .iter()
        .map(|(start, end)| end - start)
        .sum()
}

/// The genomic base holding base `offset` (from 0) of `feature`'s coding sequence.
fn coding_base(feature: &FeatureRecord, offset: u64) -> Option<u64> {
    let mut segments = coding_segments(feature);
    let reverse = feature.strand == Strand::Reverse;
    if reverse {
        segments.reverse();
    }
    let mut begin = 0;
    for (start, end) in segments {
        let length = end - start;
        if offset < begin + length {
            let within = offset - begin;
            return Some(if reverse {
                end - 1 - within
            } else {
                start + within
            });
        }
        begin += length;
    }
    None
}

/// Where `place` lies on the genome when read along `feature`: half-open, and for a codon
/// that an intron splits, from its first base to its last. `None` when the feature has no
/// coding sequence or the place is beyond its end.
#[must_use]
pub fn mutation_interval(feature: &FeatureRecord, place: &MutationPlace) -> Option<(u64, u64)> {
    match *place {
        MutationPlace::Protein { codon, .. } => {
            let first = codon.checked_sub(1)?.checked_mul(3)?;
            let ends = [
                coding_base(feature, first)?,
                coding_base(feature, first + 2)?,
            ];
            Some((ends[0].min(ends[1]), ends[0].max(ends[1]) + 1))
        }
        MutationPlace::Coding {
            position, offset, ..
        } => {
            let exonic = coding_base(feature, position.checked_sub(1)?)?;
            // Into the intron along the transcript: leftwards on the reverse strand.
            let along = if feature.strand == Strand::Reverse {
                offset.checked_neg()?
            } else {
                offset
            };
            let base = exonic.checked_add_signed(along)?;
            Some((base, base + 1))
        }
        MutationPlace::Genomic { position } => Some((position.checked_sub(1)?, position)),
    }
}

/// What the reference holds at `place` along `feature`, as the place writes it: the residue
/// of the codon, or the base on the transcript's strand. `None` when the reference does not
/// cover it, or the place is in an intron or names no reference of its own to compare.
#[must_use]
pub fn mutation_reference_found(
    feature: &FeatureRecord,
    place: &MutationPlace,
    context: CodingSequenceContext<'_>,
) -> Option<u8> {
    let reverse = feature.strand == Strand::Reverse;
    let read = |offset: u64| {
        let base = context.reference.base_at(coding_base(feature, offset)?)?;
        Some(if reverse {
            crate::reference_layout::complement(base)
        } else {
            base
        })
    };
    match *place {
        MutationPlace::Protein { codon, .. } => {
            let first = codon.checked_sub(1)?.checked_mul(3)?;
            Some(
                context
                    .genetic_code
                    .translate([read(first)?, read(first + 1)?, read(first + 2)?]),
            )
        }
        MutationPlace::Coding {
            position,
            offset: 0,
            ..
        } => read(position.checked_sub(1)?).map(|base| base.to_ascii_uppercase()),
        MutationPlace::Coding { .. } | MutationPlace::Genomic { .. } => None,
    }
}

impl MutationPlace {
    /// The reference residue or base the place itself names, to compare with what is found.
    #[must_use]
    pub const fn expected_reference(&self) -> Option<u8> {
        match *self {
            Self::Protein { reference, .. } | Self::Coding { reference, .. } => reference,
            Self::Genomic { .. } => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rgv_core::{ContigId, GeneticCode, GenomicInterval};
    use rgv_model::ReferenceSlice;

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

    fn query(text: &str) -> Option<(String, MutationPlace)> {
        parse_mutation_query(text).map(|query| (query.name, query.place))
    }

    #[test]
    fn mutations_are_read_in_the_forms_people_type() {
        let protein = |reference, alternate| MutationPlace::Protein {
            codon: 600,
            reference: Some(reference),
            alternate,
        };
        assert_eq!(
            query("BRAF:V600E"),
            Some(("BRAF".to_owned(), protein(b'V', Some(b'E'))))
        );
        assert_eq!(
            query("BRAF:p.V600E").map(|q| q.1),
            Some(protein(b'V', Some(b'E')))
        );
        assert_eq!(
            query("BRAF:p.Val600Glu").map(|q| q.1),
            Some(protein(b'V', Some(b'E')))
        );
        assert_eq!(
            query("BRAF:p.(Val600Glu)").map(|q| q.1),
            Some(protein(b'V', Some(b'E')))
        );
        assert_eq!(query("BRAF:V600").map(|q| q.1), Some(protein(b'V', None)));
        assert_eq!(
            query("TP53:p.Arg600Ter").map(|q| q.1),
            Some(protein(b'R', Some(b'*')))
        );
        // A consequence that is not a single residue keeps the place and drops the change.
        assert_eq!(
            query("BRAF:p.Val600fs").map(|q| q.1),
            Some(protein(b'V', None))
        );
        let coding = |offset, change: Option<(u8, u8)>| MutationPlace::Coding {
            position: 1799,
            offset,
            reference: change.map(|change| change.0),
            alternate: change.map(|change| change.1),
        };
        assert_eq!(
            query("BRAF:c.1799T>A").map(|q| q.1),
            Some(coding(0, Some((b'T', b'A'))))
        );
        assert_eq!(
            query("BRAF:1799T>A").map(|q| q.1),
            Some(coding(0, Some((b'T', b'A'))))
        );
        assert_eq!(query("BRAF:c.1799").map(|q| q.1), Some(coding(0, None)));
        assert_eq!(
            query("BRAF:c.1799+5G>A").map(|q| q.1),
            Some(coding(5, Some((b'G', b'A'))))
        );
        assert_eq!(query("BRAF:c.1799-2").map(|q| q.1), Some(coding(-2, None)));
        assert_eq!(
            query("chr7:g.140753336A>T"),
            Some((
                "chr7".to_owned(),
                MutationPlace::Genomic {
                    position: 140_753_336
                }
            ))
        );
    }

    #[test]
    fn loci_and_names_are_not_mistaken_for_mutations() {
        for text in [
            "chr1:12345",
            "chr1:100-200",
            "chr1:1,000-2,000",
            "BRAF",
            "chr1",
            "BRAF:",
            ":V600E",
            "BRAF:v600e",
            "BRAF:V600EE",
            "BRAF:1799",
            "BRAF:V0E",
            "BRAF:V600E TP53:R175H",
            "HLA-A:x",
        ] {
            assert_eq!(parse_mutation_query(text), None, "{text}");
        }
    }

    #[test]
    fn places_are_written_back_as_hgvs() {
        for text in [
            "p.V600E",
            "p.V600",
            "c.1799T>A",
            "c.1799+5G>A",
            "c.1799-2",
            "g.140753336",
        ] {
            let place = parse_mutation_query(&format!("X:{text}"))
                .expect(text)
                .place;
            assert_eq!(place.describe(), text);
        }
    }

    #[test]
    fn a_codon_and_a_coding_base_are_found_along_the_spliced_sequence() {
        // Coding 104..110 and 120..126: twelve bases, four codons; codon 2 is 107..110.
        let forward = transcript(Strand::Forward, &[(100, 110), (120, 130)], (104, 126));
        assert_eq!(coding_length(&forward), 12);
        let codon = |codon| MutationPlace::Protein {
            codon,
            reference: None,
            alternate: None,
        };
        let coding = |position, offset| MutationPlace::Coding {
            position,
            offset,
            reference: None,
            alternate: None,
        };
        assert_eq!(mutation_interval(&forward, &codon(1)), Some((104, 107)));
        assert_eq!(mutation_interval(&forward, &codon(2)), Some((107, 110)));
        assert_eq!(mutation_interval(&forward, &codon(3)), Some((120, 123)));
        assert_eq!(mutation_interval(&forward, &codon(5)), None);
        assert_eq!(mutation_interval(&forward, &codon(0)), None);
        assert_eq!(mutation_interval(&forward, &coding(1, 0)), Some((104, 105)));
        assert_eq!(mutation_interval(&forward, &coding(7, 0)), Some((120, 121)));
        // c.6+2 is two bases into the intron after the first exon; c.7-1 one before the next.
        assert_eq!(mutation_interval(&forward, &coding(6, 2)), Some((111, 112)));
        assert_eq!(
            mutation_interval(&forward, &coding(7, -1)),
            Some((119, 120))
        );
        assert_eq!(mutation_interval(&forward, &coding(13, 0)), None);

        // The same blocks read right to left: codon 1 is the last three coding bases.
        let reverse = transcript(Strand::Reverse, &[(100, 110), (120, 130)], (104, 126));
        assert_eq!(mutation_interval(&reverse, &codon(1)), Some((123, 126)));
        assert_eq!(mutation_interval(&reverse, &codon(3)), Some((107, 110)));
        assert_eq!(mutation_interval(&reverse, &coding(1, 0)), Some((125, 126)));
        // Into the intron along the transcript is leftwards on the genome.
        assert_eq!(mutation_interval(&reverse, &coding(6, 2)), Some((118, 119)));

        // A codon an intron splits runs from its first base to its last.
        let split = transcript(Strand::Forward, &[(100, 105), (120, 130)], (100, 127));
        assert_eq!(mutation_interval(&split, &codon(2)), Some((103, 121)));
        assert_eq!(
            mutation_interval(&split, &MutationPlace::Genomic { position: 500 }),
            Some((499, 500))
        );
    }

    #[test]
    fn the_reference_at_the_place_is_read_on_the_transcripts_strand() {
        let slice = ReferenceSlice {
            interval: GenomicInterval::new(ContigId::new(0), 100, 112).unwrap(),
            //        100 ATG GTC TAA 109
            bases: b"ATGGTCTAACAT".to_vec(),
        };
        let context = CodingSequenceContext {
            reference: &slice,
            genetic_code: GeneticCode::default(),
        };
        let forward = transcript(Strand::Forward, &[(100, 112)], (100, 109));
        let codon = |codon| MutationPlace::Protein {
            codon,
            reference: None,
            alternate: None,
        };
        assert_eq!(
            mutation_reference_found(&forward, &codon(1), context),
            Some(b'M')
        );
        assert_eq!(
            mutation_reference_found(&forward, &codon(2), context),
            Some(b'V')
        );
        assert_eq!(
            mutation_reference_found(&forward, &codon(3), context),
            Some(b'*')
        );
        let base = MutationPlace::Coding {
            position: 5,
            offset: 0,
            reference: None,
            alternate: None,
        };
        assert_eq!(
            mutation_reference_found(&forward, &base, context),
            Some(b'T')
        );
        // On the reverse strand 109..112 (CAT) reads ATG.
        let reverse = transcript(Strand::Reverse, &[(100, 112)], (103, 112));
        assert_eq!(
            mutation_reference_found(&reverse, &codon(1), context),
            Some(b'M')
        );
        // Beyond what the reference holds there is nothing to say.
        let far = transcript(Strand::Forward, &[(200, 212)], (200, 209));
        assert_eq!(mutation_reference_found(&far, &codon(1), context), None);
    }
}
