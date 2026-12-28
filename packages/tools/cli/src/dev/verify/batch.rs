//! Categorized `Show::Saved` batching and Tier-1 / Tier-2 reply verification helpers for the
//! `nv dev` watch loop.

use nativeview_edit::StepId;
use nativeview_engine::HotPatchMsg;

use crate::dev::control::DevCoordinator;
use crate::dev::live::Live;
use crate::dev::tier1::Tier1;
use crate::dev::tty::DevLogSink;
use crate::dev::watch_loop::BuildOutcome;
use crate::source::{RollbackReport, ShowReply, VerifyMode};

use super::BgVerifier;

/// Categorized `Show::Saved` replies collected during one watch-loop turn.
#[derive(Default)]
pub(crate) struct SavedBatch {
    pub(crate) show_replies: Vec<ShowReply>,
    pub(crate) tier1_bg: Vec<(StepId, String, ShowReply)>,
    pub(crate) attach_if_pending: Vec<(StepId, String)>,
    pub(crate) tier2_sync: Vec<(StepId, String, Option<ShowReply>)>,
}

impl SavedBatch {
    pub(crate) fn push_saved(&mut self, reply: ShowReply, verify: VerifyMode) {
        match verify {
            VerifyMode::None => self.show_replies.push(reply),
            VerifyMode::AttachIfPending(id, label) => {
                self.show_replies.push(reply);
                self.attach_if_pending.push((id, label));
            }
            VerifyMode::Tier1Bg(id, label) => {
                self.tier1_bg.push((id, label, reply));
            }
            VerifyMode::Tier2Sync(id, label) => {
                self.tier2_sync.push((id, label, Some(reply)));
            }
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.show_replies.is_empty()
            && self.tier1_bg.is_empty()
            && self.attach_if_pending.is_empty()
            && self.tier2_sync.is_empty()
    }

    pub(crate) fn has_verified_steps(&self) -> bool {
        !self.tier1_bg.is_empty() || !self.tier2_sync.is_empty()
    }
}

/// Completes a Tier-1-applied save batch: replies `Ok(None)` immediately to every waiting caller,
/// enqueues structural `Tier1Bg` steps (plus any co-arriving `AttachIfPending` steps) into the
/// debounced background verifier, and updates/prunes `BgVerifier` on non-structural saves.
pub(crate) fn queue_tier1_verified(
    coord: &DevCoordinator,
    bg_verifier: &mut BgVerifier,
    batch: &mut SavedBatch,
) {
    for reply in batch.show_replies.drain(..) {
        let _ = reply.send(Ok(None));
    }
    let mut bg_steps = Vec::with_capacity(batch.tier1_bg.len() + batch.tier2_sync.len());
    for (step_id, label, reply) in batch.tier1_bg.drain(..) {
        let _ = reply.send(Ok(None));
        bg_steps.push((step_id, label));
    }
    for (step_id, label, reply) in batch.tier2_sync.drain(..) {
        if let Some(reply) = reply {
            let _ = reply.send(Ok(None));
        }
        bg_steps.push((step_id, label));
    }
    let attach: Vec<(StepId, String)> = batch.attach_if_pending.drain(..).collect();
    if bg_steps.is_empty() {
        bg_verifier.on_non_structural_save(&coord.sources(), attach);
        return;
    }
    bg_steps.extend(attach);
    let snapshot_hash = coord.sources().lock().content_fingerprint();
    bg_verifier.enqueue_steps(bg_steps, snapshot_hash);
}

/// Prepares a [`SavedBatch`] right before a Tier-2 `rebuild(...)`:
/// - Replies `Ok(Some(reason))` immediately to `show_replies` and `tier1_bg` callers so Tier-1
///   structural fallbacks never hang for 400ms and always receive the real `needs_build` reason.
/// - Converts `tier1_bg` steps into detached `(step_id, label, None)` entries on `tier2_sync` so
///   a failing Tier-2 build still rolls them back and broadcasts `DevStatus`.
/// - Drains pending unverified `BgVerifier` steps into `tier2_sync` when `drain_bg_pending` is
///   `true` (`ForceRebuild`, `HostNeedsBuild`, `Tier2Sync`, or `Tier1Bg` fallback), otherwise
///   cancels any in-flight check cleanly without discarding `pending_steps`.
pub(crate) fn prepare_tier2_batch(
    bg_verifier: &mut BgVerifier,
    batch: &mut SavedBatch,
    reason: &str,
    drain_bg_pending: bool,
) {
    for reply in batch.show_replies.drain(..) {
        let _ = reply.send(Ok(Some(reason.to_owned())));
    }
    for (step_id, label, reply) in batch.tier1_bg.drain(..) {
        let _ = reply.send(Ok(Some(reason.to_owned())));
        batch.tier2_sync.push((step_id, label, None));
    }
    if drain_bg_pending
        || !batch.tier2_sync.is_empty()
        || (!batch.attach_if_pending.is_empty() && bg_verifier.has_pending())
    {
        for (step_id, label) in batch.attach_if_pending.drain(..) {
            batch.tier2_sync.push((step_id, label, None));
        }
        for (step_id, label) in bg_verifier.take_pending_for_tier2() {
            if !batch
                .tier2_sync
                .iter()
                .any(|(existing, _, _)| *existing == step_id)
            {
                batch.tier2_sync.push((step_id, label, None));
            }
        }
    } else {
        batch.attach_if_pending.clear();
        bg_verifier.cancel();
    }
}

/// Handles `Show::Saved` triggers whose files were already processed by an earlier OS FSEvents
/// notification (`live.is_new` returned `false`), dispatching explicitly on [`SavedBatch`]
/// without any `last_apply_was_tier1` heuristic. Returns `true` when rollback happened and a
/// follow-up disk scan is required.
#[allow(clippy::too_many_arguments)]
pub(crate) fn handle_already_seen_saved(
    coord: &DevCoordinator,
    live: &mut Live,
    tier1: &Tier1,
    dev_log: &DevLogSink,
    bg_verifier: &mut BgVerifier,
    batch: &mut SavedBatch,
    last_build_outcome: &BuildOutcome,
    last_build_prev_web_failed: bool,
    last_tier2_fingerprint: Option<u64>,
) -> bool {
    let failed = live.has_failed().then(|| "the build failed".to_owned());
    for reply in batch.show_replies.drain(..) {
        let _ = reply.send(Ok(failed.clone()));
    }

    let cur_fp = coord.sources().lock().content_fingerprint();
    let matched_tier2 = last_tier2_fingerprint == Some(cur_fp);
    let tier2_failed = live.has_failed()
        || (matched_tier2 && !last_build_outcome.is_verified_ok(last_build_prev_web_failed));
    let already_tier2_verified = !tier2_failed
        && matched_tier2
        && last_build_outcome.is_verified_ok(last_build_prev_web_failed);

    if !batch.tier1_bg.is_empty() {
        if tier2_failed {
            let reason = last_build_outcome.failure_reason().to_owned();
            for (step_id, label, reply) in batch.tier1_bg.drain(..) {
                let _ = reply.send(Ok(Some(reason.clone())));
                batch.tier2_sync.push((step_id, label, None));
            }
        } else {
            let mut bg_steps = Vec::with_capacity(batch.tier1_bg.len());
            for (step_id, label, reply) in batch.tier1_bg.drain(..) {
                let _ = reply.send(Ok(None));
                if !already_tier2_verified {
                    bg_steps.push((step_id, label));
                }
            }
            if !bg_steps.is_empty() {
                bg_steps.extend(batch.attach_if_pending.drain(..));
                bg_verifier.enqueue_steps(bg_steps, cur_fp);
            }
        }
    }

    if !batch.attach_if_pending.is_empty() {
        let attach: Vec<(StepId, String)> = batch.attach_if_pending.drain(..).collect();
        bg_verifier.on_non_structural_save(&coord.sources(), attach);
    }

    finish_verified_replies(
        coord,
        live,
        tier1,
        dev_log,
        &mut batch.tier2_sync,
        last_build_outcome,
        last_build_prev_web_failed,
    )
}

/// Resolves Tier-2 build-verified replies (`AddVariant`, `ExtractComponent`, library copy, or
/// detached `Tier1Bg`/`HostNeedsBuild`/`ForceRebuild` steps): on build success reports `Ok(None)`;
/// on failure automatically rolls back the exact [`StepId`]s on disk and delivers the compiler
/// explanation (falling back to `DevStatus` broadcast if the reply channel is absent or closed).
pub(crate) fn finish_verified_replies(
    coord: &DevCoordinator,
    live: &mut Live,
    tier1: &Tier1,
    dev_log: &DevLogSink,
    verify_replies: &mut Vec<(StepId, String, Option<ShowReply>)>,
    outcome: &BuildOutcome,
    prev_web_failed: bool,
) -> bool {
    if verify_replies.is_empty() {
        return false;
    }
    if outcome.is_verified_ok(prev_web_failed) {
        if outcome.web_error.is_some() && prev_web_failed {
            dev_log.info(
                "[tier-2] native build succeeded; ignoring pre-existing web build error for variant verification",
            );
        }
        for (_, _, reply) in verify_replies.drain(..) {
            if let Some(reply) = reply {
                let _ = reply.send(Ok(None));
            }
        }
        return false;
    }
    let why = outcome.failure_reason();
    let step_ids: Vec<StepId> = verify_replies.iter().map(|(id, _, _)| *id).collect();
    let rollback = coord.sources().lock().rollback_steps(&step_ids);
    let deliver = |reply: Option<ShowReply>, msg: String| {
        let failed_to_deliver = match reply {
            Some(reply) => reply.send(Err(msg.clone())).is_err(),
            None => true,
        };
        if failed_to_deliver {
            let _ = tier1.ws_hub.broadcast(&HotPatchMsg::DevStatus {
                message: msg,
                latency_ms: 0,
            });
        }
    };
    match rollback {
        Ok(RollbackReport::Reverted(restored)) => {
            live.mark_rolled_back(&restored, outcome.native_ok);
            dev_log.error(&format!(
                "[tier-2] build failed ({why}); automatically rolled back {} file(s)",
                restored.len()
            ));
            for (_, label, reply) in verify_replies.drain(..) {
                deliver(
                    reply,
                    format!("rolled back {label} because the build failed: {why}"),
                );
            }
            true
        }
        Ok(RollbackReport::AlreadyUndone) => {
            live.mark_rolled_back(&[], outcome.native_ok);
            dev_log.error(&format!(
                "[tier-2] build failed ({why}); step was already undone"
            ));
            for (_, label, reply) in verify_replies.drain(..) {
                if let Some(reply) = reply {
                    let _ = reply.send(Err(format!(
                        "build failed for {label} (already undone): {why}"
                    )));
                }
            }
            true
        }
        Ok(RollbackReport::Conflicted(paths)) => {
            let names: Vec<String> = paths.iter().map(|p| p.display().to_string()).collect();
            dev_log.error(&format!(
                "[tier-2] build failed ({why}); skipped rollback because newer edits overlapped {}",
                names.join(", ")
            ));
            for (_, label, reply) in verify_replies.drain(..) {
                deliver(
                    reply,
                    format!(
                        "build failed for {label} ({why}); skipped automatic rollback to preserve newer edits in {}",
                        names.join(", ")
                    ),
                );
            }
            false
        }
        Err(rb_err) => {
            dev_log.error(&format!(
                "[tier-2] build failed ({why}); rollback also failed: {rb_err}"
            ));
            for (_, label, reply) in verify_replies.drain(..) {
                deliver(
                    reply,
                    format!(
                        "build failed for {label} ({why}), and automatic rollback failed: {rb_err}"
                    ),
                );
            }
            false
        }
    }
}
