//! Debounced, token-guarded async validation for [`FormController`] scalars and dynamic array
//! cells: one live [`nativeview_reactive::Task`] per [`FieldRef`], cancelled on every edit,
//! reset, row removal, or re-registration.

use std::future::Future;

use nativeview_reactive::{LocalSignal, spawn};
use nativeview_timer::DefaultSleepCallback;

use crate::form::arrays::ArrayValidationToken;
use crate::form::controller::FormController;
use crate::form::ref_key::{FieldRef, FieldValidationToken};
use crate::form::state::ValidationToken;
use crate::form::value::DraftValue;

impl FormController {
    /// Schedules a debounced async validation on `ctrl` for any scalar OR dynamic array cell
    /// (`"handle"` or `"items[0].sku"`), cancelling prior timers/tasks and checking token identity.
    ///
    /// A validator that completes synchronously inside [`spawn`] (or a re-entrant edit that
    /// supersedes it) never leaves a stale task handle behind: the returned task is stored only
    /// while its validation is still the field's active one, otherwise it is cancelled.
    pub fn schedule_async_validation<F, Fut>(
        ctrl: LocalSignal<Self>,
        field: impl Into<String>,
        delay_ms: u32,
        sleep: DefaultSleepCallback,
        validator: F,
    ) -> bool
    where
        F: FnOnce(DraftValue) -> Fut + 'static,
        Fut: Future<Output = Result<(), String>> + 'static,
    {
        let field = field.into();
        let setup = ctrl.with_mut(|c| {
            let fref = c.resolve_field_ref(&field)?;
            let prev = c.async_tasks.remove(&fref);
            let val = c.typed_value_by_ref(&fref)?;
            let tok = c.begin_async_for_ref(&fref)?;
            Some((fref, prev, val, tok))
        });
        let Some((fref, prev, val, tok)) = setup else {
            return false;
        };
        if let Some((_, prev_task)) = prev {
            prev_task.cancel();
        }
        let vid = tok.validation_id;
        let fref_for_task = fref.clone();
        let spawned = spawn(async move {
            if delay_ms > 0 {
                sleep(delay_ms).await;
            }
            let still_active = ctrl.is_alive()
                && ctrl.with_untracked(|c| {
                    c.active_validation_id_for(&tok.target) == Some(tok.validation_id)
                });
            if !still_active {
                return;
            }
            let outcome = validator(val).await;
            if ctrl.is_alive() {
                ctrl.with_mut(|c| {
                    let _ = c.apply_async_for_token(&tok, outcome);
                    if c.async_tasks
                        .get(&fref_for_task)
                        .is_some_and(|(id, _)| *id == vid)
                    {
                        c.async_tasks.remove(&fref_for_task);
                    }
                });
            }
        });
        let Some(task) = spawned else {
            ctrl.with_mut(|c| c.cancel_async_for_ref(&fref));
            return false;
        };
        let stale = ctrl.with_mut(|c| {
            if c.active_validation_id_for(&fref) != Some(vid) {
                return Some(task);
            }
            c.async_tasks
                .insert(fref, (vid, task))
                .map(|(_, replaced)| replaced)
        });
        if let Some(t) = stale {
            t.cancel();
        }
        true
    }

    pub(crate) fn begin_async_for_ref(&mut self, fref: &FieldRef) -> Option<FieldValidationToken> {
        let (validation_id, generation) = match fref {
            FieldRef::Scalar(name) => {
                let t = self.state.begin_async_validation(name)?;
                (t.validation_id(), t.generation)
            }
            FieldRef::ArrayCell {
                array,
                row_id,
                subfield,
            } => {
                let t = self
                    .arrays
                    .get_mut(array)?
                    .begin_async_validation(*row_id, subfield)?;
                (t.validation_id(), t.generation)
            }
        };
        Some(FieldValidationToken {
            target: fref.clone(),
            validation_id,
            generation,
        })
    }

    /// Returns the in-flight validation ID of `fref` (`Some(0)` when idle, `None` if removed).
    pub(crate) fn active_validation_id_for(&self, fref: &FieldRef) -> Option<u64> {
        match fref {
            FieldRef::Scalar(name) => self.state.field_active_validation_id(name),
            FieldRef::ArrayCell {
                array,
                row_id,
                subfield,
            } => self
                .arrays
                .get(array)?
                .active_validation_id(*row_id, subfield),
        }
    }

    fn cancel_async_for_ref(&mut self, fref: &FieldRef) {
        match fref {
            FieldRef::Scalar(name) => {
                let _ = self.state.cancel_async_validation(name);
            }
            FieldRef::ArrayCell {
                array,
                row_id,
                subfield,
            } => {
                if let Some(a) = self.arrays.get_mut(array) {
                    let _ = a.cancel_async_validation(*row_id, subfield);
                }
            }
        }
    }

    fn apply_async_for_token(
        &mut self,
        tok: &FieldValidationToken,
        res: Result<(), String>,
    ) -> bool {
        match &tok.target {
            FieldRef::Scalar(name) => self.state.apply_async_result(
                ValidationToken {
                    field_id: name.clone(),
                    generation: tok.generation,
                    validation_id: tok.validation_id,
                },
                res,
            ),
            FieldRef::ArrayCell {
                array,
                row_id,
                subfield,
            } => self.arrays.get_mut(array).is_some_and(|a| {
                a.apply_async_result(
                    &ArrayValidationToken {
                        array: array.clone(),
                        row_id: *row_id,
                        subfield: subfield.clone(),
                        generation: tok.generation,
                        validation_id: tok.validation_id,
                    },
                    res,
                )
            }),
        }
    }

    pub(crate) fn cancel_async_task_for(&mut self, fref: &FieldRef) {
        if let Some((_, task)) = self.async_tasks.remove(fref) {
            task.cancel();
        }
    }
}
