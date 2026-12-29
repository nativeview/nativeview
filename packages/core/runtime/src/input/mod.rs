//! Zero-allocation input interception & post-dispatch default-action pipeline for
//! [`crate::SurfaceRuntime`].
//!
//! Reuses [`nativeview_engine::ext::input::InputInterceptor`] (X1) and
//! [`nativeview_engine::ext::input::DefaultAction`] (X2) directly via HRTB trait objects
//! (`for<'a> InputInterceptor<RuntimeInputCtx<'a>>` / `for<'a> DefaultAction<RuntimeInputCtx<'a>>`).
//!
//! Dispatch funnel order ([INV:close-request-single-path]):
//! 0. Pointer resolution: untargeted `RAW_POINTER` samples become the targeted W3C pointer stream
//!    (`LaidOutScene::resolve_pointer`: top-layer press, hit-test / capture, `PointerTable`,
//!    synthesized enter / leave / capture / `Press`); headless surfaces drop them.
//! 1. Pointer norm annotation (zero copy unless a pointer event lacks `TARGET_LOCAL_NORM`).
//! 2. Pre-dispatch [`InputInterceptor`] chain in `(priority DESC, id ASC)` order; skipped in one
//!    branch when empty or when no event in the batch matches [`InputChain::kinds_mask`], and
//!    zero-copy when every event passes through.
//! 3. App dispatch + static #0 [`nativeview_layout::CloseRequestAction`] (always before dynamic
//!    default actions) + dynamic [`DefaultAction`] chain #1..N in `(priority DESC, id ASC)` order.
//! 4. One non-recursive synthetic follow-up dispatch for events pushed into
//!    [`RuntimeInputCtx::synthetic_out`].
//! 5. The app's W3C pointer capture requests become pending captures.

mod app_clock;
mod dispatch;
mod gesture;
mod pointer;

pub(crate) use app_clock::{AppClock, HostClock};
pub(crate) use gesture::create_default_gesture_engine;
pub use gesture::{
    clear_default_gesture_engine, register_default_gesture_engine, DefaultGestureEngine,
    DefaultGestureEngineFactory,
};

use nativeview_abi::{
    EventBatchBuf, EventFlags, InteractionEvent, KeyOutcome, NodeId, SurfaceId, TimestampUs,
    ValidatedEvent, ValidatedEvents, NV_INPUT_DISPOSITION_CONSUMED,
    NV_INPUT_DISPOSITION_CONSUMED_PREVENT_DEFAULT, NV_INPUT_DISPOSITION_PASS_THROUGH,
};
use nativeview_engine::ext::input::{
    DefaultAction, Disposition, InputChain, InputHookId, InputInterceptor, InputKinds,
    InputPriority, ScrollKinds,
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

/// The disposition of the app's part of a batch: [`Disposition::ConsumedPreventDefault`] when
/// a `KeyDown` listener called `prevent_default()` ([`KeyOutcome::DefaultPrevented`]),
/// [`Disposition::Consumed`] when a listener consumed a key down without it (`dirty`, not
/// unconsumed, not a close request), else [`Disposition::PassThrough`].
pub(crate) fn app_key_disposition(
    part: ValidatedEvents<'_>,
    dirty: bool,
    close_request: bool,
    key: KeyOutcome,
) -> Disposition {
    if key.prevents_default() {
        Disposition::ConsumedPreventDefault
    } else if dirty
        && !key.is_unconsumed()
        && !close_request
        && part.iter().any(|ev| ev.interaction() == Some(InteractionEvent::KeyDown))
    {
        Disposition::Consumed
    } else {
        Disposition::PassThrough
    }
}

/// Outcome of one [`SurfaceRuntime::dispatch_events_with_outcome`] pass.
///
/// Disposition semantics (matching `NV_INPUT_DISPOSITION_*` in `nativeview-abi`):
/// - [`Disposition::PassThrough`]: neither interceptors, app `KeyDown` handlers, static `#0`
///   [`nativeview_layout::CloseRequestAction`], nor dynamic default actions consumed the batch or
///   requested `prevent_default`. Passive non-`KeyDown` dispatches handled only by the app (e.g.
///   `Press`, `Focus`) also report `PassThrough`.
/// - [`Disposition::Consumed`]: consumed without `prevent_default` by an interceptor, an app
///   `KeyDown` listener (`dirty`, not [`KeyOutcome::Unconsumed`], no close request), static
///   `#0 CloseRequestAction`, or a dynamic default action.
/// - [`Disposition::ConsumedPreventDefault`]: an app `KeyDown` listener called
///   `prevent_default()` ([`KeyOutcome::DefaultPrevented`]), any hook returned
///   [`Disposition::ConsumedPreventDefault`] OR set [`RuntimeInputCtx::prevent_default`] (even on
///   pass-through, e.g. a shortcut matcher forwarding `KeyDown` to the app while suppressing host
///   defaults). Native hosts should suppress OS default handling (system beep, history/back nav).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct InputDispatchOutcome {
    /// `true` when app state dirtied and needs a re-render on the next `tick()`.
    pub dirty: bool,
    /// `true` when scene-only state (e.g. focus-visible ring or `SCROLL_INTO_VIEW`) changed and
    /// needs a scene republish on the next `tick()`.
    pub scene_dirty: bool,
    /// Aggregate input disposition across interceptors, app, `#0` close request, and default actions.
    pub disposition: Disposition,
    /// What the pointer-resolution stage did with the batch's raw pointer samples
    /// (`NV_POINTER_OUTCOME_*`, bits 8.. of the `dispatch_events_ex` disposition word).
    pub pointer: nativeview_layout::PointerOutcomeFlags,
    /// A core gesture or the app's own scheduled work needs frames without a state change: a
    /// long press to arm, a fling to animate (the host learns the pace from the next `tick_ex`).
    pub gesture_pending: bool,
}

