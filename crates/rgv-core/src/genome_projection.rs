//! The whole genome as one axis: the main chromosomes laid end to end.
//!
//! A view shows an interval of one contig. The whole-genome view keeps that model by giving
//! the genome a contig of its own, named [`WHOLE_GENOME_CONTIG`], as long as the main
//! chromosomes together. A [`GenomeProjection`] says where each chromosome lies on it, so a
//! position on a chromosome can be placed on the genome axis and a place on the genome axis
//! traced back to its chromosome. Everything that pans, zooms, records history or draws from
//! a viewport then works on the genome as it does on a chromosome.
//!
//! **Which contigs are the main chromosomes.** An assembly's own chromosome order, when it
//! declares one, is taken as given. Otherwise they are the contigs named like chromosomes
//! (`1`..`99`, `X`, `Y`, `Z`, `W`, with or without `chr`), in that order. The mitochondrial
//! genome, alternate haplotypes, unplaced and decoy sequences are left out: they are far too
//! small to see at this scale and there can be thousands of them. A genome with no contig
//! named that way (a bacterium, a test reference) uses its largest contigs.

use crate::{ContigId, ReferenceDictionary};

/// The name of the contig that stands for the whole genome, as IGV writes it.
pub const WHOLE_GENOME_CONTIG: &str = "All";

/// The id of the whole-genome contig: one no dictionary gives a real contig.
pub const WHOLE_GENOME_CONTIG_ID: ContigId = ContigId::new(u32::MAX);

/// Most contigs a projection holds when a genome names none like a chromosome.
const MAXIMUM_FALLBACK_CONTIGS: usize = 100;

/// Whether `name` is the whole-genome contig.
#[must_use]
pub fn is_whole_genome_contig(name: &str) -> bool {
    name.eq_ignore_ascii_case(WHOLE_GENOME_CONTIG)
}

/// One chromosome's place on the genome axis.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProjectedContig {
    pub name: String,
    pub length: u64,
    /// Where the chromosome's first base lies on the genome axis.
    pub offset: u64,
}

impl ProjectedContig {
    /// One past the chromosome's last base on the genome axis.
    #[must_use]
    pub const fn end(&self) -> u64 {
        self.offset + self.length
    }
}

/// The main chromosomes of a genome, end to end.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct GenomeProjection {
    contigs: Vec<ProjectedContig>,
    total: u64,
}

/// Where a chromosome's name sorts among chromosomes: its number, then X, Y, Z, W. `None`
/// for a name that is not a main chromosome's.
#[must_use]
pub fn main_chromosome_rank(name: &str) -> Option<u32> {
    let bare = name
        .strip_prefix("chr")
        .or_else(|| name.strip_prefix("Chr"))
        .or_else(|| name.strip_prefix("CHR"))
        .unwrap_or(name);
    if let Ok(number) = bare.parse::<u32>() {
        return (1..=99).contains(&number).then_some(number);
    }
    match bare.to_ascii_uppercase().as_str() {
        "X" => Some(100),
        "Y" => Some(101),
        "Z" => Some(102),
        "W" => Some(103),
        _ => None,
    }
}

