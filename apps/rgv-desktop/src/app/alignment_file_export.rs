//! Exports of what an alignment track shows in a region: the reads as a SAM or BAM read from
//! the source file, and the consensus as a sequence or as base counts.
//!
//! The reads are streamed from the source on a worker, so the file is exact and is not limited
//! by display downsampling. Honouring the view's filters takes the identities of the reads the
//! committed scene kept (name, flags and start; the scene holds every eligible read whenever it
//! draws individual reads) and writes exactly those records from the source.

use crate::Viewer;
use anyhow::{Context as _, Result};
use rgv_core::{GenomicInterval, PanelId, TrackId, TrackSource};
use rgv_engine::AlignmentIndividualReadCapability;
use rgv_hts::{AlignmentExportFormat, AlignmentRegionExport, AlleleSupport};
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

/// Most positions a consensus may be copied or exported over.
pub(crate) const MAXIMUM_CONSENSUS_BASES: u64 = 1_000_000;

/// The consensus call of one position: the most supported of A, C, G and T; the IUPAC code of
/// the tied bases when several share the most support (`M` for A and C); `-` where more reads
/// have the base deleted than carry any one base; and `N` without coverage.
pub(crate) fn consensus_base(alleles: AlleleSupport) -> u8 {
    let counts = [alleles.a, alleles.c, alleles.g, alleles.t];
    let best = counts.into_iter().max().unwrap_or(0);
    if best == 0 {
        return if alleles.deletion > 0 { b'-' } else { b'N' };
    }
    if alleles.deletion > best {
        return b'-';
    }
    // Bit 0 is A, 1 is C, 2 is G, 3 is T: the index is the set of tied bases.
    const IUPAC: &[u8; 16] = b"NACMGRSVTWYHKDBN";
    let tied = counts
        .iter()
        .enumerate()
        .filter(|(_, count)| **count == best)
        .fold(0_usize, |set, (bit, _)| set | 1 << bit);
    IUPAC[tied]
}

/// The reads a filtered export writes.
///
/// A BAM record is identified by where it lies in the file, which is exact. Where that is not
/// available (a SAM or CRAM, or a BAM the view read through an indexed copy), records are
/// matched by name, flags, extent and mapping quality, counted: of several records alike in
/// all of those, as many are written as the view kept, the first met in the file.
#[derive(Default)]
pub(crate) struct KeptReads {
    bam_offsets: HashSet<u64>,
    described: HashMap<(Vec<u8>, u16, u64, u64, u8), u32>,
    /// Whether every kept read had a BAM position.
    all_have_offsets: bool,
    count: usize,
}

impl KeptReads {
    fn insert(&mut self, record: rgv_model::AlignmentRecordView<'_>) {
        let offset = match record.source_position() {
            Some(rgv_model::AlignmentSourcePosition::BamVirtualOffset(offset)) => Some(offset),
            _ => None,
        };
        self.all_have_offsets = (self.count == 0 || self.all_have_offsets) && offset.is_some();
        self.count += 1;
        if let Some(offset) = offset {
            self.bam_offsets.insert(offset);
        }
        *self
            .described
            .entry((
                record.read_name().to_vec(),
                record.flags().bits(),
                record.start(),
                record.end(),
                record.mapping_quality().unwrap_or(255),
            ))
            .or_default() += 1;
    }

    /// Whether `candidate` lies at the file position of a kept read.
    fn has_offset(&self, candidate: rgv_hts::ExportCandidate<'_>) -> bool {
        candidate
            .bam_offset_after
            .is_some_and(|offset| self.bam_offsets.contains(&offset))
    }

    /// Whether `candidate` matches the description of a kept read not yet written.
    fn take(&mut self, candidate: rgv_hts::ExportCandidate<'_>) -> bool {
        let key = (
            candidate.read_name.to_vec(),
            candidate.flags,
            candidate.start,
            candidate.end,
            candidate.mapping_quality,
        );
        match self.described.get_mut(&key) {
            Some(remaining) if *remaining > 0 => {
                *remaining -= 1;
                true
            }
            _ => false,
        }
    }
}

/// A job that writes one export file, run on a worker.
pub(crate) type ExportJob = Box<dyn FnOnce(PathBuf) -> std::io::Result<()> + Send + 'static>;

impl Viewer {
    /// The alignment track an export without a named track means: the first one shown.
    pub(crate) fn first_shown_alignment_track(&self) -> Option<TrackId> {
        self.session
            .alignment_tracks
            .iter()
            .map(|track| track.config.id)
            .find(|track_id| {
                [
                    crate::ui::TrackPane::Reads,
                    crate::ui::TrackPane::Annotation,
                ]
                .into_iter()
                .any(|pane| {
                    self.session
                        .track_presentation
                        .track_content_exposed(pane, *track_id)
                        .unwrap_or(false)
                })
            })
    }

