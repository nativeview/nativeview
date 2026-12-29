//! Targeted rollback of specific [`StepId`]s and multi-file step rebasing.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;

use nativeview_view_syntax::ByteSpan;

use crate::change::Patch;
use crate::project::{DiskOp, HistoryStep, Project, RollbackOutcome, StepId, StepOp};
use crate::structure::{ElementId, MovedRange};

impl Project {
    /// Rolls back a single recorded [`StepId`] without adding it to the redo stack.
    ///
    /// - If `id` is already undone (not on the undo stack), returns [`RollbackOutcome::AlreadyUndone`]
    ///   without touching any earlier undo step.
    /// - If `id` is the newest undo step, reverts it directly.
    /// - If newer steps landed after `id`, commutes `id`'s inverse patches past those newer steps:
    ///   when non-overlapping, reverts only `id` while keeping every newer step intact and undoable;
    ///   when a newer edit overlapped `id`'s bytes, leaves the project and newer edits untouched and
    ///   returns [`RollbackOutcome::Conflicted`].
    pub fn rollback_step(&mut self, id: StepId) -> RollbackOutcome {
        let Some(pos) = self.undo.iter().position(|s| s.id == id) else {
            if let Some(rpos) = self.redo.iter().position(|s| s.id == id) {
                // `redo` stores steps oldest-to-redo-last (`redo.last()` is next to redo): steps
                // at `0..=rpos` are this failed step and any later steps that depended on it.
                self.redo.drain(..=rpos);
            }
            return RollbackOutcome::AlreadyUndone;
        };

        if pos + 1 == self.undo.len() {
            let step = &self.undo[pos];
            if !self.can_apply_undo_step(&step.ops) {
                let paths = step.ops.iter().map(|op| op.path().to_path_buf()).collect();
                return RollbackOutcome::Conflicted(paths);
            }
            let step = self.undo.pop().expect("verified top step");
            let mut disk_ops = Vec::with_capacity(step.ops.len());
            let mut applied_patches: HashMap<PathBuf, Patch> = HashMap::new();
            let mut deleted_paths: HashSet<PathBuf> = HashSet::new();
            for op in step.ops {
                match op {
                    StepOp::Edited { path, patch } => {
                        let doc = self.files.get_mut(&path).expect("verified existing doc");
                        let expected = doc.text().to_owned();
                        let path_moves = step.moves.get(&path).map(Vec::as_slice).unwrap_or(&[]);
                        let path_restored =
                            step.restored.get(&path).map(Vec::as_slice).unwrap_or(&[]);
                        doc.apply_with_moves_and_restore(&patch, path_moves, path_restored);
                        let text = doc.text().to_owned();
                        applied_patches.insert(path.clone(), patch);
                        disk_ops.push(DiskOp::Replace {
                            path,
                            expected,
                            text,
                        });
                    }
                    StepOp::Created { path, text } => {
                        self.files.remove(&path);
                        deleted_paths.insert(path.clone());
                        disk_ops.push(DiskOp::Delete {
                            path,
                            expected: text,
                        });
                    }
                }
            }
            rebase_steps(&mut self.redo, &applied_patches, &deleted_paths);
            return RollbackOutcome::Reverted(disk_ops);
        }

        self.rollback_buried_step(pos)
    }

    /// Rolls back all specified [`StepId`]s atomically (in newest-first order) and composes any
    /// resulting [`DiskOp`]s per file.
    ///
    /// Steps already undone are skipped; if every step was already undone, returns
    /// [`RollbackOutcome::AlreadyUndone`]. If any step conflicts with newer overlapping edits,
    /// leaves `self` completely unchanged and returns [`RollbackOutcome::Conflicted`].
    pub fn rollback_steps(&mut self, ids: &[StepId]) -> RollbackOutcome {
        if ids.is_empty() {
            return RollbackOutcome::AlreadyUndone;
        }
        let mut unique: Vec<StepId> = ids.to_vec();
        unique.sort_unstable();
        unique.dedup();
        unique.reverse(); // Newest first so dependent steps revert cleanly before older ones.

        let mut next = self.clone();
        let mut combined: Vec<DiskOp> = Vec::new();
        let mut reverted_any = false;

        for id in unique {
            match next.rollback_step(id) {
                RollbackOutcome::Reverted(ops) => {
                    reverted_any = true;
                    combined = compose_disk_ops(combined, ops);
                }
                RollbackOutcome::AlreadyUndone => {}
                RollbackOutcome::Conflicted(paths) => {
                    return RollbackOutcome::Conflicted(paths);
                }
            }
        }

        if !reverted_any {
            *self = next;
            return RollbackOutcome::AlreadyUndone;
        }
        *self = next;
        RollbackOutcome::Reverted(combined)
    }