impl InputDispatchOutcome {
    /// Returns `true` when either app state (`dirty`) or scene state (`scene_dirty`) changed and
    /// requires a follow-up `tick()`.
    #[inline]
    pub const fn any_changed(self) -> bool {
        self.dirty || self.scene_dirty
    }

    /// Whether the host must tick soon: a change to publish or a pending core gesture.
    #[inline]
    pub const fn needs_tick(self) -> bool {
        self.any_changed() || self.gesture_pending
    }

    /// The outcome of two consecutive dispatches of one batch.
    #[inline]
    pub(crate) fn merge(self, next: Self) -> Self {
        let mut pointer = self.pointer;
        pointer.insert(next.pointer);
        Self {
            dirty: self.dirty | next.dirty,
            scene_dirty: self.scene_dirty | next.scene_dirty,
            disposition: merge_disposition(self.disposition, next.disposition),
            pointer,
            gesture_pending: self.gesture_pending | next.gesture_pending,
        }
    }
}

/// Applies `(target, modality)` to the scene via [`LaidOutScene::set_focus_in_store`] (or the
/// headless fallback), returning `true` only when focus or modality actually changed.
#[inline]
pub(crate) fn sync_focus_in_store(
    store: &NodeStore,
    scene: Option<&mut LaidOutScene<DynLayoutEngine>>,
    headless_focused: &mut Option<NodeId>,
    target: Option<NodeId>,
    modality: FocusModality,
) -> bool {
    if let Some(scene) = scene {
        let tracker = scene.interaction_tracker();
        if tracker.focused() == target && tracker.focus_modality() == modality {
            return false;
        }
        let _ = scene.set_focus_in_store(store, target, modality);
        true
    } else if *headless_focused != target {
        *headless_focused = target;
        true
    } else {
        false
    }
}

/// Synchronizes one incoming `Focus` or `Blur` event into the scene/headless focus tracker.
/// Returns `true` when scene focus/modality actually changed (only when a scene is present).
#[inline]
pub(crate) fn sync_incoming_focus_event(
    store: &NodeStore,
    scene: Option<&mut LaidOutScene<DynLayoutEngine>>,
    headless_focused: &mut Option<NodeId>,
    ev: &ValidatedEvent<'_>,
) -> bool {
    let has_scene = scene.is_some();
    let changed = match ev.interaction() {
        Some(InteractionEvent::Focus) => {
            let target = ev.node();
            // A host that repeats a focus move of the engine says nothing new: the move keeps its focus ring.
            let repeats = !ev.focus_visible()
                && scene.as_deref().is_some_and(|scene| {
                    let tracker = scene.interaction_tracker();
                    tracker.focused() == Some(target) && tracker.focus_modality() == FocusModality::Programmatic
                });
            if repeats {
                false
            } else if !target.is_null() && store.is_live(target) {
                let modality = if ev.focus_visible() {
                    FocusModality::Keyboard
                } else {
                    FocusModality::Pointer
                };
                sync_focus_in_store(store, scene, headless_focused, Some(target), modality)
            } else {
                false
            }
        }
        Some(InteractionEvent::Blur) => {
            let target = ev.node();
            let current = scene
                .as_deref()
                .map_or(*headless_focused, |s| s.interaction_tracker().focused());
            if current == Some(target) {
                sync_focus_in_store(store, scene, headless_focused, None, FocusModality::Programmatic)
            } else {
                false
            }
        }
        _ => false,
    };
    has_scene && changed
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

    /// Returns the [`SurfaceId`] currently receiving input.
    #[inline]
    pub const fn surface_id(&self) -> SurfaceId {
        self.surface_id
    }

    /// Borrows the surface's active [`NodeStore`].
    #[inline]
    pub fn store(&self) -> &NodeStore {
        self.store
    }

    /// Borrows the surface's [`LaidOutScene`] (`None` on headless surfaces).
    #[inline]
    pub fn scene(&self) -> Option<&LaidOutScene<DynLayoutEngine>> {
        self.scene.as_deref()
    }

    /// Mutably borrows the surface's [`LaidOutScene`] (`None` on headless surfaces).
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

    /// Updates the runtime's tracked focus from `from` to `to` via
    /// [`LaidOutScene::set_focus_in_store`] and appends synthetic `Blur` / `Focus`
    /// (`EventFlags::FOCUS_VISIBLE` when `focus_visible`) events into [`Self::synthetic_out`].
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
        let has_scene = self.scene.is_some();
        let changed = sync_focus_in_store(
            self.store,
            self.scene.as_deref_mut(),
            self.headless_focused,
            to,
            modality,
        );
        if has_scene && changed {
            self.scene_dirty = true;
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
        if sync_incoming_focus_event(
            self.store,
            self.scene.as_deref_mut(),
            self.headless_focused,
            ev,
        ) {
            self.scene_dirty = true;
        }
    }
}

