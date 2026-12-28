//! IME composition guard, cursor policy (`ControlCursorPolicy` / `ControlCursorPolicyProvider`),
//! in-flight `ActivationLock`, and disabled-click shake offset helpers for [`super::Pressable`].

use nativeview_reactive::{CopyProp, LocalSignal, provide_context, try_use_context};
use nativeview_store::ValidatedEvent;
use nativeview_tables::interaction::CursorKind;
use nativeview_tables::tables::AriaRole;
use nativeview_view::{AnyView, Prop, View, component};

/// Standard W3C UI Events `keyCode` for IME composition keystrokes (`Process`).
pub const IME_PROCESS_KEY_CODE: u32 = 229;

/// Shared IME-composition guard matching `nativeview-shortcuts` and `CommandPalette`.
///
/// Returns `true` while an IME composition session is active (`isComposing`, legacy `keyCode == 229`,
/// or `"Process"` / `"Dead"` keys) so `Enter` and shortcut handlers never fire mid-composition.
#[inline]
pub fn is_ime_composition_event(ev: &ValidatedEvent<'_>) -> bool {
    ev.is_composing()
        || ev.key_code() == IME_PROCESS_KEY_CODE
        || matches!(ev.key(), "Process" | "Dead")
}

/// Cursor policy for interactive controls (`Pressable`, `Button`, links).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ControlCursorPolicy {
    /// Native desktop/app HIG convention: `Pointer` for navigation (`AriaRole::Link`), `Default`
    /// for in-place controls (`Button`, `Switch`, `Checkbox`, etc.).
    #[default]
    Semantic,
    /// Classic web convention: `Pointer` for all enabled interactive controls.
    Pointer,
    /// Always use `Default` cursor even for navigation links.
    Default,
}

impl ControlCursorPolicy {
    /// Resolves the [`CursorKind`] for a control with `role`, `disabled`, and `busy`.
    /// Disabled controls never receive `CursorKind::Pointer`.
    #[inline]
    pub const fn resolve(self, role: AriaRole, disabled: bool, busy: bool) -> CursorKind {
        if disabled {
            return CursorKind::NotAllowed;
        }
        if busy {
            return CursorKind::Default;
        }
        match self {
            Self::Semantic => match role {
                AriaRole::Link => CursorKind::Pointer,
                _ => CursorKind::Default,
            },
            Self::Pointer => CursorKind::Pointer,
            Self::Default => CursorKind::Default,
        }
    }
}

/// Provides an ambient [`ControlCursorPolicy`] to all descendant [`super::Pressable`] controls so
/// apps and themes can switch between `Semantic` (`pointer` for links, `default` for in-place
/// buttons) and `Pointer` without touching every control.
#[component]
pub fn ControlCursorPolicyProvider(
    policy: Prop<ControlCursorPolicy>,
    children: AnyView,
) -> impl View {
    provide_context(policy.into_copy());
    children
}

/// Returns the active [`ControlCursorPolicy`] from the nearest [`ControlCursorPolicyProvider`], if any.
#[inline]
pub fn try_use_control_cursor_policy() -> Option<ControlCursorPolicy> {
    try_use_context::<CopyProp<ControlCursorPolicy>>().map(|p| p.get())
}

/// Returns the active [`ControlCursorPolicy`] from the nearest [`ControlCursorPolicyProvider`],
/// defaulting to [`ControlCursorPolicy::Semantic`].
#[inline]
pub fn use_control_cursor_policy() -> ControlCursorPolicy {
    try_use_control_cursor_policy().unwrap_or_default()
}

/// Scope-owned in-flight activation lock preventing double-submission on rapid clicks or
/// `Enter`+`Space` triggers while a handler or async task is running.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ActivationLock {
    busy: LocalSignal<bool>,
}

/// RAII guard returned by [`ActivationLock::try_acquire`] that releases the lock on drop.
pub struct ActivationLockGuard {
    lock: ActivationLock,
}

impl Drop for ActivationLockGuard {
    #[inline]
    fn drop(&mut self) {
        self.lock.release();
    }
}

impl ActivationLock {
    /// Creates an unlocked [`ActivationLock`] owned by the current reactive scope.
    #[inline]
    pub fn new() -> Self {
        Self {
            busy: LocalSignal::new(false),
        }
    }

    /// Reactively returns `true` while an activation is in-flight.
    #[inline]
    pub fn is_busy(self) -> bool {
        self.busy.get()
    }

    /// Reads whether an activation is in-flight without subscribing the active reactive observer.
    #[inline]
    pub fn is_busy_untracked(self) -> bool {
        self.busy.peek()
    }

    /// Attempts to lock synchronously, returning an RAII [`ActivationLockGuard`] on success or
    /// `None` if another activation is already in-flight.
    #[inline]
    pub fn try_acquire(self) -> Option<ActivationLockGuard> {
        if self.acquire_manual() {
            Some(ActivationLockGuard { lock: self })
        } else {
            None
        }
    }

    /// Locks synchronously for async workflows; call [`Self::release`] when the work completes.
    /// Returns `false` if already locked.
    #[inline]
    pub fn acquire_manual(self) -> bool {
        if !self.busy.is_alive() || self.busy.peek() {
            return false;
        }
        let _ = self.busy.try_set(true);
        true
    }

    /// Releases the lock so subsequent activations can proceed.
    #[inline]
    pub fn release(self) {
        if self.busy.is_alive() && self.busy.peek() {
            let _ = self.busy.try_set(false);
        }
    }
}

impl Default for ActivationLock {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

/// Creates a scope-owned [`ActivationLock`] for double-click / in-flight submission protection.
#[inline]
pub fn use_activation_lock() -> ActivationLock {
    ActivationLock::new()
}

/// Duration (in milliseconds) of the subtle horizontal disabled-click shake feedback.
pub const DISABLED_SHAKE_DURATION_MS: f32 = 220.0;

/// Computes the horizontal pixel offset for a short disabled-click shake at `elapsed_ms`.
///
/// Returns `0.0` immediately when `reduced_motion == true` (`prefers-reduced-motion`) or once
/// `elapsed_ms >= DISABLED_SHAKE_DURATION_MS`.
#[inline]
pub fn disabled_shake_offset_px(elapsed_ms: f32, reduced_motion: bool) -> f32 {
    if reduced_motion
        || !elapsed_ms.is_finite()
        || elapsed_ms <= 0.0
        || elapsed_ms >= DISABLED_SHAKE_DURATION_MS
    {
        return 0.0;
    }
    let t = elapsed_ms / DISABLED_SHAKE_DURATION_MS;
    let envelope = 1.0 - t;
    let cycles = t * 3.0 * core::f32::consts::TAU;
    (cycles.sin() * 4.0 * envelope * 100.0).round() / 100.0
}
