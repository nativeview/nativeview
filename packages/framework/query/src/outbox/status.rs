//! Aggregate outbox status snapshots ([`OutboxSummary`]), [`TerminalFailurePolicy`], exact
//! wakeup deadline scheduling (`next_wakeup_ms`), and policy-driven failure/discard helpers on
//! [`super::MutationQueue`].

use std::collections::BTreeSet;

use crate::entity::{EntityCache, EntityId};
use crate::types::MutationId;

use super::types::{DispatchToken, MutationKind, MutationStatus, OutboxFailureKind};
use super::MutationQueue;

/// Policy applied when a queued outbox mutation reaches [`MutationStatus::TerminalFailed`]
/// (either via [`OutboxFailureKind::Terminal`] or by exhausting `max_attempts`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum TerminalFailurePolicy {
    /// Retain the failed mutation and its optimistic overlay in the queue (`TerminalFailed`) so
    /// UI error banners can show the failure reason and let the user retry/edit or explicitly
    /// discard.
    #[default]
    RetainForUser,
    /// Immediately discard the terminal failed mutation (cascading to any dependent `tmp:`
    /// mutations) and roll back their optimistic overlays.
    AutoRollback,
}

/// Zero-allocation aggregate snapshot of [`MutationQueue`] counts for UI sync badges.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct OutboxSummary {
    /// Total queued mutations across all lifecycle statuses.
    pub total: usize,
    /// Mutations awaiting dispatch (`Pending`).
    pub pending: usize,
    /// Mutations currently dispatched (`InFlight`).
    pub in_flight: usize,
    /// Retryable failed mutations waiting for backoff or manual retry (`Failed`).
    pub failed: usize,
    /// Terminal non-retryable failed mutations (`TerminalFailed`).
    pub terminal_failed: usize,
    /// Server-conflicted mutations awaiting resolution (`Conflicted`).
    pub conflicted: usize,
    /// `true` when offline dispatch gating is active.
    pub offline: bool,
}

impl OutboxSummary {
    /// Returns `true` when no mutations are queued.
    #[inline]
    pub const fn is_idle(&self) -> bool {
        self.total == 0
    }

    /// Returns `true` when one or more mutations are failed or conflicted.
    #[inline]
    pub const fn has_errors(&self) -> bool {
        self.failed > 0 || self.terminal_failed > 0 || self.conflicted > 0
    }
}

impl MutationQueue {
    /// Resolves a `&str` entity ID through `id_rewrites` with zero heap allocations.
    #[inline]
    pub(crate) fn resolve_id_str<'a>(&'a self, id: &'a str) -> &'a str {
        let mut cur = id;
        for _ in 0..16 {
            match self.id_rewrites.get(cur) {
                Some(next) if next.as_str() != cur => cur = next.as_str(),
                _ => break,
            }
        }
        cur
    }

    /// Computes an aggregate [`OutboxSummary`] snapshot in a single zero-allocation pass.
    pub fn summary(&self) -> OutboxSummary {
        let mut out = OutboxSummary {
            total: self.queue.len(),
            offline: self.is_offline(),
            ..OutboxSummary::default()
        };
        for m in &self.queue {
            match m.status {
                MutationStatus::Pending => out.pending += 1,
                MutationStatus::InFlight => out.in_flight += 1,
                MutationStatus::Failed => out.failed += 1,
                MutationStatus::TerminalFailed => out.terminal_failed += 1,
                MutationStatus::Conflicted => out.conflicted += 1,
            }
        }
        out
    }

    /// Returns `(pending_or_in_flight, failed_or_terminal, conflicted)` mutation counts for
    /// `(table, record_id)` with zero heap allocations.
    pub fn record_counts(&self, table: &str, record_id: &str) -> (u32, u32, u32) {
        let resolved = self.resolve_id_str(record_id);
        let mut pending = 0u32;
        let mut failed = 0u32;
        let mut conflicted = 0u32;
        for m in &self.queue {
            if m.table == table && m.record_id.as_str() == resolved {
                match m.status {
                    MutationStatus::Pending | MutationStatus::InFlight => {
                        pending = pending.saturating_add(1);
                    }
                    MutationStatus::Failed | MutationStatus::TerminalFailed => {
                        failed = failed.saturating_add(1);
                    }
                    MutationStatus::Conflicted => {
                        conflicted = conflicted.saturating_add(1);
                    }
                }
            }
        }
        (pending, failed, conflicted)
    }

    /// Returns the most recent failure message recorded on any queued mutation targeting
    /// `(table, record_id)`, if any.
    pub fn last_error_for_record(&self, table: &str, record_id: &str) -> Option<&str> {
        let resolved = self.resolve_id_str(record_id);
        self.queue.iter().rev().find_map(|m| {
            (m.table == table && m.record_id.as_str() == resolved)
                .then_some(m.last_error.as_deref())
                .flatten()
        })
    }