    /// Prepares the export of the reads of `track_id` in the region `panel_id` shows to
    /// `output` (`.sam` or `.bam`). With `honour_filters` only the reads the view keeps are
    /// written; otherwise every record of the file in the region is.
    pub(crate) fn alignment_region_export_job(
        &self,
        panel_id: PanelId,
        track_id: TrackId,
        output: &Path,
        honour_filters: bool,
    ) -> Result<ExportJob> {
        let format = AlignmentExportFormat::of_path(output)
            .context("the file name must end in .sam or .bam")?;
        let panel = self
            .session
            .panels
            .get(panel_id)
            .context("the panel was not found")?;
        let interval = panel.viewport.interval();
        let track = self
            .session
            .alignment_tracks
            .iter()
            .find(|track| track.config.id == track_id)
            .context("the alignment track was not found")?;
        // A file on this machine is copied record for record. A URL, or a file on a server,
        // is read through RGV's own source layer and written out again.
        let (source, by_query) = match &track.config.source {
            TrackSource::Local { path } => (path.clone(), rgv_core::is_served_location(path)),
            TrackSource::Remote { url } => (url.clone(), true),
        };
        anyhow::ensure!(
            Path::new(&source) != output,
            "the export would overwrite its own source file"
        );
        let open_options = rgv_hts::AlignmentOpenOptions {
            reference_path: self
                .session
                .reference_source
                .as_ref()
                .map(crate::sources::source_path),
            remote_index_url: track.config.remote_index_url.clone(),
            remote_reference_index_url: self.session.remote_reference_index_url.clone(),
            ..rgv_hts::AlignmentOpenOptions::default()
        };
        let kept = honour_filters
            .then(|| self.filtered_read_identities(panel_id, track_id, interval))
            .transpose()?;
        let request = AlignmentRegionExport {
            source: PathBuf::from(&source),
            index: None,
            reference: self
                .session
                .reference_source
                .as_ref()
                .map(crate::sources::source_path),
            contig: panel.contig_name.clone(),
            start: interval.start(),
            end: interval.end(),
            output: output.to_owned(),
            format,
        };
        Ok(Box::new(move |path| {
            let request = AlignmentRegionExport {
                output: path,
                ..request
            };
            let export = |keep: &mut dyn FnMut(rgv_hts::ExportCandidate<'_>) -> bool| {
                if by_query {
                    rgv_hts::export_alignment_region_by_query(
                        &source,
                        &open_options,
                        &request,
                        keep,
                    )
                } else {
                    rgv_hts::export_alignment_region(&request, keep)
                }
                .map_err(|error| std::io::Error::other(error.to_string()))
            };
            let Some(mut kept) = kept else {
                return export(&mut |_| true).map(|_| ());
            };
            // File positions are exact, but only mean something when the view read this very
            // file (an unindexed BAM is read through an indexed copy). They did if they pick
            // out exactly as many records as the view kept.
            if kept.all_have_offsets
                && export(&mut |candidate| kept.has_offset(candidate))? == kept.count as u64
            {
                return Ok(());
            }
            export(&mut |candidate| kept.take(candidate)).map(|_| ())
        }))
    }

    /// The identity of every read the committed scene of `track_id` keeps in `interval` after
    /// the view's filters.
    fn filtered_read_identities(
        &self,
        panel_id: PanelId,
        track_id: TrackId,
        interval: GenomicInterval,
    ) -> Result<KeptReads> {
        let presented = self
            .presented_alignment_lane(panel_id, track_id)
            .context("the reads have not finished loading")?;
        let snapshot = presented
            .lane
            .snapshot
            .as_ref()
            .context("the reads have not finished loading")?;
        anyhow::ensure!(
            presented.lane.summary_current()
                && presented.source.semantic_target_complete
                && snapshot.prepared_interval().contains_interval(interval),
            "the reads have not finished loading for this region"
        );
        anyhow::ensure!(
            matches!(
                presented.source.individual_reads,
                AlignmentIndividualReadCapability::Complete { scene_revision }
                    if scene_revision == snapshot.revision()
            ),
            "the filters can only be applied where individual reads are shown: zoom in, or \
             export every read of the region"
        );
        let mut kept = KeptReads::default();
        snapshot
            .reads()
            .for_each_placement(interval, |record| kept.insert(record))?;
        Ok(kept)
    }