    /// Commutes the undo step at `pos` (`pos + 1 < self.undo.len()`) past all newer steps
    /// `self.undo[pos + 1..]`, reverting only `self.undo[pos]` while preserving every newer step.
    fn rollback_buried_step(&mut self, pos: usize) -> RollbackOutcome {
        let after = &self.undo[pos + 1..];
        let target = &self.undo[pos];

        // 1. Collect current texts for every path mentioned by `target` or `after`.
        let mut texts: HashMap<PathBuf, Option<String>> = HashMap::new();
        for op in target
            .ops
            .iter()
            .chain(after.iter().flat_map(|s| s.ops.iter()))
        {
            texts
                .entry(op.path().to_path_buf())
                .or_insert_with(|| self.files.get(op.path()).map(|d| d.text().to_owned()));
        }

        // 2. Walk backwards through `after` to recover each step's forward ops and the texts
        //    immediately after `target` (`T_target_after`).
        let mut fwd_steps: Vec<Vec<StepOp>> = vec![Vec::new(); after.len()];
        for k in (0..after.len()).rev() {
            let mut step_fwds = Vec::with_capacity(after[k].ops.len());
            for op in &after[k].ops {
                match op {
                    StepOp::Edited { path, patch: inv_k } => {
                        let Some(Some(cur)) = texts.get(path) else {
                            return RollbackOutcome::Conflicted(vec![path.clone()]);
                        };
                        if !inv_k.fits(cur) {
                            return RollbackOutcome::Conflicted(vec![path.clone()]);
                        }
                        let fwd_k = inv_k.inverse(cur);
                        let prev = inv_k.apply(cur);
                        step_fwds.push(StepOp::Edited {
                            path: path.clone(),
                            patch: fwd_k,
                        });
                        texts.insert(path.clone(), Some(prev));
                    }
                    StepOp::Created { path, text } => {
                        let Some(Some(cur)) = texts.get(path) else {
                            return RollbackOutcome::Conflicted(vec![path.clone()]);
                        };
                        if cur != text {
                            return RollbackOutcome::Conflicted(vec![path.clone()]);
                        }
                        step_fwds.push(StepOp::Created {
                            path: path.clone(),
                            text: text.clone(),
                        });
                        texts.insert(path.clone(), None);
                    }
                }
            }
            fwd_steps[k] = step_fwds;
        }

        // 3. Validate `target` against `T_target_after` and compute `T_0` (state before `target`).
        let mut cur_inv: HashMap<PathBuf, Patch> = HashMap::new();
        let mut cur_created: HashMap<PathBuf, String> = HashMap::new();
        let mut t0_texts = texts.clone();
        for op in &target.ops {
            match op {
                StepOp::Edited { path, patch } => {
                    let Some(Some(t)) = texts.get(path) else {
                        return RollbackOutcome::Conflicted(vec![path.clone()]);
                    };
                    if !patch.fits(t) {
                        return RollbackOutcome::Conflicted(vec![path.clone()]);
                    }
                    t0_texts.insert(path.clone(), Some(patch.apply(t)));
                    cur_inv.insert(path.clone(), patch.clone());
                }
                StepOp::Created { path, text } => {
                    let Some(Some(t)) = texts.get(path) else {
                        return RollbackOutcome::Conflicted(vec![path.clone()]);
                    };
                    if t != text {
                        return RollbackOutcome::Conflicted(vec![path.clone()]);
                    }
                    t0_texts.insert(path.clone(), None);
                    cur_created.insert(path.clone(), text.clone());
                }
            }
        }

        // 4. Commute `(cur_inv, cur_created)` forward past each step in `fwd_steps`, rebasing
        //    `moves` and `restored` along the exact commutative square:
        //    `inv_t: before_old -> before_new`, `fwd_k: before_old -> after_old`,
        //    `next_inv_t: after_old -> after_new`, `new_fwd_k: before_new -> after_new`.
        let mut target_moves_at_cur = target.moves.clone();
        let mut target_restored_at_cur = target.restored.clone();
        let mut new_fwd_steps: Vec<Vec<StepOp>> = Vec::with_capacity(fwd_steps.len());
        type RebasedMeta = (
            HashMap<PathBuf, Vec<MovedRange>>,
            HashMap<PathBuf, Vec<(ByteSpan, ElementId)>>,
        );
        let mut rebased_after_meta: Vec<RebasedMeta> = Vec::with_capacity(fwd_steps.len());
        for (k, step_fwds) in fwd_steps.into_iter().enumerate() {
            let mut rebased_fwds = Vec::with_capacity(step_fwds.len());
            let mut step_moves: HashMap<PathBuf, Vec<MovedRange>> = HashMap::new();
            let mut step_restored: HashMap<PathBuf, Vec<(ByteSpan, ElementId)>> = HashMap::new();
            for op in step_fwds {
                match op {
                    StepOp::Created { path, text } => {
                        if cur_inv.contains_key(&path) || cur_created.contains_key(&path) {
                            return RollbackOutcome::Conflicted(vec![path]);
                        }
                        rebased_fwds.push(StepOp::Created { path, text });
                    }
                    StepOp::Edited { path, patch: fwd_k } => {
                        if cur_created.contains_key(&path) {
                            return RollbackOutcome::Conflicted(vec![path]);
                        }
                        if let Some(inv_t) = cur_inv.get(&path).cloned() {
                            let (Some(next_inv_t), Some(new_fwd_k)) =
                                (inv_t.after(&fwd_k), fwd_k.after(&inv_t))
                            else {
                                return RollbackOutcome::Conflicted(vec![path]);
                            };
                            if let Some(ms) = after[k].moves.get(&path) {
                                let mapped = rebase_moves(ms, &next_inv_t, &inv_t);
                                if !mapped.is_empty() {
                                    step_moves.insert(path.clone(), mapped);
                                }
                            }
                            if let Some(rs) = after[k].restored.get(&path) {
                                let mapped = rebase_restored(rs, &inv_t);
                                if !mapped.is_empty() {
                                    step_restored.insert(path.clone(), mapped);
                                }
                            }
                            if let Some(tm) = target_moves_at_cur.get(&path).cloned() {
                                target_moves_at_cur
                                    .insert(path.clone(), rebase_moves(&tm, &fwd_k, &new_fwd_k));
                            }
                            if let Some(tr) = target_restored_at_cur.get(&path).cloned() {
                                target_restored_at_cur
                                    .insert(path.clone(), rebase_restored(&tr, &new_fwd_k));
                            }
                            cur_inv.insert(path.clone(), next_inv_t);
                            rebased_fwds.push(StepOp::Edited {
                                path,
                                patch: new_fwd_k,
                            });
                        } else {
                            if let Some(ms) = after[k].moves.get(&path) {
                                step_moves.insert(path.clone(), ms.clone());
                            }
                            if let Some(rs) = after[k].restored.get(&path) {
                                step_restored.insert(path.clone(), rs.clone());
                            }
                            rebased_fwds.push(StepOp::Edited { path, patch: fwd_k });
                        }
                    }
                }
            }
            new_fwd_steps.push(rebased_fwds);
            rebased_after_meta.push((step_moves, step_restored));
        }

        // 5. Verify rebased inverse patches fit the current tracked documents.
        for (path, inv_t) in &cur_inv {
            if !self.files.get(path).is_some_and(|d| inv_t.fits(d.text())) {
                return RollbackOutcome::Conflicted(vec![path.clone()]);
            }
        }
        for (path, created_text) in &cur_created {
            if !self
                .files
                .get(path)
                .is_some_and(|d| d.text() == created_text.as_str())
            {
                return RollbackOutcome::Conflicted(vec![path.clone()]);
            }
        }

        // 6. Recompute updated undo inverse ops for every step in `after` from `t0_texts`.
        let mut new_after_steps: Vec<HistoryStep> = Vec::with_capacity(after.len());
        let mut walk_texts = t0_texts;
        for (k, (rebased_fwds, (rebased_moves, rebased_restored))) in new_fwd_steps
            .into_iter()
            .zip(rebased_after_meta)
            .enumerate()
        {
            let mut new_undo_ops = Vec::with_capacity(rebased_fwds.len());
            for op in rebased_fwds {
                match op {
                    StepOp::Edited { path, patch: fwd_k } => {
                        let before = walk_texts
                            .get(&path)
                            .and_then(|o| o.as_deref())
                            .expect("rebased path text present");
                        if !fwd_k.fits(before) {
                            return RollbackOutcome::Conflicted(vec![path]);
                        }
                        let inv_k = fwd_k.inverse(before);
                        let after_text = fwd_k.apply(before);
                        walk_texts.insert(path.clone(), Some(after_text));
                        new_undo_ops.push(StepOp::Edited { path, patch: inv_k });
                    }
                    StepOp::Created { path, text } => {
                        walk_texts.insert(path.clone(), Some(text.clone()));
                        new_undo_ops.push(StepOp::Created { path, text });
                    }
                }
            }
            new_after_steps.push(HistoryStep {
                id: after[k].id,
                ops: new_undo_ops,
                moves: rebased_moves,
                restored: rebased_restored,
            });
        }

        // 7. Apply `(cur_inv, cur_created)` to `self.files` in deterministic order and commit
        //    the updated undo/redo stacks.
        let mut disk_ops = Vec::with_capacity(cur_inv.len() + cur_created.len());
        let ordered_paths: Vec<PathBuf> = target
            .ops
            .iter()
            .map(|op| op.path().to_path_buf())
            .collect();
        for path in ordered_paths {
            if let Some(patch) = cur_inv.get(&path) {
                let doc = self.files.get_mut(&path).expect("verified existing doc");
                let expected = doc.text().to_owned();
                let path_moves = target_moves_at_cur
                    .get(&path)
                    .map(Vec::as_slice)
                    .unwrap_or(&[]);
                let path_restored = target_restored_at_cur
                    .get(&path)
                    .map(Vec::as_slice)
                    .unwrap_or(&[]);
                doc.apply_with_moves_and_restore(patch, path_moves, path_restored);
                let text = doc.text().to_owned();
                disk_ops.push(DiskOp::Replace {
                    path,
                    expected,
                    text,
                });
            } else if let Some(expected) = cur_created.get(&path) {
                self.files.remove(&path);
                disk_ops.push(DiskOp::Delete {
                    path,
                    expected: expected.clone(),
                });
            }
        }

        let deleted_paths: HashSet<PathBuf> = cur_created.keys().cloned().collect();
        self.undo.truncate(pos);
        self.undo.extend(new_after_steps);
        rebase_steps(&mut self.redo, &cur_inv, &deleted_paths);

        RollbackOutcome::Reverted(disk_ops)
    }
}

