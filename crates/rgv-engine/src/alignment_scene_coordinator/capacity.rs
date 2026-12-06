use std::{
    collections::{HashSet, VecDeque},
    sync::Arc,
    time::Instant,
};

use rgv_alignment_scene::{
    AlignmentSceneSnapshot, AllocationId, AllocationLease, AllocationOwner, EvidenceStoreError,
    LedgerError,
};
use rgv_core::GenomicInterval;

use crate::{CanonicalAlignmentSourceBackend, SourceIntentKind, SourceOwnerId};

use super::{
    AlignmentBoundedTrim, AlignmentCoordinatorEviction, AlignmentCoordinatorPressure,
    AlignmentForegroundCapacityPlan, AlignmentSceneCoordinatorError, AlignmentSceneOwnerPressure,
    AlignmentSceneSourceCoordinator, elapsed_nanoseconds, presentation_owner,
};

pub(crate) const MAXIMUM_FOREGROUND_WORKING_SET_ISLANDS: usize = 32;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct ForegroundWorkingSetSample {
    pub(crate) interval: GenomicInterval,
    pub(crate) bytes: usize,
}

/// The least the other tracks' need must fall by before a refused request is asked again.
const REFUSAL_RELIEF_BYTES: usize = 64 << 20;
/// How long a lifted refusal may wait for the view to be asked for again before its turn
/// passes to another track.
const RETRY_START_GRACE: std::time::Duration = std::time::Duration::from_secs(2);

