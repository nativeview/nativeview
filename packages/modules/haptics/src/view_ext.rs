//! Ergonomic `nativeview-view` modifiers ([`NodeHapticExt`], [`haptic_modifier`]) and automatic
//! zero-alloc pre-dispatch [`InputInterceptor`](nativeview_engine::ext::input::InputInterceptor)
//! backed by [`DirectHostHandle`](nativeview_app::DirectHostHandle).
//!
//! Attaching `.haptic(...)` / `.haptic_on(...)` / `.haptic_for(...)` on any `Node` or `LeafNode`:
//! 1. Writes the packed trigger lane into the sparse 1-word `nv.haptic` table (reactively when
//!    given a dynamic `Prop<PressHaptic>`, e.g. `Switch` toggling `ToggleOn` / `ToggleOff`).
//! 2. Ensures one keyed `ViewHapticInterceptor` is installed per `ReactiveSurface` so **every**
//!    host (iOS/macOS SwiftUI, Android/Compose, Flutter, Windows, GTK, Qt, Skia desktop, and Web)
//!    fires declarative haptics pre-dispatch via its bound `NvModHapticsHostOps` with zero
//!    app boilerplate and 0 steady-state heap allocations.

use std::cell::Cell;
use std::fmt;
use std::rc::Rc;
use std::sync::Arc;

use nativeview_abi::{xxh64, InteractionEvent, NvDirectHostEnv, SurfaceToken, ValidatedEvent};
use nativeview_app::{try_use_direct_host, DirectHostHandle};
use nativeview_engine::ext::input::{Disposition, InputInterceptor, InputPriority};
use nativeview_store::{NodeId, Transaction};
use nativeview_tables::tables::Interaction;
use nativeview_view::{
    table_cleanup, table_effect, IntoProp, LeafNode, Modifier, MountCx, Node, Prop, ViewInputCtx,
};

use crate::press::{
    consume_runtime_haptic_handled, dispatch_haptic_event, HAPTICS_INPUT_KINDS,
    HAPTICS_SCROLL_KINDS,
};
use crate::spec::{
    HapticsService, ImpactStyle, InteractionHaptic, NotificationHaptic,
};
use crate::table::{
    node_haptic_packed, pack_haptic_trigger, Haptic, HapticTrigger, PressHaptic, PressPhase,
};
use crate::DirectHapticsClient;

/// Deterministic registration key (`xxh64("nv.haptic.view_interceptor", 0)`) ensuring
/// `ViewHapticInterceptor` is installed at most once per `ReactiveSurface`.
const VIEW_HAPTIC_INTERCEPTOR_KEY: u64 = xxh64(b"nv.haptic.view_interceptor", 0);

/// Pre-dispatch [`InputInterceptor`] on [`nativeview_view::ReactiveSurface`] caching the surface's
/// [`DirectHapticsClient`] across `DirectHostHandle` bind/rebind transitions (0 allocs on
/// steady-state dispatch).
struct ViewHapticInterceptor {
    host: DirectHostHandle,
    cached_env: Option<NvDirectHostEnv>,
    client: Option<DirectHapticsClient>,
}

impl ViewHapticInterceptor {
    fn new(host: DirectHostHandle) -> Self {
        Self {
            host,
            cached_env: None,
            client: None,
        }
    }

    #[inline]
    fn refresh_client(&mut self) -> Option<&DirectHapticsClient> {
        let env = self.host.peek_env();
        let unchanged = match (self.cached_env, env) {
            (None, None) => true,
            (Some(a), Some(b)) => a.same_binding(&b),
            _ => false,
        };
        if !unchanged {
            self.cached_env = env;
            self.client = env.and_then(|e| {
                // SAFETY: `DirectHostHandle` guarantees `e` stays live until `bind_direct_host(None)`
                // or surface teardown, which runs strictly before any further event dispatch.
                unsafe {
                    DirectHapticsClient::from_env(e, std::sync::Arc::clone(self.host.local_async()))
                }
            });
        }
        self.client.as_ref()
    }
}

