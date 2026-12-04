//! Zero-allocation [`nv_runtime::SurfaceRuntime`] D-pad / Select / Back input adapter for
//! `nativeview-tv`.
//!
//! [`TvRuntimeInput`] plugs directly into `SurfaceRuntime` using the core input extension points:
//! - [`InputInterceptor`]: maps D-pad arrow keys (`ArrowUp`/`ArrowDown`/`ArrowLeft`/`ArrowRight`,
//!   respecting `ev.in_text_input()` and `ev.is_composing()`) through the surface's active
//!   [`nativeview_layout::FocusTraversalPolicy`] (e.g. [`crate::SpatialFocusPolicy`]), emits
//!   synthetic `Blur` + `Focus` (`FOCUS_VISIBLE`) into [`RuntimeInputCtx::synthetic_out`], and
//!   returns [`Disposition::ConsumedPreventDefault`]; maps TV `Select`/`Enter` (outside text
//!   inputs) to a synthetic `Press` on the focused node.
//! - [`DefaultAction`]: handles unconsumed TV `Back`/`Escape`/`GoBack` strictly AFTER static #0
//!   [`nativeview_layout::CloseRequestAction`], so open modals/popovers close first via #0 and the
//!   fallback callback runs only when no overlay handled the close key.

use nativeview_abi::{FocusMove, ValidatedEvent};
use nativeview_engine::ext::input::{
    DefaultAction, Disposition, InputHookId, InputInterceptor, InputPriority, KEY_DOWN,
};
use nativeview_layout::FocusTraverseFlags;
use nativeview_store::NodeId;
use nv_runtime::{RuntimeError, RuntimeInputCtx, SurfaceRuntime};

use crate::action::{FocusDirection, RemoteAction};
use crate::throttle::RepeatThrottle;

/// Fallback callback invoked by [`TvRuntimeInput`] as a post-dispatch [`DefaultAction`] when an
/// unconsumed TV `Back` / `Escape` / `GoBack` key was not handled by the app or static #0
/// `CloseRequestAction`. Return `true` when handled.
pub type TvBackCallback = Box<dyn FnMut(Option<NodeId>) -> bool>;

/// Runtime input adapter implementing both [`InputInterceptor`] (D-pad spatial focus + Select
/// press) and [`DefaultAction`] (post-#0 Back fallback) on [`SurfaceRuntime`].
pub struct TvRuntimeInput {
    traverse_flags: FocusTraverseFlags,
    throttle: RepeatThrottle,
    on_back: Option<TvBackCallback>,
}

impl Default for TvRuntimeInput {
    fn default() -> Self {
        Self::new()
    }
}

impl TvRuntimeInput {
    /// Creates a runtime TV input adapter with [`FocusTraverseFlags::SCROLL_INTO_VIEW`] and no
    /// repeat throttle (`interval_us = 0`).
    pub fn new() -> Self {
        Self {
            traverse_flags: FocusTraverseFlags::SCROLL_INTO_VIEW,
            throttle: RepeatThrottle::new(0),
            on_back: None,
        }
    }

    /// Configures the [`FocusTraverseFlags`] forwarded to [`RuntimeInputCtx::traverse_focus`].
    #[inline]
    pub fn with_traverse_flags(mut self, flags: FocusTraverseFlags) -> Self {
        self.traverse_flags = flags;
        self
    }

    /// Configures auto-repeat rate limiting in microseconds (`0` disables rate limiting).
    #[inline]
    pub fn with_repeat_interval_us(mut self, interval_us: u64) -> Self {
        self.throttle.set_interval_us(interval_us);
        self
    }

    /// Sets the fallback callback invoked for unconsumed `Back` / `Escape` / `GoBack` keys after
    /// static #0 `CloseRequestAction`.
    pub fn with_on_back<F>(mut self, on_back: F) -> Self
    where
        F: FnMut(Option<NodeId>) -> bool + 'static,
    {
        self.on_back = Some(Box::new(on_back));
        self
    }