impl SurfaceRuntime {
    /// Registers an input interceptor for `kinds` at [`InputPriority::NORMAL`].
    pub fn add_input_interceptor(
        &mut self,
        kinds: InputKinds,
        interceptor: Box<RuntimeInputInterceptor>,
    ) -> Result<InputHookId, RuntimeError> {
        self.add_input_interceptor_with_priority(kinds, InputPriority::NORMAL, interceptor)
    }

    /// Registers an input interceptor for `kinds` at `priority`.
    pub fn add_input_interceptor_with_priority(
        &mut self,
        kinds: InputKinds,
        priority: InputPriority,
        interceptor: Box<RuntimeInputInterceptor>,
    ) -> Result<InputHookId, RuntimeError> {
        self.add_input_interceptor_with_scroll_kinds(kinds, ScrollKinds::EMPTY, priority, interceptor)
    }

    /// Registers an input interceptor for both interaction `kinds` and `scroll_kinds` at `priority`.
    pub fn add_input_interceptor_with_scroll_kinds(
        &mut self,
        kinds: InputKinds,
        scroll_kinds: ScrollKinds,
        priority: InputPriority,
        interceptor: Box<RuntimeInputInterceptor>,
    ) -> Result<InputHookId, RuntimeError> {
        self.with_write(|inner| {
            Ok(inner.state.input_interceptors.push_with_scroll_kinds(
                kinds,
                scroll_kinds,
                priority,
                interceptor,
            ))
        })
    }

    /// Removes the previously registered input interceptor `id`, returning `true` if it existed.
    pub fn remove_input_interceptor(&mut self, id: InputHookId) -> Result<bool, RuntimeError> {
        let removed = self.with_write(|inner| Ok(inner.state.input_interceptors.remove(id)))?;
        let existed = removed.is_some();
        drop(removed);
        Ok(existed)
    }

    /// Registers a default-action handler for `kinds` at [`InputPriority::NORMAL`].
    pub fn add_default_action(
        &mut self,
        kinds: InputKinds,
        action: Box<RuntimeDefaultAction>,
    ) -> Result<InputHookId, RuntimeError> {
        self.add_default_action_with_priority(kinds, InputPriority::NORMAL, action)
    }

    /// Registers a default-action handler for `kinds` at `priority`.
    pub fn add_default_action_with_priority(
        &mut self,
        kinds: InputKinds,
        priority: InputPriority,
        action: Box<RuntimeDefaultAction>,
    ) -> Result<InputHookId, RuntimeError> {
        self.with_write(|inner| {
            let id = inner
                .state
                .default_actions
                .push_with_priority(kinds, priority, action);
            inner.state.needs_publish = true;
            Ok(id)
        })
    }

    /// Removes the previously registered default-action handler `id`, returning `true` if it existed.
    pub fn remove_default_action(&mut self, id: InputHookId) -> Result<bool, RuntimeError> {
        let removed = self.with_write(|inner| {
            let r = inner.state.default_actions.remove(id);
            if r.is_some() {
                inner.state.needs_publish = true;
            }
            Ok(r)
        })?;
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

    /// Dispatches a validated event batch through interceptors, the attached app, and default actions.
    pub fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> Result<bool, RuntimeError> {
        self.dispatch_events_shared(events)
    }

    /// Dispatches a validated event batch and returns the detailed [`InputDispatchOutcome`].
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
            .map(InputDispatchOutcome::any_changed)
    }