impl<'a> InputInterceptor<ViewInputCtx<'a>> for ViewHapticInterceptor {
    #[inline]
    fn intercept(&mut self, ev: &ValidatedEvent<'_>, cx: &mut ViewInputCtx<'a>) -> Disposition {
        if consume_runtime_haptic_handled(ev) {
            return Disposition::PassThrough;
        }
        let Some(client) = self.refresh_client() else {
            return Disposition::PassThrough;
        };
        let _ = dispatch_haptic_event(cx.store(), ev, client);
        Disposition::PassThrough
    }
}

/// Ensures the surface-wide [`ViewHapticInterceptor`] is installed once on `cx` whenever a
/// [`DirectHostHandle`] is in scope.
#[inline]
fn ensure_view_haptic_interceptor(cx: &mut MountCx<'_>) {
    if let Some(host) = try_use_direct_host() {
        cx.ensure_input_interceptor_with_scroll_kinds(
            VIEW_HAPTIC_INTERCEPTOR_KEY,
            HAPTICS_INPUT_KINDS,
            HAPTICS_SCROLL_KINDS,
            InputPriority::HIGH,
            move || Box::new(ViewHapticInterceptor::new(host)),
        );
    }
}

/// Writes `style` into `trigger`'s byte lane of `nv.haptic` on `node`, detaching the row if all
/// four trigger lanes become empty.
#[inline]
fn write_trigger_lane(
    tx: &mut Transaction<'_>,
    node: NodeId,
    trigger: HapticTrigger,
    style: Option<PressHaptic>,
) {
    if !tx.store().is_live(node) {
        return;
    }
    let prev = node_haptic_packed(tx.store(), node);
    let next = pack_haptic_trigger(prev, trigger, style);
    if next == 0 {
        if prev != 0 {
            tx.detach::<Haptic>(node);
        }
    } else if next != prev || !tx.store().has::<Haptic>(node) {
        tx.edit::<Haptic>(node).packed(next);
    }
}

/// Modifier attaching a declarative haptic style to `node` (optionally fixing the [`HapticTrigger`]
/// or deriving it from `PressHaptic::default_trigger`). A `None` style clears the lane it wrote.
pub struct HapticModifier {
    trigger: Option<HapticTrigger>,
    style: Prop<Option<PressHaptic>>,
}

/// Lifts a required style prop into the optional one [`HapticModifier`] stores (a static style
/// stays static: no effect, no closure).
fn some_style(style: Prop<PressHaptic>) -> Prop<Option<PressHaptic>> {
    match style {
        Prop::Static(s) => Prop::Static(Some(s)),
        reactive => Prop::Derived(Box::new(move || Some(reactive.get()))),
    }
}

impl Modifier for HapticModifier {
    fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
        ensure_view_haptic_interceptor(cx);
        let fixed_trigger = self.trigger;

        // Opt-in `PressPhase::Down` needs `PointerDown` on every platform (including Web's lazy
        // `RootEventDelegator`). On native targets, press/long-press haptics also register
        // `PointerDown` so `LaidOutScene::resolve_pointer` emits `PointerDown` for
        // `HapticsSpec::prepare` pre-warming without forcing `PointerDown` on Web where `prepare`
        // is a no-op.
        let needs_pointer_down = if cfg!(target_arch = "wasm32") {
            fixed_trigger == Some(HapticTrigger::PressDown)
        } else {
            fixed_trigger != Some(HapticTrigger::Snap)
        };
        if needs_pointer_down {
            cx.subscribe_event_passive::<Interaction>(node, InteractionEvent::PointerDown, false);
        }
        // `HapticTrigger::Snap` passively subscribes to `ScrollEvent::Snap` ONLY when `Scroll` is
        // attached (never mutating non-scroll nodes into vertical scrollers and never installing a
        // dummy callback that forces full app re-renders).
        if fixed_trigger == Some(HapticTrigger::Snap) {
            cx.subscribe_scroll_snap_passive(node);
        }

        let active_trig = Rc::new(Cell::new(None::<HapticTrigger>));
        let active_for_cleanup = Rc::clone(&active_trig);
        table_effect(self.style, move |tx, n, style: &Option<PressHaptic>| {
            let trig = style.map(|s| fixed_trigger.unwrap_or_else(|| s.default_trigger()));
            if let Some(old) = active_trig.get()
                && Some(old) != trig
            {
                write_trigger_lane(tx, n, old, None);
            }
            if let Some(t) = trig {
                write_trigger_lane(tx, n, t, *style);
            }
            active_trig.set(trig);
        })
        .apply(cx, node);