    /// Installs this configured [`TvRuntimeInput`] onto `runtime` as both a `KeyDown` interceptor
    /// (preserving `traverse_flags` and `repeat_interval_us`) and a `KeyDown` default action
    /// (preserving `on_back` after static `#0 CloseRequestAction`).
    pub fn install_with(
        mut self,
        runtime: &mut SurfaceRuntime,
    ) -> Result<(InputHookId, InputHookId), RuntimeError> {
        let on_back = self.on_back.take();
        let default_action = Self {
            traverse_flags: self.traverse_flags,
            throttle: RepeatThrottle::new(self.throttle.interval_us()),
            on_back,
        };
        let interceptor_id = runtime.add_input_interceptor_with_priority(
            KEY_DOWN,
            InputPriority::NORMAL,
            Box::new(self),
        )?;
        let default_id = runtime.add_default_action_with_priority(
            KEY_DOWN,
            InputPriority::NORMAL,
            Box::new(default_action),
        )?;
        Ok((interceptor_id, default_id))
    }

    /// Convenience installer registering a default [`TvRuntimeInput`] with `on_back` as both a
    /// `KeyDown` interceptor and a `KeyDown` default action.
    pub fn install<F>(
        runtime: &mut SurfaceRuntime,
        on_back: F,
    ) -> Result<(InputHookId, InputHookId), RuntimeError>
    where
        F: FnMut(Option<NodeId>) -> bool + 'static,
    {
        Self::new().with_on_back(on_back).install_with(runtime)
    }
}

#[inline]
const fn direction_to_focus_move(dir: FocusDirection) -> FocusMove {
    match dir {
        FocusDirection::Up => FocusMove::Up,
        FocusDirection::Down => FocusMove::Down,
        FocusDirection::Left => FocusMove::Left,
        FocusDirection::Right => FocusMove::Right,
    }
}

impl<'a> InputInterceptor<RuntimeInputCtx<'a>> for TvRuntimeInput {
    fn intercept(&mut self, ev: &ValidatedEvent<'_>, cx: &mut RuntimeInputCtx<'a>) -> Disposition {
        if ev.is_composing() || ev.in_text_input() || ev.meta() || ev.ctrl() || ev.alt() {
            return Disposition::PassThrough;
        }
        let Some(action) = RemoteAction::from_key_name(ev.key()) else {
            return Disposition::PassThrough;
        };
        match action {
            RemoteAction::Move(dir) => {
                if ev.shift() {
                    return Disposition::PassThrough;
                }
                if !self.throttle.admit(action, ev.repeat(), ev.timestamp().0) {
                    return Disposition::ConsumedPreventDefault;
                }
                let current = cx.focused();
                let Some(outcome) =
                    cx.traverse_focus(current, direction_to_focus_move(dir), self.traverse_flags)
                else {
                    return Disposition::PassThrough;
                };
                if let Some(next) = outcome.target {
                    cx.emit_focus_change(current, Some(next), true, ev.timestamp());
                    return Disposition::ConsumedPreventDefault;
                }
                if outcome.trapped || outcome.scrolled {
                    return Disposition::ConsumedPreventDefault;
                }
                Disposition::PassThrough
            }
            RemoteAction::Select => {
                if ev.repeat() {
                    return Disposition::ConsumedPreventDefault;
                }
                let Some(focused) = cx.focused() else {
                    return Disposition::PassThrough;
                };
                cx.emit_press(focused, ev.timestamp());
                Disposition::ConsumedPreventDefault
            }
            _ => Disposition::PassThrough,
        }
    }
}

impl<'a> DefaultAction<RuntimeInputCtx<'a>> for TvRuntimeInput {
    fn run(&mut self, ev: &ValidatedEvent<'_>, cx: &mut RuntimeInputCtx<'a>) -> Disposition {
        if ev.is_composing() || ev.meta() || ev.ctrl() || ev.alt() {
            return Disposition::PassThrough;
        }
        if RemoteAction::from_key_name(ev.key()) != Some(RemoteAction::Back) {
            return Disposition::PassThrough;
        }
        if ev.repeat() {
            return Disposition::ConsumedPreventDefault;
        }
        // Matching `WebTvController`: Back inside a focused text control blurs it first before
        // falling through to route-level `on_back` navigation.
        if ev.in_text_input()
            && let Some(focused) = cx.focused()
        {
            cx.emit_focus_change(Some(focused), None, false, ev.timestamp());
            return Disposition::ConsumedPreventDefault;
        }
        let Some(cb) = self.on_back.as_mut() else {
            return Disposition::PassThrough;
        };
        if cb(cx.focused()) {
            Disposition::ConsumedPreventDefault
        } else {
            Disposition::PassThrough
        }
    }
}
