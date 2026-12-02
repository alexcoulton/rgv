//! Names in the locus box that need the annotation to resolve: a mutation named against a
//! gene (`BRAF:V600E`, `BRAF:c.1799T>A`), and several names or loci at once (`BRAF TP53
//! chr1:100-200`), which open as one panel each.
//!
//! Each name is searched for in the loaded annotation, one after another, exactly as a single
//! gene name is; nothing is navigated until every item has resolved, so a name that does not
//! resolve opens nothing. A mutation goes to its codon or base along the transcript that
//! answers the name (the one with the longest coding sequence that reaches the place), and
//! once the reference there has loaded, what it reads is compared with what was typed.

use rgv_core::PanelId;
use rgv_engine::TrackSearchHit;
use rgv_layout::{MutationPlace, MutationQuery};

use crate::Viewer;
use crate::workspace::navigation::{
    annotation_search_hit_primary_label, preferred_annotation_search_hit,
};
use crate::workspace::navigation_controller::LocusSearchNote;

/// Bases shown either side of a mutation, so the codon is read in its surroundings.
const MUTATION_FLANK_BASES: u64 = 20;

/// The items of a locus box entry being resolved, in order.
#[derive(Clone, Debug)]
pub(crate) struct PendingLocusNames {
    /// The entry as typed, for the note beside the box.
    typed: String,
    items: Vec<String>,
    /// The locus each item so far resolved to.
    resolved: Vec<String>,
    /// What the items resolved from, for the status line.
    described: Vec<String>,
    /// Items that did not resolve are left out and named, not a reason to open nothing: how a
    /// gene list opens, where one unknown name should not hide the rest.
    skip_unresolved: bool,
    skipped: Vec<String>,
    /// The mutation of a single-item entry, to compare with the reference once it loads.
    mutation: Option<(rgv_model::FeatureRecord, MutationPlace, String)>,
}

/// A mutation that was navigated to, waiting for the reference there to load.
#[derive(Clone, Debug)]
pub(crate) struct PendingMutationCheck {
    panel_id: PanelId,
    feature: rgv_model::FeatureRecord,
    place: MutationPlace,
    /// `BRAF p.V600E`, as the status line names it.
    label: String,
}

/// `contig:start-end`, one-based, for zero-based half-open `start..end` widened by `flank`
/// bases either side. The far end is left to the navigation to hold within the contig.
pub(crate) fn flanked_locus(contig: &str, start: u64, end: u64, flank: u64) -> String {
    format!(
        "{contig}:{}-{}",
        start.saturating_sub(flank).saturating_add(1),
        end.max(start.saturating_add(1)).saturating_add(flank)
    )
}

/// What the reference at a mutation says about what was typed: a plain confirmation, or a
/// warning that another transcript may be meant. `None` when the place names no reference.
pub(crate) fn mutation_reference_verdict(
    label: &str,
    place: &MutationPlace,
    found: u8,
) -> Option<(String, bool)> {
    let expected = place.expected_reference()?;
    let what = match place {
        MutationPlace::Protein { .. } => "residue",
        MutationPlace::Coding { .. } | MutationPlace::Genomic { .. } => "base",
    };
    let (found, expected) = (char::from(found), char::from(expected));
    Some(if found == expected {
        (
            format!("{label}: the reference {what} there is {found}, as written"),
            true,
        )
    } else {
        (
            format!(
                "{label}: the reference {what} there is {found}, not {expected}; another \
                 transcript or assembly may be meant"
            ),
            false,
        )
    })
}

impl Viewer {
    /// Whether a locus box entry needs names resolved before it can navigate: a mutation
    /// named against a gene or contig, or several items of which any is not coordinates.
    pub(crate) fn locus_entry_needs_names(&self, typed: &str) -> bool {
        let typed = typed.trim();
        if rgv_layout::parse_mutation_query(typed).is_some() {
            return true;
        }
        let items = rgv_core::split_loci(typed);
        items.len() > 1
            && items.iter().any(|item| {
                rgv_layout::parse_mutation_query(item).is_some()
                    || !self.locus_expression_is_coordinates(item)
            })
    }

