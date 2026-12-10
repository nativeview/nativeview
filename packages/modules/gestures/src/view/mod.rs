//! `view!` authoring (feature `view`): callback-bearing [`Gesture`]s and the [`NodeGestureExt`]
//! modifiers that attach them to `nativeview_view::Node` / `LeafNode`.
//!
//! Every gesture modifier of a node merges into one `nv.gesture` row (and one recognizer slot
//! table), sets the node's `touch-action` from its gestures unless the app set one, and runs its
//! callbacks wherever the host recognizes:
//!
//! - **Stage 2**: a host scene with a gesture engine (`install_gestures` / `RuntimeGestureEngine`
//!   on Skia desktop, the web host) emits `NV_TABLE_GESTURE` events; each gesture node's
//!   listeners decode them (no allocation) and run the callbacks of the recognizer slot.
//! - **Stage 3**: on a host scene without an engine, the surface recognizes itself from the
//!   pointer and trackpad events its gesture nodes subscribe to. The first Stage 2 event turns
//!   this off for the surface, so callbacks never fire twice. Stage 3 runs deadlines (long press,
//!   the double-tap window) when the next sample arrives, does not arbitrate with the host's
//!   scrolling, and reports the viewport of the surface's root trait store (the size the host
//!   last laid the root out at) to custom recognizers.
//!
//! ```
//! use nativeview_gestures::SwipeDirection;
//! use nativeview_gestures::view::{Gesture, NodeGestureExt};
//! use nativeview_view::Node;
//!
//! let card = Node::new()
//!     .on_double_tap(|e| println!("like at {}, {}", e.common.x, e.common.y))
//!     .on_swipe(SwipeDirection::LEFT, |e| println!("dismiss at {} dp/s", e.velocity_x))
//!     .simultaneous_gesture(Gesture::simultaneous(
//!         Gesture::pinch().on_update(|e| println!("scale {}", e.scale)),
//!         Gesture::rotate().on_update(|e| println!("angle {}", e.rotation_rad)),
//!     ));
//! # let _ = card;
//! ```

mod gesture;
mod handlers;
mod surface;

use std::rc::Rc;

use nativeview_abi::{GestureEventKind, InteractionEvent, NV_TABLE_GESTURE, xxh64};
use nativeview_engine::ext::input::{Disposition, InputInterceptor, InputKinds, InputPriority};
use nativeview_reactive::{ScopeId, current_scope_id, on_node_cleanup_in_scope};
use nativeview_store::NodeId;
use nativeview_tables::tables::Interaction;
use nativeview_abi::ValidatedEvent;
use nativeview_view::{
    EventCx, EventListener, LeafNode, Modifier, MountCx, Node, RawEventModifier, ViewInputCtx,
    with_mount_cx,
};

pub use gesture::{Gesture, IntoGesture};
pub use handlers::GestureEventType;

use crate::compose::TreePriority;
use crate::config::{PanConfig, SwipeDirection};
use crate::events::{LongPressEvent, PanEvent, PinchEvent, RotateEvent, SwipeEvent, TapEvent};
use surface::ViewGestures;

/// Key of the per-surface [`ViewGestures`] registry and of its Stage 3 interceptor.
const VIEW_GESTURES_KEY: u64 = xxh64(b"nv.gesture.view", 0);

const ALL_KINDS: [GestureEventKind; 8] = [
    GestureEventKind::Tap,
    GestureEventKind::LongPress,
    GestureEventKind::Pan,
    GestureEventKind::Swipe,
    GestureEventKind::Pinch,
    GestureEventKind::Rotate,
    GestureEventKind::StateChange,
    GestureEventKind::Custom,
];

const POINTER_KINDS: [InteractionEvent; 4] = [
    InteractionEvent::PointerDown,
    InteractionEvent::PointerMove,
    InteractionEvent::PointerUp,
    InteractionEvent::PointerCancel,
];

/// The Stage 3 interceptor's interaction kinds: pointer and trackpad samples.
const STAGE3_KINDS: InputKinds = InputKinds::from_raw(
    (1 << InteractionEvent::PointerDown as u32)
        | (1 << InteractionEvent::PointerMove as u32)
        | (1 << InteractionEvent::PointerUp as u32)
        | (1 << InteractionEvent::PointerCancel as u32)
        | (1 << InteractionEvent::Magnify as u32)
        | (1 << InteractionEvent::Rotate as u32),
);

/// Feeds the surface's Stage 3 engine (pass-through: the app still sees every sample).
struct Stage3(Rc<ViewGestures>);

impl<'a> InputInterceptor<ViewInputCtx<'a>> for Stage3 {
    fn intercept(&mut self, ev: &ValidatedEvent<'_>, cx: &mut ViewInputCtx<'a>) -> Disposition {
        self.0.on_input(cx.store(), ev);
        Disposition::PassThrough
    }
}

/// The modifier behind [`NodeGestureExt`]: attaches one gesture with a tree priority.
pub struct GestureModifier {
    priority: TreePriority,
    gesture: Gesture,
}

impl GestureModifier {
    /// Attaches `gesture` with `priority`.
    pub fn new(priority: TreePriority, gesture: impl IntoGesture) -> Self {
        Self {
            priority,
            gesture: gesture.into_gesture(),
        }
    }
}

impl Modifier for GestureModifier {
    fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
        let Some(state) = cx.surface_state(VIEW_GESTURES_KEY, ViewGestures::default) else {
            return;
        };
        let scope: ScopeId = current_scope_id();
        state.bind_traits();
        let (id, needs) = state.attach(cx.tx(), node, self.priority, self.gesture, scope);

