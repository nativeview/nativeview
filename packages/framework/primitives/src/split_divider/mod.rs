//! The divider between two sides that people resize: [`split_divider`].
//!
//! It knows nothing of what the sides are. A [`SplitHost`] says how large they are, and puts the divider where
//! [`SplitMetrics`] says. `SplitPane` and the dividers of `DockLayout` are such hosts.

mod state;
#[cfg(test)]
mod tests;

use std::rc::Rc;

use nativeview_abi::InteractionEvent;
use nativeview_reactive::{CopyProp, Memo, StoredValue, untrack};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaOrientation, AriaRole, CursorKind, Interaction, UserSelect};
use nativeview_tables::TouchAction;
use nativeview_view::{AriaProps, Modifier, OptProp, Prop, TypedEventModifier, table_effect};

use crate::focus::Orientation;
use crate::pan::{PanPhase, pan_modifier};

pub use state::{
    DEFAULT_SNAP_TOLERANCE_PX, DEFAULT_SPLIT_DETENTS, ResizeSteps, SplitKey, SplitMetrics, SplitPlace, SplitSide,
    split_detents,
};

/// Below this a pointer that is down on a divider has not moved it.
const MOVES_FROM_PX: f32 = 2.0;

/// Something that is divided in two. A cheap handle: every call works on what it is at that moment.
pub trait SplitHost: Copy + 'static {
    /// The sizes now, or `None` while people cannot move the divider. Tracks what they depend on.
    fn metrics(self) -> Option<SplitMetrics>;
    /// Puts the divider at `place`, and tells the app if that is another one.
    fn put(self, place: SplitPlace);
    /// The axis along which the two sides lie.
    fn axis(self) -> Orientation;
    /// Whether the first side is on the right of a horizontal split.
    fn is_rtl(self) -> bool;
    /// The sizes from when a pointer took the divider, until it is let go.
    fn held(self) -> Option<SplitMetrics>;
    /// Stores what [`Self::held`] returns.
    fn hold(self, held: Option<SplitMetrics>);
    /// Whether keys reach the divider now, besides the one that gives a drag up.
    fn takes_keys(self) -> bool {
        true
    }
    /// What screen readers say for the position `percent`.
    fn value_text(self, percent: f32) -> String {
        format!("{percent}%")
    }
}

/// How a divider moves.
#[derive(Clone, Copy)]
pub struct SplitDividerOptions {
    steps: CopyProp<ResizeSteps>,
    detents: Memo<Vec<f32>>,
    snap_tolerance_px: CopyProp<f32>,
}

impl SplitDividerOptions {
    /// The steps of the arrow keys, the detents ([`split_detents`]), and how near to one counts.
    pub fn new(steps: CopyProp<ResizeSteps>, snap_detents: OptProp<Vec<f32>>, snap_tolerance_px: CopyProp<f32>) -> Self {
        let snap_detents = snap_detents.into_copy();
        Self { steps, detents: Memo::new(move || split_detents(snap_detents.get())), snap_tolerance_px }
    }
}

/// Puts the divider of `host` back to where a pointer took it, and ends the drag. Returns `false` if none holds it.
pub fn cancel_split_drag(host: impl SplitHost) -> bool {
    let held = host.held();
    host.hold(None);
    if let Some(held) = held {
        host.put(held.place);
    }
    held.is_some()
}

