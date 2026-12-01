//! Fiber-seq annotations of a read held in the evidence store.

use rgv_model::{
    AlignmentRecordView, FIBERSEQ_TAGS, MolecularAnnotationKind, MolecularAnnotations,
    PackedRecordError, SequenceView, decode_molecular_annotations,
};

use crate::EvidenceSelection;

/// The annotations of record `index`, or `None` when it carries none (or they are malformed).
pub(crate) fn record_molecular_annotations(
    selection: &EvidenceSelection,
    index: usize,
    record: AlignmentRecordView<'_>,
) -> Result<Option<MolecularAnnotations>, PackedRecordError> {
    let mut fields = Vec::new();
    for tag in FIBERSEQ_TAGS {
        if let Some(field) = selection.auxiliary_field(index, tag)? {
            fields.push(field);
        }
    }
    if fields.is_empty() {
        return Ok(None);
    }
    let sequence_length = match selection.sequence(index) {
        Some(SequenceView::Present { bases, .. }) => bases.len(),
        _ => 0,
    };
    Ok(decode_molecular_annotations(
        |tag| {
            fields
                .iter()
                .find(|field| field.tag == tag)
                .map(|field| &field.value)
        },
        sequence_length,
        record.flags().is_reverse(),
        record.start(),
        record.cigar(),
    ))
}

/// The order and the group a read takes from what it carries at `position`: FIRE elements
/// first, the highest quality first, then other MSPs, nucleosomes, and reads with nothing
/// there.
pub(crate) fn annotation_sort_key(
    annotations: Option<&MolecularAnnotations>,
    position: Option<u64>,
) -> (u8, u8) {
    match position.and_then(|position| annotations?.annotation_at(position)) {
        Some((MolecularAnnotationKind::Fire, interval)) => (0, u8::MAX - interval.quality),
        Some((MolecularAnnotationKind::Msp, _)) => (1, 0),
        Some((MolecularAnnotationKind::Nucleosome, _)) => (2, 0),
        None => (3, 0),
    }
}

/// The group name of a sort key's rank. The names sort in rank order.
pub(crate) const fn annotation_group_label(key: (u8, u8)) -> &'static str {
    match key.0 {
        0 => "FIRE",
        1 => "MSP",
        2 => "Nucleosome",
        _ => "Unannotated",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rgv_model::MolecularInterval;

    #[test]
    fn reads_rank_by_what_they_carry_at_the_anchor() {
        let interval = |start, end, quality| MolecularInterval {
            start,
            end,
            quality,
        };
        let annotations = MolecularAnnotations {
            nucleosomes: vec![interval(0, 100, 0)],
            msps: vec![
                interval(100, 200, 0),
                interval(200, 300, 90),
                interval(300, 400, 250),
            ],
        };
        let key = |position| annotation_sort_key(Some(&annotations), Some(position));
        // The stronger FIRE first, then the weaker, an MSP, a nucleosome, and nothing.
        let mut keys = [key(450), key(50), key(150), key(250), key(350)];
        keys.sort_unstable();
        assert_eq!(keys, [key(350), key(250), key(150), key(50), key(450)]);
        assert_eq!(
            keys.map(annotation_group_label),
            ["FIRE", "FIRE", "MSP", "Nucleosome", "Unannotated"]
        );
        // The group names sort in rank order, which is the order groups are shown in.
        let mut names = ["Unannotated", "Nucleosome", "MSP", "FIRE"];
        names.sort_unstable();
        assert_eq!(names, ["FIRE", "MSP", "Nucleosome", "Unannotated"]);
        // No anchor, or no annotations: unannotated.
        assert_eq!(annotation_sort_key(Some(&annotations), None), (3, 0));
        assert_eq!(annotation_sort_key(None, Some(50)), (3, 0));
    }
}
