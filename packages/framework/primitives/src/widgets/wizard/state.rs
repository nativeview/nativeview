//! Headless multi-step wizard state machine ([`WizardState`]) supporting linear & non-linear
//! flows, per-step [`StepStatus`], sync & async guarded validation with stale-ticket rejection,
//! direction-aware step transitions, and optional-step skipping.

/// Lifecycle status of a single step inside [`WizardState`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StepStatus {
    /// Step has not been completed yet.
    #[default]
    Pending,
    /// Step is currently active.
    Current,
    /// Step passed validation and completed.
    Complete,
    /// Step failed validation and requires user attention.
    Error,
    /// Optional step was explicitly skipped.
    Skipped,
}

/// Direction of the most recent step transition (drives direction-aware step animations).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WizardDirection {
    /// Moving forward toward later steps.
    #[default]
    Forward,
    /// Moving backward toward earlier steps.
    Backward,
}

impl WizardDirection {
    /// Stable string identifier for `data-direction` attributes.
    #[inline]
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Forward => "forward",
            Self::Backward => "backward",
        }
    }
}

/// Navigation mode governing direct step jumping in [`WizardState`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WizardMode {
    /// Users must validate and complete earlier required steps before jumping forward (jumping
    /// backward to already-visited steps is always permitted).
    #[default]
    Linear,
    /// Users may jump directly to any enabled step in any order.
    NonLinear,
}

/// Descriptor for one step inside a [`WizardState`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WizardStep {
    /// Stable identifier (e.g. `"account"`, `"billing"`, `"review"`).
    pub id: String,
    /// Human-readable step title.
    pub title: String,
    /// Optional supporting subtitle/description.
    pub description: Option<String>,
    /// When `true`, users may skip this step without validating.
    pub optional: bool,
    /// When `true`, navigation skips over this step and users cannot jump to it.
    pub disabled: bool,
    /// Current per-step status.
    pub status: StepStatus,
}

impl WizardStep {
    /// Creates an enabled, required, [`StepStatus::Pending`] step.
    pub fn new(id: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            description: None,
            optional: false,
            disabled: false,
            status: StepStatus::Pending,
        }
    }

    /// Attaches a supporting description string.
    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Marks whether this step is optional (skippable).
    #[inline]
    pub const fn with_optional(mut self, optional: bool) -> Self {
        self.optional = optional;
        self
    }

    /// Marks whether this step is disabled.
    #[inline]
    pub const fn with_disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Sets the initial [`StepStatus`].
    #[inline]
    pub const fn with_status(mut self, status: StepStatus) -> Self {
        self.status = status;
        self
    }
}

/// Outcome returned by sync or async step validation guards.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WizardValidationResult {
    /// Current step is valid and may advance.
    Valid,
    /// Current step is invalid with a user-facing error message.
    Invalid(String),
}

/// Generation-stamped token for async/deferred step validation; stale tickets from superseded or
/// cancelled transitions are cleanly ignored by [`WizardState::resolve_validation`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ValidationTicket {
    /// Step index that initiated validation.
    pub step_index: usize,
    /// Explicit destination step (`None` = advance to next enabled step or finish wizard).
    pub target_index: Option<usize>,
    /// Monotonic generation guard rejecting stale completions.
    pub generation: u64,
}

/// Pure, deterministic headless multi-step wizard state machine.
#[derive(Debug, Clone)]
pub struct WizardState {
    steps: Vec<WizardStep>,
    current: usize,
    mode: WizardMode,
    direction: WizardDirection,
    validating: bool,
    validation_gen: u64,
    error: Option<String>,
    completed: bool,
}

impl WizardState {
    /// Creates a new [`WizardState`] in [`WizardMode::Linear`], activating the first enabled step.
    #[must_use]
    pub fn new(mut steps: Vec<WizardStep>) -> Self {
        let first_enabled = steps.iter().position(|s| !s.disabled).unwrap_or(0);
        if let Some(step) = steps.get_mut(first_enabled)
            && !step.disabled
        {
            step.status = StepStatus::Current;
        }
        Self {
            steps,
            current: first_enabled,
            mode: WizardMode::Linear,
            direction: WizardDirection::Forward,
            validating: false,
            validation_gen: 0,
            error: None,
            completed: false,
        }
    }

    /// Configures [`WizardMode::Linear`] vs [`WizardMode::NonLinear`].
    #[must_use]
    pub const fn with_mode(mut self, mode: WizardMode) -> Self {
        self.mode = mode;
        self
    }

