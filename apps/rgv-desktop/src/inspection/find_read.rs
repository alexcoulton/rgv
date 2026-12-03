//! The viewer's side of **Find read…** ([`crate::ui::find_read`]): which file and area a
//! request means, the instant lookup among loaded reads, and going to a result.

use anyhow::{Context as _, Result};
use rgv_core::{Locus, TrackId, TrackSource};
use rgv_hts::{AuxValue, ReadSearch, ReadSearchArea, ReadSearchHit, ReadSearchSource};

use crate::{
    Viewer,
    ui::{
        self,
        find_read::{
            AreaRequest, FindReadContext, FindReadRequest, FoundAlignment, SearchJob, SearchTarget,
        },
    },
    workspace::{panels::PendingReadSelection, tracks::replace_panel_track_selection},
};

impl Viewer {
    pub(crate) fn find_read_context(&self) -> FindReadContext {
        let panel = self.session.panels.active();
        FindReadContext {
            tracks: self
                .session
                .alignment_tracks
                .iter()
                .map(|track| (track.config.id, track.config.name.clone()))
                .collect(),
            selected_track: panel.selected_alignment_track,
            chromosome: Some(panel.contig_name.clone()).filter(|name| !name.is_empty()),
            genome_bases: self.primary_alignment_dictionary().map_or(0, |dictionary| {
                dictionary.iter().map(|contig| contig.length()).sum()
            }),
        }
    }

    /// Carries out what the Find read window asked for.
    pub(crate) fn handle_find_read_request(&mut self, request: FindReadRequest) {
        match request {
            FindReadRequest::LookUpLoaded { track, names } => {
                let hits = self.loaded_reads_named(track, &names);
                let next = self.find_read.borrow_mut().loaded_results(hits);
                if let Some(next) = next {
                    self.handle_find_read_request(next);
                }
            }
            FindReadRequest::Search {
                track,
                names,
                area,
                first_hit_only,
            } => match self.read_search_job(track, names, &area, first_hit_only) {
                Ok(job) => self.find_read.borrow_mut().start(job),
                Err(error) => self.find_read.borrow_mut().failed(format!("{error:#}")),
            },
            FindReadRequest::GoTo {
                track,
                alignment,
                new_panel,
            } => {
                if let Err(error) = self.go_to_found_alignment(track, &alignment, new_panel) {
                    self.find_read
                        .borrow_mut()
                        .failed(format!("Could not go there: {error:#}"));
                }
            }
        }
    }

    /// Alignments named any of `names` among the reads loaded for `track` in the active panel.
    fn loaded_reads_named(&self, track: TrackId, names: &[String]) -> Vec<ReadSearchHit> {
        let panel_id = self.session.panels.active().id;
        let Some(snapshot) = self
            .presented_alignment_lane(panel_id, track)
            .and_then(|presented| presented.lane.snapshot.clone())
        else {
            return Vec::new();
        };
        let dictionary = self.alignment_dictionary_for_track(track);
        let contig_name = |contig| {
            dictionary
                .and_then(|dictionary| dictionary.get(contig))
                .map(|entry| entry.name().to_owned())
        };
        let scene = snapshot.reads();
        let mut hits = Vec::new();
        for name in names {
            for handle in scene.handles_for_read_name(name.as_bytes()) {
                let Ok(Some(record)) = scene.inspect_retained(handle) else {
                    continue;
                };
                let supplementary = record.auxiliary_fields.iter().find_map(|field| {
                    match (&field.tag, &field.value) {
                        (b"SA", AuxValue::String(value)) => Some(value.clone()),
                        _ => None,
                    }
                });
                hits.push(ReadSearchHit {
                    read_name: String::from_utf8_lossy(&record.read_name).into_owned(),
                    contig: contig_name(record.contig),
                    start: record.start,
                    end: record.end.max(record.start + 1),
                    flags: record.flags.bits(),
                    mapping_quality: record.mapping_quality.unwrap_or(255),
                    mate_contig: record.mate_contig.and_then(contig_name),
                    mate_start: record.mate_start,
                    supplementary,
                });
            }
        }
        hits.sort_by(|left, right| (&left.contig, left.start).cmp(&(&right.contig, right.start)));
        hits.dedup();
        hits
    }

