//! Shared panel chrome (card, headings, readouts) and the gesture-log hook every panel uses.

use nativeview_gestures::view::{Gesture, GestureEventType};
use nativeview_gestures::{
    CustomEvent, GestureEvent, LongPressEvent, PanEvent, PinchEvent, RotateEvent,
    StateChangeEvent, SwipeEvent, TapEvent,
};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_ui::use_theme;
use nativeview_view::{AnyView, View, view};

use crate::state::GestureLog;

/// A typed gesture event that converts back into the [`GestureEvent`] the log records.
pub trait Loggable: GestureEventType + Copy {
    fn event(&self) -> GestureEvent;
}

macro_rules! loggable {
    ($($variant:ident => $ty:ty),*) => {$(
        impl Loggable for $ty {
            fn event(&self) -> GestureEvent {
                GestureEvent::$variant(*self)
            }
        }
    )*};
}

loggable!(Tap => TapEvent, LongPress => LongPressEvent, Pan => PanEvent, Swipe => SwipeEvent,
    Pinch => PinchEvent, Rotate => RotateEvent, StateChange => StateChangeEvent,
    Custom => CustomEvent);

impl Loggable for GestureEvent {
    fn event(&self) -> GestureEvent {
        *self
    }
}

/// Adds every event of `g` to `log` under `source` (and `kind`, for custom recognizers).
pub fn logged<E: Loggable>(
    g: Gesture<E>,
    log: LocalSignal<GestureLog>,
    source: &'static str,
    kind: Option<&'static str>,
) -> Gesture<E> {
    g.on_state(move |e, _| log.with_mut(|l| l.record(source, kind, &e.event())))
}

pub fn title_style() -> TypedStyle {
    let t = use_theme();
    TypedStyle::new().font_size(15.0).font_weight(650).color(t.text.primary)
}

pub fn caption_style() -> TypedStyle {
    let t = use_theme();
    TypedStyle::new().font_size(12.0).line_height_ratio(1.35).color(t.text.secondary)
}

pub fn readout_style() -> TypedStyle {
    let t = use_theme();
    TypedStyle::new()
        .font_size(12.0)
        .font_weight(550)
        .color(t.text.primary)
        .padding_xy(10.0, 6.0)
        .radius(8.0)
        .bg(t.surface.sunken)
}

/// One showcase panel: a raised card with a title, the composition it demonstrates, and `content`.
pub fn panel(test_id: &'static str, title: &'static str, recipe: &'static str, content: AnyView) -> impl View {
    view! {
        Node(
            test_id: test_id,
            style: move || {
                let t = use_theme();
                TypedStyle::col()
                    .flex_grow(1.0)
                    .flex_shrink(1.0)
                    .flex_basis_px(420.0)
                    .min_width_px(0.0)
                    .padding(16.0)
                    .gap(12.0)
                    .radius(16.0)
                    .border(1.0, t.border.subtle)
                    .bg(t.surface.raised)
            },
        ) {
            Node(style: TypedStyle::col().width_pct(100.0).gap(4.0)) {
                Text(title, style: title_style)
                Text(recipe, style: caption_style)
            }
            {content}
        }
    }
}
