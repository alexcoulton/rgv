//! `find_reads` and `go_to_found_read`: **Find read…** driven by automation. The search runs in
//! the same window and background thread as the menu command, so this exercises that path.

use std::time::Instant;

use rgv_automation::{
    AutomationErrorCode, AutomationNavigationDestination, AutomationReadSearchScope,
};
use rgv_core::TrackId;

use crate::{
    Viewer,
    automation::{AutomationExecution, AutomationWait, automation_failure},
    ui::find_read::{AreaRequest, FindReadRequest, FindScope, FoundBy},
};

impl Viewer {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn start_automation_read_search(
        &mut self,
        command_index: usize,
        names: &[String],
        scope: AutomationReadSearchScope,
        region: Option<String>,
        first_hit_only: bool,
        track_id: Option<TrackId>,
        deadline: Instant,
    ) -> AutomationExecution {
        let Some(track) = track_id
            .or(self.session.panels.active().selected_alignment_track)
            .or_else(|| {
                self.session
                    .alignment_tracks
                    .first()
                    .map(|track| track.config.id)
            })
        else {
            return automation_failure(AutomationErrorCode::InvalidState, "no reads track is open");
        };
        let names = names
            .iter()
            .map(|name| {
                String::from_utf8_lossy(rgv_hts::normalize_read_name(name.trim().as_bytes()))
                    .into_owned()
            })
            .collect::<Vec<_>>();
        let region = region.unwrap_or_default();
        let (window_scope, request) = match scope {
            AutomationReadSearchScope::Loaded => (
                FindScope::Loaded,
                FindReadRequest::LookUpLoaded {
                    track,
                    names: names.clone(),
                },
            ),
            AutomationReadSearchScope::Region => (
                FindScope::Region,
                FindReadRequest::Search {
                    track,
                    names: names.clone(),
                    area: AreaRequest::Region(region.clone()),
                    first_hit_only,
                },
            ),
            AutomationReadSearchScope::Chromosome => (
                FindScope::Chromosome,
                FindReadRequest::Search {
                    track,
                    names: names.clone(),
                    area: AreaRequest::Chromosome,
                    first_hit_only,
                },
            ),
            AutomationReadSearchScope::WholeFile => (
                FindScope::WholeFile,
                FindReadRequest::Search {
                    track,
                    names: names.clone(),
                    area: AreaRequest::WholeFile,
                    first_hit_only,
                },
            ),
        };
        {
            let mut window = self.find_read.borrow_mut();
            window.open_window(None, Some(track));
            window.set_query(&names.join("\n"), window_scope, &region);
        }
        self.handle_find_read_request(request);
        if self.find_read.borrow().is_searching() {
            return AutomationExecution::Wait(AutomationWait::ReadSearch {
                command_index,
                deadline,
            });
        }
        match self.automation_read_search_outcome() {
            Ok((message, data)) => AutomationExecution::Complete { message, data },
            Err((code, message)) => AutomationExecution::Failed { code, message },
        }
    }

    pub(super) fn poll_automation_read_search(
        &mut self,
        command_index: usize,
        deadline: Instant,
        now: Instant,
    ) {
        self.find_read.borrow_mut().poll();
        if !self.find_read.borrow().is_searching() {
            let outcome = self.automation_read_search_outcome();
            self.finish_automation_command(command_index, outcome);
        } else if now >= deadline {
            self.find_read.borrow_mut().cancel();
            self.finish_automation_command(
                command_index,
                Err((
                    AutomationErrorCode::Timeout,
                    "the read search did not finish before timeout_ms; it was cancelled".to_owned(),
                )),
            );
        }
    }

    fn automation_read_search_outcome(
        &self,
    ) -> Result<(String, serde_json::Value), (AutomationErrorCode, String)> {
        let window = self.find_read.borrow();
        if let Some(error) = window.error() {
            return Err((AutomationErrorCode::InvalidCommand, error.to_owned()));
        }
        let results = window
            .results()
            .iter()
            .enumerate()
            .map(|(index, row)| {
                // Read names are sensitive in automation (as in `find_alignments`): not echoed.
                serde_json::json!({
                    "index": index,
                    "contig": row.contig,
                    "start": row.start,
                    "end": row.end,
                    "strand": row.reverse.map(|reverse| if reverse { "-" } else { "+" }),
                    "kind": row.kind,
                    "mapping_quality": row.mapping_quality,
                    "found_by": match row.found_by {
                        FoundBy::Search => "search",
                        FoundBy::SupplementaryTag => "sa_tag",
                        FoundBy::Mate => "mate",
                    },
                })
            })
            .collect::<Vec<_>>();
        let status = window.status().unwrap_or_default().to_owned();
        Ok((
            status.clone(),
            serde_json::json!({ "status": status, "results": results }),
        ))
    }

    pub(super) fn go_to_automation_found_read(
        &mut self,
        index: usize,
        destination: AutomationNavigationDestination,
    ) -> anyhow::Result<serde_json::Value> {
        let (track, alignment) = {
            let window = self.find_read.borrow();
            let alignment = window
                .results()
                .get(index)
                .cloned()
                .ok_or_else(|| anyhow::anyhow!("find_reads has no result {index}"))?;
            (
                window
                    .track()
                    .ok_or_else(|| anyhow::anyhow!("find_reads has not run"))?,
                alignment,
            )
        };
        let locus = alignment.locus();
        self.handle_find_read_request(FindReadRequest::GoTo {
            track,
            alignment,
            new_panel: destination == AutomationNavigationDestination::NewPanel,
        });
        if let Some(error) = self.find_read.borrow().error() {
            anyhow::bail!("{error}");
        }
        Ok(serde_json::json!({
            "locus": locus,
            "panel_id": self.session.panels.active().id.get(),
        }))
    }
}