        table_cleanup(move |tx, n| {
            if let Some(trig) = active_for_cleanup.take() {
                write_trigger_lane(tx, n, trig, None);
            }
        })
        .apply(cx, node);
    }
}

/// Builds a [`HapticModifier`] targeting an explicit [`HapticTrigger`] (useful in `ModifierList`).
#[inline]
pub fn haptic_modifier<M>(
    trigger: HapticTrigger,
    style: impl IntoProp<PressHaptic, M>,
) -> HapticModifier {
    HapticModifier {
        trigger: Some(trigger),
        style: some_style(style.into_prop()),
    }
}

/// Builds a [`HapticModifier`] using [`PressHaptic::default_trigger`] (`LongPress` → `ContextMenu`,
/// all other styles → `Press`).
#[inline]
pub fn press_haptic_modifier<M>(style: impl IntoProp<PressHaptic, M>) -> HapticModifier {
    HapticModifier {
        trigger: None,
        style: some_style(style.into_prop()),
    }
}

/// The haptic of a control's optional `haptic` prop: nothing for a static `None`, otherwise a
/// [`press_haptic_modifier`] whose lane follows the prop and is cleared while it reads `None`.
///
/// Controls push it with their built-in modifiers, before the caller's `with:` modifiers. All of
/// them then run at the same scope depth in creation order, so a caller effect that writes or
/// detaches `nv.haptic` always runs after this one and wins.
#[must_use]
pub fn opt_press_haptic_modifier<M>(
    style: impl IntoProp<Option<PressHaptic>, M>,
) -> Option<HapticModifier> {
    let style = style.into_prop();
    if matches!(style, Prop::Static(None)) {
        return None;
    }
    Some(HapticModifier {
        trigger: None,
        style,
    })
}

/// Extension trait adding `.haptic(...)`, `.haptic_on(...)`, `.haptic_down(...)`,
/// `.haptic_long_press(...)`, `.haptic_snap(...)`, and `.haptic_for(...)` to
/// [`nativeview_view::Node`] and [`nativeview_view::LeafNode`] (also resolved by `view!` named
/// arguments when in scope).
pub trait NodeHapticExt: Sized {
    /// Attaches a declarative haptic using [`PressHaptic::default_trigger`] (`Press` for
    /// selection/impact/notification/toggle; `ContextMenu` for `PressHaptic::LongPress`).
    fn haptic<M>(self, style: impl IntoProp<PressHaptic, M>) -> Self;

    /// Attaches a declarative press haptic for an explicit [`PressPhase`] (`Activate` or `Down`).
    fn haptic_on<M>(self, phase: PressPhase, style: impl IntoProp<PressHaptic, M>) -> Self;

    /// Shorthand for `.haptic_on(PressPhase::Down, style)` usable as a single `view!` named arg.
    fn haptic_down<M>(self, style: impl IntoProp<PressHaptic, M>) -> Self {
        self.haptic_on(PressPhase::Down, style)
    }

    /// Shorthand for `.haptic_for(HapticTrigger::LongPress, style)` usable as a `view!` named arg.
    fn haptic_long_press<M>(self, style: impl IntoProp<PressHaptic, M>) -> Self {
        self.haptic_for(HapticTrigger::LongPress, style)
    }

    /// Shorthand for `.haptic_for(HapticTrigger::Snap, style)` usable as a `view!` named arg.
    fn haptic_snap<M>(self, style: impl IntoProp<PressHaptic, M>) -> Self {
        self.haptic_for(HapticTrigger::Snap, style)
    }

    /// Attaches a declarative haptic for an explicit [`HapticTrigger`]
    /// (`PressActivate`, `PressDown`, `LongPress`, or `Snap`).
    fn haptic_for<M>(self, trigger: HapticTrigger, style: impl IntoProp<PressHaptic, M>) -> Self;
}

#[nativeview_view::origins(callers)]
impl NodeHapticExt for Node {
    #[inline]
    fn haptic<M>(self, style: impl IntoProp<PressHaptic, M>) -> Self {
        self.with(press_haptic_modifier(style))
    }

    #[inline]
    fn haptic_on<M>(self, phase: PressPhase, style: impl IntoProp<PressHaptic, M>) -> Self {
        let trigger = match phase {
            PressPhase::Activate => HapticTrigger::PressActivate,
            PressPhase::Down => HapticTrigger::PressDown,
        };
        self.with(haptic_modifier(trigger, style))
    }

