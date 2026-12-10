//! Panel 3: long-press-to-drag reorder (`Sequenced(LongPress, Pan)`). Holding a row for
//! 350 ms lifts it; the same contact then drags it, and `on_finalize` drops it into the slot it
//! is over, whether the drag ended or was cancelled.

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_gestures::view::{Gesture, NodeGestureExt};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{BoxShadow, FlexWrap, UserSelect};
use nativeview_ui::use_theme;
use nativeview_view::{AnyView, View, view};

use super::chrome::{caption_style, logged, panel, readout_style};
use crate::state::{GestureLog, LIFT_MS, REORDER_ITEMS, REORDER_PITCH, ReorderState};

const SOURCE: &str = "Reorder";
const ROW_HEIGHT: f32 = REORDER_PITCH - 6.0;

/// Item `item`'s gesture: hold to lift, then drag on the same contact.
pub fn row_gesture(item: usize, strip: LocalSignal<ReorderState>, log: LocalSignal<GestureLog>) -> Gesture {
    Gesture::sequenced(
        logged(Gesture::long_press(), log, SOURCE, None)
            .min_duration_ms(LIFT_MS)
            .on_start(move |_| strip.with_mut(|s| s.lift(item)))
            // The long press stays active until the contact lifts, so this also drops a row
            // that was lifted but never dragged.
            .on_finalize(move |_| strip.with_mut(|s| s.settle(item))),
        logged(Gesture::pan(), log, SOURCE, None)
            .on_start(move |e| strip.with_mut(|s| s.drag(item, e.translation_y)))
            .on_update(move |e| strip.with_mut(|s| s.drag(item, e.translation_y)))
            .on_end(move |e| strip.with_mut(|s| s.drag(item, e.translation_y)))
            .on_finalize(move |_| strip.with_mut(|s| s.settle(item))),
    )
}

fn row(item: usize, strip: LocalSignal<ReorderState>, log: LocalSignal<GestureLog>) -> AnyView {
    AnyView::new(view! {
        Node(
            test_id: format!("reorder-row-{item}"),
            gesture: row_gesture(item, strip, log),
            style: move || {
                let t = use_theme();
                let s = strip.get();
                let lifted = s.lifted.is_some_and(|(i, _)| i == item);
                let style = TypedStyle::row()
                    .user_select(UserSelect::None)
                    .position_absolute()
                    .inset_left_px(0.0)
                    .inset_right_px(0.0)
                    .inset_top_px(0.0)
                    .height_px(ROW_HEIGHT)
                    .padding_xy(14.0, 0.0)
                    .gap(12.0)
                    .align(FlexAlign::Center)
                    .radius(10.0)
                    .border(1.0, if lifted { t.status.accent.border } else { t.border.subtle })
                    .bg(if lifted { t.status.accent.subtle } else { t.surface.base })
                    .z_index(if lifted { 2 } else { 1 })
                    .translate_y(s.offset_of(item))
                    .scale(if lifted { 1.03 } else { 1.0 });
                if lifted {
                    style.box_shadows([BoxShadow::new(0.0, 8.0, 18.0, t.scrim.into())])
                } else {
                    style.transition_transform().spring_snappy()
                }
            },
        ) {
            Text("⋮⋮", style: move || TypedStyle::new().font_size(14.0).color(use_theme().text.tertiary))
            Text(REORDER_ITEMS[item], style: move || TypedStyle::new().flex_grow(1.0).font_size(14.0).font_weight(600).color(use_theme().text.primary))
            Text(
                move || {
                    let s = strip.get();
                    match s.lifted {
                        Some((i, _)) if i == item => format!("→ slot {}", s.target_slot().unwrap_or(0) + 1),
                        _ => format!("#{}", s.slot_of(item) + 1),
                    }
                },
                style: caption_style,
            )
        }
    })
}

pub fn reorder_panel(log: LocalSignal<GestureLog>) -> impl View {
    let strip = LocalSignal::new(ReorderState::default());
    let rows: Vec<AnyView> = (0..REORDER_ITEMS.len()).map(|i| row(i, strip, log)).collect();
    let body = AnyView::new(view! {
        Node(style: TypedStyle::col().width_pct(100.0).gap(8.0)) {
            Node(
                test_id: "reorder-strip",
                style: TypedStyle::col()
                    .position_relative()
                    .width_pct(100.0)
                    .height_px(REORDER_PITCH * REORDER_ITEMS.len() as f32 - 6.0),
            ) {
                {rows}
            }
            Node(style: TypedStyle::row().width_pct(100.0).flex_wrap(FlexWrap::Wrap).justify(FlexJustify::SpaceBetween).gap(8.0)) {
                Text(move || strip.get().order_label(), test_id: "reorder-order", style: readout_style)
                Text(
                    move || {
                        let s = strip.get();
                        match s.lifted {
                            Some((i, _)) => format!("lifted {} · moves {}", REORDER_ITEMS[i], s.moves),
                            None => format!("idle · moves {}", s.moves),
                        }
                    },
                    test_id: "reorder-status",
                    style: readout_style,
                )
            }
        }
    });
    panel(
        "panel-reorder",
        "Long press, then drag to reorder",
        "Sequenced(LongPress(350 ms), Pan). Hold a row until it lifts, then drag it without lifting the finger; on_finalize drops it into place.",
        body,
    )
}
