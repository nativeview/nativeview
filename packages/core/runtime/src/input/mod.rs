//! Zero-allocation input interception & post-dispatch default-action pipeline for
//! [`crate::SurfaceRuntime`].
//!
//! Reuses [`nativeview_engine::ext::input::InputInterceptor`] (X1) and
//! [`nativeview_engine::ext::input::DefaultAction`] (X2) directly via HRTB trait objects
//! (`for<'a> InputInterceptor<RuntimeInputCtx<'a>>` / `for<'a> DefaultAction<RuntimeInputCtx<'a>>`).
//!
//! Dispatch funnel order ([INV:close-request-single-path]):
//! 1. Pointer norm annotation (zero copy unless a pointer event lacks `TARGET_LOCAL_NORM`).
//! 2. Pre-dispatch [`InputInterceptor`] chain in `(priority DESC, id ASC)` order; skipped in one
//!    branch when empty or when no event in the batch matches [`InputChain::kinds_mask`], and
//!    zero-copy when every event passes through.
//! 3. App dispatch + static #0 [`nativeview_layout::CloseRequestAction`] (always before dynamic
//!    default actions) + dynamic [`DefaultAction`] chain #1..N in `(priority DESC, id ASC)` order.
//! 4. One non-recursive synthetic follow-up dispatch for events pushed into
//!    [`RuntimeInputCtx::synthetic_out`].

mod dispatch;

use nativeview_abi::{
    EventBatchBuf, EventFlags, InteractionEvent, NodeId, SurfaceId, TimestampUs, ValidatedEvent,
    ValidatedEvents, NV_INPUT_DISPOSITION_CONSUMED,
    NV_INPUT_DISPOSITION_CONSUMED_PREVENT_DEFAULT, NV_INPUT_DISPOSITION_PASS_THROUGH,
};
use nativeview_engine::ext::input::{
    DefaultAction, Disposition, InputChain, InputHookId, InputInterceptor, InputKinds,
    InputPriority,
};
use nativeview_layout::{
    DynLayoutEngine, FocusMove, FocusTraversalOutcome, FocusTraverseFlags, LaidOutScene,
};
use nativeview_store::NodeStore;
use nativeview_tables::interaction::FocusModality;

use crate::builder::RuntimeError;
use crate::surface::SurfaceRuntime;

/// Boxed pre-dispatch interceptor type stored on [`SurfaceRuntime`].
pub type RuntimeInputInterceptor = dyn for<'a> InputInterceptor<RuntimeInputCtx<'a>>;
/// Boxed post-dispatch default action type stored on [`SurfaceRuntime`].
pub type RuntimeDefaultAction = dyn for<'a> DefaultAction<RuntimeInputCtx<'a>>;
/// Ordered chain of runtime pre-dispatch interceptors.
pub(crate) type RuntimeInterceptorChain = InputChain<RuntimeInputInterceptor>;
/// Ordered chain of runtime post-dispatch default actions.
pub(crate) type RuntimeDefaultActionChain = InputChain<RuntimeDefaultAction>;

/// Converts [`Disposition`] into its C ABI `NV_INPUT_DISPOSITION_*` word.
#[inline]
pub const fn disposition_to_abi(disposition: Disposition) -> u32 {
    match disposition {
        Disposition::PassThrough => NV_INPUT_DISPOSITION_PASS_THROUGH,
        Disposition::Consumed => NV_INPUT_DISPOSITION_CONSUMED,
        Disposition::ConsumedPreventDefault => NV_INPUT_DISPOSITION_CONSUMED_PREVENT_DEFAULT,
    }
}

/// Monotonically combines two [`Disposition`] values (`ConsumedPreventDefault > Consumed > PassThrough`).
#[inline]
pub(crate) const fn merge_disposition(a: Disposition, b: Disposition) -> Disposition {
    match (a, b) {
        (Disposition::ConsumedPreventDefault, _) | (_, Disposition::ConsumedPreventDefault) => {
            Disposition::ConsumedPreventDefault
        }
        (Disposition::Consumed, _) | (_, Disposition::Consumed) => Disposition::Consumed,
        (Disposition::PassThrough, Disposition::PassThrough) => Disposition::PassThrough,
    }
}

/// Outcome of one [`SurfaceRuntime::dispatch_events_with_outcome`] pass.
///
/// Disposition semantics:
/// - [`Disposition::PassThrough`]: neither interceptors, app key handlers, static #0 close
///   request, nor dynamic default actions consumed the batch or requested `prevent_default`.
/// - [`Disposition::Consumed`]: handled by an interceptor, an app key listener, static #0
///   [`nativeview_layout::CloseRequestAction`], or a dynamic default action without `prevent_default`.
/// - [`Disposition::ConsumedPreventDefault`]: any hook returned
///   [`Disposition::ConsumedPreventDefault`] OR set [`RuntimeInputCtx::prevent_default`] (even on
///   pass-through, e.g. a shortcut matcher forwarding `KeyDown` to the app while suppressing host
///   defaults). Native hosts should suppress OS default handling (system beep, history/back nav).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct InputDispatchOutcome {
    /// `true` when app state dirtied and needs a re-render on the next `tick()`.
    pub dirty: bool,
    /// Aggregate input disposition across interceptors, app, #0 close request, and default actions.
    pub disposition: Disposition,
}

