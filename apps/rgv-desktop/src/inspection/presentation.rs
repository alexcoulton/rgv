//! What the Properties panel says first about a selection: the size beside its location, the
//! numbers on its tiles and the picture under them.
//!
//! The adapters in this module's siblings build a document from the fields a source gave.
//! The functions here read the few facts a person looks for out of those fields and set them
//! where the panel shows them large, and take out of the rows what the tiles and the picture
//! already say.

use crate::inspection::document::{
    InspectorDocument, InspectorPart, InspectorSection, InspectorStat, InspectorValue,
    InspectorVisual, InspectorVisualKind,
};

pub(crate) const MATCH_COLOR: [u8; 3] = [154, 164, 178];
pub(crate) const INSERTION_COLOR: [u8; 3] = [136, 84, 208];
pub(crate) const DELETION_COLOR: [u8; 3] = [52, 58, 68];
pub(crate) const SPLICE_COLOR: [u8; 3] = [198, 205, 214];
pub(crate) const CLIP_COLOR: [u8; 3] = [227, 154, 45];
pub(crate) const BLUE: [u8; 3] = [63, 143, 224];
pub(crate) const DEEP_BLUE: [u8; 3] = [47, 95, 208];
pub(crate) const RED: [u8; 3] = [217, 72, 59];
pub(crate) const GREEN: [u8; 3] = [58, 166, 106];
pub(crate) const ORANGE: [u8; 3] = [227, 154, 45];
pub(crate) const PALE: [u8; 3] = [201, 214, 234];
pub(crate) const GREY: [u8; 3] = [212, 216, 222];

/// A length as people say it: `100 bp`, `85.2 kb`, `1.25 Mb`.
pub(crate) fn span_label(bases: u64) -> String {
    let bases_f = bases as f64;
    if bases < 1_000 {
        format!("{bases} bp")
    } else if bases < 1_000_000 {
        format!("{} kb", trimmed(bases_f / 1_000.0))
    } else {
        format!("{} Mb", trimmed(bases_f / 1_000_000.0))
    }
}

/// Three significant figures, without a trailing `.0`.
fn trimmed(value: f64) -> String {
    let text = if value >= 100.0 {
        format!("{value:.0}")
    } else if value >= 10.0 {
        format!("{value:.1}")
    } else {
        format!("{value:.2}")
    };
    if text.contains('.') {
        text.trim_end_matches('0').trim_end_matches('.').to_owned()
    } else {
        text
    }
}

/// A count with thousands separators.
pub(crate) fn grouped(value: u64) -> String {
    crate::inspection::inspector_controller::grouped_position(value)
}

/// `1 read`, `2 reads`.
pub(crate) fn counted(count: u64, singular: &str) -> String {
    format!(
        "{} {singular}{}",
        grouped(count),
        if count == 1 { "" } else { "s" }
    )
}

/// A share as a whole percentage.
pub(crate) fn percent(part: f64, whole: f64) -> String {
    if whole <= 0.0 {
        "0%".to_owned()
    } else {
        format!("{:.0}%", part * 100.0 / whole)
    }
}

/// What a CIGAR adds up to.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct CigarSummary {
    pub(crate) matched: u64,
    pub(crate) inserted: u64,
    pub(crate) insertions: u64,
    pub(crate) deleted: u64,
    pub(crate) deletions: u64,
    pub(crate) spliced: u64,
    pub(crate) splices: u64,
    pub(crate) soft_clipped: u64,
    pub(crate) hard_clipped: u64,
}

impl CigarSummary {
    /// Reads a CIGAR string. `None` when it is not one (abbreviated for display, or missing).
    pub(crate) fn parse(cigar: &str) -> Option<Self> {
        let mut summary = Self::default();
        let mut length = String::new();
        let mut operations = 0;
        for character in cigar.trim().chars() {
            if character.is_ascii_digit() {
                length.push(character);
                continue;
            }
            let count = length.parse::<u64>().ok()?;
            length.clear();
            operations += 1;
            match character {
                'M' | '=' | 'X' => summary.matched += count,
                'I' => {
                    summary.inserted += count;
                    summary.insertions += 1;
                }
                'D' => {
                    summary.deleted += count;
                    summary.deletions += 1;
                }
                'N' => {
                    summary.spliced += count;
                    summary.splices += 1;
                }
                'S' => summary.soft_clipped += count,
                'H' => summary.hard_clipped += count,
                'P' => {}
                _ => return None,
            }
        }
        (length.is_empty() && operations > 0).then_some(summary)
    }

