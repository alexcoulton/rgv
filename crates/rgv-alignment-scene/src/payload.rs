use std::sync::Arc;

use rgv_model::{
    AlignmentPayloadBatch, AlignmentRecord, AuxField, PackedRecordError, SequenceData, SequenceView,
};
use thiserror::Error;

use crate::{
    AlignmentSourceRevision, AllocationClass, AllocationLease, CanonicalRecordChunk,
    CapabilityRequirement, LedgerError, PayloadContract, SourceChunkId,
};

/// Independently charged optional sequence/quality/tag capability for one canonical core chunk.
#[derive(Debug)]
pub struct PayloadSidecar {
    source_revision: AlignmentSourceRevision,
    chunk_id: SourceChunkId,
    contract: PayloadContract,
    payload: Arc<AlignmentPayloadBatch>,
    allocation: AllocationLease,
}

impl PayloadSidecar {
    pub fn new(
        core: &CanonicalRecordChunk,
        contract: PayloadContract,
        payload: Arc<AlignmentPayloadBatch>,
        allocation: AllocationLease,
    ) -> Result<Self, PayloadSidecarError> {
        if core.batch().len() != payload.len() {
            return Err(PayloadSidecarError::RecordCountMismatch {
                core: core.batch().len(),
                payload: payload.len(),
            });
        }
        for index in 0..core.batch().len() {
            if core.batch().source_position(index) != payload.source_position(index) {
                return Err(PayloadSidecarError::SourcePositionMismatch { record: index });
            }
        }
        // A contract for the drawn reads is met by what was decoded for the reads whose
        // payload is held; one for every read is met only if none was let go.
        let drawn_only = contract.scope().is_drawn_reads();
        let (decoded_sequence, decoded_qualities, decoded_every_tag, decoded_tags) =
            payload.decoded_capability();
        let has_sequence = if drawn_only {
            decoded_sequence
        } else {
            payload.has_complete_sequence_capability()
        };
        let has_qualities = if drawn_only {
            decoded_sequence && decoded_qualities
        } else {
            payload.has_complete_quality_capability()
        };
        let has_every_tag = if drawn_only {
            decoded_every_tag
        } else {
            payload.has_all_auxiliary_tag_capability()
        };
        let has_tag = |tag: [u8; 2]| {
            if drawn_only {
                decoded_every_tag || decoded_tags.binary_search(&tag).is_ok()
            } else {
                payload.has_auxiliary_tag_capability(tag)
            }
        };
        if contract.sequence() == CapabilityRequirement::Required && !has_sequence {
            return Err(PayloadSidecarError::MissingSequenceCapability);
        }
        if contract.qualities() == CapabilityRequirement::Required && !has_qualities {
            return Err(PayloadSidecarError::MissingQualityCapability);
        }
        if contract.all_auxiliary_tags() && !has_every_tag {
            return Err(PayloadSidecarError::MissingAllAuxiliaryCapability);
        }
        if !contract.all_auxiliary_tags()
            && contract.auxiliary_tags().iter().any(|tag| !has_tag(*tag))
        {
            return Err(PayloadSidecarError::MissingAuxiliaryTagCapability);
        }
        if !drawn_only && payload.has_let_go() {
            // Nothing was required, but a block that let payloads go still cannot stand for
            // every read.
            return Err(PayloadSidecarError::MissingSequenceCapability);
        }
        let allocation_snapshot = allocation.snapshot()?;
        if allocation_snapshot.class != AllocationClass::PayloadSidecar {
            return Err(PayloadSidecarError::WrongAllocationClass {
                actual: allocation_snapshot.class,
            });
        }
        let expected = payload.estimated_bytes();
        if allocation_snapshot.charged_capacity != expected {
            return Err(PayloadSidecarError::WrongAllocationCapacity {
                expected,
                actual: allocation_snapshot.charged_capacity,
            });
        }
        Ok(Self {
            source_revision: core.source_revision(),
            chunk_id: core.id(),
            contract,
            payload,
            allocation,
        })
    }

