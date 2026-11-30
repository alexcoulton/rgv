//! Wire form of [`AlignmentBatch`] for the remote server protocol (ADR 0010).
//!
//! A batch is not encoded field by field. Its packed storage may be shared with other batches
//! (`Arc`), may be a projection or a composite of several storages, carries stable ids that are
//! derived from content, and widens every auxiliary integer to eight bytes. Instead a batch
//! travels as its logical records, each with its source position, followed by its filtered-record
//! spans. Decoding pushes those records into a fresh batch through the ordinary builder, so the
//! storage, stable ids and capability flags are rebuilt exactly as a local query builds them, and
//! a batch that fails [`AlignmentBatch::validate`] is refused.

use serde::{
    Deserialize, Deserializer, Serialize, Serializer,
    de::Error as _,
    ser::{Error as _, SerializeSeq, SerializeStruct},
};

use super::{AlignmentBatch, AlignmentRecord, AlignmentSourcePosition, FilteredRecordSpan};

#[derive(Serialize)]
struct WireRecordRef<'a> {
    record: &'a AlignmentRecord,
    source_position: Option<AlignmentSourcePosition>,
}

#[derive(Deserialize)]
struct WireRecord {
    record: AlignmentRecord,
    source_position: Option<AlignmentSourcePosition>,
}

#[derive(Deserialize)]
struct WireBatch {
    records: Vec<WireRecord>,
    filtered_record_spans: Vec<FilteredRecordSpan>,
    filtered_record_spans_complete: bool,
}

/// The records of a batch, materialised one at a time while they are written.
struct Records<'a>(&'a AlignmentBatch);

impl Serialize for Records<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let batch = self.0;
        let mut sequence = serializer.serialize_seq(Some(batch.len()))?;
        for index in 0..batch.len() {
            let record = batch
                .materialize_record(index)
                .map_err(|error| S::Error::custom(format!("record {index}: {error:?}")))?;
            sequence.serialize_element(&WireRecordRef {
                record: &record,
                source_position: batch.source_position(index),
            })?;
        }
        sequence.end()
    }
}

impl Serialize for AlignmentBatch {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut batch = serializer.serialize_struct("AlignmentBatch", 3)?;
        batch.serialize_field("records", &Records(self))?;
        batch.serialize_field("filtered_record_spans", &self.filtered_record_spans)?;
        batch.serialize_field(
            "filtered_record_spans_complete",
            &self.filtered_record_spans_complete,
        )?;
        batch.end()
    }
}

impl<'de> Deserialize<'de> for AlignmentBatch {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let wire = WireBatch::deserialize(deserializer)?;
        let mut batch = Self::default();
        for (
            index,
            WireRecord {
                record,
                source_position,
            },
        ) in wire.records.iter().enumerate()
        {
            batch
                .push_with_optional_source_position(record, *source_position)
                .map_err(|error| D::Error::custom(format!("record {index}: {error:?}")))?;
        }
        for span in wire.filtered_record_spans {
            batch.push_filtered_record(span.start, span.end, span.reason);
        }
        if !wire.filtered_record_spans_complete {
            batch.mark_filtered_record_spans_incomplete();
        }
        if !batch.validate() {
            return Err(D::Error::custom("alignment batch failed validation"));
        }
        Ok(batch)
    }
}