    /// Returns the exact millisecond delay until the next outbox mutation becomes dispatchable
    /// at `now_ms`, or `None` when offline or when no eligible mutation has a finite retry
    /// deadline (enabling zero-polling event-driven flushers).
    pub fn next_wakeup_ms(&self, now_ms: u64) -> Option<u64> {
        if self.is_offline() || self.queue.is_empty() {
            return None;
        }
        let mut seen_records: BTreeSet<(&str, &EntityId)> = BTreeSet::new();
        let mut tmp_refs = BTreeSet::new();
        let mut min_delay: Option<u64> = None;

        for m in &self.queue {
            if !seen_records.insert((m.table.as_str(), &m.record_id)) {
                continue;
            }
            if !matches!(m.status, MutationStatus::Pending | MutationStatus::Failed) {
                continue;
            }
            if m.retry_after_ms == u64::MAX {
                continue;
            }
            if !matches!(m.kind, MutationKind::Insert { .. }) && m.record_id.is_temp() {
                continue;
            }
            tmp_refs.clear();
            m.kind.collect_temp_refs(&mut tmp_refs);
            if !tmp_refs.is_empty() {
                continue;
            }
            let delay = m.retry_after_ms.saturating_sub(now_ms);
            if delay == 0 {
                return Some(0);
            }
            min_delay = Some(min_delay.map_or(delay, |best| best.min(delay)));
        }
        min_delay
    }

    /// Marks `token` as failed and applies `policy` when the mutation transitions to
    /// [`MutationStatus::TerminalFailed`].
    ///
    /// Returns `(accepted, discarded_ids)`: under [`TerminalFailurePolicy::AutoRollback`],
    /// `discarded_ids` contains the failed mutation plus any cascaded `tmp:` dependents whose
    /// optimistic overlays were rolled back.
    pub fn mark_failed_with_policy(
        &mut self,
        cache: &mut EntityCache,
        token: DispatchToken,
        failure: OutboxFailureKind,
        policy: TerminalFailurePolicy,
        now_ms: u64,
    ) -> (bool, Vec<MutationId>) {
        if !self.mark_failed(token, failure, now_ms) {
            return (false, Vec::new());
        }
        let is_terminal = self
            .queue
            .iter()
            .find(|m| m.id == token.mutation_id)
            .is_some_and(|m| m.status == MutationStatus::TerminalFailed);
        if is_terminal && policy == TerminalFailurePolicy::AutoRollback {
            let discarded = self.discard(cache, token.mutation_id);
            (true, discarded)
        } else {
            (true, Vec::new())
        }
    }

    /// Discards every [`MutationStatus::TerminalFailed`] mutation, rolling back their overlays
    /// and cascading cleanly to any dependent `tmp:` mutations.
    pub fn discard_terminal_failed(&mut self, cache: &mut EntityCache) -> Vec<MutationId> {
        let ids: Vec<MutationId> = self
            .queue
            .iter()
            .filter(|m| m.status == MutationStatus::TerminalFailed)
            .map(|m| m.id)
            .collect();
        let mut all_discarded = Vec::new();
        for id in ids {
            let dropped = self.discard(cache, id);
            all_discarded.extend(dropped);
        }
        all_discarded
    }

    /// Transitions every retryable [`MutationStatus::Failed`] mutation back to immediate
    /// [`MutationStatus::Pending`], returning how many mutations were re-armed.
    pub fn retry_all_failed(&mut self) -> usize {
        let mut count = 0usize;
        for m in &mut self.queue {
            if m.status == MutationStatus::Failed {
                m.status = MutationStatus::Pending;
                m.retry_after_ms = 0;
                m.last_error = None;
                count += 1;
            }
        }
        count
    }

    /// Pauses an `InFlight` mutation after an unauthenticated (`401`) response without consuming
    /// its retry budget, holding it in `Failed` with `retry_after_ms = u64::MAX` until cleared or
    /// explicitly retried via [`Self::retry`] / [`Self::retry_all_failed`].
    pub(crate) fn pause_unauthorized(&mut self, token: DispatchToken) -> bool {
        let Some(m) = self
            .queue
            .iter_mut()
            .find(|m| token.matches_mutation(m) && m.status == MutationStatus::InFlight)
        else {
            return false;
        };
        m.status = MutationStatus::Failed;
        m.attempts = m.attempts.saturating_sub(1);
        m.retry_after_ms = u64::MAX;
        m.last_error = Some("unauthorized".to_owned());
        self.saved_size = None;
        true
    }

    /// Reverts an `InFlight` mutation back to `Pending` when a flusher task is dropped mid-flight
    /// so cancellation never leaves a mutation wedged in `InFlight`.
    pub(crate) fn cancel_in_flight(&mut self, token: DispatchToken) -> bool {
        let Some(m) = self
            .queue
            .iter_mut()
            .find(|m| token.matches_mutation(m) && m.status == MutationStatus::InFlight)
        else {
            return false;
        };
        m.status = MutationStatus::Pending;
        m.attempts = m.attempts.saturating_sub(1);
        true
    }
}