/// Makes a node the divider of `host`: a separator that people drag and that takes the focus.
///
/// - A drag moves it, folds a side below [`SplitMetrics::fold_below_px`], and snaps to a detent at the end, unless Alt or
///   Option is held. `Escape` and a lost pointer put it back.
/// - A double click, `Delete` and `Backspace` bring the first ratio back. A single click does nothing.
/// - Arrows move it by [`ResizeSteps`], `Home` and `End` go to the limits, `Enter` and `Space` fold the smaller side and
///   open it again.
///
/// The node needs [`split_divider_style`], a place and a label.
pub fn split_divider<H: SplitHost>(host: H, options: SplitDividerOptions) -> impl Modifier {
    let metrics = Memo::new(move || host.metrics());
    let now = move || untrack(|| host.metrics());
    let value = move |of: fn(&SplitMetrics) -> f32| metrics.with(|metrics| metrics.as_ref().map(of));
    let is_movable = move || metrics.with(Option::is_some);
    // The click that ends a drag is none.
    let is_dragged = StoredValue::new(false);

    let aria = AriaProps::new()
        .role(AriaRole::Separator)
        .orientation(move || {
            Some(match host.axis() {
                Orientation::Horizontal => AriaOrientation::Vertical,
                Orientation::Vertical => AriaOrientation::Horizontal,
            })
        })
        .value_min(move || value(SplitMetrics::value_min))
        .value_max(move || value(SplitMetrics::value_max))
        .value_now(move || value(SplitMetrics::value_now))
        .value_text(move || value(SplitMetrics::value_now).map(|percent| host.value_text(percent)));
    let focus = table_effect(Prop::Derived(Box::new(is_movable)), |tx, node, &is_movable: &bool| {
        tx.edit::<Interaction>(node).focusable(is_movable).tab_index(is_movable.then_some(0));
    });

    let pan = pan_modifier(move |pan| {
        let (by, moved) = match untrack(|| host.axis()) {
            Orientation::Horizontal if untrack(|| host.is_rtl()) => (-pan.total_dx, pan.max_abs_dx),
            Orientation::Horizontal => (pan.total_dx, pan.max_abs_dx),
            Orientation::Vertical => (pan.total_dy, pan.max_abs_dy),
        };
        match pan.phase {
            PanPhase::Start => {
                is_dragged.set(false);
                host.hold(now());
            }
            PanPhase::Move => {
                if moved > MOVES_FROM_PX && by.is_finite() {
                    is_dragged.set(true);
                    if let (Some(held), Some(metrics)) = (host.held(), now()) {
                        host.put(metrics.dragged(&held, by));
                    }
                }
            }
            PanPhase::End => {
                let is_held = host.held().is_some();
                host.hold(None);
                if is_held && is_dragged.get() && !pan.alt && let Some(metrics) = now() {
                    let tolerance_px = untrack(|| options.snap_tolerance_px.get());
                    host.put(untrack(|| options.detents.with(|detents| metrics.snapped(detents, tolerance_px))));
                }
            }
            PanPhase::Cancel => {
                cancel_split_drag(host);
            }
        }
    });
    let press = TypedEventModifier::<Interaction> {
        event: InteractionEvent::Press,
        listener: Rc::new(move |cx| {
            if is_dragged.get() {
                is_dragged.set(false);
            } else if cx.event().click_count() >= 2 && let Some(metrics) = now() {
                host.put(metrics.after_key(SplitKey::Reset, 0.0));
            }
        }),
    };
    let key = TypedEventModifier::<Interaction> {
        event: InteractionEvent::KeyDown,
        listener: Rc::new(move |cx| {
            let ev = cx.event();
            if ev.is_composing() || ev.meta() || ev.ctrl() || ev.alt() {
                return;
            }
            let is_mine = if ev.key() == "Escape" {
                cancel_split_drag(host)
            } else {
                let key = SplitKey::of(ev.key(), untrack(|| host.axis()), untrack(|| host.is_rtl()));
                let metrics = now().filter(|metrics| {
                    host.takes_keys() && key.is_some_and(|key| key != SplitKey::Fold || metrics.can_fold())
                });
                if let (Some(metrics), Some(key)) = (metrics, key) {
                    // A key that is held down moves on, but does not fold and open in turn.
                    if !(ev.repeat() && key == SplitKey::Fold) {
                        host.put(metrics.after_key(key, untrack(|| options.steps.get()).px(ev.shift())));
                    }
                    true
                } else {
                    false
                }
            };
            if is_mine {
                cx.prevent_default();
                cx.stop_propagation();
            }
        }),
    };
    ((aria, focus), (pan, press, key))
}

/// What the node of a [`split_divider`] needs in its style, whatever it looks like.
#[must_use]
pub fn split_divider_style(style: TypedStyle, axis: Orientation) -> TypedStyle {
    style
        .capture_on_primary_down()
        .user_select(UserSelect::None)
        .touch_action(TouchAction::NONE)
        .cursor(match axis {
            Orientation::Horizontal => CursorKind::ColResize,
            Orientation::Vertical => CursorKind::RowResize,
        })
}
