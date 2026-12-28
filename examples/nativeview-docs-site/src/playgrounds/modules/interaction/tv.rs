//! `module-tv`: a 10-foot cinema shelf driven by `SpatialFocusEngine`, focus-group memory, and `TvOverscanInsets`.

use nativeview_docs::{DemoPanel, demo_choice};

use crate::playgrounds::source::region;

// region: demo
use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_reactive::LocalSignal;
use nativeview_store::NodeId;
use nativeview_style::TypedStyle;
use nativeview_tables::CursorKind;
use nativeview_tables::tables::{AriaLive, AriaRole, AriaTriState, FlexWrap, Interaction, InteractionEvent, Overflow, TextOverflow, WhiteSpace};
use nativeview_tv::{
    FocusDirection, RemoteAction, SpatialFocusEngine, SpatialFocusGroupId, SpatialFocusNode,
    SpatialRect, TvOverscanInsets, WebKeyInput, WebTvPlatform, map_web_tv_key,
};
use nativeview_ui::{Button, ButtonSize, ButtonVariant, use_theme};
use nativeview_view::{AnyView, AriaProps, Node, View, component, table_fn, view};

#[derive(Clone, Copy)]
struct Show {
    id: u32,
    row: u32,
    col: u32,
    title: &'static str,
    meta: &'static str,
    tint: ColorRgba,
}

const SHOWS: [Show; 6] = [
    Show { id: 1, row: 0, col: 0, title: "Alpine Rail", meta: "Ep 3 · 14m left", tint: ColorRgba::rgb(30, 58, 138) },
    Show { id: 2, row: 0, col: 1, title: "Night Harbor", meta: "Ep 1 · 38m left", tint: ColorRgba::rgb(17, 94, 89) },
    Show { id: 3, row: 0, col: 2, title: "Glass City", meta: "Ep 6 · 9m left", tint: ColorRgba::rgb(88, 28, 135) },
    Show { id: 4, row: 1, col: 0, title: "Deep Current", meta: "4K HDR · 52m", tint: ColorRgba::rgb(12, 74, 110) },
    Show { id: 5, row: 1, col: 1, title: "Solaris Lab", meta: "4K · 44m", tint: ColorRgba::rgb(120, 53, 15) },
    Show { id: 6, row: 1, col: 2, title: "Quiet Peaks", meta: "4K HDR · 61m", tint: ColorRgba::rgb(20, 83, 45) },
];

fn node_id(id: u32) -> NodeId {
    NodeId::from_raw(id).unwrap_or(NodeId::ROOT)
}

fn build_engine() -> SpatialFocusEngine {
    let mut engine = SpatialFocusEngine::new();
    for show in SHOWS {
        let x = 16.0 + (show.col as f32) * 108.0;
        let y = 16.0 + (show.row as f32) * 84.0;
        engine.register(
            SpatialFocusNode::new(node_id(show.id), SpatialRect::new(x, y, 98.0, 68.0))
                .with_group(SpatialFocusGroupId(show.row + 1)),
        );
    }
    engine.set_focus(node_id(1));
    engine
}

fn show_for(id: u32) -> Show {
    SHOWS.iter().copied().find(|s| s.id == id).unwrap_or(SHOWS[0])
}

