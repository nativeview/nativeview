//! Scroll Snapping Showcase (Layout section): horizontal card carousel (`snap-x`,
//! `snap-mandatory` / `snap-proximity`, `snap-center`, `snap-always` / `snap-normal`) and
//! vertical wheel-style picker (`snap-y snap-mandatory snap-center`) with live active-item
//! readouts driven by `on_scroll_snap` (`ev.scroll_snap_index()`).

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_reactive::LocalSignal;
use nativeview_style::{tw, TypedStyle};
use nativeview_tables::tables::{FlexWrap, Overflow, ScrollSnapStop, ScrollSnapStrictness};
use nativeview_ui::{use_theme, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, Theme};
use nativeview_view::{component, view, AnyView, Node, Prop, Text, View};

use crate::i18n_copy::copy;
use crate::sections::{caption_muted_style, ui_bold_style, ui_muted_style, ui_text_style, DemoStage};

const CAROUSEL_CARDS: [(&str, &str); 6] = [
    ("01 · Momentum", "Native platform deceleration"),
    ("02 · Centering", "Snap-center aligns midpoints"),
    ("03 · Barriers", "Snap-always stops fast flings"),
    ("04 · Proximity", "Free scroll outside capture zone"),
    ("05 · RTL Aware", "Start and end flip automatically"),
    ("06 · Index Event", "0-based index via on_scroll_snap"),
];

fn carousel_card_tone(theme: Theme, idx: usize) -> nativeview_ui::Tone {
    match idx % 5 {
        0 => theme.status.accent,
        1 => theme.status.success,
        2 => theme.status.info,
        3 => theme.status.warning,
        _ => theme.status.danger,
    }
}

const PICKER_SLOTS: [&str; 8] = [
    "08:00 AM", "09:00 AM", "10:00 AM", "11:00 AM",
    "12:00 PM", "01:00 PM", "02:00 PM", "03:00 PM",
];

