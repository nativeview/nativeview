//! Validation follows step identities while the caller edits the step list.

use super::state::{WizardState, WizardStep, WizardValidationResult};

/// A deferred validation, bound to an enabled source and optional explicit destination.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidationTicket {
    /// Stable identity of the step being validated.
    pub step_id: String,
    /// Explicit destination, or the next enabled step at completion time.
    pub target_id: Option<String>,
    generation: u64,
}

impl WizardState {
    pub(super) fn enabled_index(&self, id: &str) -> Option<usize> {
        self.steps().iter().position(|s| s.id == id && !s.disabled)
    }

    /// Synchronously validate and advance, keeping a failed step active.
    pub fn advance_with<F>(&mut self, validate: F) -> Result<usize, String>
    where
        F: FnOnce(&WizardStep, usize) -> WizardValidationResult,
    {
        let step = self.validation_source()?;
        let result = validate(step, self.current_index());
        self.apply_validation(result, None)
    }

    pub(super) fn validation_source(&self) -> Result<&WizardStep, String> {
        let step = self
            .current_step()
            .ok_or_else(|| String::from("No active wizard step"))?;
        if step.disabled {
            return Err(String::from("Active wizard step is disabled"));
        }
        if self.is_validating() {
            return Err(String::from("Validation already in progress"));
        }
        Ok(step)
    }

    pub(super) fn apply_validation(
        &mut self,
        result: WizardValidationResult,
        target: Option<usize>,
    ) -> Result<usize, String> {
        match result {
            WizardValidationResult::Valid => {
                self.complete_and_move(target);
                Ok(self.current_index())
            }
            WizardValidationResult::Invalid(msg) => {
                self.mark_current_error(msg.clone());
                Err(msg)
            }
        }
    }

    /// Begin a deferred transition. Only an explicit destination is pinned by identity.
    pub fn begin_validation(&mut self, target_index: Option<usize>) -> Option<ValidationTicket> {
        let step_id = self.validation_source().ok()?.id.clone();
        let target_id = match target_index {
            Some(index) => Some(self.steps().get(index).filter(|s| !s.disabled)?.id.clone()),
            None => None,
        };
        self.validation_gen = self.validation_gen.wrapping_add(1);
        let ticket = ValidationTicket {
            step_id,
            target_id,
            generation: self.validation_gen,
        };
        self.error = None;
        self.validation = Some(ticket.clone());
        Some(ticket)
    }

    /// Resolve only the live request. A stale completion cannot release a newer guard.
    pub fn resolve_validation(
        &mut self,
        ticket: ValidationTicket,
        result: WizardValidationResult,
    ) -> bool {
        if self.validation.as_ref() != Some(&ticket) {
            return false;
        }
        self.validation = None;
        if self.enabled_index(&ticket.step_id) != Some(self.current_index()) {
            return false;
        }
        let target = match ticket.target_id {
            Some(id) => {
                let Some(index) = self.enabled_index(&id) else {
                    return false;
                };
                Some(index)
            }
            None => None,
        };
        let _ = self.apply_validation(result, target);
        true
    }

    /// Cancel any in-flight validation, leaving its ticket unable to match a later request.
    pub fn cancel_validation(&mut self) {
        self.validation = None;
    }
}