#[component]
pub fn CinemaShelf(show_safe_frame: LocalSignal<bool>) -> impl View {
    let engine = Rc::new(RefCell::new(build_engine()));
    let focused_id = LocalSignal::new(1_u32);
    let playing = LocalSignal::new(None::<u32>);

    let move_dir = {
        let engine = Rc::clone(&engine);
        move |dir: FocusDirection| {
            if let Some(next) = engine.borrow_mut().move_focus(dir) {
                focused_id.set(next.raw());
                playing.set(None);
            }
        }
    };
    let select_show = {
        let engine = Rc::clone(&engine);
        move |id: u32| {
            engine.borrow_mut().set_focus(node_id(id));
            focused_id.set(id);
            playing.set(Some(id));
        }
    };

    let render_row = |row_idx: u32, heading: &'static str| {
        let cards: Vec<AnyView> = SHOWS
            .iter()
            .copied()
            .filter(|s| s.row == row_idx)
            .map(|show| {
                let engine = Rc::clone(&engine);
                AnyView::new(
                    Node::new()
                        .debug_id(format!("tv-card-{}", show.id))
                        .test_id(format!("tv-card-{}", show.id))
                        .aria(
                            AriaProps::new()
                                .role(AriaRole::Option)
                                .selected(move || {
                                    if focused_id.get() == show.id {
                                        AriaTriState::True
                                    } else {
                                        AriaTriState::False
                                    }
                                }),
                        )
                        .on_press(move |_| {
                            engine.borrow_mut().set_focus(node_id(show.id));
                            focused_id.set(show.id);
                            playing.set(Some(show.id));
                        })
                        .style(move || {
                            let active = focused_id.get() == show.id;
                            TypedStyle::col()
                                .flex_grow(1.0)
                                .min_width_px(0.0)
                                .padding_xy(7.0, 9.0)
                                .gap(3.0)
                                .radius(10.0)
                                .cursor(CursorKind::Pointer)
                                .background(show.tint)
                                .border(
                                    2.0,
                                    if active {
                                        ColorRgba::rgb(255, 255, 255)
                                    } else {
                                        ColorRgba::rgba(255, 255, 255, 35)
                                    },
                                )
                        })
                        .child(view! {
                            Text(
                                show.title,
                                style: TypedStyle::new()
                                    .font_size(11.5)
                                    .font_weight(600)
                                    .white_space(WhiteSpace::NoWrap)
                                    .overflow(Overflow::Hidden)
                                    .text_overflow(TextOverflow::Ellipsis)
                                    .color(ColorRgba::rgb(248, 250, 252)),
                            )
                        })
                        .child(view! {
                            Text(
                                show.meta,
                                style: TypedStyle::new()
                                    .font_size(10.0)
                                    .white_space(WhiteSpace::NoWrap)
                                    .overflow(Overflow::Hidden)
                                    .text_overflow(TextOverflow::Ellipsis)
                                    .color(ColorRgba::rgba(226, 232, 240, 210)),
                            )
                        }),
                )
            })
            .collect();

        view! {
            Node(
                aria: AriaProps::new().role(AriaRole::Group).label(heading),
                style: TypedStyle::col().gap(5.0),
            ) {
                Text(
                    heading,
                    style: TypedStyle::new()
                        .font_size(11.0)
                        .font_weight(600)
                        .color(ColorRgba::rgba(203, 213, 225, 220)),
                )
                Node(style: TypedStyle::row().gap(6.0)) {
                    {cards}
                }
            }
        }
    };

    // Standard 5% title-safe overscan margin for this 340×192 preview (`17.0 × 9.6 px`).
    let overscan = TvOverscanInsets::for_viewport(
        340.0,
        192.0,
        TvOverscanInsets::DEFAULT_OVERSCAN_RATIO,
    );
    let inset_x = overscan.left;
    let inset_y = overscan.top;

    let on_key_move = move_dir.clone();
    let on_up = move_dir.clone();
    let on_down = move_dir.clone();
    let on_left = move_dir.clone();
    let on_right = move_dir;

    let tv_screen = Node::new()
        .test_id("tv-screen")
        .aria(
            AriaProps::new()
                .role(AriaRole::ListBox)
                .label("Living room cinema shelf")
                .active_descendant(move || Some(format!("tv-card-{}", focused_id.get()))),
        )
        .with(table_fn(|tx, node| {
            tx.edit::<Interaction>(node).focusable(true).tab_index(Some(0));
        }))
        .on_key(InteractionEvent::KeyDown, move |cx| {
            let ev = cx.event();
            let mapped = map_web_tv_key(
                WebTvPlatform::Standard,
                &WebKeyInput {
                    key: ev.key(),
                    code: ev.code(),
                    is_composing: ev.is_composing(),
                    command_modifier: ev.meta() || ev.ctrl() || ev.alt(),
                    ..WebKeyInput::default()
                },
            );
            match mapped {
                Some(RemoteAction::Move(dir)) => {
                    cx.prevent_default();
                    cx.stop_propagation();
                    on_key_move(dir);
                }
                Some(RemoteAction::Select) => {
                    cx.prevent_default();
                    cx.stop_propagation();
                    select_show(focused_id.peek());
                }
                Some(RemoteAction::Back) if playing.peek().is_some() => {
                    cx.prevent_default();
                    cx.stop_propagation();
                    playing.set(None);
                }
                _ => {}
            }
        })
        .style(move || {
            let theme = use_theme();
            TypedStyle::col()
                .position_relative()
                .padding_xy(inset_x + 6.0, inset_y + 6.0)
                .gap(10.0)
                .radius(14.0)
                .background(ColorRgba::rgb(15, 23, 42))
                .border(1.0, theme.border.default)
                .on_focus_visible_with(|p| p.ring(2.0, theme.border.focus).ring_offset(2.0))
        })
        .child(render_row(0, "Continue watching"))
        .child(render_row(1, "Documentaries"))
        .child(view! {
            Node(
                test_id: "tv-overscan-frame",
                aria: AriaProps::new().hidden(true),
                style: move || {
                    let base = TypedStyle::new()
                        .position_absolute()
                        .inset_top_px(inset_y)
                        .inset_right_px(inset_x)
                        .inset_bottom_px(inset_y)
                        .inset_left_px(inset_x)
                        .radius(8.0)
                        .pointer_events_none();
                    if show_safe_frame.get() {
                        base.border(1.0, ColorRgba::rgba(56, 189, 248, 220))
                    } else {
                        base
                    }
                },
            )
        });

    view! {
        Node(style: TypedStyle::col().width_px(340.0).max_width_pct(100.0).gap(12.0)) {
            {tv_screen}
            Node(
                style: TypedStyle::row()
                    .align_items(FlexAlign::Center)
                    .justify_content(FlexJustify::SpaceBetween)
                    .flex_wrap(FlexWrap::Wrap)
                    .gap(8.0),
            ) {
                Node(style: TypedStyle::row().align_items(FlexAlign::Center).gap(4.0)) {
                    Button(label: "◄", accessibility_label: "Move left", test_id: "tv-dpad-left", size: ButtonSize::Sm, variant: ButtonVariant::Secondary, on_press: move |()| on_left(FocusDirection::Left))
                    Button(label: "▲", accessibility_label: "Move up", test_id: "tv-dpad-up", size: ButtonSize::Sm, variant: ButtonVariant::Secondary, on_press: move |()| on_up(FocusDirection::Up))
                    Button(label: "▼", accessibility_label: "Move down", test_id: "tv-dpad-down", size: ButtonSize::Sm, variant: ButtonVariant::Secondary, on_press: move |()| on_down(FocusDirection::Down))
                    Button(label: "►", accessibility_label: "Move right", test_id: "tv-dpad-right", size: ButtonSize::Sm, variant: ButtonVariant::Secondary, on_press: move |()| on_right(FocusDirection::Right))
                }
                Button(
                    label: move || if playing.get().is_some() { "Back" } else { "Play" },
                    test_id: "tv-dpad-select",
                    size: ButtonSize::Sm,
                    variant: ButtonVariant::Primary,
                    on_press: move |()| {
                        if playing.peek().is_some() {
                            playing.set(None);
                        } else {
                            playing.set(Some(focused_id.peek()));
                        }
                    },
                )
            }
            Text(
                move || {
                    let cur = show_for(focused_id.get());
                    match playing.get() {
                        Some(id) => format!("Playing {} · press Back to browse", show_for(id).title),
                        None => format!("Focused: {} ({})", cur.title, cur.meta),
                    }
                },
                test_id: "tv-status",
                aria: AriaProps::new().live(AriaLive::Polite),
                style: move || TypedStyle::new()
                    .font_size(13.0)
                    .color(use_theme().text.secondary),
            )
        }
    }
}
// endregion: demo