/// Per-dispatch runtime context passed to [`InputInterceptor`]s and [`DefaultAction`]s registered
/// on [`SurfaceRuntime`].
pub struct RuntimeInputCtx<'a> {
    surface_id: SurfaceId,
    store: &'a NodeStore,
    scene: Option<&'a mut LaidOutScene<DynLayoutEngine>>,
    headless_focused: &'a mut Option<NodeId>,
    synthetic_out: &'a mut EventBatchBuf,
    /// Set by pass-through hooks (e.g. `ShortcutsRuntimeInterceptor`) to request OS/host
    /// `preventDefault()` while still forwarding the event to the app.
    pub prevent_default: bool,
    /// Set when a hook mutated scene state (e.g. scroll-into-view or focus visual state) that
    /// requires republishing the scene on the next `tick()`.
    pub scene_dirty: bool,
}

impl<'a> RuntimeInputCtx<'a> {
    #[inline]
    pub(crate) fn new(
        surface_id: SurfaceId,
        store: &'a NodeStore,
        scene: Option<&'a mut LaidOutScene<DynLayoutEngine>>,
        headless_focused: &'a mut Option<NodeId>,
        synthetic_out: &'a mut EventBatchBuf,
    ) -> Self {
        Self {
            surface_id,
            store,
            scene,
            headless_focused,
            synthetic_out,
            prevent_default: false,
            scene_dirty: false,
        }
    }

    #[inline]
    pub const fn surface_id(&self) -> SurfaceId {
        self.surface_id
    }

    #[inline]
    pub fn store(&self) -> &NodeStore {
        self.store
    }

    #[inline]
    pub fn scene(&self) -> Option<&LaidOutScene<DynLayoutEngine>> {
        self.scene.as_deref()
    }

    #[inline]
    pub fn scene_mut(&mut self) -> Option<&mut LaidOutScene<DynLayoutEngine>> {
        self.scene.as_deref_mut()
    }

    /// Currently focused node tracked on the surface's scene (or headless fallback).
    #[inline]
    pub fn focused(&self) -> Option<NodeId> {
        match self.scene.as_deref() {
            Some(scene) => scene.interaction_tracker().focused(),
            None => *self.headless_focused,
        }
    }

    /// Runs the surface's installed [`nativeview_layout::FocusTraversalPolicy`] and sets
    /// [`Self::scene_dirty`] whenever a scroll container adjusted (`outcome.scrolled`).
    /// Returns `None` on headless surfaces.
    pub fn traverse_focus(
        &mut self,
        current: Option<NodeId>,
        direction: FocusMove,
        flags: FocusTraverseFlags,
    ) -> Option<FocusTraversalOutcome> {
        let scene = self.scene.as_deref_mut()?;
        let outcome = scene.traverse_focus(self.store, current, direction, flags);
        if outcome.scrolled {
            self.scene_dirty = true;
        }
        Some(outcome)
    }

    /// Reused scratch batch for non-recursive synthetic follow-up events dispatched to the app
    /// after the current batch finishes.
    #[inline]
    pub fn synthetic_out(&mut self) -> &mut EventBatchBuf {
        self.synthetic_out
    }

    /// Updates the runtime's tracked focus from `from` to `to` and appends synthetic `Blur` /
    /// `Focus` (`EventFlags::FOCUS_VISIBLE` when `focus_visible`) events into
    /// [`Self::synthetic_out`].
    pub fn emit_focus_change(
        &mut self,
        from: Option<NodeId>,
        to: Option<NodeId>,
        focus_visible: bool,
        timestamp: TimestampUs,
    ) {
        let modality = if focus_visible {
            FocusModality::Keyboard
        } else {
            FocusModality::Pointer
        };
        if let Some(scene) = self.scene.as_deref_mut() {
            let _ = scene.set_focus_slice(to, modality);
            self.scene_dirty = true;
        } else {
            *self.headless_focused = to;
        }
        if from != to {
            if let Some(prev) = from {
                self.synthetic_out.push_blur(self.surface_id, prev, timestamp);
            }
            if let Some(next) = to {
                let flags = if focus_visible {
                    EventFlags::FOCUS_VISIBLE
                } else {
                    EventFlags::EMPTY
                };
                self.synthetic_out
                    .push_focus_with_flags(self.surface_id, next, timestamp, flags);
            }
        }
    }

    /// Appends a synthetic `Press` event targeting `target` (centered on its layout rect when
    /// available, else `(0.0, 0.0)`) into [`Self::synthetic_out`].
    pub fn emit_press(&mut self, target: NodeId, timestamp: TimestampUs) {
        let (x, y) = self
            .scene
            .as_deref()
            .and_then(|s| s.layout_of(target))
            .map_or((0.0, 0.0), |r| (r.x + r.width * 0.5, r.y + r.height * 0.5));
        self.synthetic_out
            .push_press(self.surface_id, target, timestamp, x, y);
    }