    /// Bases of the read itself, as sequenced.
    pub(crate) const fn read_length(&self) -> u64 {
        self.matched + self.inserted + self.soft_clipped + self.hard_clipped
    }

    /// The alignment along the read and the reference, as the parts of a bar.
    pub(crate) fn parts(&self) -> Vec<InspectorPart> {
        [
            ("Aligned", self.matched, MATCH_COLOR, "bp"),
            ("Inserted", self.inserted, INSERTION_COLOR, "bp"),
            ("Deleted", self.deleted, DELETION_COLOR, "bp"),
            ("Spliced over", self.spliced, SPLICE_COLOR, "bp"),
            (
                "Clipped",
                self.soft_clipped + self.hard_clipped,
                CLIP_COLOR,
                "bp",
            ),
        ]
        .into_iter()
        .filter(|(_, bases, _, _)| *bases > 0)
        .map(|(label, bases, color, unit)| {
            InspectorPart::new(
                label,
                format!("{} {unit}", grouped(bases)),
                // A long intron would leave the read itself a sliver: it is drawn short.
                if label == "Spliced over" {
                    (bases as f32).min(self.matched as f32 * 0.25)
                } else {
                    bases as f32
                },
                color,
            )
        })
        .collect()
    }

    /// What differs from a plain end-to-end match, in words.
    pub(crate) fn remark(&self) -> String {
        let mut remarks = Vec::new();
        if self.insertions > 0 {
            remarks.push(counted(self.insertions, "insertion"));
        }
        if self.deletions > 0 {
            remarks.push(counted(self.deletions, "deletion"));
        }
        if self.splices > 0 {
            remarks.push(counted(self.splices, "splice"));
        }
        let clipped = self.soft_clipped + self.hard_clipped;
        if clipped > 0 {
            remarks.push(format!("{} bp clipped", grouped(clipped)));
        }
        if remarks.is_empty() {
            "no insertions, deletions or clipping".to_owned()
        } else {
            remarks.join(" · ")
        }
    }
}

/// A divided bar with a legend row for each part.
pub(crate) fn parts_visual(
    title: &str,
    note: Option<String>,
    parts: Vec<InspectorPart>,
    legend: bool,
    caption: Option<String>,
) -> InspectorVisual {
    InspectorVisual {
        title: title.to_owned(),
        note,
        kind: InspectorVisualKind::Parts { parts, legend },
        caption,
    }
}

/// The value of the first field with this label, in any section.
pub(crate) fn field_text(document: &InspectorDocument, label: &str) -> Option<String> {
    document
        .all_fields()
        .find(|field| field.label == label)
        .map(|field| field.value.display_text())
}

/// Takes the fields with these labels out of the rows: the header, a tile or the picture
/// says them.
pub(crate) fn drop_fields(document: &mut InspectorDocument, labels: &[&str]) {
    for section in &mut document.sections {
        section
            .fields
            .retain(|field| !labels.contains(&field.label.as_str()));
    }
}

/// Takes out rows that say only that there is nothing to say.
pub(crate) fn drop_empty_answers(document: &mut InspectorDocument) {
    for section in &mut document.sections {
        section.fields.retain(|field| {
            let text = field.value.display_text();
            let text = text.trim();
            !(matches!(
                field.value,
                InspectorValue::Missing {
                    consequential: false,
                    ..
                }
            ) || text.is_empty()
                || text.eq_ignore_ascii_case("unknown")
                || text.eq_ignore_ascii_case("none")
                || text.eq_ignore_ascii_case("not supplied")
                || text.starts_with("0 bases across 0 events")
                || text.starts_with("No base-modification calls"))
        });
    }
}

