//! Quick consensus: which positions of a tile carry an alternate allele frequent enough to be
//! shown on the reads.
//!
//! The rule is the one the coverage lane colours a column by, so a column coloured there is
//! exactly a column whose mismatches are drawn on the reads here.

use std::sync::Arc;

use rgv_core::GenomicInterval;
use rgv_model::{PileupBin, ReferenceSlice};

use crate::{
    AlleleSummaryContract, AlleleSummaryDetail, AllocationLedger, CanonicalGenomicTile,
    EvidenceRoot, ExactAlleleSummaryError, ExactAlleleSummaryTile, ReservationKind,
    fingerprint::StableHasher,
};

/// Whether the alternate alleles of one position reach `minimum_fraction` of its base
/// observations: the coverage lane's rule for colouring a column, and quick consensus's for
/// drawing a mismatch. `reference_base` is upper case. Quality-weighted counts weigh each
/// observation by its base quality.
#[must_use]
pub fn alternate_fraction_passes(
    bin: &PileupBin,
    reference_base: u8,
    quality_weighted: bool,
    minimum_fraction: f64,
) -> bool {
    let denominator = if quality_weighted {
        bin.quality_weighted.total()
    } else {
        u64::from(bin.alleles.base_observations())
    };
    if denominator == 0 {
        return false;
    }
    let alternate = [b'A', b'C', b'G', b'T', b'N']
        .into_iter()
        .filter(|base| *base != reference_base)
        .fold(0_u64, |total, base| {
            total.saturating_add(if quality_weighted {
                bin.quality_weighted.for_base(base)
            } else {
                u64::from(bin.alleles.for_base(base))
            })
        });
    alternate != 0 && alternate as f64 / denominator as f64 >= minimum_fraction
}

/// The quick-consensus rule of one alignment track: how alleles are counted and the fraction
/// an alternate must reach.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct QuickConsensus {
    /// How alleles are counted; the coverage lane's own contract.
    pub alleles: AlleleSummaryContract,
    /// `f32` bits of the minimum alternate allele fraction, the coverage lane's threshold.
    pub minimum_fraction_bits: u32,
}

impl QuickConsensus {
    #[must_use]
    pub fn new(alleles: AlleleSummaryContract, minimum_fraction: f32) -> Self {
        Self {
            alleles,
            minimum_fraction_bits: minimum_fraction.to_bits(),
        }
    }

    #[must_use]
    pub fn minimum_fraction(self) -> f64 {
        f64::from(f32::from_bits(self.minimum_fraction_bits))
    }

    #[must_use]
    pub fn quality_weighted(self) -> bool {
        self.alleles.detail() == AlleleSummaryDetail::QualityWeighted
    }

    pub(crate) fn write_fingerprint(self, hash: &mut StableHasher) {
        hash.write(b"quick-consensus\0");
        hash.write(&self.alleles.fingerprint().get().to_le_bytes());
        hash.write(&self.minimum_fraction_bits.to_le_bytes());
    }
}

/// For each position of a tile, whether its mismatches are drawn under quick consensus.
#[derive(Debug)]
pub struct ConsensusSites {
    start: u64,
    passing: Vec<bool>,
}