impl<B> AlignmentSceneSourceCoordinator<B>
where
    B: CanonicalAlignmentSourceBackend,
{
    pub(crate) fn observe_prepared_foreground_working_sets(
        &mut self,
    ) -> Result<(), AlignmentSceneCoordinatorError<B::Error>> {
        let observations = self
            .lanes
            .iter()
            .filter_map(|(owner, lane)| {
                let desired = lane.desired.as_ref()?;
                let scene = self.presentation.prepared_for(presentation_owner(*owner))?;
                (self.last_measured_scene_by_owner.get(owner).copied() != Some(scene.revision()))
                    .then(|| (*owner, desired.source_horizon, Arc::clone(scene)))
            })
            .collect::<Vec<_>>();
        for (owner, interval, scene) in observations {
            let bytes =
                alignment_scene_derivative_bytes(&scene).map_err(EvidenceStoreError::from)?;
            self.last_measured_scene_by_owner
                .insert(owner, scene.revision());
            self.record_foreground_working_set(interval, bytes);
        }
        Ok(())
    }

    pub(crate) fn record_foreground_working_set(
        &mut self,
        interval: GenomicInterval,
        bytes: usize,
    ) {
        if bytes == 0 {
            return;
        }
        if let Some(index) = self
            .foreground_working_set_history
            .iter()
            .rposition(|sample| sample.interval.overlaps(interval))
        {
            let mut sample = self
                .foreground_working_set_history
                .remove(index)
                .expect("the located foreground sample remains present");
            sample.bytes = sample.bytes.max(bytes);
            sample.interval = GenomicInterval::new(
                interval.contig(),
                sample.interval.start().min(interval.start()),
                sample.interval.end().max(interval.end()),
            )
            .expect("the union of two overlapping non-empty horizons remains non-empty");
            self.foreground_working_set_history.push_back(sample);
        } else {
            self.foreground_working_set_history
                .push_back(ForegroundWorkingSetSample { interval, bytes });
            if self.foreground_working_set_history.len() > MAXIMUM_FOREGROUND_WORKING_SET_ISLANDS {
                self.foreground_working_set_history.pop_front();
            }
        }
    }

    /// Calculates the stable aggregate low-water mark for one latest foreground demand. A
    /// measured matching island wins; the most recently measured working set is only a first-visit
    /// fallback. A failed allocation expands the island envelope so the next reclaim reserves the
    /// whole known demand instead of exactly one page.
    pub fn foreground_capacity_plan(
        &mut self,
        owner: SourceOwnerId,
        refused_foreground_bytes: usize,
    ) -> Result<AlignmentForegroundCapacityPlan, AlignmentSceneCoordinatorError<B::Error>> {
        self.observe_prepared_foreground_working_sets()?;
        let interval = self
            .lanes
            .get(&owner)
            .and_then(|lane| lane.desired.as_ref())
            .map(|desired| desired.source_horizon)
            .ok_or(AlignmentSceneCoordinatorError::MissingCamera)?;
        if refused_foreground_bytes > 0 {
            self.record_foreground_working_set(interval, refused_foreground_bytes);
        }
        let foreground_reserve_bytes =
            foreground_working_set_reserve(&self.foreground_working_set_history, interval)
                .max(refused_foreground_bytes);
        let progress = self
            .actor
            .store()
            .ledger()
            .progress()
            .map_err(EvidenceStoreError::from)?;
        let mut residency = self.presentation.cache_residency_inventory()?;
        residency.merge(self.actor.store().cache_residency_inventory()?);
        let low_water_target = alignment_foreground_low_water_target(
            progress.budget,
            progress.reserved,
            progress.pinned,
            foreground_reserve_bytes,
        );
        Ok(AlignmentForegroundCapacityPlan {
            budget: progress.budget,
            charged: progress.charged,
            pinned: progress.pinned,
            reserved: progress.reserved,
            foreground_reserve_bytes,
            low_water_target,
            return_cache_bytes: residency.recent_locus_return_cache_bytes,
            disposable_speculation_bytes: residency.disposable_speculation_bytes,
        })
    }

    /// Strictest low-water mark across every live lane, used when a desktop GPU replacement asks
    /// the source worker to release aggregate CPU ownership. This prevents an external exact-fit
    /// request from weakening the measured reserve already learned by the source coordinator.
    pub fn aggregate_foreground_low_water_target(
        &mut self,
    ) -> Result<Option<usize>, AlignmentSceneCoordinatorError<B::Error>> {
        self.observe_prepared_foreground_working_sets()?;
        let intervals = self
            .lanes
            .values()
            .filter_map(|lane| lane.desired.as_ref().map(|desired| desired.source_horizon))
            .collect::<Vec<_>>();
        if intervals.is_empty() {
            return Ok(None);
        }
        let reserve = intervals
            .iter()
            .map(|interval| {
                foreground_working_set_reserve(&self.foreground_working_set_history, *interval)
            })
            .max()
            .unwrap_or(0);
        let progress = self
            .actor
            .store()
            .ledger()
            .progress()
            .map_err(EvidenceStoreError::from)?;
        Ok(Some(alignment_foreground_low_water_target(
            progress.budget,
            progress.reserved,
            progress.pinned,
            reserve,
        )))
    }

    pub fn reduce_budget(
        &mut self,
        budget: usize,
    ) -> Result<AlignmentCoordinatorPressure, AlignmentSceneCoordinatorError<B::Error>> {
        // The budget is sent again whenever the workspace rebalances it, which is often and
        // usually with the same number (a pane changing height is enough). Only more room is a
        // new admission decision. Clearing refusals on every message made each refused track
        // load its whole view again, be refused again, and so on for as long as panes moved.
        let cap_before = self
            .actor
            .store()
            .ledger()
            .owner_usage(AllocationOwner::Evidence)
            .map_or(0, |usage| usage.hard_cap);
        for lane in self.lanes.values_mut() {
            lane.vertical_residency_budget_limited = false;
            lane.vertical_residency_failed = false;
            lane.speculation_refusal = None;
        }
        let speculation_was_pending = self.actor.schedule().desired_speculation().is_some()
            || self
                .actor
                .schedule()
                .active()
                .is_some_and(|work| work.kind() == crate::SourceIntentKind::Speculative);
        let aborted = self.actor.abort_speculation();
        if let Some(work) = &aborted
            && let Some(lane) = self.lanes.get_mut(&work.intent().owner())
        {
            lane.telemetry.resource_pressure_speculation_aborts = lane
                .telemetry
                .resource_pressure_speculation_aborts
                .saturating_add(1);
        }
        let presentation = self.presentation.reduce_budget(budget)?;
        if presentation.evicted_read_pages > 0 {
            self.reconcile_vertical_residency_after_reclaim();
        }
        let evidence = self.actor.store_mut().reduce_budget(budget)?;
        let ledger = self.actor.store().ledger();
        let more_room = !ledger.is_bounded()
            || ledger
                .owner_usage(AllocationOwner::Evidence)
                .is_ok_and(|usage| usage.hard_cap > cap_before);
        if more_room {
            // A prior refusal must not suppress work after the user grants more room.
            for lane in self.lanes.values_mut() {
                lane.foreground_pressure_refusal = None;
                lane.foreground_pressure = None;
            }
        }
        let progress = self
            .actor
            .store()
            .ledger()
            .progress()
            .map_err(EvidenceStoreError::from)?;
        Ok(AlignmentCoordinatorPressure {
            budget,
            speculation_was_pending,
            active_speculation_aborted: aborted.is_some(),
            presentation,
            evidence,
            charged: progress.charged,
            pinned: progress.pinned,
            pinned_overage: progress.pinned_overage,
            remaining_overage: progress.charged.saturating_sub(budget),
        })
    }

    /// Releases inactive source and semantic-page ownership toward an aggregate headroom goal
    /// without changing policy. This is deliberately deterministic (presentation pages first,
    /// then source/summary/layout caches), aborts optional read-ahead, and preserves every
    /// published pin.
    pub fn evict_inactive_until(
        &mut self,
        target_charged: usize,
    ) -> Result<AlignmentCoordinatorEviction, AlignmentSceneCoordinatorError<B::Error>> {
        self.evict_inactive_batch(target_charged, usize::MAX)
    }

    /// Performs one bounded cache-maintenance quantum. Foreground work remains on the same owner
    /// thread, but the engine can now inspect newer camera intent between quanta and cancel or
    /// retarget stale reclaim work.
    pub fn evict_inactive_batch(
        &mut self,
        target_charged: usize,
        maximum_entries: usize,
    ) -> Result<AlignmentCoordinatorEviction, AlignmentSceneCoordinatorError<B::Error>> {
        let started = Instant::now();
        let before = self
            .actor
            .store()
            .ledger()
            .progress()
            .map_err(EvidenceStoreError::from)?;
        let speculation_was_pending = self.actor.schedule().desired_speculation().is_some()
            || self
                .actor
                .schedule()
                .active()
                .is_some_and(|work| work.kind() == crate::SourceIntentKind::Speculative);
        let aborted = self.actor.abort_speculation();
        if let Some(work) = &aborted
            && let Some(lane) = self.lanes.get_mut(&work.intent().owner())
        {
            lane.telemetry.resource_pressure_speculation_aborts = lane
                .telemetry
                .resource_pressure_speculation_aborts
                .saturating_add(1);
        }
        let mut presentation = self
            .presentation
            .evict_inactive_batch(target_charged, maximum_entries)?;
        if presentation.evicted_read_pages > 0 {
            self.reconcile_vertical_residency_after_reclaim();
        }
        let presentation_entries = presentation.evicted_pages();
        let remaining_entries = maximum_entries.saturating_sub(presentation_entries);
        let mut evidence = self
            .actor
            .store_mut()
            .evict_inactive_batch(target_charged, remaining_entries)?;
        let progress = self
            .actor
            .store()
            .ledger()
            .progress()
            .map_err(EvidenceStoreError::from)?;
        let evidence_entries = evidence
            .evicted_acquisitions
            .saturating_add(evidence.evicted_chunks)
            .saturating_add(evidence.evicted_exact_summaries)
            .saturating_add(evidence.evicted_row_atlases);
        let relinquished_cache_entries = presentation_entries.saturating_add(evidence_entries);
        let reclaim_complete = progress.charged <= target_charged
            || (presentation.reclaim_complete && evidence.reclaim_complete);
        if reclaim_complete {
            presentation.residency = self.presentation.cache_residency_inventory()?;
            evidence.residency = self.actor.store().cache_residency_inventory()?;
        }
        Ok(AlignmentCoordinatorEviction {
            target_charged,
            speculation_was_pending,
            active_speculation_aborted: aborted.is_some(),
            presentation,
            evidence,
            charged_before: before.charged,
            charged: progress.charged,
            pinned: progress.pinned,
            released: before.charged.saturating_sub(progress.charged),
            relinquished_cache_entries,
            remaining: progress.charged.saturating_sub(target_charged),
            quantum_entries: relinquished_cache_entries,
            quanta: 1,
            elapsed_nanoseconds: elapsed_nanoseconds(started),
            reclaim_complete,
        })
    }

    /// One maintenance pass of the `Bounded` memory policy; a no-op under `Complete`.
    ///
    /// Each owner's caches are trimmed, least recently used first, back to that owner's share.
    /// Nothing published or prepared is released, and neither is evidence inside a live source
    /// horizon. When what cannot be released alone exceeds an owner's hard cap, the request
    /// still being served gives way, in this order: optional read-ahead is aborted and not
    /// resubmitted for that horizon; then the active foreground decode, or else the staged scene
    /// build, is abandoned, latched, and returned as `pressure` to be reported exactly once.
    /// With no request in flight nothing is reported: content already on screen stays.
    #[allow(clippy::result_large_err)]
    pub fn trim_bounded_caches(
        &mut self,
        maximum_entries: usize,
    ) -> Result<AlignmentBoundedTrim, AlignmentSceneCoordinatorError<B::Error>> {
        let mut outcome = AlignmentBoundedTrim {
            complete: true,
            ..AlignmentBoundedTrim::default()
        };
        if !self.actor.store().ledger().is_bounded() {
            return Ok(outcome);
        }
        // A refusal stands only while its reason does. It was made because every track's needs
        // together passed the cap; once the other tracks need clearly less (they moved to a
        // smaller view, closed, or were refused themselves and let go of what they had loaded),
        // the refused request is asked again. That last case is what shows as many files as
        // fit: files refused together retry in turn, each loads if there is room beside those
        // already shown, and the rest are refused once more against a need which no longer
        // changes. Without this it stayed refused until the user
        // moved the view, however much room had appeared.
        //
        // One track retries at a time. Tracks refused together see each other release what they
        // had loaded, and would all retry at once, pass the cap at once and be refused again
        // without end. In turn, the first that fits stays, and each of the rest is refused once
        // more against a need that no longer changes.
        let others_need = self.actor.store().evidence_needed_by_others();
        let relief = REFUSAL_RELIEF_BYTES.max(
            self.actor
                .store()
                .ledger()
                .owner_usage(AllocationOwner::Evidence)
                .map_or(usize::MAX, |usage| usage.hard_cap / 32),
        );
        let mut retrying = false;
        let owners = self.lanes.keys().copied().collect::<Vec<_>>();
        for owner in owners {
            let pending = self.actor.schedule().foreground_pending_for(owner);
            let complete = self.lanes[&owner]
                .frame(owner, &self.presentation)
                .is_some_and(|frame| frame.visible_complete());
            let lane = self
                .lanes
                .get_mut(&owner)
                .expect("the owner was just listed");
            let horizon = lane.desired.as_ref().map(|desired| desired.source_horizon);
            let refused = lane.foreground_pressure_refusal.is_some()
                && lane.foreground_pressure_refusal == horizon;
            if let Some(since) = lane.retrying_since {
                // The turn ends when the retry loads, is refused again, or was never taken up.
                let waiting_to_start = !pending && since.elapsed() < RETRY_START_GRACE;
                if !refused && !complete && (pending || waiting_to_start) {
                    retrying = true;
                } else {
                    lane.retrying_since = None;
                }
            } else if refused
                && outcome.refusal_lifted.is_none()
                && !retrying
                && others_need.saturating_add(relief) <= lane.refused_while_others_needed
                && self.actor.store().take_retry_turn()
            {
                lane.foreground_pressure_refusal = None;
                lane.foreground_pressure = None;
                lane.scene_build_failed = false;
                lane.retrying_since = Some(std::time::Instant::now());
                outcome.refusal_lifted = Some(owner);
                retrying = true;
            }
        }
        if !retrying {
            self.actor.store().give_back_retry_turn();
        }
        let presentation = self.presentation.trim_to_owner_budget(maximum_entries)?;
        if presentation.evicted_read_pages > 0 {
            self.reconcile_vertical_residency_after_reclaim();
        }
        outcome.evicted_entries = presentation.evicted_entries;
        outcome.complete = presentation.complete;
        let mut pressure = presentation.pressure;
        let mut evidence_pressure = false;
        let mut summary_pressure = false;
        // The second pass runs only after read-ahead was withdrawn from the shield.
        for _ in 0..2 {
            let shielded = self.bounded_trim_shield();
            let quantum = maximum_entries
                .saturating_sub(outcome.evicted_entries)
                .max(1);
            let evidence = self
                .actor
                .store_mut()
                .trim_to_owner_budgets(&shielded, quantum)?;
            outcome.evicted_entries = outcome
                .evicted_entries
                .saturating_add(evidence.evicted_entries);
            outcome.complete &= evidence.complete;
            if evidence.pressure_owner != Some(AllocationOwner::Evidence) {
                // Summaries are counted as reads load, so a load can pass the summary cap as
                // well as the evidence cap. It is the same load which has to stop.
                summary_pressure = evidence.pressure_owner == Some(AllocationOwner::Summary);
                pressure = pressure.or(evidence.pressure);
                break;
            }
            if !self.yield_speculation_to_bounded_pressure() {
                pressure = evidence.pressure;
                evidence_pressure = true;
                break;
            }
            outcome.speculation_aborted = true;
        }
        let Some(pressure) = pressure else {
            self.report_reads_held_over_cap(outcome.complete);
            return Ok(outcome);
        };
        let others_need = self.actor.store().evidence_needed_by_others();
        // Only evidence pressure is relieved by stopping a decode; derived owners give way at
        // the scene build which is producing their content.
        if (evidence_pressure || summary_pressure)
            && let Some(work) = self.actor.abort_active_foreground()
        {
            let owner = work.intent().owner();
            if let Some(lane) = self.lanes.get_mut(&owner) {
                lane.foreground_pressure_refusal =
                    lane.desired.as_ref().map(|desired| desired.source_horizon);
                lane.foreground_pressure = Some(pressure);
                lane.refused_while_others_needed = others_need;
                lane.refused_contract_epoch = lane.contract_epoch;
            }
            self.log_memory_refusal(owner, work.intent().spec().target(), pressure);
            outcome.pressure = Some(AlignmentSceneOwnerPressure {
                owner,
                target: work.intent().spec().target(),
                intent: SourceIntentKind::Foreground,
                pressure,
            });
            return Ok(outcome);
        }
        let building = self
            .last_scene_build_owner
            .filter(|owner| {
                self.lanes
                    .get(owner)
                    .is_some_and(|lane| lane.scene_build.is_some())
            })
            .or_else(|| {
                self.lanes
                    .iter()
                    .find_map(|(owner, lane)| lane.scene_build.is_some().then_some(*owner))
            });
        if let Some(owner) = building
            && let Some(lane) = self.lanes.get_mut(&owner)
            && let Some(target) = lane.desired.as_ref().map(|desired| desired.source_horizon)
        {
            let intent = if lane
                .frame(owner, &self.presentation)
                .is_none_or(|frame| !frame.visible_complete())
            {
                SourceIntentKind::Foreground
            } else {
                SourceIntentKind::Speculative
            };
            // Dropping the build returns every candidate it pinned. It is not rebuilt until a
            // camera, contract, reference or explicit retry asks again.
            lane.scene_build = None;
            lane.scene_build_failed = true;
            lane.foreground_pressure_refusal = Some(target);
            lane.foreground_pressure = Some(pressure);
            lane.refused_while_others_needed = others_need;
            lane.refused_contract_epoch = lane.contract_epoch;
            self.actor.cancel_foreground_for(owner);
            self.actor.cancel_speculation_for(owner);
            self.log_memory_refusal(owner, target, pressure);
            outcome.pressure = Some(AlignmentSceneOwnerPressure {
                owner,
                target,
                intent,
                pressure,
            });
        }
        Ok(outcome)
    }

    /// Writes why a request was refused for memory: the refusal, what each lane of this track
    /// wants and holds, and the cache's own account of every loaded region. A refusal is the
    /// one event a user sees as "too many reads", and it has to be explainable from the log.
    pub(crate) fn log_memory_refusal(
        &self,
        owner: SourceOwnerId,
        target: GenomicInterval,
        pressure: rgv_alignment_scene::LedgerError,
    ) {
        let lanes = self
            .lanes
            .iter()
            .map(|(lane_owner, lane)| {
                let prepared = self
                    .presentation
                    .prepared_for(presentation_owner(*lane_owner));
                format!(
                    "lane {}: camera {:?}, source horizon {:?}, holds scene {:?} with {} reads",
                    lane_owner.get(),
                    lane.desired
                        .as_ref()
                        .map(|desired| desired.camera.interval()),
                    lane.desired.as_ref().map(|desired| desired.source_horizon),
                    prepared.map(|scene| scene.prepared_interval()),
                    prepared.map_or(0, |scene| scene.reads().evidence().record_count()),
                )
            })
            .collect::<Vec<_>>()
            .join("; ");
        let ledger = self.actor.store().ledger();
        let by_kind = [
            AllocationOwner::Evidence,
            AllocationOwner::Summary,
            AllocationOwner::Presentation,
            AllocationOwner::Gpu,
        ]
        .into_iter()
        .filter_map(|kind| ledger.owner_usage(kind).ok())
        .map(|usage| {
            format!(
                "{:?} charged {} MiB, pinned {} MiB, cap {} MiB",
                usage.owner,
                usage.charged >> 20,
                usage.pinned >> 20,
                usage.hard_cap >> 20
            )
        })
        .collect::<Vec<_>>()
        .join("; ");
        tracing::warn!(
            owner = owner.get(),
            ?target,
            %pressure,
            %by_kind,
            %lanes,
            cache = %self.actor.store().memory_report(&self.bounded_trim_shield()),
            "reads refused for memory"
        );
    }

    /// Evidence the `Bounded` trim must leave alone: every live source horizon, less a read-ahead
    /// target which was already refused for it.
    /// Records, at most once every few seconds for the whole program, that reads are held over
    /// their hard cap after a trim that refused nothing: memory the policy says cannot be
    /// there. The record names what this track's store still holds and whether it is pinned,
    /// which is what tells a cache nothing trims from an allocation something else keeps alive.
    fn report_reads_held_over_cap(&self, trim_complete: bool) {
        use std::sync::atomic::{AtomicU64, Ordering};
        static LAST_REPORT_SECONDS: AtomicU64 = AtomicU64::new(0);
        const INTERVAL_SECONDS: u64 = 5;
        let Ok(usage) = self
            .actor
            .store()
            .ledger()
            .owner_usage(AllocationOwner::Evidence)
        else {
            return;
        };
        if usage.charged <= usage.hard_cap {
            return;
        }
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_secs());
        let last = LAST_REPORT_SECONDS.load(Ordering::Relaxed);
        if now < last.saturating_add(INTERVAL_SECONDS)
            || LAST_REPORT_SECONDS
                .compare_exchange(last, now, Ordering::Relaxed, Ordering::Relaxed)
                .is_err()
        {
            return;
        }
        let shielded = self.bounded_trim_shield();
        tracing::warn!(
            trim_complete,
            source = ?self.actor.store().source_revision(),
            report = %self.actor.store().memory_report(&shielded),
            "reads held over their cap after a trim that refused nothing"
        );
    }

    fn bounded_trim_shield(&self) -> Vec<GenomicInterval> {
        let mut shielded = Vec::new();
        for lane in self.lanes.values() {
            let Some(horizon) = lane.desired.as_ref().map(|desired| desired.source_horizon) else {
                continue;
            };
            // A horizon refused for memory is not being loaded, so what was decoded for it
            // before the refusal is ordinary cache. Keeping it shielded held the very memory
            // whose shortage caused the refusal, for a view that shows no reads.
            if lane.foreground_pressure_refusal == Some(horizon) {
                continue;
            }
            match lane
                .speculation_refusal
                .filter(|refused| refused.overlaps(horizon))
            {
                None => shielded.push(horizon),
                Some(refused) => {
                    for (start, end) in [
                        (horizon.start(), refused.start().min(horizon.end())),
                        (refused.end().max(horizon.start()), horizon.end()),
                    ] {
                        if start < end
                            && let Ok(piece) = GenomicInterval::new(horizon.contig(), start, end)
                        {
                            shielded.push(piece);
                        }
                    }
                }
            }
        }
        shielded
    }

    /// Withdraws pending and active read-ahead and latches each target as refused, so the same
    /// margin is not requested again for its horizon. Returns whether there was any.
    fn yield_speculation_to_bounded_pressure(&mut self) -> bool {
        let mut yielded = false;
        for (owner, lane) in &mut self.lanes {
            let Some(target) = self
                .actor
                .schedule()
                .desired_speculation_for(*owner)
                .map(|intent| intent.spec().target())
            else {
                continue;
            };
            lane.speculation_refusal = Some(target);
            lane.telemetry.resource_pressure_speculation_aborts = lane
                .telemetry
                .resource_pressure_speculation_aborts
                .saturating_add(1);
            yielded = true;
        }
        if let Some(work) = self.actor.abort_speculation() {
            if let Some(lane) = self.lanes.get_mut(&work.intent().owner())
                && lane.speculation_refusal.is_none()
            {
                lane.speculation_refusal = Some(work.intent().spec().target());
            }
            yielded = true;
        }
        yielded
    }

    pub(crate) fn reconcile_vertical_residency_after_reclaim(&mut self) {
        let presentation = &self.presentation;
        for (owner, lane) in &mut self.lanes {
            let removed = lane.reconcile_vertical_residency_cache(*owner, presentation);
            if removed > 0 {
                // Full-stack warming is disposable cache work. Do not immediately refill pages
                // just relinquished for foreground admission; a new preparation policy or source
                // horizon explicitly makes it eligible again.
                lane.vertical_residency_budget_limited = true;
            }
        }
    }
}