/// Moves the fields with these labels out of the first section into a closed one at the
/// end: what is kept for completeness and seldom read.
pub(crate) fn tuck_away(document: &mut InspectorDocument, id: &str, title: &str, labels: &[&str]) {
    let mut tucked = Vec::new();
    for section in &mut document.sections {
        let (moved, kept) = std::mem::take(&mut section.fields)
            .into_iter()
            .partition(|field| labels.contains(&field.label.as_str()));
        section.fields = kept;
        tucked.extend::<Vec<_>>(moved);
    }
    if !tucked.is_empty() {
        document.sections.push(
            InspectorSection::new(id, title, 95)
                .collapsed()
                .with_fields(tucked),
        );
    }
}

/// Moves every field of the first section but those named into a closed section at the end.
pub(crate) fn tuck_all_but(document: &mut InspectorDocument, id: &str, title: &str, keep: &[&str]) {
    let Some(first) = document.sections.first_mut() else {
        return;
    };
    let (kept, tucked): (Vec<_>, Vec<_>) = std::mem::take(&mut first.fields)
        .into_iter()
        .partition(|field| keep.contains(&field.label.as_str()));
    first.fields = kept;
    if !tucked.is_empty() {
        document.sections.push(
            InspectorSection::new(id, title, 95)
                .collapsed()
                .with_fields(tucked),
        );
    }
}

/// Reads counts written as `A 29 · C 0 · G 13`: each name with its number.
pub(crate) fn named_counts(text: &str) -> Vec<(String, u64)> {
    text.split('·')
        .filter_map(|part| {
            let (name, count) = part.trim().rsplit_once(' ')?;
            Some((name.trim().to_owned(), count.replace(',', "").parse().ok()?))
        })
        .collect()
}

/// The colour a base is drawn in on the panel's bars.
pub(crate) fn base_color(base: &str) -> [u8; 3] {
    match base.to_ascii_uppercase().as_str() {
        "A" => GREEN,
        "C" => BLUE,
        "G" => ORANGE,
        "T" => RED,
        _ => GREY,
    }
}

/// Up to three tiles, skipping any whose value is missing.
pub(crate) fn set_stats(document: &mut InspectorDocument, stats: Vec<Option<InspectorStat>>) {
    document.stats = stats.into_iter().flatten().take(3).collect();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lengths_are_said_as_people_say_them() {
        assert_eq!(span_label(100), "100 bp");
        assert_eq!(span_label(85_183), "85.2 kb");
        assert_eq!(span_label(1_250_000), "1.25 Mb");
        assert_eq!(span_label(2_000_000), "2 Mb");
    }

    #[test]
    fn a_cigar_adds_up_to_what_the_bar_and_its_remark_say() {
        let plain = CigarSummary::parse("100M").unwrap();
        assert_eq!(plain.read_length(), 100);
        assert_eq!(plain.remark(), "no insertions, deletions or clipping");
        assert_eq!(plain.parts().len(), 1);

        let busy = CigarSummary::parse("5S40M2I10M3D20M500N23M").unwrap();
        assert_eq!(busy.read_length(), 100);
        assert_eq!(
            busy.remark(),
            "1 insertion · 1 deletion · 1 splice · 5 bp clipped"
        );
        assert_eq!(
            busy.parts()
                .iter()
                .map(|part| part.label.as_str())
                .collect::<Vec<_>>(),
            ["Aligned", "Inserted", "Deleted", "Spliced over", "Clipped"]
        );
        // An abbreviated CIGAR is not read as one.
        assert_eq!(CigarSummary::parse("100M…"), None);
        assert_eq!(CigarSummary::parse(""), None);
    }

    #[test]
    fn counts_written_in_a_row_are_read_back() {
        assert_eq!(
            named_counts("A 29 · C 0 · G 13 · T 0 · N 0"),
            [("A", 29), ("C", 0), ("G", 13), ("T", 0), ("N", 0)]
                .map(|(name, count)| (name.to_owned(), count))
        );
        assert_eq!(
            named_counts("forward 22 · reverse 1,020"),
            [("forward".to_owned(), 22), ("reverse".to_owned(), 1_020)]
        );
        assert!(named_counts("unavailable").is_empty());
    }
}