    #[must_use]
    pub const fn source_revision(&self) -> AlignmentSourceRevision {
        self.source_revision
    }

    #[must_use]
    pub const fn chunk_id(&self) -> SourceChunkId {
        self.chunk_id
    }

    #[must_use]
    pub const fn contract(&self) -> &PayloadContract {
        &self.contract
    }

    #[must_use]
    pub const fn allocation(&self) -> &AllocationLease {
        &self.allocation
    }

    #[must_use]
    pub fn sequence(&self, index: usize) -> Option<SequenceView<'_>> {
        self.payload.sequence(index)
    }

    /// Whether the payload of record `index` is held. Always true under a contract for every
    /// read; under one for the drawn reads, true for those and false for the rest.
    #[must_use]
    pub fn holds_payload_of(&self, index: usize) -> bool {
        self.payload.holds_payload_of(index)
    }

    pub fn auxiliary_field(
        &self,
        index: usize,
        tag: [u8; 2],
    ) -> Result<Option<AuxField>, PackedRecordError> {
        self.payload.auxiliary_field(index, tag)
    }

    #[must_use]
    pub fn auxiliary_encoded_len(&self, index: usize) -> Option<usize> {
        self.payload.auxiliary_encoded_len(index)
    }

    pub fn auxiliary_value_payload_len(
        &self,
        index: usize,
        tag: [u8; 2],
    ) -> Result<Option<usize>, PackedRecordError> {
        self.payload.auxiliary_value_payload_len(index, tag)
    }

    /// Materialises the retained payload together with one core record. Callers requiring a
    /// lossless source record must additionally require `contract.all_auxiliary_tags()`.
    pub fn materialize_retained_record(
        &self,
        core: &CanonicalRecordChunk,
        index: usize,
    ) -> Result<AlignmentRecord, PackedRecordError> {
        if core.source_revision() != self.source_revision || core.id() != self.chunk_id {
            return Err(PackedRecordError::InvalidIndex(index));
        }
        let mut record = core.batch().materialize_record(index)?;
        record.sequence = match self
            .payload
            .sequence(index)
            .ok_or(PackedRecordError::InvalidSequence(index))?
        {
            SequenceView::NotLoaded => SequenceData::NotLoaded,
            SequenceView::Missing => SequenceData::Missing,
            SequenceView::Present { bases, qualities } => SequenceData::Present {
                bases: bases.to_vec(),
                qualities: qualities.map(<[u8]>::to_vec),
            },
        };
        record.auxiliary_fields = self.payload.auxiliary_fields(index)?;
        Ok(record)
    }
}

#[derive(Clone, Copy, Debug, Error, Eq, PartialEq)]
pub enum PayloadSidecarError {
    #[error(transparent)]
    Ledger(#[from] LedgerError),
    #[error("payload record count {payload} does not match core record count {core}")]
    RecordCountMismatch { core: usize, payload: usize },
    #[error("payload record {record} does not address the corresponding core source record")]
    SourcePositionMismatch { record: usize },
    #[error("payload contract promises sequence capability which is not retained")]
    MissingSequenceCapability,
    #[error("payload contract promises quality capability which is not retained")]
    MissingQualityCapability,
    #[error("payload contract promises every auxiliary tag but only a filtered set was retained")]
    MissingAllAuxiliaryCapability,
    #[error("payload contract promises an auxiliary tag which was not considered during decode")]
    MissingAuxiliaryTagCapability,
    #[error("payload sidecar uses allocation class {actual:?} instead of PayloadSidecar")]
    WrongAllocationClass { actual: AllocationClass },
    #[error("payload allocation capacity is {actual} bytes; expected exactly {expected}")]
    WrongAllocationCapacity { expected: usize, actual: usize },
}

#[cfg(test)]
mod tests {
    use rgv_core::{ContigId, GenomicInterval};
    use rgv_model::{
        AlignmentBatch, AlignmentFlags, AlignmentPayloadBatch, AlignmentRecord,
        AlignmentSourcePosition, AuxField, AuxValue, CigarOp, CigarOpKind, SequenceData,
    };

