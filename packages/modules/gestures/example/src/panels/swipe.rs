//! Panel 2: swipe-to-dismiss cards inside a vertical scroll view. Each card's pan activates after
//! 12 dp horizontally and fails after 6 dp vertically, so vertical drags keep scrolling the list;
//! a horizontal swipe (`SwipeDirection::LEFT | RIGHT`) or a long enough drag dismisses the card.

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_gestures::SwipeDirection;
use nativeview_gestures::view::{Gesture, NodeGestureExt};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{Display, OverscrollBehavior, ScrollAxes, UserSelect};
use nativeview_ui::{Button, ButtonSize, ButtonVariant, use_theme};
use nativeview_view::{AnyView, ScrollProps, View, view};

use super::chrome::{caption_style, logged, panel, readout_style};
use crate::state::{DECK, DISMISS_DISTANCE_DP, DeckState, GestureLog, dismiss_side};

const SOURCE: &str = "Swipe";

/// Card `i`'s gesture: a horizontal pan that follows the finger and a horizontal swipe, together.
pub fn card_gesture(i: usize, deck: LocalSignal<DeckState>, log: LocalSignal<GestureLog>) -> Gesture {
    Gesture::simultaneous(
        logged(Gesture::pan(), log, SOURCE, None)
            .active_offset_x(-12.0..=12.0)
            .fail_offset_y(-6.0..=6.0)
            .on_start(move |e| deck.with_mut(|d| d.drag[i] = e.translation_x))
            .on_update(move |e| deck.with_mut(|d| d.drag[i] = e.translation_x))
            .on_end(move |e| {
                if let Some(side) = dismiss_side(e.translation_x, e.velocity_x) {
                    deck.with_mut(|d| d.dismiss(i, side));
                }
            })
            .on_finalize(move |_| deck.with_mut(|d| d.drag[i] = 0.0)),
        logged(Gesture::swipe(SwipeDirection::LEFT | SwipeDirection::RIGHT), log, SOURCE, None).on_end(
            move |e| {
                let side = if e.direction.contains(SwipeDirection::LEFT) { -1 } else { 1 };
                deck.with_mut(|d| d.dismiss(i, side));
            },
        ),
    )
}

fn card(i: usize, deck: LocalSignal<DeckState>, log: LocalSignal<GestureLog>) -> AnyView {
    let item = DECK[i];
    AnyView::new(view! {
        Node(
            test_id: format!("swipe-card-{i}"),
            gesture: card_gesture(i, deck, log),
            style: move || {
                let t = use_theme();
                let d = deck.get();
                let dx = d.drag[i];
                let fade = 1.0 - (dx.abs() / (DISMISS_DISTANCE_DP * 2.5)).min(0.6);
                let ready = dx.abs() >= DISMISS_DISTANCE_DP;
                let style = TypedStyle::row()
                    .user_select(UserSelect::None)
                    .width_pct(100.0)
                    .height_px(64.0)
                    .flex_shrink(0.0)
                    .padding_xy(14.0, 10.0)
                    .gap(12.0)
                    .align(FlexAlign::Center)
                    .radius(12.0)
                    .border(1.0, if ready { t.status.danger.border } else { t.border.subtle })
                    .bg(if ready { t.status.danger.subtle } else { t.surface.base })
                    .opacity(fade)
                    .translate_x(dx)
                    .display(if d.is_dismissed(i) { Display::None } else { Display::Flex });
                if dx == 0.0 { style.transition_transform().spring_snappy() } else { style }
            },
        ) {
            Node(
                style: move || {
                    let t = use_theme();
                    TypedStyle::row()
                        .width_px(36.0)
                        .height_px(36.0)
                        .radius(18.0)
                        .align(FlexAlign::Center)
                        .justify(FlexJustify::Center)
                        .bg(t.status.accent.subtle)
                },
            ) {
                Text(format!("{}", i + 1), style: move || TypedStyle::new().font_size(13.0).font_weight(700).color(use_theme().status.accent.text))
            }
            Node(style: TypedStyle::col().flex_grow(1.0).min_width_px(0.0).gap(2.0)) {
                Text(item.title, style: move || TypedStyle::new().font_size(14.0).font_weight(600).color(use_theme().text.primary))
                Text(item.detail, style: caption_style)
            }
        }
    })
}

pub fn swipe_panel(log: LocalSignal<GestureLog>) -> impl View {
    let deck = LocalSignal::new(DeckState::default());
    let cards: Vec<AnyView> = (0..DECK.len()).map(|i| card(i, deck, log)).collect();
    let body = AnyView::new(view! {
        Node(style: TypedStyle::col().width_pct(100.0).gap(8.0)) {
            Node(
                test_id: "swipe-list",
                with: ScrollProps::new()
                    .axes(ScrollAxes::Vertical)
                    .overscroll_behavior_y(OverscrollBehavior::Contain),
                style: move || {
                    let t = use_theme();
                    TypedStyle::col()
                        .width_pct(100.0)
                        .height_px(250.0)
                        .padding(8.0)
                        .gap(8.0)
                        .radius(12.0)
                        .border(1.0, t.border.subtle)
                        .bg(t.surface.sunken)
                },
            ) {
                {cards}
                Text(
                    move || if deck.get().remaining() == 0 { "All cards dismissed. Press Reset list." } else { "" },
                    style: caption_style,
                )
            }
            Node(
                style: TypedStyle::row()
                    .width_pct(100.0)
                    .align(FlexAlign::Center)
                    .justify(FlexJustify::SpaceBetween)
                    .gap(8.0),
            ) {
                Text(move || deck.get().status(), test_id: "swipe-status", style: move || readout_style().flex_grow(1.0).flex_shrink(1.0))
                Button(
                    test_id: "swipe-reset",
                    size: ButtonSize::Sm,
                    variant: ButtonVariant::Secondary,
                    on_press: move |()| deck.set(DeckState::default()),
                ) {
                    Text("Reset list")
                }
            }
        }
    });
    panel(
        "panel-swipe",
        "Swipe to dismiss in a scroll view",
        "Pan.active_offset_x(-12..=12).fail_offset_y(-6..=6) + Swipe(LEFT | RIGHT) on each card. Drag vertically to scroll the list, sideways to dismiss a card.",
        body,
    )
}