/// Composes two sequential batches of [`DiskOp`]s into one minimal batch per file.
fn compose_disk_ops(first: Vec<DiskOp>, second: Vec<DiskOp>) -> Vec<DiskOp> {
    let mut order: Vec<PathBuf> = Vec::new();
    let mut map: BTreeMap<PathBuf, DiskOp> = BTreeMap::new();

    for op in first.into_iter().chain(second) {
        let path = op.path().to_path_buf();
        if let Some(prev) = map.remove(&path) {
            let merged = match (prev, op) {
                (DiskOp::Replace { path, expected, .. }, DiskOp::Replace { text, .. }) => {
                    if expected == text {
                        None
                    } else {
                        Some(DiskOp::Replace {
                            path,
                            expected,
                            text,
                        })
                    }
                }
                (DiskOp::Replace { path, expected, .. }, DiskOp::Delete { .. }) => {
                    Some(DiskOp::Delete { path, expected })
                }
                (DiskOp::Create { path, .. }, DiskOp::Replace { text, .. }) => {
                    Some(DiskOp::Create { path, text })
                }
                (DiskOp::Create { .. }, DiskOp::Delete { .. }) => None,
                (DiskOp::Delete { path, expected }, DiskOp::Create { text, .. }) => {
                    if expected == text {
                        None
                    } else {
                        Some(DiskOp::Replace {
                            path,
                            expected,
                            text,
                        })
                    }
                }
                (_, next) => Some(next),
            };
            if let Some(m) = merged {
                map.insert(path, m);
            }
        } else {
            order.push(path.clone());
            map.insert(path, op);
        }
    }

    order.into_iter().filter_map(|p| map.remove(&p)).collect()
}