impl GenomeProjection {
    /// The projection of `dictionary`'s main chromosomes, in `chromosome_order` when the
    /// assembly declares one. `None` for a genome with fewer than two contigs to lay out:
    /// its one chromosome is already the whole of it.
    #[must_use]
    pub fn of(dictionary: &ReferenceDictionary, chromosome_order: &[String]) -> Option<Self> {
        let declared = chromosome_order
            .iter()
            .filter_map(|name| dictionary.get(dictionary.id_by_name(name)?))
            .filter(|contig| contig.length() > 0)
            .collect::<Vec<_>>();
        let chosen = if declared.is_empty() {
            let mut named = dictionary
                .iter()
                .filter(|contig| contig.length() > 0)
                .filter_map(|contig| Some((main_chromosome_rank(contig.name())?, contig)))
                .collect::<Vec<_>>();
            if named.len() >= 2 {
                // A stable sort: `chr1` before a `1` that some dictionaries also carry.
                named.sort_by_key(|(rank, _)| *rank);
                named.dedup_by_key(|(rank, _)| *rank);
                named.into_iter().map(|(_, contig)| contig).collect()
            } else {
                // No chromosome names: the largest contigs, kept in the dictionary's order.
                let mut sized = dictionary
                    .iter()
                    .filter(|contig| contig.length() > 0)
                    .collect::<Vec<_>>();
                if sized.len() > MAXIMUM_FALLBACK_CONTIGS {
                    let mut lengths = sized
                        .iter()
                        .map(|contig| contig.length())
                        .collect::<Vec<_>>();
                    lengths.sort_unstable_by(|left, right| right.cmp(left));
                    let floor = lengths[MAXIMUM_FALLBACK_CONTIGS - 1];
                    sized.retain(|contig| contig.length() >= floor);
                    sized.truncate(MAXIMUM_FALLBACK_CONTIGS);
                }
                sized
            }
        } else {
            declared
        };
        if chosen.len() < 2 {
            return None;
        }
        let mut total = 0_u64;
        let contigs = chosen
            .into_iter()
            .map(|contig| {
                let projected = ProjectedContig {
                    name: contig.name().to_owned(),
                    length: contig.length(),
                    offset: total,
                };
                total = total.saturating_add(contig.length());
                projected
            })
            .collect();
        Some(Self { contigs, total })
    }

    /// The chromosomes, left to right.
    #[must_use]
    pub fn contigs(&self) -> &[ProjectedContig] {
        &self.contigs
    }

    /// The length of the genome axis.
    #[must_use]
    pub const fn total_length(&self) -> u64 {
        self.total
    }

    /// The chromosome named `name`, under the spellings RGV reconciles (`1` and `chr1`).
    #[must_use]
    pub fn contig(&self, name: &str) -> Option<&ProjectedContig> {
        self.contigs
            .iter()
            .find(|contig| contig.name == name)
            .or_else(|| {
                self.contigs
                    .iter()
                    .find(|contig| crate::contig_names_match(&contig.name, name))
            })
    }

    /// Where position `position` of the chromosome named `name` lies on the genome axis.
    /// `None` for a contig that is not on it; a position past the chromosome's end is held
    /// at its end.
    #[must_use]
    pub fn to_genome(&self, name: &str, position: u64) -> Option<u64> {
        let contig = self.contig(name)?;
        Some(contig.offset + position.min(contig.length))
    }

    /// The chromosome holding `position` of the genome axis, and the position within it.
    /// A position at or past the end of the axis is on the last chromosome.
    #[must_use]
    pub fn locate(&self, position: u64) -> Option<(&ProjectedContig, u64)> {
        let index = self
            .contigs
            .partition_point(|contig| contig.end() <= position)
            .min(self.contigs.len().checked_sub(1)?);
        let contig = &self.contigs[index];
        Some((
            contig,
            position.saturating_sub(contig.offset).min(contig.length),
        ))
    }