    /// The base counts of every covered position of `track_id` in the region `panel_id` shows,
    /// from the coverage the view already holds.
    fn consensus_sites(
        &self,
        panel_id: PanelId,
        track_id: TrackId,
    ) -> Result<(String, GenomicInterval, Vec<Option<AlleleSupport>>)> {
        let panel = self
            .session
            .panels
            .get(panel_id)
            .context("the panel was not found")?;
        let interval = panel.viewport.interval();
        anyhow::ensure!(
            interval.end() - interval.start() <= MAXIMUM_CONSENSUS_BASES,
            "the region is too long for a consensus: zoom in to at most {MAXIMUM_CONSENSUS_BASES} bases"
        );
        let presented = self
            .presented_alignment_lane(panel_id, track_id)
            .context("the coverage has not finished loading")?;
        let snapshot = presented
            .lane
            .snapshot
            .as_ref()
            .context("the coverage has not finished loading")?;
        anyhow::ensure!(
            presented.lane.summary_current()
                && snapshot.prepared_interval().contains_interval(interval),
            "the coverage has not finished loading for this region"
        );
        let sites = (interval.start()..interval.end())
            .map(|position| {
                snapshot
                    .summaries()
                    .pileup_site_evidence_at(position)
                    .map(|evidence| evidence.bin.alleles)
            })
            .collect::<Vec<_>>();
        anyhow::ensure!(
            sites.iter().any(Option::is_some),
            "base counts are not available at this zoom: zoom in until bases are counted"
        );
        Ok((panel.contig_name.clone(), interval, sites))
    }

    /// The consensus of the shown region as FASTA: one record named after the locus.
    pub(crate) fn consensus_fasta(&self, panel_id: PanelId, track_id: TrackId) -> Result<String> {
        let (contig, interval, sites) = self.consensus_sites(panel_id, track_id)?;
        let mut text = format!(">{contig}:{}-{}\n", interval.start() + 1, interval.end());
        let sequence = self.consensus_sequence_of(&sites);
        for line in sequence.as_bytes().chunks(60) {
            text.push_str(&String::from_utf8_lossy(line));
            text.push('\n');
        }
        Ok(text)
    }

    #[allow(clippy::unused_self)]
    fn consensus_sequence_of(&self, sites: &[Option<AlleleSupport>]) -> String {
        sites
            .iter()
            .map(|site| site.map_or('N', |alleles| char::from(consensus_base(alleles))))
            .collect()
    }

    /// The consensus of the shown region as a bare base string.
    pub(crate) fn consensus_sequence(
        &self,
        panel_id: PanelId,
        track_id: TrackId,
    ) -> Result<String> {
        let (_, _, sites) = self.consensus_sites(panel_id, track_id)?;
        Ok(self.consensus_sequence_of(&sites))
    }

    /// The base counts of the shown region as a tab-separated position frequency matrix: one
    /// row per position (one-based), with the counts of A, C, G, T, N, deletions and
    /// insertions.
    pub(crate) fn consensus_matrix(&self, panel_id: PanelId, track_id: TrackId) -> Result<String> {
        let (contig, interval, sites) = self.consensus_sites(panel_id, track_id)?;
        let mut text = "contig\tposition\tA\tC\tG\tT\tN\tdeletion\tinsertion\n".to_owned();
        for (offset, site) in sites.iter().enumerate() {
            let alleles = site.unwrap_or_default();
            let _ = writeln!(
                text,
                "{contig}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
                interval.start() + offset as u64 + 1,
                alleles.a,
                alleles.c,
                alleles.g,
                alleles.t,
                alleles.n,
                alleles.deletion,
                alleles.insertion
            );
        }
        Ok(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_consensus_call_is_the_majority_base() {
        let alleles = |a, c, g, t, deletion| AlleleSupport {
            a,
            c,
            g,
            t,
            deletion,
            ..AlleleSupport::default()
        };
        assert_eq!(consensus_base(alleles(9, 1, 0, 0, 0)), b'A');
        assert_eq!(consensus_base(alleles(0, 2, 7, 1, 3)), b'G');
        // More reads delete the base than carry any one base.
        assert_eq!(consensus_base(alleles(2, 0, 0, 1, 5)), b'-');
        assert_eq!(consensus_base(alleles(0, 0, 0, 0, 4)), b'-');
        // No coverage.
        assert_eq!(consensus_base(alleles(0, 0, 0, 0, 0)), b'N');
        // Ties are written as the IUPAC code of the tied bases.
        assert_eq!(consensus_base(alleles(4, 4, 0, 0, 0)), b'M');
        assert_eq!(consensus_base(alleles(4, 0, 4, 0, 0)), b'R');
        assert_eq!(consensus_base(alleles(0, 3, 0, 3, 1)), b'Y');
        assert_eq!(consensus_base(alleles(2, 2, 2, 2, 0)), b'N');
    }
}