    use super::*;
    use crate::{
        AllocationLedger, CompleteCoverage, ContractFingerprint, FilteredRecordProvenance,
        ReservationKind, RevisionFingerprint, SourceFingerprint,
    };

    fn revision() -> AlignmentSourceRevision {
        AlignmentSourceRevision::new(
            SourceFingerprint::new(RevisionFingerprint::new(1, 2)),
            RevisionFingerprint::new(3, 4),
        )
    }

    fn contract() -> PayloadContract {
        PayloadContract::new(
            CapabilityRequirement::Required,
            CapabilityRequirement::Required,
            [*b"RG"],
            None,
        )
    }

    #[test]
    fn payload_enrichment_preserves_core_handle_and_is_charged_independently() {
        let record = AlignmentRecord {
            contig: ContigId::new(0),
            start: 10,
            end: 14,
            flags: AlignmentFlags::from_bits(0),
            mapping_quality: Some(60),
            mate_contig: None,
            mate_start: None,
            template_length: 0,
            read_name: b"payload".to_vec(),
            cigar: vec![CigarOp {
                kind: CigarOpKind::Match,
                len: 4,
            }],
            sequence: SequenceData::Present {
                bases: b"ACGT".to_vec(),
                qualities: Some(vec![30; 4]),
            },
            auxiliary_fields: vec![AuxField {
                tag: *b"RG",
                value: AuxValue::String("group-a".to_owned()),
            }],
        };
        let position = AlignmentSourcePosition::bam_virtual_offset((7 << 16) | 10);
        let mut decoded = AlignmentBatch::default();
        decoded
            .push_with_source_position(&record, position)
            .unwrap();
        let payload = Arc::new(
            AlignmentPayloadBatch::from_batch(&decoded, true, true, Some(&[*b"RG"])).unwrap(),
        );
        let core = Arc::new(decoded.copy_core().unwrap());
        let coverage = CompleteCoverage::new(
            revision(),
            ContractFingerprint::new(9),
            GenomicInterval::new(ContigId::new(0), 0, 100).unwrap(),
            FilteredRecordProvenance {
                records_seen: 1,
                eligible_records: 1,
                ..FilteredRecordProvenance::default()
            },
        )
        .unwrap();
        let core = CanonicalRecordChunk::new(
            revision(),
            SourceChunkId::BamBlock {
                compressed_offset: 7,
            },
            core,
            coverage.record_contract(),
        )
        .unwrap();
        let handle = core.handles().get(0).unwrap();
        let ledger = AllocationLedger::new(1 << 20, 0);
        let bytes = payload.estimated_bytes();
        let mut reservation = ledger
            .reserve(
                AllocationClass::PayloadSidecar,
                bytes,
                ReservationKind::Normal,
            )
            .unwrap();
        let allocation = reservation.register(bytes, 1).unwrap();
        let sidecar = PayloadSidecar::new(&core, contract(), payload, allocation).unwrap();

        assert_eq!(core.handles().iter().collect::<Vec<_>>(), [handle]);
        assert!(core.batch().is_core_only());
        assert_eq!(
            sidecar.sequence(0),
            Some(SequenceView::Present {
                bases: b"ACGT",
                qualities: Some(&[30; 4]),
            })
        );
        assert_eq!(
            sidecar.auxiliary_field(0, *b"RG").unwrap(),
            Some(AuxField {
                tag: *b"RG",
                value: AuxValue::String("group-a".to_owned()),
            })
        );
        assert_eq!(ledger.snapshot().unwrap().charged, bytes);
        drop(sidecar);
        assert_eq!(ledger.snapshot().unwrap().charged, 0);
    }
    #[test]
    fn a_block_holding_payload_for_some_reads_serves_only_a_contract_for_the_drawn_reads() {
        let record = |name: &[u8], start: u64| AlignmentRecord {
            contig: ContigId::new(0),
            start,
            end: start + 4,
            flags: AlignmentFlags::from_bits(0),
            mapping_quality: Some(60),
            mate_contig: None,
            mate_start: None,
            template_length: 0,
            read_name: name.to_vec(),
            cigar: vec![CigarOp {
                kind: CigarOpKind::Match,
                len: 4,
            }],
            sequence: SequenceData::Present {
                bases: b"ACGT".to_vec(),
                qualities: Some(vec![30; 4]),
            },
            auxiliary_fields: vec![AuxField {
                tag: *b"RG",
                value: AuxValue::String("group-a".to_owned()),
            }],
        };
        let mut decoded = AlignmentBatch::default();
        for (index, name) in [b"drawn".as_slice(), b"not-drawn".as_slice()]
            .into_iter()
            .enumerate()
        {
            decoded
                .push_with_source_position(
                    &record(name, 10 + index as u64),
                    AlignmentSourcePosition::bam_virtual_offset((7 << 16) | (10 + index as u64)),
                )
                .unwrap();
        }
        let whole =
            AlignmentPayloadBatch::from_batch(&decoded, true, true, Some(&[*b"RG"])).unwrap();
        let thinned = Arc::new(whole.keeping(|index| index == 0));
        let coverage = CompleteCoverage::new(
            revision(),
            ContractFingerprint::new(9),
            GenomicInterval::new(ContigId::new(0), 0, 100).unwrap(),
            FilteredRecordProvenance {
                records_seen: 2,
                eligible_records: 2,
                ..FilteredRecordProvenance::default()
            },
        )
        .unwrap();
        let core = CanonicalRecordChunk::new(
            revision(),
            SourceChunkId::BamBlock {
                compressed_offset: 7,
            },
            Arc::new(decoded.copy_core().unwrap()),
            coverage.record_contract(),
        )
        .unwrap();
        let ledger = AllocationLedger::new(1 << 20, 0);
        let allocate = || {
            let bytes = thinned.estimated_bytes();
            ledger
                .reserve(
                    AllocationClass::PayloadSidecar,
                    bytes,
                    ReservationKind::Normal,
                )
                .unwrap()
                .register(bytes, 1)
                .unwrap()
        };
        let every_read = contract();
        let rule = |maximum_reads| crate::DrawnReadsRule {
            window_bases: std::num::NonZeroU32::new(50).unwrap(),
            maximum_reads: std::num::NonZeroU32::new(maximum_reads).unwrap(),
            sought_template: None,
            view_filter: crate::AlignmentViewFilterContract::default(),
            allele_tally: None,
            keep_templates_whole: false,
            kept_tags: Arc::from([]),
        };
        let drawn_reads =
            contract().with_scope(crate::PayloadScope::DrawnReads(Arc::new(rule(100))));

        // It cannot stand for every read of the block.
        assert!(
            PayloadSidecar::new(&core, every_read.clone(), Arc::clone(&thinned), allocate())
                .is_err()
        );
        // For the drawn reads it can: the drawn read is whole, the other answers nothing.
        let sidecar =
            PayloadSidecar::new(&core, drawn_reads.clone(), Arc::clone(&thinned), allocate())
                .unwrap();
        assert!(sidecar.holds_payload_of(0) && !sidecar.holds_payload_of(1));
        assert!(matches!(
            sidecar.sequence(0),
            Some(SequenceView::Present { .. })
        ));
        assert_eq!(sidecar.sequence(1), Some(SequenceView::NotLoaded));
        assert!(sidecar.auxiliary_field(1, *b"RG").is_err());

        // Held for every read serves a need for the drawn ones; never the reverse.
        assert!(every_read.satisfies(&drawn_reads));
        assert!(!drawn_reads.satisfies(&every_read));
        assert!(drawn_reads.satisfies(&drawn_reads));
        // Thinned for one sampling rule, it does not serve another.
        let other = contract().with_scope(crate::PayloadScope::DrawnReads(Arc::new(rule(200))));
        assert!(!drawn_reads.satisfies(&other) && every_read.satisfies(&other));
        assert_ne!(every_read.fingerprint(), drawn_reads.fingerprint());
    }
}
