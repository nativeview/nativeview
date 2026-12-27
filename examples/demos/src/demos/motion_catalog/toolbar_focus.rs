//! Column 4 middle cards: Rich Text Formatting Toolbar and Weekly Focus Bar Chart.

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify, InteractionEvent};
use nativeview_haptics::{NodeHapticExt, PressHaptic};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, AriaTriState, TextDecoration, WhiteSpace};
use nativeview_view::{AnyView, AriaProps, IntoAnyView, Node, Text};

use super::palette::{
    BLUE, BOUNCY_SPRING, SNAP_SPRING, card_node, focusable_mod, interactive_style, is_rtl,
    palette, pill_surface_style, row_center, use_spring_signal, wire_button_activation,
};
use super::shared::{SlidingTrackStyle, icons, sliding_pill_track};
use super::vector::stroked_icon;

/// 18. Rich Text Formatting Toolbar (`14px v | B I U | align`).
#[must_use]
pub fn format_toolbar_card() -> AnyView {
    const SIZES: [&str; 4] = ["12px", "14px", "16px", "18px"];
    let size_idx = LocalSignal::new(1usize);
    let style_idx = LocalSignal::new(0usize);
    let align_idx = LocalSignal::new(0usize);

    let size_btn = wire_button_activation(
        Node::new()
            .test_id("mc-fmt-size")
            .aria(AriaProps::new().role(AriaRole::Button).label("Cycle font size")),
        move || size_idx.set((size_idx.peek() + 1) % SIZES.len()),
    )
    .style(move || {
        interactive_style(row_center(2.0).padding_xy(4.0, 4.0).radius(8.0), palette().focus)
    })
        .child(Text(move || SIZES[size_idx.get()]).style(move || {
            TypedStyle::new()
                .font_size(11.5)
                .font_weight(500)
                .tabular_nums()
                .color(palette().ink_secondary)
                .white_space(WhiteSpace::NoWrap)
        }))
        .child(stroked_icon(24.0, 10.0, 2.2, icons::CHEVRON_DOWN, || palette().ink_tertiary));

    let style_track = sliding_pill_track(
        "mc-fmt-style",
        "Text emphasis format",
        3,
        style_idx,
        SlidingTrackStyle {
            slot_w: 25.0,
            slot_h: 26.0,
            gap: 2.0,
            pill_radius: 8.0,
            spring: SNAP_SPRING,
            elevated_pill: false,
        },
        move |idx| style_idx.set(idx),
        |idx, selected| {
            let ch = match idx {
                0 => "B",
                1 => "I",
                _ => "U",
            };
            Text(ch)
                .style(move || {
                    let p = palette();
                    let mut st = TypedStyle::new()
                        .font_size(12.5)
                        .font_weight(if idx == 0 { 700 } else { 500 })
                        .color(if selected { p.pill_ink } else { p.ink });
                    if idx == 1 {
                        st = st.italic();
                    }
                    if idx == 2 {
                        st = st.text_decoration(TextDecoration::UNDERLINE);
                    }
                    st
                })
                .into_any_view()
        },
    );

    const ALIGNS: [(&str, &[&str]); 4] = [
        ("Align left", icons::ALIGN_LEFT),
        ("Align center", icons::ALIGN_CENTER),
        ("Align right", icons::ALIGN_RIGHT),
        ("Justify", icons::ALIGN_JUSTIFY),
    ];

    let align_btns: Vec<AnyView> = ALIGNS
        .iter()
        .enumerate()
        .map(|(i, &(label, glyph))| {
            wire_button_activation(
                Node::new().test_id(format!("mc-fmt-align-{i}")).aria(
                    AriaProps::new()
                        .role(AriaRole::Button)
                        .label(label)
                        .pressed(move || {
                            Some(if align_idx.get() == i {
                                AriaTriState::True
                            } else {
                                AriaTriState::False
                            })
                        }),
                ),
                move || align_idx.set(i),
            )
            .style(move || {
                let p = palette();
                let active = align_idx.get() == i;
                interactive_style(
                    row_center(0.0)
                        .width_px(21.0)
                        .height_px(25.0)
                        .radius(7.0)
                        .bg(if active { p.inset } else { ColorRgba::TRANSPARENT }),
                    p.focus,
                )
            })
                .child(stroked_icon(24.0, 14.0, 2.0, glyph, move || {
                    let p = palette();
                    if align_idx.get() == i { p.ink } else { p.ink_secondary }
                }))
                .into_any_view()
        })
        .collect();

    Node::new()
        .test_id("mc-format-toolbar")
        .style(move || {
            let p = palette();
            pill_surface_style(&p)
                .radius(18.0)
                .padding_xy(8.0, 7.0)
                .justify_content(FlexJustify::SpaceBetween)
                .gap(3.0)
        })
        .child(size_btn)
        .child(style_track)
        .child(Node::new().style(TypedStyle::row().gap(2.0)).children(align_btns))
        .into_any_view()
}

#[derive(Clone, Copy)]
struct FocusDay {
    short: &'static str,
    full: &'static str,
    duration: &'static str,
    height_ratio: f32,
}