    /// Starts resolving a locus box entry that [`Self::locus_entry_needs_names`].
    pub(crate) fn submit_locus_names(&mut self, typed: &str) {
        self.submit_locus_names_with(typed, false);
    }

    /// Opens the names and loci of `typed` as panels, leaving out any that do not resolve.
    pub(crate) fn open_names_as_panels(&mut self, typed: &str) {
        self.pending_locus_names = None;
        self.submit_locus_names_with(typed, true);
    }

    fn submit_locus_names_with(&mut self, typed: &str, skip_unresolved: bool) {
        let typed = typed.trim();
        self.pending_mutation_check = None;
        let items = rgv_core::split_loci(typed)
            .into_iter()
            .map(str::to_owned)
            .collect::<Vec<_>>();
        if items.len() > rgv_core::MAXIMUM_VIEW_PANELS {
            self.report_error(format!(
                "a workspace supports at most {} view panels",
                rgv_core::MAXIMUM_VIEW_PANELS
            ));
            return;
        }
        self.advance_locus_names(PendingLocusNames {
            typed: typed.to_owned(),
            items,
            resolved: Vec::new(),
            described: Vec::new(),
            skip_unresolved,
            skipped: Vec::new(),
            mutation: None,
        });
    }

    /// Resolves items until one needs a search (which is then awaited) or all are resolved.
    fn advance_locus_names(&mut self, mut pending: PendingLocusNames) {
        loop {
            let Some(item) = pending.items.get(pending.resolved.len()).cloned() else {
                self.finish_locus_names(pending);
                return;
            };
            let name = match rgv_layout::parse_mutation_query(&item) {
                Some(MutationQuery {
                    name,
                    place: place @ MutationPlace::Genomic { position },
                }) => {
                    pending.resolved.push(flanked_locus(
                        &name,
                        position.saturating_sub(1),
                        position,
                        MUTATION_FLANK_BASES,
                    ));
                    pending
                        .described
                        .push(format!("{name}:{}", place.describe()));
                    continue;
                }
                Some(query) => query.name,
                None if self.locus_expression_is_coordinates(&item) => {
                    pending.described.push(item.clone());
                    pending.resolved.push(item);
                    continue;
                }
                None => item,
            };
            if self.session.track_engine.is_none() {
                self.fail_locus_names(
                    &pending.typed,
                    "No searchable annotation tracks are open".to_owned(),
                );
                return;
            }
            self.pending_locus_names = Some(pending);
            self.request_annotation_search(&name, true, false);
            return;
        }
    }