pub(crate) fn alignment_foreground_low_water_target(
    budget: usize,
    reserved: usize,
    pinned: usize,
    measured_foreground_reserve: usize,
) -> usize {
    budget
        .saturating_sub(measured_foreground_reserve)
        .saturating_sub(reserved)
        .max(pinned)
}

pub(crate) fn alignment_scene_derivative_bytes(
    scene: &AlignmentSceneSnapshot,
) -> Result<usize, LedgerError> {
    let mut allocations = HashSet::<AllocationId>::new();
    let mut bytes = 0_usize;
    observe_distinct_derivative_allocation(
        &mut allocations,
        &mut bytes,
        scene.metadata_allocation(),
    )?;
    observe_distinct_derivative_allocation(
        &mut allocations,
        &mut bytes,
        scene.reads().metadata_allocation(),
    )?;
    for page in scene.reads().pages() {
        observe_distinct_derivative_allocation(&mut allocations, &mut bytes, page.allocation())?;
    }
    for page in scene.summary_pages() {
        observe_distinct_derivative_allocation(&mut allocations, &mut bytes, page.allocation())?;
    }
    Ok(bytes)
}

pub(crate) fn foreground_working_set_reserve(
    history: &VecDeque<ForegroundWorkingSetSample>,
    interval: GenomicInterval,
) -> usize {
    let matching = history
        .iter()
        .filter(|sample| sample.interval.overlaps(interval))
        .map(|sample| sample.bytes)
        .max();
    // A locus which has not yet produced a measured scene inherits the bounded recent upper
    // envelope, not merely the last visited locus. Otherwise visiting one sparse locus after
    // ACTB would erase the only useful first-admission estimate and recreate exact-fit reclaim
    // when the next dense island was opened.
    matching.unwrap_or_else(|| history.iter().map(|sample| sample.bytes).max().unwrap_or(0))
}

pub(crate) fn observe_distinct_derivative_allocation(
    allocations: &mut HashSet<AllocationId>,
    bytes: &mut usize,
    allocation: &AllocationLease,
) -> Result<(), LedgerError> {
    if allocations.insert(allocation.id()) {
        *bytes = bytes.saturating_add(allocation.snapshot()?.charged_capacity);
    }
    Ok(())
}