/// Moves history `steps` (oldest first, top applies to the text before `external`) past external
/// saves in `external` and deleted/conflicting files in `initially_blocked`.
///
/// Whenever any op in a step touches an external save or a blocked file, that entire step is
/// dropped and **every** file in that step is added to `blocked` so no older step on those files
/// can apply out of order and no multi-file step is ever half-undone.
pub(crate) fn rebase_steps(
    steps: &mut Vec<HistoryStep>,
    external: &HashMap<PathBuf, Patch>,
    initially_blocked: &HashSet<PathBuf>,
) {
    let mut pending = external.clone();
    let mut blocked = initially_blocked.clone();
    let mut kept = Vec::with_capacity(steps.len());

    for step in steps.iter().rev() {
        let touches_blocked = step.ops.iter().any(|op| blocked.contains(op.path()));
        if touches_blocked {
            for op in &step.ops {
                blocked.insert(op.path().to_path_buf());
            }
            continue;
        }
        let mut rebased_ops = Vec::with_capacity(step.ops.len());
        let mut rebased_moves: HashMap<PathBuf, Vec<MovedRange>> = HashMap::new();
        let mut rebased_restored: HashMap<PathBuf, Vec<(ByteSpan, ElementId)>> = HashMap::new();
        let mut next_pending_updates: Vec<(PathBuf, Patch)> = Vec::new();
        let mut conflict = false;

        for op in &step.ops {
            match op {
                StepOp::Edited { path, patch } => {
                    if let Some(other) = pending.get(path) {
                        if let (Some(after), Some(before)) =
                            (patch.after(other), other.after(patch))
                        {
                            if let Some(ms) = step.moves.get(path) {
                                let mapped = rebase_moves(ms, other, &before);
                                if !mapped.is_empty() {
                                    rebased_moves.insert(path.clone(), mapped);
                                }
                            }
                            if let Some(rs) = step.restored.get(path) {
                                let mapped = rebase_restored(rs, &before);
                                if !mapped.is_empty() {
                                    rebased_restored.insert(path.clone(), mapped);
                                }
                            }
                            rebased_ops.push(StepOp::Edited {
                                path: path.clone(),
                                patch: after,
                            });
                            next_pending_updates.push((path.clone(), before));
                        } else {
                            conflict = true;
                            break;
                        }
                    } else {
                        if let Some(ms) = step.moves.get(path) {
                            rebased_moves.insert(path.clone(), ms.clone());
                        }
                        if let Some(rs) = step.restored.get(path) {
                            rebased_restored.insert(path.clone(), rs.clone());
                        }
                        rebased_ops.push(op.clone());
                    }
                }
                StepOp::Created { path, .. } => {
                    // Any non-empty foreign edit on a created file invalidates deleting it on undo.
                    if pending.get(path).is_some_and(|p| !p.is_empty()) {
                        conflict = true;
                        break;
                    }
                    rebased_ops.push(op.clone());
                }
            }
        }

        if conflict {
            for op in &step.ops {
                blocked.insert(op.path().to_path_buf());
            }
        } else {
            for (path, before) in next_pending_updates {
                pending.insert(path, before);
            }
            kept.push(HistoryStep {
                id: step.id,
                ops: rebased_ops,
                moves: rebased_moves,
                restored: rebased_restored,
            });
        }
    }

    kept.reverse();
    *steps = kept;
}

fn rebase_moves(moves: &[MovedRange], old_shift: &Patch, new_shift: &Patch) -> Vec<MovedRange> {
    moves
        .iter()
        .filter_map(|m| {
            let (old_start, old_end) = old_shift.map_span(m.old_start, m.old_end)?;
            let (new_start, new_end) = new_shift.map_span(m.new_start, m.new_end)?;
            Some(MovedRange {
                old_start,
                old_end,
                new_start,
                new_end,
            })
        })
        .collect()
}

fn rebase_restored(
    restored: &[(ByteSpan, ElementId)],
    target_shift: &Patch,
) -> Vec<(ByteSpan, ElementId)> {
    restored
        .iter()
        .filter_map(|&(span, eid)| {
            let (start, end) = target_shift.map_span(span.start, span.end)?;
            Some((ByteSpan::new(start, end), eid))
        })
        .collect()
}
