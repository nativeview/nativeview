//! Disposed-scope-safe reactive [`WizardHandle`] and [`use_wizard`] hook backed by
//! [`super::state::WizardState`].

use std::future::Future;

use nativeview_reactive::{LocalSignal, ScopeId, current_scope_id, spawn_in_scope, untrack};

use super::state::{
    ValidationTicket, WizardDirection, WizardMode, WizardState, WizardStep, WizardValidationResult,
};

/// Disposed-scope-safe reactive `Copy` handle wrapping [`WizardState`].
#[derive(Clone, Copy)]
pub struct WizardHandle {
    state: LocalSignal<WizardState>,
    scope_id: ScopeId,
}

impl WizardHandle {
    /// Creates a reactive handle bound to the current reactive scope.
    #[must_use]
    pub fn new(state: WizardState) -> Self {
        Self {
            state: LocalSignal::new(state),
            scope_id: current_scope_id(),
        }
    }

    /// Returns `true` while the owning reactive scope is still alive.
    #[inline]
    #[must_use]
    pub fn is_alive(&self) -> bool {
        self.state.try_with_untracked(|_| ()).is_ok()
    }

    /// Reads the underlying [`WizardState`] reactively (`None` if disposed).
    #[inline]
    pub fn with<R>(&self, f: impl FnOnce(&WizardState) -> R) -> Option<R> {
        self.state.try_with(f).ok()
    }

    /// Mutates the underlying [`WizardState`] safely (`None` if disposed).
    #[inline]
    pub fn write<R>(&self, f: impl FnOnce(&mut WizardState) -> R) -> Option<R> {
        self.state.try_write(f).ok()
    }

    /// Active step index (`0` if disposed).
    #[inline]
    #[must_use]
    pub fn current_index(&self) -> usize {
        self.with(WizardState::current_index).unwrap_or(0)
    }

    /// Latest transition direction.
    #[inline]
    #[must_use]
    pub fn direction(&self) -> WizardDirection {
        self.with(WizardState::direction).unwrap_or_default()
    }

    /// Returns `true` while async validation is running.
    #[inline]
    #[must_use]
    pub fn is_validating(&self) -> bool {
        self.with(WizardState::is_validating).unwrap_or(false)
    }

    /// Returns `true` once the wizard has completed.
    #[inline]
    #[must_use]
    pub fn is_completed(&self) -> bool {
        self.with(WizardState::is_completed).unwrap_or(false)
    }

    /// Moves backward to the previous enabled step.
    #[inline]
    pub fn back(&self) -> bool {
        self.write(WizardState::back).unwrap_or(false)
    }

    /// Jumps directly to `target` when permitted.
    #[inline]
    pub fn jump_to(&self, target: usize) -> bool {
        self.write(|s| s.jump_to(target)).unwrap_or(false)
    }

    /// Skips the current optional step.
    #[inline]
    pub fn skip_current(&self) -> bool {
        self.write(WizardState::skip_current).unwrap_or(false)
    }

    /// Synchronously validates and advances.
    pub fn advance_with<F>(&self, validate: F) -> Result<usize, String>
    where
        F: FnOnce(&WizardStep, usize) -> WizardValidationResult,
    {
        // User code may inspect the handle or install its own asynchronous guard.
        let disposed = || String::from("Wizard scope disposed");
        let (step, index, generation) = untrack(|| {
            self.with(|s| {
                s.validation_source()
                    .map(|step| (step.clone(), s.current_index(), s.validation_gen))
            })
        })
        .ok_or_else(disposed)??;
        let result = validate(&step, index);
        self.write(|s| {
            if s.validation_gen != generation || s.validation_source()?.id != step.id {
                return Err(String::from("Validation superseded"));
            }
            s.apply_validation(result, None)
        })
        .ok_or_else(disposed)?
    }

    /// Advances without extra validation.
    pub fn next(&self) -> Result<usize, String> {
        self.advance_with(|_, _| WizardValidationResult::Valid)
    }

    /// Runs an async validation future scoped to the wizard's owning scope, automatically
    /// dropping stale completions if the user navigated away or the scope disposed.
    pub fn validate_and_advance_async<F>(
        &self,
        target_index: Option<usize>,
        fut: F,
    ) -> Option<ValidationTicket>
    where
        F: Future<Output = WizardValidationResult> + 'static,
    {
        let ticket = untrack(|| self.write(|s| s.begin_validation(target_index)))??;
        let completion = ticket.clone();
        let handle = *self;
        let _ = spawn_in_scope(self.scope_id, async move {
            let outcome = fut.await;
            if handle.is_alive() {
                let _ = handle.write(|s| s.resolve_validation(completion, outcome));
            }
        });
        Some(ticket)
    }

    /// Resets the wizard back to its initial step.
    #[inline]
    pub fn reset(&self) {
        let _ = self.write(WizardState::reset);
    }
}

/// Creates a scoped [`WizardHandle`] with `steps` and `mode`.
#[inline]
#[must_use]
pub fn use_wizard(steps: Vec<WizardStep>, mode: WizardMode) -> WizardHandle {
    WizardHandle::new(WizardState::new(steps).with_mode(mode))
}
