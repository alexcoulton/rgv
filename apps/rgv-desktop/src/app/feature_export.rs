//! The reference sequence of a selected feature, and exports of the features in view.

use std::fmt::Write as _;
use std::path::PathBuf;

use anyhow::{Context as _, Result};
use rgv_core::{GenomicInterval, TrackId, TrackKind, TrackSource};
use rgv_engine::TrackSnapshotData;
use rgv_layout::{FeatureSequencePart, exon_number, feature_part_segments, feature_sequence};

use crate::{Viewer, ui};

/// Longest feature extent, in bases, whose sequence is read for a copy or an export.
pub(crate) const MAX_FEATURE_SEQUENCE_BASES: u64 = 20_000_000;

/// Bases per FASTA line.
const FASTA_LINE_BASES: usize = 60;

/// Where the selected feature was clicked: the record and the genomic position.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct FeatureClick {
    pub(crate) track_id: TrackId,
    pub(crate) record_index: usize,
    pub(crate) position: u64,
}

fn push_fasta_record(fasta: &mut String, header: &str, sequence: &str) {
    let _ = writeln!(fasta, ">{header}");
    for line in sequence.as_bytes().chunks(FASTA_LINE_BASES) {
        fasta.push_str(&String::from_utf8_lossy(line));
        fasta.push('\n');
    }
}

impl Viewer {
    /// The feature selected in the active panel, with its track.
    pub(crate) fn selected_feature_record(&self) -> Option<(TrackId, rgv_hts::FeatureRecord)> {
        let panel = self.session.panels.active();
        let selection = panel.selected_feature?;
        panel
            .track_snapshots
            .iter()
            .find(|snapshot| snapshot.id == selection.track_id)
            .and_then(|snapshot| match &snapshot.data {
                TrackSnapshotData::Features(records) => records.get(selection.record_index),
                _ => None,
            })
            .map(|record| (selection.track_id, record.clone()))
    }

    /// The exon of the selected feature that was clicked, by its index in genomic order.
    pub(crate) fn selected_feature_exon(&self) -> Option<usize> {
        let selection = self.session.panels.active().selected_feature?;
        let click = self.feature_click.filter(|click| {
            click.track_id == selection.track_id && click.record_index == selection.record_index
        })?;
        let (_, record) = self.selected_feature_record()?;
        // A feature without blocks is one exon; that is its whole extent, not a part of it.
        (record.blocks.len() > 1)
            .then(|| rgv_layout::exon_at(&record, click.position))
            .flatten()
    }

    /// The reference bases of `[start, end)` on the active panel's contig: the panel's loaded
    /// bases when they hold the interval, else read from a local reference file.
    fn feature_reference_bases(&self, start: u64, end: u64) -> Result<rgv_hts::ReferenceSlice> {
        anyhow::ensure!(
            end.saturating_sub(start) <= MAX_FEATURE_SEQUENCE_BASES,
            "the feature spans more than {MAX_FEATURE_SEQUENCE_BASES} bases"
        );
        let panel = self.session.panels.active();
        if panel.reference_slice_revision == self.session.reference_revision
            && let Some(slice) = panel.reference_slice.as_deref()
            && slice.interval.start() <= start
            && end <= slice.interval.end()
        {
            return Ok(slice.clone());
        }
        let path = match self.session.reference_source.as_ref() {
            Some(TrackSource::Local { path }) => PathBuf::from(path),
            Some(TrackSource::Remote { .. }) => anyhow::bail!(
                "the feature's bases are not loaded from the remote reference; zoom in until \
                 the whole feature's sequence is shown"
            ),
            None => anyhow::bail!("no reference sequence is loaded"),
        };
        let interval = GenomicInterval::new(panel.viewport.interval().contig(), start, end)
            .context("the feature has no extent")?;
        rgv_hts::FastaReference::open(&path)
            .with_context(|| format!("could not open the reference {}", path.display()))?
            .fetch_slice_by_name(&panel.contig_name, interval)?
            .with_context(|| format!("the reference has no contig {}", panel.contig_name))
    }

    /// The strand-aware reference sequence of `part` of the selected feature.
    pub(crate) fn selected_feature_sequence(&self, part: FeatureSequencePart) -> Result<String> {
        let (_, record) = self
            .selected_feature_record()
            .context("no feature is selected")?;
        let segments = feature_part_segments(&record, part);
        let (Some(first), Some(last)) = (segments.first(), segments.last()) else {
            anyhow::bail!("the selected feature has no such part");
        };
        let slice = self.feature_reference_bases(first.0, last.1)?;
        feature_sequence(&record, part, |position| slice.base_at(position))
            .context("the reference does not hold all of the feature's bases")
    }