    /// The file `track` reads and the area `area` means, as a background search.
    fn read_search_job(
        &self,
        track: TrackId,
        names: Vec<String>,
        area: &AreaRequest,
        first_hit_only: bool,
    ) -> Result<SearchJob> {
        anyhow::ensure!(!names.is_empty(), "Type a read name to search for.");
        let config = &self
            .session
            .alignment_tracks
            .iter()
            .find(|candidate| candidate.config.id == track)
            .context("that reads track is no longer open")?
            .config;
        let dictionary = self
            .alignment_dictionary_for_track(track)
            .context("the reads track is still opening")?;
        let (area, area_label) = match area {
            AreaRequest::WholeFile => (ReadSearchArea::WholeFile, "the whole file".to_owned()),
            AreaRequest::Chromosome => {
                let name = &self.session.panels.active().contig_name;
                let locus = Locus::resolve(name, dictionary, &self.session.contig_aliases)
                    .with_context(|| format!("the reads have no chromosome {name}"))?;
                (
                    ReadSearchArea::Region {
                        contig: locus.contig_name.clone(),
                        start: 0,
                        end: locus.contig_length,
                    },
                    locus.contig_name,
                )
            }
            AreaRequest::Region(text) => {
                anyhow::ensure!(
                    !text.is_empty(),
                    "Type a region to search, such as chr7:5.5M-5.6M."
                );
                let locus = Locus::resolve(text, dictionary, &self.session.contig_aliases)
                    .with_context(|| format!("{text} is not a region of these reads"))?;
                let interval = locus.interval(0)?;
                (
                    ReadSearchArea::Region {
                        contig: locus.contig_name.clone(),
                        start: interval.start(),
                        end: interval.end(),
                    },
                    format!(
                        "{}:{}-{}",
                        locus.contig_name,
                        interval.start() + 1,
                        interval.end()
                    ),
                )
            }
        };
        let reference_path = self
            .session
            .reference_source
            .as_ref()
            .map(crate::sources::source_path);
        let (path, options) = crate::workspace::alignments::alignment_source_open_request(
            config,
            reference_path,
            self.session.remote_reference_index_url.clone(),
        );
        let target = match &config.source {
            TrackSource::Remote { url } if rgv_core::is_served_location(url) => {
                SearchTarget::Served {
                    location: url.clone(),
                    index: options.index_path,
                    reference: options.reference_path,
                }
            }
            _ => SearchTarget::Local(ReadSearchSource {
                path,
                index_path: options.index_path,
                reference_path: options.reference_path,
            }),
        };
        Ok(SearchJob {
            track,
            target,
            search: ReadSearch {
                names,
                area,
                first_hit_only,
            },
            area_label,
        })
    }

    /// Shows `alignment` in the active panel (or a new one) and selects its read there once the
    /// panel's reads arrive.
    fn go_to_found_alignment(
        &mut self,
        track: TrackId,
        alignment: &FoundAlignment,
        new_panel: bool,
    ) -> Result<()> {
        let locus = alignment
            .locus()
            .context("an unmapped read without a position cannot be shown")?;
        let contig = self
            .alignment_dictionary_for_track(track)
            .zip(alignment.contig.as_deref())
            .and_then(|(dictionary, name)| dictionary.id_by_name(name));
        let mut selection =
            PendingReadSelection::by_name(track, alignment.read_name.clone().into_bytes())
                .context("the read has no name")?;
        selection.target_contig = contig;
        selection.target_start = Some(alignment.start);
        selection.template_end = alignment.flags.and_then(|flags| {
            crate::workspace::panels::template_read_end(rgv_hts::AlignmentFlags::from_bits(flags))
        });
        selection.reveal_when_resolved = true;
        self.retain_active_read_selection_for_query_refresh();
        let panel_id = if new_panel {
            self.add_view_panel(&locus)?
        } else {
            let panel_id = self.session.panels.active().id;
            self.navigate_to_locus(panel_id, &locus)?;
            panel_id
        };
        let panel = self
            .session
            .panels
            .get_mut(panel_id)
            .context("the destination panel is unavailable")?;
        panel.pending_read_selection = Some(selection);
        panel.note_sought_read();
        panel.pending_alignment_reveal = None;
        panel.selected_alignment_track = Some(track);
        panel.selected_alignment_hit = None;
        panel.selected_chain = None;
        replace_panel_track_selection(
            panel,
            ui::TrackFrameKey::Alignment(track),
            ui::TrackPane::Reads,
        );
        self.synchronize_alignment_scene_interactions(panel_id);
        self.mark_display_dirty("find read navigation");
        Ok(())
    }
}