impl ConsensusSites {
    /// Counts every eligible read of `evidence` over `tile`, exactly as the coverage lane does,
    /// and applies the rule position by position.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn build(
        evidence: &Arc<EvidenceRoot>,
        tile: CanonicalGenomicTile,
        contig_length: u64,
        rule: QuickConsensus,
        reference: &ReferenceSlice,
        ledger: &AllocationLedger,
        reservation_kind: ReservationKind,
        publication_revision: u64,
    ) -> Result<Self, ExactAlleleSummaryError> {
        // Counts taken as the reads were loaded, where the root carries them: the reads may
        // no longer hold the bases to count from.
        let summary = match evidence.tallied_allele_tile(tile, rule.alleles) {
            Some(summary) => Arc::clone(summary),
            None => ExactAlleleSummaryTile::build(
                evidence,
                tile,
                contig_length,
                rule.alleles,
                ledger,
                reservation_kind,
                publication_revision,
            )?,
        };
        Ok(Self::from_sites(
            tile.interval(contig_length)?,
            |position| summary.site_at(position),
            reference,
            rule,
        ))
    }

    fn from_sites(
        interval: GenomicInterval,
        site_at: impl Fn(u64) -> Option<PileupBin>,
        reference: &ReferenceSlice,
        rule: QuickConsensus,
    ) -> Self {
        let passing = (interval.start()..interval.end())
            .map(|position| {
                // Without a reference base or counts nothing can be judged: leave it shown.
                match (reference.base_at(position), site_at(position)) {
                    (Some(base), Some(bin)) => alternate_fraction_passes(
                        &bin,
                        base.to_ascii_uppercase(),
                        rule.quality_weighted(),
                        rule.minimum_fraction(),
                    ),
                    _ => true,
                }
            })
            .collect();
        Self {
            start: interval.start(),
            passing,
        }
    }

    /// Whether mismatches at `position` are drawn. A position outside the tile is not hidden.
    #[must_use]
    pub fn passes(&self, position: u64) -> bool {
        position
            .checked_sub(self.start)
            .and_then(|offset| usize::try_from(offset).ok())
            .and_then(|offset| self.passing.get(offset))
            .copied()
            .unwrap_or(true)
    }
}

#[cfg(test)]
mod tests {
    use rgv_core::ContigId;
    use rgv_model::{AlleleSupport, ReferenceSlice};

    use super::*;

    fn bin(a: u32, c: u32, g: u32, t: u32) -> PileupBin {
        PileupBin {
            depth: a + c + g + t,
            alleles: AlleleSupport {
                a,
                c,
                g,
                t,
                ..AlleleSupport::default()
            },
            ..PileupBin::default()
        }
    }

    #[test]
    fn a_position_passes_when_its_alternates_reach_the_fraction() {
        // Reference A. One alternate read in ten is below 20%; two are at it.
        assert!(!alternate_fraction_passes(
            &bin(9, 1, 0, 0),
            b'A',
            false,
            0.2
        ));
        assert!(alternate_fraction_passes(
            &bin(8, 2, 0, 0),
            b'A',
            false,
            0.2
        ));
        // Alternates are summed: 1 C and 1 G of ten reach 20% together.
        assert!(alternate_fraction_passes(
            &bin(8, 1, 1, 0),
            b'A',
            false,
            0.2
        ));
        // No alternate at all never passes, whatever the threshold; nor does an empty position.
        assert!(!alternate_fraction_passes(
            &bin(10, 0, 0, 0),
            b'A',
            false,
            0.0
        ));
        assert!(!alternate_fraction_passes(
            &bin(0, 0, 0, 0),
            b'A',
            false,
            0.0
        ));
        // The reference decides what is alternate.
        assert!(alternate_fraction_passes(
            &bin(9, 1, 0, 0),
            b'C',
            false,
            0.2
        ));
    }

    #[test]
    fn sites_are_judged_one_by_one_and_unknown_positions_stay_shown() {
        let interval = GenomicInterval::new(ContigId::new(0), 100, 104).unwrap();
        let reference = ReferenceSlice {
            interval,
            bases: b"AAAA".to_vec(),
        };
        let rule = QuickConsensus::new(
            AlleleSummaryContract::new(
                rgv_core::OverlappingMatePolicy::CountOnce,
                0,
                AlleleSummaryDetail::Counts,
            ),
            0.2,
        );
        let sites = ConsensusSites::from_sites(
            interval,
            |position| match position {
                100 => Some(bin(9, 1, 0, 0)),
                101 => Some(bin(5, 5, 0, 0)),
                102 => Some(bin(10, 0, 0, 0)),
                _ => None,
            },
            &reference,
            rule,
        );
        assert!(!sites.passes(100));
        assert!(sites.passes(101));
        assert!(!sites.passes(102));
        // No counts for 103, and 99 and 104 lie outside the tile: none is hidden.
        assert!(sites.passes(103));
        assert!(sites.passes(99));
        assert!(sites.passes(104));
        assert!((rule.minimum_fraction() - 0.2).abs() < 1e-6);
        assert!(!rule.quality_weighted());
    }
}