const SAFE_CHOICES: [(bool, &str, &str); 2] = [
    (false, "off", "Hidden"),
    (true, "on", "Title-safe 5%"),
];

pub(super) fn source() -> &'static str {
    region(include_str!("tv.rs"), "demo")
}

#[component]
pub fn ModuleTvDemo() -> impl View {
    let show_safe = LocalSignal::new(false);
    DemoPanel::new("pg-mod-tv-root")
        .control(demo_choice(
            "pg-mod-tv-overscan",
            "Overscan",
            &SAFE_CHOICES,
            move || show_safe.get(),
            move |v| show_safe.set(v),
        ))
        .demo(CinemaShelf::new(show_safe))
        .build()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spatial_focus_engine_remembers_last_focused_card_per_row() {
        let mut engine = build_engine();
        assert_eq!(engine.move_focus(FocusDirection::Right), Some(node_id(2)));
        assert_eq!(engine.move_focus(FocusDirection::Right), Some(node_id(3)));
        assert_eq!(engine.move_focus(FocusDirection::Down), Some(node_id(6)));
        assert_eq!(engine.move_focus(FocusDirection::Left), Some(node_id(5)));
        // Returning to row 1 restores card 3 via SpatialFocusGroupId LRU memory.
        assert_eq!(engine.move_focus(FocusDirection::Up), Some(node_id(3)));
    }
}