    #[inline]
    fn haptic_for<M>(self, trigger: HapticTrigger, style: impl IntoProp<PressHaptic, M>) -> Self {
        self.with(haptic_modifier(trigger, style))
    }
}

#[nativeview_view::origins(callers)]
impl NodeHapticExt for LeafNode {
    #[inline]
    fn haptic<M>(self, style: impl IntoProp<PressHaptic, M>) -> Self {
        self.with(press_haptic_modifier(style))
    }

    #[inline]
    fn haptic_on<M>(self, phase: PressPhase, style: impl IntoProp<PressHaptic, M>) -> Self {
        let trigger = match phase {
            PressPhase::Activate => HapticTrigger::PressActivate,
            PressPhase::Down => HapticTrigger::PressDown,
        };
        self.with(haptic_modifier(trigger, style))
    }

    #[inline]
    fn haptic_for<M>(self, trigger: HapticTrigger, style: impl IntoProp<PressHaptic, M>) -> Self {
        self.with(haptic_modifier(trigger, style))
    }
}

/// Scope-owned imperative haptics handle returned by [`use_haptics`].
///
/// Dispatches through the active surface's [`DirectHostHandle`] (`DirectHapticsClient`) on every
/// native and Web host, falling back to a scoped `Arc<HapticsService>` context (used in headless
/// unit tests with [`crate::MemoryHaptics`]) and finally to the process-wide
/// `DirectHapticsClient::for_surface(SurfaceToken::NULL)` for standalone native apps without an
/// explicit `DirectHostHandle` binding.
#[derive(Clone)]
pub struct ViewHaptics {
    host: Option<DirectHostHandle>,
    service: Option<Arc<HapticsService>>,
}

impl fmt::Debug for ViewHaptics {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ViewHaptics")
            .field("has_host", &self.host.is_some())
            .field("has_service", &self.service.is_some())
            .finish()
    }
}

impl ViewHaptics {
    #[inline]
    fn dispatch<F, G>(&self, direct_op: F, service_op: G)
    where
        F: FnOnce(&DirectHapticsClient),
        G: FnOnce(&HapticsService),
    {
        if let Some(host) = &self.host
            && host.peek_env().is_some()
            && let Some(client) = host.client::<DirectHapticsClient>()
        {
            direct_op(&client);
            return;
        }
        if let Some(svc) = &self.service {
            service_op(svc);
            return;
        }
        if let Some(client) = DirectHapticsClient::for_surface(SurfaceToken::NULL) {
            direct_op(&client);
        }
    }

    /// Fires a physical impact haptic pulse (`Light`, `Medium`, `Heavy`, `Soft`, `Rigid`).
    #[inline]
    pub fn impact(&self, style: ImpactStyle) {
        self.dispatch(
            |c| {
                let _ = c.impact(style);
            },
            |s| {
                let _ = s.impact(style);
            },
        );
    }

    /// Fires a subtle selection-change tick haptic.
    #[inline]
    pub fn selection(&self) {
        self.dispatch(
            |c| {
                let _ = c.selection();
            },
            |s| {
                let _ = s.selection();
            },
        );
    }

    /// Fires a semantic notification haptic (`Success`, `Warning`, `Error`).
    #[inline]
    pub fn notification(&self, kind: NotificationHaptic) {
        self.dispatch(
            |c| {
                let _ = c.notification(kind);
            },
            |s| {
                let _ = s.notification(kind);
            },
        );
    }

    /// Fires a semantic UI interaction haptic.
    #[inline]
    pub fn interaction(&self, kind: InteractionHaptic) {
        self.dispatch(
            |c| {
                let _ = c.interaction(kind);
            },
            |s| {
                let _ = s.interaction(kind);
            },
        );
    }
}

/// Captures a [`ViewHaptics`] handle for imperative haptic pulses inside gesture, animation, or
/// keyboard callbacks across Web, native hosts, and headless tests.
#[must_use]
pub fn use_haptics() -> ViewHaptics {
    ViewHaptics {
        host: try_use_direct_host(),
        service: nativeview_reactive::try_use_context::<Arc<HapticsService>>(),
    }
}