const FOCUS_DAYS: [FocusDay; 7] = [
    FocusDay { short: "M", full: "Monday", duration: "2h 20m", height_ratio: 0.62 },
    FocusDay { short: "T", full: "Tuesday", duration: "2h 50m", height_ratio: 0.78 },
    FocusDay { short: "W", full: "Wednesday", duration: "3h 30m", height_ratio: 0.92 },
    FocusDay { short: "T", full: "Thursday", duration: "2h 10m", height_ratio: 0.56 },
    FocusDay { short: "F", full: "Friday", duration: "3h 10m", height_ratio: 0.88 },
    FocusDay { short: "S", full: "Saturday", duration: "2h 15m", height_ratio: 0.60 },
    FocusDay { short: "S", full: "Sunday", duration: "2h 05m", height_ratio: 0.48 },
];

/// 19. Weekly Focus Bar Chart (`18h 20m` <-> `Friday · 3h 10m`).
#[must_use]
pub fn weekly_focus_card() -> AnyView {
    let selected = LocalSignal::new(Option::<usize>::None);

    let bars: Vec<AnyView> = FOCUS_DAYS
        .iter()
        .copied()
        .enumerate()
        .map(|(i, day)| {
            let bar_h = use_spring_signal(day.height_ratio * 58.0, BOUNCY_SPRING, move || {
                let is_sel = selected.get() == Some(i);
                let boost = if is_sel { 1.12 } else { 1.0 };
                (day.height_ratio * 58.0 * boost).min(68.0)
            });

            Node::new()
                .test_id(format!("mc-focus-bar-{i}"))
                .aria(
                    AriaProps::new()
                        .role(AriaRole::Button)
                        .label(day.full)
                        .pressed(move || {
                            Some(if selected.get() == Some(i) {
                                AriaTriState::True
                            } else {
                                AriaTriState::False
                            })
                        }),
                )
                .with(focusable_mod())
                .haptic(PressHaptic::Selection)
                .on_press(move |_| {
                    let cur = selected.peek();
                    selected.set(if cur == Some(i) { None } else { Some(i) });
                })
                .on_key(InteractionEvent::KeyDown, move |cx| {
                    let step = |delta: isize| {
                        let len = FOCUS_DAYS.len() as isize;
                        let base = selected.peek().map_or(i as isize, |c| c as isize);
                        selected.set(Some((base + delta).rem_euclid(len) as usize));
                    };
                    match cx.event().key() {
                        "Enter" | " " => {
                            cx.stop_propagation();
                            let cur = selected.peek();
                            selected.set(if cur == Some(i) { None } else { Some(i) });
                        }
                        "ArrowRight" => {
                            cx.stop_propagation();
                            step(if is_rtl() { -1 } else { 1 });
                        }
                        "ArrowLeft" => {
                            cx.stop_propagation();
                            step(if is_rtl() { 1 } else { -1 });
                        }
                        _ => {}
                    }
                })
                .style(move || {
                    interactive_style(
                        TypedStyle::col()
                            .flex_grow(1.0)
                            .height_px(84.0)
                            .align_items(FlexAlign::Center)
                            .justify_content(FlexJustify::FlexEnd)
                            .gap(6.0),
                        palette().focus,
                    )
                })
                .child(Node::new().style(move || {
                    let p = palette();
                    let active = selected.get().unwrap_or(3) == i;
                    TypedStyle::new()
                        .width_px(22.0)
                        .height_px(bar_h.get())
                        .radius(7.0)
                        .bg(if active { BLUE } else { p.muted_fill })
                }))
                .child(Text(day.short).style(move || {
                    let p = palette();
                    let active = selected.get().unwrap_or(3) == i;
                    TypedStyle::new()
                        .font_size(10.5)
                        .font_weight(if active { 600 } else { 500 })
                        .color(if active { p.ink } else { p.ink_tertiary })
                }))
                .into_any_view()
        })
        .collect();

    card_node("mc-weekly-focus", 16.0, 14.0)
        .child(Text("Weekly focus").style(move || {
            TypedStyle::new().font_size(12.5).font_weight(500).color(palette().ink_secondary)
        }))
        .child(
            Text(move || match selected.get() {
                None => "18h 20m".to_owned(),
                Some(i) => format!("{} · {}", FOCUS_DAYS[i].full, FOCUS_DAYS[i].duration),
            })
            .style(move || {
                TypedStyle::new()
                    .margin_top(3.0)
                    .margin_bottom(12.0)
                    .font_size(20.0)
                    .font_weight(500)
                    .letter_spacing(-0.4)
                    .tabular_nums()
                    .color(palette().ink)
                    .white_space(WhiteSpace::NoWrap)
            }),
        )
        .child(
            Node::new()
                .style(
                    TypedStyle::row()
                        .width_pct(100.0)
                        .align_items(FlexAlign::FlexEnd)
                        .justify_content(FlexJustify::SpaceBetween)
                        .gap(4.0),
                )
                .children(bars),
        )
        .into_any_view()
}