    /// The selected feature's sequences as FASTA: its genomic extent, its exons joined, its
    /// coding sequence, and each exon, as its strand reads them.
    pub(crate) fn selected_feature_fasta(&self) -> Result<String> {
        let (_, record) = self
            .selected_feature_record()
            .context("no feature is selected")?;
        let slice = self.feature_reference_bases(record.start, record.end)?;
        let base_at = |position| slice.base_at(position);
        let name = record
            .display_label()
            .or(record.name.as_deref())
            .unwrap_or("feature")
            .replace(char::is_whitespace, "_");
        let strand = match record.strand {
            rgv_hts::Strand::Forward => "+",
            rgv_hts::Strand::Reverse => "-",
            rgv_hts::Strand::Unstranded => ".",
        };
        let place = |segments: &[(u64, u64)]| {
            // One-based inclusive, as loci are written elsewhere.
            segments
                .iter()
                .map(|(start, end)| format!("{}-{}", start + 1, end))
                .collect::<Vec<_>>()
                .join(",")
        };
        let mut fasta = String::new();
        let mut push = |label: &str, part: FeatureSequencePart| -> Result<()> {
            let segments = feature_part_segments(&record, part);
            if segments.is_empty() {
                return Ok(());
            }
            let sequence = feature_sequence(&record, part, base_at)
                .context("the reference does not hold all of the feature's bases")?;
            push_fasta_record(
                &mut fasta,
                &format!(
                    "{name} {label} {}:{} strand={strand} length={}",
                    record.contig,
                    place(&segments),
                    sequence.len()
                ),
                &sequence,
            );
            Ok(())
        };
        push("genomic", FeatureSequencePart::Span)?;
        if record.blocks.len() > 1 {
            push("spliced", FeatureSequencePart::Spliced)?;
        }
        push("coding", FeatureSequencePart::Coding)?;
        if record.blocks.len() > 1 {
            let mut exons = (0..record.blocks.len()).collect::<Vec<_>>();
            exons.sort_by_key(|index| exon_number(&record, *index));
            for index in exons {
                push(
                    &format!("exon_{}", exon_number(&record, index)),
                    FeatureSequencePart::Exon(index),
                )?;
            }
        }
        Ok(fasta)
    }

    /// Copies the sequence of `part` of the selected feature to the clipboard.
    pub(crate) fn copy_selected_feature_sequence(&mut self, part: FeatureSequencePart) {
        match self.selected_feature_sequence(part) {
            Ok(sequence) => self.egui_context.copy_text(sequence),
            Err(error) => self.report_error(format!("Could not copy the sequence: {error:#}")),
        }
    }

    /// The feature and gene-model tracks whose content is shown, in track order.
    fn shown_feature_tracks(&self) -> Vec<&rgv_core::TrackConfig> {
        self.session
            .tracks
            .tracks()
            .iter()
            .filter(|track| matches!(track.kind, TrackKind::Feature | TrackKind::GeneModel))
            .filter(|track| {
                self.session
                    .track_presentation
                    .track_content_exposed(ui::TrackPane::Annotation, track.id)
                    .unwrap_or(false)
            })
            .collect()
    }

    /// The features drawn in the active panel's view as BED, track by track: those a track's
    /// settings hide (other transcripts of a gene, non-coding genes) are left out.
    pub(crate) fn visible_features_bed(&self) -> Result<String> {
        let panel = self.session.panels.active();
        let interval = panel.viewport.interval();
        let mut bed = String::new();
        let mut tracks = 0_usize;
        for track in self.shown_feature_tracks() {
            let Some(records) = panel
                .track_snapshots
                .iter()
                .find(|snapshot| snapshot.id == track.id)
                .and_then(|snapshot| match &snapshot.data {
                    TrackSnapshotData::Features(records) => Some(records),
                    _ => None,
                })
            else {
                continue;
            };
            tracks += 1;
            let presentation = crate::display::auxiliary::feature_presentation(track, records);
            let _ = writeln!(
                bed,
                "track name=\"{}\"",
                track.name.replace(['"', '\n', '\t'], " ")
            );
            bed.push_str(&rgv_layout::features_bed(
                records
                    .iter()
                    .enumerate()
                    .filter(|(index, record)| {
                        record.end > interval.start()
                            && record.start < interval.end()
                            && !presentation
                                .as_ref()
                                .is_some_and(|presentation| presentation.is_hidden(*index))
                    })
                    .map(|(_, record)| record),
            ));
        }
        anyhow::ensure!(tracks > 0, "no feature track with loaded features is shown");
        Ok(bed)
    }

    /// A job writing the lines of the first shown text feature track's file that overlap the
    /// active panel's view, in the file's own format.
    pub(crate) fn source_feature_export_job(
        &self,
        track_id: Option<TrackId>,
    ) -> Result<impl FnOnce(PathBuf) -> std::io::Result<()> + Send + 'static> {
        let panel = self.session.panels.active();
        let interval = panel.viewport.interval();
        let contig = panel.contig_name.clone();
        let track = self
            .shown_feature_tracks()
            .into_iter()
            .find(|track| track_id.is_none_or(|id| id == track.id))
            .context("no feature track is shown")?;
        let TrackSource::Local { path } = &track.source else {
            anyhow::bail!(
                "{} is a remote file; export features as BED instead",
                track.name
            );
        };
        let source = PathBuf::from(path);
        let format = match track.format {
            Some(rgv_core::TrackFormat::Source { format }) => Some(format),
            Some(_) => None,
            None => rgv_hts::read_text_head(&source, 64 * 1024)
                .ok()
                .and_then(|head| rgv_core::sniff_genomic_source_format(&head)),
        }
        .filter(|format| rgv_hts::source_feature_export_supported(*format))
        .with_context(|| {
            format!(
                "{} is not a text feature file; export features as BED instead",
                track.name
            )
        })?;
        Ok(move |destination: PathBuf| {
            let writer = std::io::BufWriter::new(std::fs::File::create(destination)?);
            rgv_hts::export_source_feature_lines(
                &source,
                format,
                &contig,
                interval.start(),
                interval.end(),
                writer,
            )
            .map(|_| ())
            .map_err(std::io::Error::other)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fasta_records_wrap_at_sixty_bases() {
        let mut fasta = String::new();
        push_fasta_record(&mut fasta, "x genomic", &"A".repeat(61));
        assert_eq!(fasta, format!(">x genomic\n{}\nA\n", "A".repeat(60)));
    }
}