    /// Takes the results of the search the pending entry was waiting for. Returns whether
    /// they were its own (a search for anything else leaves the entry dropped).
    pub(crate) fn locus_names_search_completed(&mut self, query: &str) -> bool {
        let Some(mut pending) = self.pending_locus_names.take() else {
            return false;
        };
        let Some(item) = pending.items.get(pending.resolved.len()).cloned() else {
            return false;
        };
        let mutation = rgv_layout::parse_mutation_query(&item);
        let name = mutation.as_ref().map_or(item.as_str(), |query| &query.name);
        if !name.eq_ignore_ascii_case(query.trim()) {
            return false;
        }
        match mutation {
            Some(mutation) => match self.mutation_hit(&mutation) {
                Ok((hit, (start, end))) => {
                    let label = format!("{} {}", mutation.name, mutation.place.describe());
                    pending.described.push(format!(
                        "{label} on {} ({})",
                        annotation_search_hit_primary_label(&hit),
                        hit.track_name
                    ));
                    pending.resolved.push(flanked_locus(
                        &hit.record.contig,
                        start,
                        end,
                        MUTATION_FLANK_BASES,
                    ));
                    pending.mutation = Some((hit.record, mutation.place, label));
                }
                Err(reason) => {
                    if !pending.skip_unresolved {
                        self.fail_locus_names(&pending.typed, reason);
                        return true;
                    }
                    pending.skipped.push(item.clone());
                    pending.items.remove(pending.resolved.len());
                }
            },
            None => {
                let results = &self.annotation_search_results;
                let Some(hit) = preferred_annotation_search_hit(results, &item) else {
                    let reason = if results.hits.is_empty() {
                        format!("No annotation matches for {item}")
                    } else {
                        format!(
                            "{} matches for {item}; type the exact name",
                            results.hits.len()
                        )
                    };
                    if !pending.skip_unresolved {
                        self.fail_locus_names(&pending.typed, reason);
                        return true;
                    }
                    pending.skipped.push(item.clone());
                    pending.items.remove(pending.resolved.len());
                    self.advance_locus_names(pending);
                    return true;
                };
                pending.resolved.push(flanked_locus(
                    &hit.record.contig,
                    hit.record.start,
                    hit.record.end,
                    u64::from(self.session.settings.search_flank_bases),
                ));
                pending
                    .described
                    .push(annotation_search_hit_primary_label(hit).to_owned());
            }
        }
        self.advance_locus_names(pending);
        true
    }

    /// The transcript a mutation is read along and where on the genome that puts it: of the
    /// hits that answer the name exactly, the one with the longest coding sequence that
    /// reaches the place.
    fn mutation_hit(
        &self,
        mutation: &MutationQuery,
    ) -> Result<(TrackSearchHit, (u64, u64)), String> {
        let name = &mutation.name;
        let hits = &self.annotation_search_results.hits;
        if hits.is_empty() {
            return Err(format!("No annotation matches for {name}"));
        }
        let normalized = name.to_lowercase();
        let exact = hits
            .iter()
            .filter(|hit| hit.matched_term == normalized)
            .collect::<Vec<_>>();
        let pool = match (exact.is_empty(), hits.len()) {
            (false, _) => exact,
            (true, 1) => hits.iter().collect(),
            (true, count) => {
                return Err(format!(
                    "{count} matches for {name}; type the exact gene name"
                ));
            }
        };
        pool.into_iter()
            .filter_map(|hit| {
                rgv_layout::mutation_interval(&hit.record, &mutation.place)
                    .map(|interval| (hit, interval))
            })
            .max_by_key(|(hit, _)| {
                (
                    rgv_layout::coding_length(&hit.record),
                    std::cmp::Reverse(hit.record.start),
                )
            })
            .map(|(hit, interval)| (hit.clone(), interval))
            .ok_or_else(|| {
                format!(
                    "{name} has no loaded transcript whose coding sequence reaches {}",
                    mutation.place.describe()
                )
            })
    }

    fn fail_locus_names(&mut self, typed: &str, reason: String) {
        self.pending_locus_names = None;
        self.report_warning(reason.clone());
        self.locus_search_note = Some(LocusSearchNote {
            query: typed.to_owned(),
            text: reason,
            failure: true,
        });
    }

