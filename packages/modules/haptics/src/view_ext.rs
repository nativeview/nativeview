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
use std::rc::Rc;

use nativeview_abi::{xxh64, InteractionEvent, NvDirectHostEnv, ScrollEvent, ValidatedEvent};
use nativeview_app::{try_use_direct_host, DirectHostHandle};
use nativeview_engine::ext::input::{Disposition, InputInterceptor, InputPriority};
use nativeview_store::{NodeId, Transaction};
use nativeview_tables::tables::{Interaction, Scroll};
use nativeview_view::{
    table_cleanup, table_effect, IntoProp, LeafNode, Modifier, MountCx, Node, Prop,
    TypedEventModifier, ViewInputCtx,
};

use crate::press::{dispatch_haptic_event, HAPTICS_INPUT_KINDS, HAPTICS_SCROLL_KINDS};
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
/// or deriving it from `PressHaptic::default_trigger`).
pub struct HapticModifier {
    trigger: Option<HapticTrigger>,
    style: Prop<PressHaptic>,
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
            TypedEventModifier::<Interaction> {
                event: InteractionEvent::PointerDown,
                listener: Rc::new(|_| {}),
            }
            .apply(cx, node);
        }
        // `HapticTrigger::Snap` needs `ScrollEvent::Snap` subscription so lazy hosts (Web
        // `scrollsnapchange`, Skia desktop) emit snap settle events even without an explicit app
        // `on_scroll_snap` handler.
        if fixed_trigger == Some(HapticTrigger::Snap) {
            TypedEventModifier::<Scroll> {
                event: ScrollEvent::Snap,
                listener: Rc::new(|_| {}),
            }
            .apply(cx, node);
        }

        let active_trig = Rc::new(Cell::new(None::<HapticTrigger>));
        let active_for_cleanup = Rc::clone(&active_trig);
        table_effect(self.style, move |tx, n, style: &PressHaptic| {
            let trig = fixed_trigger.unwrap_or_else(|| style.default_trigger());
            if let Some(old) = active_trig.get()
                && old != trig
            {
                write_trigger_lane(tx, n, old, None);
            }
            write_trigger_lane(tx, n, trig, Some(*style));
            active_trig.set(Some(trig));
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
        style: style.into_prop(),
    }
}

/// Builds a [`HapticModifier`] using [`PressHaptic::default_trigger`] (`LongPress` → `ContextMenu`,
/// all other styles → `Press`).
#[inline]
pub fn press_haptic_modifier<M>(style: impl IntoProp<PressHaptic, M>) -> HapticModifier {
    HapticModifier {
        trigger: None,
        style: style.into_prop(),
    }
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

impl NodeHapticExt for Node {
    #[inline]
    fn haptic<M>(self, style: impl IntoProp<PressHaptic, M>) -> Self {
        self.with(press_haptic_modifier(style))
    }

    #[inline]
    fn haptic_on<M>(self, phase: PressPhase, style: impl IntoProp<PressHaptic, M>) -> Self {
        self.with(haptic_modifier(phase.to_trigger(), style))
    }

    #[inline]
    fn haptic_for<M>(self, trigger: HapticTrigger, style: impl IntoProp<PressHaptic, M>) -> Self {
        self.with(haptic_modifier(trigger, style))
    }
}

impl NodeHapticExt for LeafNode {
    #[inline]
    fn haptic<M>(self, style: impl IntoProp<PressHaptic, M>) -> Self {
        self.with(press_haptic_modifier(style))
    }

    #[inline]
    fn haptic_on<M>(self, phase: PressPhase, style: impl IntoProp<PressHaptic, M>) -> Self {
        self.with(haptic_modifier(phase.to_trigger(), style))
    }

    #[inline]
    fn haptic_for<M>(self, trigger: HapticTrigger, style: impl IntoProp<PressHaptic, M>) -> Self {
        self.with(haptic_modifier(trigger, style))
    }
}