    /// Sets the initial active step index (clamped to the nearest enabled step if valid).
    #[must_use]
    pub fn with_initial_step(mut self, index: usize) -> Self {
        if let Some(target) = self.steps.get(index)
            && !target.disabled
        {
            if let Some(prev) = self.steps.get_mut(self.current)
                && prev.status == StepStatus::Current
            {
                prev.status = StepStatus::Pending;
            }
            self.current = index;
            if let Some(cur) = self.steps.get_mut(index) {
                cur.status = StepStatus::Current;
            }
        }
        self
    }

    /// Slice of all configured steps.
    #[inline]
    #[must_use]
    pub fn steps(&self) -> &[WizardStep] {
        &self.steps
    }

    /// Number of steps in the wizard.
    #[inline]
    #[must_use]
    pub fn len(&self) -> usize {
        self.steps.len()
    }

    /// Returns `true` when zero steps are configured.
    #[inline]
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.steps.is_empty()
    }

    /// Active step index.
    #[inline]
    #[must_use]
    pub const fn current_index(&self) -> usize {
        self.current
    }

    /// Reference to the active [`WizardStep`], if any.
    #[inline]
    #[must_use]
    pub fn current_step(&self) -> Option<&WizardStep> {
        self.steps.get(self.current)
    }

    /// Configured navigation mode.
    #[inline]
    #[must_use]
    pub const fn mode(&self) -> WizardMode {
        self.mode
    }

    /// Direction of the latest step transition (`Forward` or `Backward`).
    #[inline]
    #[must_use]
    pub const fn direction(&self) -> WizardDirection {
        self.direction
    }

    /// Returns `true` while an async/guarded transition is in flight.
    #[inline]
    #[must_use]
    pub const fn is_validating(&self) -> bool {
        self.validating
    }

    /// Latest validation error message, if any.
    #[inline]
    #[must_use]
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// Returns `true` once the final step has been validated and submitted.
    #[inline]
    #[must_use]
    pub const fn is_completed(&self) -> bool {
        self.completed
    }

    /// Number of steps currently marked [`StepStatus::Complete`] or [`StepStatus::Skipped`].
    #[must_use]
    pub fn completed_count(&self) -> usize {
        self.steps
            .iter()
            .filter(|s| matches!(s.status, StepStatus::Complete | StepStatus::Skipped))
            .count()
    }

    /// Normalized completion progress ratio in `0.0..=1.0`.
    #[must_use]
    pub fn progress_ratio(&self) -> f32 {
        let enabled = self.steps.iter().filter(|s| !s.disabled).count();
        if enabled == 0 {
            return 0.0;
        }
        if self.completed {
            return 1.0;
        }
        let done = self.completed_count().min(enabled);
        (done as f32 / enabled as f32).clamp(0.0, 1.0)
    }

    /// Finds the next enabled step strictly after `index`.
    #[must_use]
    pub fn next_enabled_after(&self, index: usize) -> Option<usize> {
        let start = index.saturating_add(1);
        (start..self.steps.len()).find(|&i| !self.steps[i].disabled)
    }

    /// Finds the previous enabled step strictly before `index`.
    #[must_use]
    pub fn prev_enabled_before(&self, index: usize) -> Option<usize> {
        (0..index.min(self.steps.len()))
            .rev()
            .find(|&i| !self.steps[i].disabled)
    }

    /// Returns `true` when there is no earlier enabled step.
    #[inline]
    #[must_use]
    pub fn is_first(&self) -> bool {
        self.prev_enabled_before(self.current).is_none()
    }

    /// Returns `true` when there is no later enabled step.
    #[inline]
    #[must_use]
    pub fn is_last(&self) -> bool {
        self.next_enabled_after(self.current).is_none()
    }

    /// Returns `true` when going backward is permitted.
    #[inline]
    #[must_use]
    pub fn can_go_back(&self) -> bool {
        !self.validating && self.prev_enabled_before(self.current).is_some()
    }

    /// Returns `true` when advancing or submitting from the current step is permitted.
    #[inline]
    #[must_use]
    pub fn can_advance(&self) -> bool {
        !self.validating && self.current_step().is_some_and(|s| !s.disabled)
    }

    /// Returns `true` when jumping directly to `target` is permitted under the active [`WizardMode`].
    #[must_use]
    pub fn can_jump_to(&self, target: usize) -> bool {
        if self.validating || target >= self.steps.len() || target == self.current {
            return false;
        }
        if self.steps[target].disabled {
            return false;
        }
        match self.mode {
            WizardMode::NonLinear => true,
            WizardMode::Linear => {
                if target < self.current {
                    return true;
                }
                // In Linear mode, forward jumping is allowed only if every enabled step strictly
                // before `target` is already Complete, Skipped, or optional.
                self.steps.iter().take(target).all(|s| {
                    s.disabled
                        || s.optional
                        || matches!(s.status, StepStatus::Complete | StepStatus::Skipped)
                })
            }
        }
    }

    /// Updates the step list reactively while preserving existing [`StepStatus`] values by
    /// `step.id` and keeping the active step anchored by `step.id` (falling back to the nearest
    /// enabled step when removed or newly disabled).
    pub fn set_steps(&mut self, mut steps: Vec<WizardStep>) {
        for step in &mut steps {
            if step.status == StepStatus::Pending
                && let Some(old) = self.steps.iter().find(|old| old.id == step.id)
            {
                step.status = old.status;
            }
        }
        let kept = self.current_step().and_then(|active| {
            steps
                .iter()
                .position(|step| step.id == active.id && !step.disabled)
        });
        self.steps = steps;
        if let Some(index) = kept {
            self.current = index;
        } else {
            self.cancel_validation();
            self.error = None;
            let nearest = self.current.min(self.steps.len().saturating_sub(1));
            let next = (nearest..self.steps.len())
                .chain((0..nearest).rev())
                .find(|&i| !self.steps[i].disabled)
                .unwrap_or(0);
            self.direction = if next < self.current {
                WizardDirection::Backward
            } else {
                WizardDirection::Forward
            };
            self.current = next;
        }
        // Exactly the active step is `Current`, unless its own status says more.
        for (index, step) in self.steps.iter_mut().enumerate() {
            let is_active = index == self.current && !step.disabled;
            step.status = match step.status {
                StepStatus::Pending if is_active => StepStatus::Current,
                StepStatus::Current if !is_active => StepStatus::Pending,
                status => status,
            };
        }
        self.completed = self.completed
            && !self.steps.is_empty()
            && self.steps.iter().all(|step| {
                step.disabled || matches!(step.status, StepStatus::Complete | StepStatus::Skipped)
            });
    }

    /// Moves backward to the previous enabled step, clearing errors and cancelling any in-flight
    /// async validation ticket without overwriting persistent completion statuses.
    pub fn back(&mut self) -> bool {
        let Some(prev) = self.prev_enabled_before(self.current) else {
            return false;
        };
        self.cancel_validation();
        self.error = None;
        self.completed = false;
        if let Some(cur) = self.steps.get_mut(self.current)
            && cur.status == StepStatus::Current
        {
            cur.status = StepStatus::Pending;
        }
        self.direction = WizardDirection::Backward;
        self.current = prev;
        if let Some(next_cur) = self.steps.get_mut(prev)
            && next_cur.status == StepStatus::Pending
        {
            next_cur.status = StepStatus::Current;
        }
        true
    }

    /// Jumps directly to `target` if permitted by [`Self::can_jump_to`], updating `direction`
    /// (`Forward` vs `Backward`) and cancelling any stale in-flight validation without overwriting
    /// persistent completion statuses.
    pub fn jump_to(&mut self, target: usize) -> bool {
        if !self.can_jump_to(target) {
            return false;
        }
        self.cancel_validation();
        self.error = None;
        self.completed = false;
        if let Some(cur) = self.steps.get_mut(self.current)
            && cur.status == StepStatus::Current
        {
            cur.status = StepStatus::Pending;
        }
        self.direction = if target > self.current {
            WizardDirection::Forward
        } else {
            WizardDirection::Backward
        };
        self.current = target;
        if let Some(next_cur) = self.steps.get_mut(target)
            && next_cur.status == StepStatus::Pending
        {
            next_cur.status = StepStatus::Current;
        }
        true
    }

    /// Skips the current step when it is marked `optional`, marking it [`StepStatus::Skipped`]
    /// and advancing forward (or completing the wizard if it was the final step).
    pub fn skip_current(&mut self) -> bool {
        if self.validating
            || !self
                .current_step()
                .is_some_and(|s| s.optional && !s.disabled)
        {
            return false;
        }
        self.error = None;
        if let Some(cur) = self.steps.get_mut(self.current) {
            cur.status = StepStatus::Skipped;
        }
        self.direction = WizardDirection::Forward;
        if let Some(next) = self.next_enabled_after(self.current) {
            self.current = next;
            if let Some(step) = self.steps.get_mut(next)
                && step.status == StepStatus::Pending
            {
                step.status = StepStatus::Current;
            }
        } else {
            self.completed = true;
        }
        true
    }

    /// Synchronously validates the current step via `validate`, marking it [`StepStatus::Complete`]
    /// and advancing forward on [`WizardValidationResult::Valid`], or marking it
    /// [`StepStatus::Error`] and recording the message on [`WizardValidationResult::Invalid`].
    pub fn advance_with<F>(&mut self, validate: F) -> Result<usize, String>
    where
        F: FnOnce(&WizardStep, usize) -> WizardValidationResult,
    {
        let Some(step) = self.steps.get(self.current).cloned() else {
            return Err(String::from("No active wizard step"));
        };
        if step.disabled {
            return Err(String::from("Active wizard step is disabled"));
        }
        if self.validating {
            return Err(String::from("Validation already in progress"));
        }
        match validate(&step, self.current) {
            WizardValidationResult::Valid => {
                self.complete_and_move(None);
                Ok(self.current)
            }
            WizardValidationResult::Invalid(msg) => {
                self.mark_current_error(msg.clone());
                Err(msg)
            }
        }
    }

    /// Begins an async/deferred guarded transition from the current step, returning a
    /// generation-stamped [`ValidationTicket`] or `None` if already validating / empty.
    pub fn begin_validation(&mut self, target_index: Option<usize>) -> Option<ValidationTicket> {
        if !self.can_advance() {
            return None;
        }
        if let Some(target) = target_index
            && (target >= self.steps.len() || self.steps[target].disabled)
        {
            return None;
        }
        self.validating = true;
        self.error = None;
        self.validation_gen = self.validation_gen.wrapping_add(1).max(1);
        Some(ValidationTicket {
            step_index: self.current,
            target_index,
            generation: self.validation_gen,
        })
    }

    /// Resolves a previously issued [`ValidationTicket`]; returns `false` if the ticket is stale
    /// (superseded by a back/jump/cancel/reset) without mutating wizard state.
    pub fn resolve_validation(
        &mut self,
        ticket: ValidationTicket,
        result: WizardValidationResult,
    ) -> bool {
        if !self.validating
            || ticket.generation != self.validation_gen
            || ticket.step_index != self.current
        {
            return false;
        }
        self.validating = false;
        match result {
            WizardValidationResult::Valid => {
                self.complete_and_move(ticket.target_index);
            }
            WizardValidationResult::Invalid(msg) => {
                self.mark_current_error(msg);
            }
        }
        true
    }

    /// Cancels any in-flight validation and increments the generation counter so pending async
    /// results are ignored upon arrival.
    pub fn cancel_validation(&mut self) {
        if self.validating {
            self.validating = false;
            self.validation_gen = self.validation_gen.wrapping_add(1).max(1);
        }
    }

    /// Updates a specific step's [`StepStatus`] explicitly.
    pub fn set_step_status(&mut self, index: usize, status: StepStatus) {
        if let Some(step) = self.steps.get_mut(index) {
            step.status = status;
        }
    }

    /// Resets the wizard back to the first enabled step with all steps reset to pending.
    pub fn reset(&mut self) {
        self.cancel_validation();
        self.error = None;
        self.completed = false;
        self.direction = WizardDirection::Forward;
        for step in &mut self.steps {
            step.status = StepStatus::Pending;
        }
        let first = self.steps.iter().position(|s| !s.disabled).unwrap_or(0);
        self.current = first;
        if let Some(step) = self.steps.get_mut(first)
            && !step.disabled
        {
            step.status = StepStatus::Current;
        }
    }

    fn complete_and_move(&mut self, explicit_target: Option<usize>) {
        self.error = None;
        if let Some(cur) = self.steps.get_mut(self.current) {
            cur.status = StepStatus::Complete;
        }
        let destination = match explicit_target {
            Some(t) if t < self.steps.len() && !self.steps[t].disabled => Some(t),
            _ => self.next_enabled_after(self.current),
        };
        if let Some(next) = destination {
            self.direction = if next >= self.current {
                WizardDirection::Forward
            } else {
                WizardDirection::Backward
            };
            self.current = next;
            if let Some(step) = self.steps.get_mut(next)
                && step.status == StepStatus::Pending
            {
                step.status = StepStatus::Current;
            }
            self.completed = false;
        } else {
            self.direction = WizardDirection::Forward;
            self.completed = true;
        }
    }

    fn mark_current_error(&mut self, message: String) {
        self.error = Some(message);
        if let Some(cur) = self.steps.get_mut(self.current) {
            cur.status = StepStatus::Error;
        }
    }
}