#[component]
pub fn ScrollSnapShowcase(pseudo: Prop<bool>) -> impl View {
    let pseudo = pseudo.into_copy();
    let active_card = LocalSignal::new(0usize);
    let mandatory = LocalSignal::new(true);
    let always_stop = LocalSignal::new(false);
    let active_slot = LocalSignal::new(0usize);

    let carousel_items: Vec<AnyView> = CAROUSEL_CARDS
        .iter()
        .enumerate()
        .map(|(idx, (title, subtitle))| {
            let title = *title;
            let subtitle = *subtitle;
            AnyView::new(
                Node::new()
                    .test_id(format!("ks-snap-card-{idx}"))
                    .style(move || {
                        let theme = use_theme();
                        let tone = carousel_card_tone(theme, idx);
                        let selected = active_card.get() == idx;
                        TypedStyle::new()
                            .width_px(210.0)
                            .height_px(116.0)
                            .flex_shrink(0.0)
                            .flex_col()
                            .justify_content(FlexJustify::SpaceBetween)
                            .padding(14.0)
                            .radius(12.0)
                            .bg(if selected { tone.solid } else { theme.surface.base })
                            .border(if selected { 2.0 } else { 1.0 }, if selected { tone.border } else { theme.border.default })
                            .snap_center()
                            .scroll_snap_stop(if always_stop.get() {
                                ScrollSnapStop::Always
                            } else {
                                ScrollSnapStop::Normal
                            })
                    })
                    .child(
                        Text(title).style(move || {
                            let theme = use_theme();
                            let tone = carousel_card_tone(theme, idx);
                            let selected = active_card.get() == idx;
                            TypedStyle::new()
                                .font_size(14.0)
                                .font_weight(600)
                                .color(if selected { tone.on_solid } else { theme.text.primary })
                        }),
                    )
                    .child(
                        Text(subtitle).style(move || {
                            let theme = use_theme();
                            let tone = carousel_card_tone(theme, idx);
                            let selected = active_card.get() == idx;
                            TypedStyle::new()
                                .font_size(12.0)
                                .color(if selected {
                                    tone.on_solid.with_alpha(220)
                                } else {
                                    theme.text.secondary
                                })
                        }),
                    ),
            )
        })
        .collect();

    let dot_views: Vec<AnyView> = (0..CAROUSEL_CARDS.len())
        .map(|idx| {
            AnyView::new(Node::new().test_id(format!("ks-snap-dot-{idx}")).style(move || {
                let theme = use_theme();
                let active = active_card.get() == idx;
                TypedStyle::new()
                    .width_px(if active { 18.0 } else { 6.0 })
                    .height_px(6.0)
                    .radius(3.0)
                    .bg(if active {
                        theme.status.accent.text
                    } else {
                        theme.border.strong
                    })
            }))
        })
        .collect();

    let mut picker_children: Vec<AnyView> = Vec::with_capacity(PICKER_SLOTS.len() + 2);
    // Leading non-snapping spacer so the first slot centers inside the 144px viewport.
    picker_children.push(AnyView::new(
        Node::new()
            .test_id("ks-snap-picker-spacer-top")
            .style(TypedStyle::new().width_pct(100.0).height_px(48.0).flex_shrink(0.0)),
    ));
    for (idx, label) in PICKER_SLOTS.iter().enumerate() {
        let label = *label;
        picker_children.push(AnyView::new(
            Node::new()
                .test_id(format!("ks-snap-picker-item-{idx}"))
                .class(tw!("snap-center snap-always"))
                .style(move || {
                    let theme = use_theme();
                    let selected = active_slot.get() == idx;
                    TypedStyle::new()
                        .width_pct(100.0)
                        .height_px(48.0)
                        .flex_shrink(0.0)
                        .flex_row()
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::Center)
                        .radius(8.0)
                        .bg(if selected {
                            theme.surface.subtle
                        } else {
                            ColorRgba::TRANSPARENT
                        })
                        .border(
                            if selected { 1.0 } else { 0.0 },
                            if selected {
                                theme.status.accent.text
                            } else {
                                ColorRgba::TRANSPARENT
                            },
                        )
                })
                .child(Text(label).style(move || {
                    let theme = use_theme();
                    let selected = active_slot.get() == idx;
                    TypedStyle::new()
                        .font_size(if selected { 16.0 } else { 14.0 })
                        .font_weight(if selected { 600 } else { 400 })
                        .color(if selected {
                            theme.text.primary
                        } else {
                            theme.text.tertiary
                        })
                })),
        ));
    }
    // Trailing non-snapping spacer so the last slot centers inside the 144px viewport.
    picker_children.push(AnyView::new(
        Node::new()
            .test_id("ks-snap-picker-spacer-bottom")
            .style(TypedStyle::new().width_pct(100.0).height_px(48.0).flex_shrink(0.0)),
    ));

    let carousel_node = Node::new()
        .test_id("ks-snap-carousel")
        .style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .width_px(350.0)
                .max_width_pct(100.0)
                .height_px(140.0)
                .flex_row()
                .align_items(FlexAlign::Center)
                .gap(12.0)
                .padding_xy(70.0, 12.0)
                .radius(14.0)
                .bg(theme.surface.subtle)
                .border(1.0, theme.border.subtle)
                .overflow_x(Overflow::Auto)
                .overflow_y(Overflow::Hidden)
                .scroll_snap_x()
                .scroll_snap_strictness(if mandatory.get() {
                    ScrollSnapStrictness::Mandatory
                } else {
                    ScrollSnapStrictness::Proximity
                })
        })
        .on_scroll_snap(move |cx| {
            if let Some(idx) = cx.event().scroll_snap_index() {
                active_card.set((idx as usize).min(CAROUSEL_CARDS.len() - 1));
            }
        })
        .children(carousel_items);

    let picker_node = Node::new()
        .test_id("ks-snap-picker")
        .class(tw!("overflow-y-auto overflow-x-hidden snap-y snap-mandatory"))
        .style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .width_px(220.0)
                .max_width_pct(100.0)
                .height_px(144.0)
                .flex_col()
                .padding_xy(10.0, 0.0)
                .radius(12.0)
                .bg(theme.surface.base)
                .border(1.0, theme.border.default)
        })
        .on_scroll_snap(move |cx| {
            if let Some(idx) = cx.event().scroll_snap_index() {
                active_slot.set((idx as usize).min(PICKER_SLOTS.len() - 1));
            }
        })
        .children(picker_children);

    view! {
        DemoStage(
            test_id: "ks-scroll-snap-showcase",
            title: move || Some(copy("Scroll Snapping", pseudo.get())),
        ) {
            Text(
                move || copy(
                    "Item-level scroll snapping using each platform's own scroll physics: horizontal card carousel and vertical wheel picker with live snapped-item readouts.",
                    pseudo.get(),
                ),
                style: ui_muted_style,
            )

            // Controls for strictness (mandatory vs proximity) and stop (normal vs always).
            Node(
                style: TypedStyle::new()
                    .flex_row()
                    .flex_wrap(FlexWrap::Wrap)
                    .align_items(FlexAlign::Center)
                    .gap(8.0),
            ) {
                Button(
                    test_id: "ks-snap-strictness-toggle",
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Sm,
                    on_press: move |()| mandatory.set(!mandatory.peek()),
                ) {
                    Text(move || {
                        if mandatory.get() {
                            "Strictness: Mandatory"
                        } else {
                            "Strictness: Proximity"
                        }
                    })
                }
                Button(
                    test_id: "ks-snap-stop-toggle",
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Sm,
                    on_press: move |()| always_stop.set(!always_stop.peek()),
                ) {
                    Text(move || {
                        if always_stop.get() {
                            "Stop: Always"
                        } else {
                            "Stop: Normal"
                        }
                    })
                }
                Node(test_id: "ks-snap-carousel-readout") {
                    Badge(
                        label: move || format!("Card {} / {}", active_card.get() + 1, CAROUSEL_CARDS.len()),
                        variant: BadgeVariant::Accent,
                    )
                }
            }

            // Horizontal card carousel + vertical wheel picker side by side (wraps cleanly on mobile).
            Node(
                style: TypedStyle::new()
                    .width_pct(100.0)
                    .flex_row()
                    .flex_wrap(FlexWrap::Wrap)
                    .align_items(FlexAlign::FlexStart)
                    .gap(16.0),
            ) {
                Node(style: TypedStyle::new().flex_col().gap(8.0).max_width_pct(100.0)) {
                    Node(style: TypedStyle::new().flex_row()) {
                        Text("Horizontal Carousel (snap-x · snap-center)", style: ui_bold_style)
                    }
                    {carousel_node}
                    Node(
                        style: TypedStyle::new()
                            .flex_row()
                            .align_items(FlexAlign::Center)
                            .gap(6.0),
                    ) {
                        {dot_views}
                    }
                }

                Node(style: TypedStyle::new().flex_col().gap(8.0).max_width_pct(100.0)) {
                    Node(
                        style: TypedStyle::new()
                            .flex_row()
                            .align_items(FlexAlign::Center)
                            .gap(8.0),
                    ) {
                        Text("Wheel Picker (snap-y · snap-always)", style: ui_bold_style)
                    }
                    {picker_node}
                    Text(
                        move || {
                            let i = active_slot.get();
                            format!("Selected: {} ({} / {})", PICKER_SLOTS[i], i + 1, PICKER_SLOTS.len())
                        },
                        test_id: "ks-snap-picker-readout",
                        style: ui_text_style,
                    )
                    Text(
                        "Leading and trailing spacers carry no snap-align, so item indices stay 0..7.",
                        style: caption_muted_style,
                    )
                }
            }
        }
    }
}