    /// The chromosomes that overlap `start..end` of the genome axis, each with the part of it
    /// that does, in the chromosome's own coordinates.
    pub fn overlapping(
        &self,
        start: u64,
        end: u64,
    ) -> impl Iterator<Item = (&ProjectedContig, u64, u64)> {
        self.contigs
            .iter()
            .filter(move |contig| contig.offset < end && start < contig.end())
            .map(move |contig| {
                (
                    contig,
                    start.saturating_sub(contig.offset),
                    end.min(contig.end()) - contig.offset,
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dictionary(contigs: &[(&str, u64)]) -> ReferenceDictionary {
        ReferenceDictionary::from_contigs(
            contigs
                .iter()
                .map(|(name, length)| ((*name).to_owned(), *length)),
        )
    }

    #[test]
    fn main_chromosomes_are_laid_end_to_end_in_chromosome_order() {
        let dictionary = dictionary(&[
            ("chr2", 200),
            ("chrM", 16),
            ("chrX", 150),
            ("chr1", 300),
            ("chr1_KI270706v1_random", 50),
            ("chrUn_GL000195v1", 40),
            ("chr10", 100),
            ("chrEBV", 20),
        ]);
        let projection = GenomeProjection::of(&dictionary, &[]).unwrap();
        let names = projection
            .contigs()
            .iter()
            .map(|contig| (contig.name.as_str(), contig.offset))
            .collect::<Vec<_>>();
        assert_eq!(
            names,
            [("chr1", 0), ("chr2", 300), ("chr10", 500), ("chrX", 600)]
        );
        assert_eq!(projection.total_length(), 750);
    }

    #[test]
    fn an_assemblys_own_order_is_taken_as_given() {
        let dictionary = dictionary(&[("a", 10), ("b", 20), ("c", 30)]);
        let order = ["c".to_owned(), "missing".to_owned(), "a".to_owned()];
        let projection = GenomeProjection::of(&dictionary, &order).unwrap();
        assert_eq!(
            projection
                .contigs()
                .iter()
                .map(|contig| contig.name.as_str())
                .collect::<Vec<_>>(),
            ["c", "a"]
        );
    }

    #[test]
    fn a_genome_without_chromosome_names_uses_its_contigs_and_one_contig_has_no_view() {
        let plasmids = dictionary(&[("main", 5_000), ("plasmidA", 300), ("plasmidB", 200)]);
        let projection = GenomeProjection::of(&plasmids, &[]).unwrap();
        assert_eq!(projection.contigs().len(), 3);
        assert_eq!(projection.total_length(), 5_500);
        assert_eq!(
            GenomeProjection::of(&dictionary(&[("only", 100)]), &[]),
            None
        );
        // One chromosome name is not enough to call the rest minor.
        let mixed = dictionary(&[("chr1", 100), ("scaffold", 80)]);
        assert_eq!(
            GenomeProjection::of(&mixed, &[]).unwrap().contigs().len(),
            2
        );
    }

    #[test]
    fn positions_go_to_the_genome_axis_and_back() {
        let dictionary = dictionary(&[("chr1", 300), ("chr2", 200), ("chrX", 150)]);
        let projection = GenomeProjection::of(&dictionary, &[]).unwrap();
        assert_eq!(projection.to_genome("chr2", 50), Some(350));
        // The other spelling of a name is the same chromosome.
        assert_eq!(projection.to_genome("2", 50), Some(350));
        assert_eq!(projection.to_genome("chr2", 9_999), Some(500));
        assert_eq!(projection.to_genome("chrM", 5), None);
        let locate = |position| {
            projection
                .locate(position)
                .map(|(contig, within)| (contig.name.as_str(), within))
        };
        assert_eq!(locate(0), Some(("chr1", 0)));
        assert_eq!(locate(299), Some(("chr1", 299)));
        assert_eq!(locate(300), Some(("chr2", 0)));
        assert_eq!(locate(649), Some(("chrX", 149)));
        assert_eq!(locate(10_000), Some(("chrX", 150)));
        // A span across a boundary is a piece of each chromosome.
        let pieces = projection
            .overlapping(250, 520)
            .map(|(contig, start, end)| (contig.name.as_str(), start, end))
            .collect::<Vec<_>>();
        assert_eq!(
            pieces,
            [("chr1", 250, 300), ("chr2", 0, 200), ("chrX", 0, 20)]
        );
    }

    #[test]
    fn chromosome_names_rank_and_others_do_not() {
        assert_eq!(main_chromosome_rank("chr7"), Some(7));
        assert_eq!(main_chromosome_rank("7"), Some(7));
        assert_eq!(main_chromosome_rank("chrX"), Some(100));
        assert_eq!(main_chromosome_rank("y"), Some(101));
        for name in [
            "chrM",
            "MT",
            "chrUn_KI270302v1",
            "chr1_alt",
            "chrEBV",
            "HLA-A",
            "0",
        ] {
            assert_eq!(main_chromosome_rank(name), None, "{name}");
        }
        assert!(is_whole_genome_contig("All") && is_whole_genome_contig("all"));
        assert!(!is_whole_genome_contig("chrAll"));
    }
}