    pub(crate) fn dispatch_events_with_outcome_shared(
        &self,
        events: ValidatedEvents<'_>,
    ) -> Result<InputDispatchOutcome, RuntimeError> {
        let surface_id = self.core.surface_id;
        let (outcome, needs_wake) = self.with_write(|inner| {
            if inner.app.is_some() {
                let outcome = inner.dispatch_app_events_with_outcome(surface_id, events);
                inner.state.needs_render |= outcome.dirty;
                inner.state.needs_publish |= outcome.scene_dirty;
                return Ok((outcome, outcome.needs_tick()));
            }
            if let Some(pair) = inner.pair.as_mut() {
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

#[cfg(test)]
mod paste_disposition_tests {
    use super::*;
    use nativeview_abi::{
        EventBatchBuf, EventFlags, FrameId, KeyEventInput, NodeId, PasteEventInput, TimestampUs,
    };
    use nativeview_engine::{AppFrame, RuntimeApp, Viewport};

    struct PasteTestApp {
        prevent_paste: bool,
        prevent_key: bool,
        default_prevented: bool,
        paste_seen: usize,
    }

    impl RuntimeApp for PasteTestApp {
        fn render_frame(&mut self, _frame_id: FrameId) -> AppFrame<'_> {
            AppFrame::Clean
        }
        fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
            for ev in events.iter() {
                if ev.interaction() == Some(InteractionEvent::Paste) {
                    self.paste_seen += 1;
                    if self.prevent_paste {
                        self.default_prevented = true;
                    }
                } else if ev.interaction() == Some(InteractionEvent::KeyDown) && self.prevent_key {
                    self.default_prevented = true;
                }
            }
            true
        }
        fn take_default_prevented(&mut self) -> bool {
            core::mem::take(&mut self.default_prevented)
        }
    }

    #[test]
    fn paste_prevent_default_propagates_to_consumed_prevent_default_and_isolates_batches() {
        let mut rt = SurfaceRuntime::new(SurfaceId::ROOT, Viewport::default());
        rt.attach_app(Box::new(PasteTestApp {
            prevent_paste: true,
            prevent_key: false,
            default_prevented: false,
            paste_seen: 0,
        }))
        .expect("attach");
        let mut batch = EventBatchBuf::new();
        batch
            .try_push_paste(PasteEventInput::text(SurfaceId::ROOT, NodeId::ROOT, TimestampUs(1), "hi"))
            .expect("push paste");
        let out = rt.dispatch_events_with_outcome(batch.as_validated()).expect("dispatch");
        assert_eq!(out.disposition, Disposition::ConsumedPreventDefault);
        assert_eq!(disposition_to_abi(out.disposition), NV_INPUT_DISPOSITION_CONSUMED_PREVENT_DEFAULT);

        // Without prevent_default on Paste -> PassThrough even when a preceding KeyDown prevented default.
        let mut rt2 = SurfaceRuntime::new(SurfaceId::ROOT, Viewport::default());
        rt2.attach_app(Box::new(PasteTestApp {
            prevent_paste: false,
            prevent_key: true,
            default_prevented: false,
            paste_seen: 0,
        }))
        .expect("attach 2");
        batch.clear();
        batch
            .try_push_paste(PasteEventInput::text(SurfaceId::ROOT, NodeId::ROOT, TimestampUs(2), "plain"))
            .expect("push paste");
        let out2 = rt2.dispatch_events_with_outcome(batch.as_validated()).expect("dispatch 2");
        assert_eq!(out2.disposition, Disposition::PassThrough);

        // Mixed [KeyDown(no key_outcome prevent), Paste(no prevent)] isolates Paste slice cleanly.
        batch.clear();
        batch.push_key(
            InteractionEvent::KeyDown,
            KeyEventInput {
                surface: SurfaceId::ROOT,
                node: NodeId::ROOT,
                timestamp: TimestampUs(3),
                key: "v",
                code: "KeyV",
                flags: EventFlags::MOD_CTRL,
                key_code: 0,
            },
        );
        batch
            .try_push_paste(PasteEventInput::text(SurfaceId::ROOT, NodeId::ROOT, TimestampUs(4), "ok"))
            .expect("push paste");
        let out3 = rt2.dispatch_events_with_outcome(batch.as_validated()).expect("dispatch 3");
        assert_ne!(out3.disposition, Disposition::ConsumedPreventDefault);
    }
}