    /// Every item resolved: navigate, one panel to an item.
    fn finish_locus_names(&mut self, pending: PendingLocusNames) {
        if pending.resolved.is_empty() {
            let reason = format!("Not found: {}", pending.skipped.join(", "));
            self.fail_locus_names(&pending.typed, reason);
            return;
        }
        let expression = pending.resolved.join(" ");
        if let Err(error) = self.navigate_to_loci(&expression) {
            self.fail_locus_names(&pending.typed, error.to_string());
            return;
        }
        self.persist_settings();
        self.session.data_status = match pending.described.as_slice() {
            [only] => format!("{only} · {expression}"),
            several => format!("Opened {}", several.join(", ")),
        };
        if !pending.skipped.is_empty() {
            let skipped = format!("Not found: {}", pending.skipped.join(", "));
            self.session.data_status = format!("{} · {skipped}", self.session.data_status);
            self.session.notifications.push_reported(
                rgv_session::notifications::NotificationSeverity::Warning,
                None,
                &skipped,
            );
        }
        if pending.items.len() == 1
            && let Some((feature, place, label)) = pending.mutation
        {
            // Said beside the box, which now holds the locus the mutation resolved to.
            self.locus_search_note = Some(LocusSearchNote {
                query: expression.clone(),
                text: pending.described.join(", "),
                failure: false,
            });
            self.pending_mutation_check = Some(PendingMutationCheck {
                panel_id: self.session.panels.active().id,
                feature,
                place,
                label,
            });
        }
    }

    /// Once the reference at a mutation that was navigated to has loaded, says whether it
    /// reads what was typed. Dropped if the panel has gone or moved away first.
    pub(crate) fn check_pending_mutation(&mut self) {
        let Some(check) = &self.pending_mutation_check else {
            return;
        };
        let Some(panel) = self.session.panels.get(check.panel_id) else {
            self.pending_mutation_check = None;
            return;
        };
        let Some((start, end)) = rgv_layout::mutation_interval(&check.feature, &check.place) else {
            self.pending_mutation_check = None;
            return;
        };
        let view = panel.viewport.interval();
        if !rgv_core::contig_names_match(&panel.contig_name, &check.feature.contig)
            || view.end() <= start
            || end <= view.start()
        {
            self.pending_mutation_check = None;
            return;
        }
        let Some((reference, genetic_code)) = self.feature_coding_reference(check.panel_id) else {
            return;
        };
        let Some(found) = rgv_layout::mutation_reference_found(
            &check.feature,
            &check.place,
            rgv_layout::CodingSequenceContext {
                reference: &reference,
                genetic_code,
            },
        ) else {
            // Not loaded that far yet, or a place with nothing to read (an intron).
            if reference.interval.start() <= start && end <= reference.interval.end() {
                self.pending_mutation_check = None;
            }
            return;
        };
        let verdict = mutation_reference_verdict(&check.label, &check.place, found);
        self.pending_mutation_check = None;
        let Some((text, matches)) = verdict else {
            return;
        };
        if matches {
            self.session.data_status.clone_from(&text);
        } else {
            self.report_warning(text.clone());
        }
        // Beside the box too, while it still holds the locus the mutation resolved to.
        if let Some(note) = &mut self.locus_search_note {
            note.text = text;
            note.failure = !matches;
        }
        self.window.request_redraw();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_flanked_locus_is_one_based_and_never_starts_before_the_contig() {
        // Zero-based 99..102 is bases 100 to 102.
        assert_eq!(flanked_locus("chr1", 99, 102, 0), "chr1:100-102");
        assert_eq!(flanked_locus("chr1", 99, 102, 20), "chr1:80-122");
        assert_eq!(flanked_locus("chr1", 5, 8, 20), "chr1:1-28");
    }

    #[test]
    fn the_reference_confirms_or_questions_what_was_typed() {
        let place = rgv_layout::parse_mutation_query("BRAF:V600E")
            .expect("mutation")
            .place;
        assert_eq!(
            mutation_reference_verdict("BRAF p.V600E", &place, b'V'),
            Some((
                "BRAF p.V600E: the reference residue there is V, as written".to_owned(),
                true
            ))
        );
        let (text, matches) =
            mutation_reference_verdict("BRAF p.V600E", &place, b'K').expect("verdict");
        assert!(!matches);
        assert!(text.contains("is K, not V"));
        // A place that names no reference has nothing to compare.
        let bare = rgv_layout::parse_mutation_query("BRAF:c.1799")
            .expect("mutation")
            .place;
        assert_eq!(mutation_reference_verdict("BRAF c.1799", &bare, b'T'), None);
    }
}