    #[inline]
    pub(crate) fn sync_incoming_focus(&mut self, ev: &ValidatedEvent<'_>) {
        match ev.interaction() {
            Some(InteractionEvent::Focus) => {
                let target = ev.node();
                if !target.is_null() && self.store.is_live(target) {
                    let modality = if ev.focus_visible() {
                        FocusModality::Keyboard
                    } else {
                        FocusModality::Pointer
                    };
                    if let Some(scene) = self.scene.as_deref_mut() {
                        let _ = scene.set_focus_slice(Some(target), modality);
                    } else {
                        *self.headless_focused = Some(target);
                    }
                }
            }
            Some(InteractionEvent::Blur) => {
                let target = ev.node();
                if self.focused() == Some(target) {
                    if let Some(scene) = self.scene.as_deref_mut() {
                        let _ = scene.set_focus_slice(None, FocusModality::Programmatic);
                    } else {
                        *self.headless_focused = None;
                    }
                }
            }
            _ => {}
        }
    }
}

impl SurfaceRuntime {
    pub fn add_input_interceptor(
        &mut self,
        kinds: InputKinds,
        interceptor: Box<RuntimeInputInterceptor>,
    ) -> Result<InputHookId, RuntimeError> {
        self.add_input_interceptor_with_priority(kinds, InputPriority::NORMAL, interceptor)
    }

    pub fn add_input_interceptor_with_priority(
        &mut self,
        kinds: InputKinds,
        priority: InputPriority,
        interceptor: Box<RuntimeInputInterceptor>,
    ) -> Result<InputHookId, RuntimeError> {
        self.with_write(|inner| {
            Ok(inner
                .state
                .input_interceptors
                .push_with_priority(kinds, priority, interceptor))
        })
    }

    pub fn remove_input_interceptor(&mut self, id: InputHookId) -> Result<bool, RuntimeError> {
        let removed = self.with_write(|inner| Ok(inner.state.input_interceptors.remove(id)))?;
        let existed = removed.is_some();
        drop(removed);
        Ok(existed)
    }

    pub fn add_default_action(
        &mut self,
        kinds: InputKinds,
        action: Box<RuntimeDefaultAction>,
    ) -> Result<InputHookId, RuntimeError> {
        self.add_default_action_with_priority(kinds, InputPriority::NORMAL, action)
    }

    pub fn add_default_action_with_priority(
        &mut self,
        kinds: InputKinds,
        priority: InputPriority,
        action: Box<RuntimeDefaultAction>,
    ) -> Result<InputHookId, RuntimeError> {
        self.with_write(|inner| {
            Ok(inner
                .state
                .default_actions
                .push_with_priority(kinds, priority, action))
        })
    }

    pub fn remove_default_action(&mut self, id: InputHookId) -> Result<bool, RuntimeError> {
        let removed = self.with_write(|inner| Ok(inner.state.default_actions.remove(id)))?;
        let existed = removed.is_some();
        drop(removed);
        Ok(existed)
    }

    /// Returns the currently focused node tracked on this surface (owner thread).
    pub fn focused_node(&self) -> Result<Option<NodeId>, RuntimeError> {
        self.check_not_poisoned()?;
        self.check_owner_thread()?;
        let _guard = self.core.lock.read_guard().ok_or(RuntimeError::SceneBusy)?;
        // SAFETY: Owner-thread affinity and reader lock serialize access to `inner`.
        let inner = unsafe { &*self.core.inner.get() };
        Ok(match inner.state.scene.as_ref() {
            Some(scene) => scene.interaction_tracker().focused(),
            None => inner.state.headless_focused,
        })
    }

    pub fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> Result<bool, RuntimeError> {
        self.dispatch_events_shared(events)
    }

    pub fn dispatch_events_with_outcome(
        &mut self,
        events: ValidatedEvents<'_>,
    ) -> Result<InputDispatchOutcome, RuntimeError> {
        self.dispatch_events_with_outcome_shared(events)
    }

    pub(crate) fn dispatch_events_shared(
        &self,
        events: ValidatedEvents<'_>,
    ) -> Result<bool, RuntimeError> {
        self.dispatch_events_with_outcome_shared(events)
            .map(|outcome| outcome.dirty)
    }

    pub(crate) fn dispatch_events_with_outcome_shared(
        &self,
        events: ValidatedEvents<'_>,
    ) -> Result<InputDispatchOutcome, RuntimeError> {
        let surface_id = self.core.surface_id;
        let (outcome, needs_wake) = self.with_write(|inner| {
            if inner.app.is_some() {
                let prev_publish = inner.state.needs_publish;
                let outcome = inner.dispatch_app_events_with_outcome(surface_id, events);
                inner.state.needs_render |= outcome.dirty;
                let publish_dirtied = !prev_publish && inner.state.needs_publish;
                return Ok((outcome, outcome.dirty || publish_dirtied));
            }
            if let Some(pair) = inner.pair.as_ref() {
                let _ = pair.send_events(events);
                return Ok((InputDispatchOutcome::default(), false));
            }
            Ok((InputDispatchOutcome::default(), false))
        })?;
        if needs_wake {
            self.core.wake.trigger();
        }
        Ok(outcome)
    }
}