        let st = Rc::clone(&state);
        let listener: EventListener = Rc::new(move |ecx: &mut EventCx<'_, ValidatedEvent<'_>>| {
            let ev = ecx.event();
            if ev.node() == node && ecx.current_target() == node {
                st.on_stage2(node, id, ev);
            }
        });
        for kind in ALL_KINDS
            .into_iter()
            .filter(|k| needs.kinds & (1 << *k as u8) != 0)
        {
            RawEventModifier {
                table: NV_TABLE_GESTURE,
                event: kind.event_id(),
                listener: Rc::clone(&listener),
            }
            .apply(cx, node);
        }

        let trackpad = [InteractionEvent::Magnify, InteractionEvent::Rotate];
        let trackpad = if needs.trackpad { &trackpad[..] } else { &[] };
        for &kind in POINTER_KINDS.iter().chain(trackpad) {
            cx.subscribe_event_passive::<Interaction>(node, kind, false);
        }
        let st = Rc::clone(&state);
        cx.ensure_input_interceptor(
            VIEW_GESTURES_KEY,
            STAGE3_KINDS,
            InputPriority::NORMAL,
            move || Box::new(Stage3(st)),
        );

        on_node_cleanup_in_scope(scope, scope, move |payload, _| {
            let detached = with_mount_cx(payload, |cx| {
                let tx = cx.tx();
                let live = tx.store().is_live(node);
                state.detach(live.then_some(tx), node, id);
            });
            if detached.is_none() {
                state.detach(None, node, id);
            }
        });
    }
}

/// Attaches gestures to `nativeview_view::Node` and `LeafNode` (also as `view!` named
/// arguments when in scope). Several gesture modifiers on one node merge (an implicit race
/// between them; `simultaneous_gesture` coexists).
pub trait NodeGestureExt: Sized {
    /// Attaches `g`; it competes with the gestures of ancestors and descendants (the innermost
    /// wins ties).
    fn gesture(self, g: impl IntoGesture) -> Self;

    /// Attaches `g`; it coexists with every other gesture, on this node and around it.
    fn simultaneous_gesture(self, g: impl IntoGesture) -> Self;

    /// Attaches `g`; descendants' gestures wait until it failed, and it cancels them when it
    /// activates.
    fn high_priority_gesture(self, g: impl IntoGesture) -> Self;

    /// `f` runs when a double tap completes.
    fn on_double_tap(self, f: impl Fn(&TapEvent) + 'static) -> Self {
        self.gesture(Gesture::double_tap().on_end(f))
    }

    /// `f` runs when a press rested long enough (the long press activates).
    fn on_long_press(self, f: impl Fn(&LongPressEvent) + 'static) -> Self {
        self.gesture(Gesture::long_press().on_start(f))
    }

    /// `f` runs when a pan in any direction activates, on every move, and when it ends
    /// (`e.common.phase` tells which).
    fn on_pan(self, f: impl Fn(&PanEvent) + 'static) -> Self {
        self.on_pan_with(PanConfig::new(), f)
    }

    /// [`Self::on_pan`] with `config` (`PanConfig::horizontal()` inside a vertical scroll view).
    fn on_pan_with(self, config: PanConfig, f: impl Fn(&PanEvent) + 'static) -> Self {
        let f = Rc::new(f);
        let (a, b) = (Rc::clone(&f), Rc::clone(&f));
        self.gesture(
            Gesture::pan()
                .config(|_| config)
                .on_start(move |e| a(e))
                .on_update(move |e| b(e))
                .on_end(move |e| f(e)),
        )
    }

    /// `f` runs when a swipe in one of `directions` is recognized.
    fn on_swipe(self, directions: SwipeDirection, f: impl Fn(&SwipeEvent) + 'static) -> Self {
        self.gesture(Gesture::swipe(directions).on_end(f))
    }

    /// `f` runs when a pinch activates, on every change, and when it ends. The pinch is a
    /// `simultaneous_gesture`, so it runs together with `on_rotate` and the node's other
    /// gestures.
    fn on_pinch(self, f: impl Fn(&PinchEvent) + 'static) -> Self {
        let f = Rc::new(f);
        let (a, b) = (Rc::clone(&f), Rc::clone(&f));
        self.simultaneous_gesture(
            Gesture::pinch()
                .on_start(move |e| a(e))
                .on_update(move |e| b(e))
                .on_end(move |e| f(e)),
        )
    }

    /// `f` runs when a rotation activates, on every change, and when it ends (a
    /// `simultaneous_gesture`, like [`Self::on_pinch`]).
    fn on_rotate(self, f: impl Fn(&RotateEvent) + 'static) -> Self {
        let f = Rc::new(f);
        let (a, b) = (Rc::clone(&f), Rc::clone(&f));
        self.simultaneous_gesture(
            Gesture::rotate()
                .on_start(move |e| a(e))
                .on_update(move |e| b(e))
                .on_end(move |e| f(e)),
        )
    }
}

macro_rules! node_gesture_ext {
    ($($ty:ty),*) => {$(
        impl NodeGestureExt for $ty {
            fn gesture(self, g: impl IntoGesture) -> Self {
                self.with(GestureModifier::new(TreePriority::Default, g))
            }

            fn simultaneous_gesture(self, g: impl IntoGesture) -> Self {
                self.with(GestureModifier::new(TreePriority::Simultaneous, g))
            }

            fn high_priority_gesture(self, g: impl IntoGesture) -> Self {
                self.with(GestureModifier::new(TreePriority::High, g))
            }
        }
    )*};
}

node_gesture_ext!(Node, LeafNode);
