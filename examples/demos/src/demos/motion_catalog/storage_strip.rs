//! Column 1 interactive cards: Segmented Tab Bar, Storage Ring, Pagination Pill, and Photo Strip.

use nativeview_abi::{FlexAlign, FlexJustify, InteractionEvent};
use nativeview_motion::content::NumericDirection;
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, BoxShadow, Interaction, Overflow, PointerEvents, WhiteSpace};
use nativeview_ui::{Dial, DialPaint, DialShape};
use nativeview_view::{AnyView, AriaProps, IntoAnyView, Match, Node, Text, table_effect};

use super::palette::{
    BLUE, BOUNCY_SPRING, SILKY_SPRING, SNAP_SPRING, card_style, interactive_style, is_rtl,
    palette, pill_surface_style, row_center, use_spring_signal, wire_button_activation,
};
use super::shared::{SlidingTrackStyle, icons, rolling_metric, sliding_pill_track};
use super::vector::{PhotoScene, stroked_icon};

#[derive(Clone, Copy)]
struct StoragePreset {
    tab: &'static str,
    title: &'static str,
    pct: u32,
    gb: u32,
    use_blue: bool,
}

const STORAGE_PRESETS: [StoragePreset; 3] = [
    StoragePreset { tab: "Storage", title: "Cloud storage", pct: 72, gb: 144, use_blue: false },
    StoragePreset { tab: "Files", title: "Local files", pct: 54, gb: 108, use_blue: false },
    StoragePreset { tab: "Shared", title: "Shared files", pct: 35, gb: 70, use_blue: true },
];

/// 2. Segmented Tab Bar (`Storage | Files | Shared`) synced with [`storage_ring_card`].
#[must_use]
pub fn segmented_tabs_bar(storage_tab: LocalSignal<usize>) -> AnyView {
    let track = sliding_pill_track(
        "mc-seg-tab",
        "Storage category tabs",
        STORAGE_PRESETS.len(),
        storage_tab,
        SlidingTrackStyle {
            slot_w: 74.0,
            slot_h: 34.0,
            gap: 4.0,
            pill_radius: 12.0,
            spring: SNAP_SPRING,
            elevated_pill: false,
        },
        move |idx| storage_tab.set(idx),
        |idx, selected| {
            Text(STORAGE_PRESETS[idx].tab)
                .style(move || {
                    let p = palette();
                    TypedStyle::new()
                        .font_size(12.5)
                        .font_weight(if selected { 600 } else { 500 })
                        .color(if selected { p.pill_ink } else { p.ink_secondary })
                        .white_space(WhiteSpace::NoWrap)
                })
                .into_any_view()
        },
    );

    Node::new()
        .test_id("mc-segmented-tabs")
        .style(move || {
            let p = palette();
            pill_surface_style(&p)
                .radius(18.0)
                .padding(5.0)
                .justify_content(FlexJustify::Center)
        })
        .child(track)
        .into_any_view()
}

/// 3. Storage Ring card composed directly on `nativeview_ui::Dial` + `TransitionText`.
#[must_use]
pub fn storage_ring_card(storage_tab: LocalSignal<usize>) -> AnyView {
    let cycle = move || storage_tab.set((storage_tab.peek() + 1) % STORAGE_PRESETS.len());

    let dial = Dial::builder()
        .value(move || STORAGE_PRESETS[storage_tab.get()].pct as f32)
        .min(0.0)
        .max(100.0)
        .size_px(68.0)
        .thickness_px(5.5)
        .shape(DialShape::Ring)
        .track(move || Some(DialPaint::Solid(palette().inset)))
        .fill(move || {
            let p = palette();
            let preset = STORAGE_PRESETS[storage_tab.get()];
            Some(DialPaint::Solid(if preset.use_blue { BLUE } else { p.ink }))
        })
        .spring(Some(SILKY_SPRING))
        .label("Storage used")
        .value_text(move || format!("{} percent", STORAGE_PRESETS[storage_tab.get()].pct))
        .children(rolling_metric(
            move || format!("{}%", STORAGE_PRESETS[storage_tab.get()].pct),
            move || f64::from(STORAGE_PRESETS[storage_tab.get()].pct),
            || TypedStyle::new().font_size(14.5).font_weight(600).color(palette().ink),
            NumericDirection::Auto,
        ))
        .build();

    wire_button_activation(
        Node::new()
            .test_id("mc-storage-ring")
            .aria(AriaProps::new().role(AriaRole::Button).label("Cycle storage ring breakdown")),
        cycle,
    )
    .style(move || {
            let p = palette();
            interactive_style(
                card_style(&p, 22.0)
                    .flex_row()
                    .align_items(FlexAlign::Center)
                    .padding_xy(16.0, 14.0)
                    .gap(16.0),
                p.focus,
            )
        })
        .child(dial)
        .child(Node::new().style(move || {
            TypedStyle::new().width_px(1.0).height_px(42.0).bg(palette().divider)
        }))
        .child(
            Node::new()
                .style(TypedStyle::col().gap(3.0).flex_grow(1.0).min_width_px(0.0))
                .child(Text(move || STORAGE_PRESETS[storage_tab.get()].title).style(move || {
                    TypedStyle::new()
                        .font_size(13.5)
                        .font_weight(600)
                        .color(palette().ink)
                        .white_space(WhiteSpace::NoWrap)
                }))
                .child(rolling_metric(
                    move || format!("{} of 200 GB", STORAGE_PRESETS[storage_tab.get()].gb),
                    move || f64::from(STORAGE_PRESETS[storage_tab.get()].gb),
                    || TypedStyle::new().font_size(11.5).color(palette().ink_secondary),
                    NumericDirection::Auto,
                )),
        )
        .into_any_view()
}

/// 4. Pagination Pill (`< 1 2 3 4 5 >`) with gliding carbon badge and arrow steppers.
#[must_use]
pub fn pagination_pill_bar() -> AnyView {
    let page = LocalSignal::new(1usize);

    let nav_btn = move |id: &'static str,
                        label: &'static str,
                        ltr_glyph: &'static [&'static str],
                        rtl_glyph: &'static [&'static str],
                        delta: isize| {
        let step = move || {
            let cur = page.peek() as isize;
            page.set((cur + delta).clamp(0, 4) as usize);
        };
        wire_button_activation(
            Node::new()
                .test_id(id)
                .aria(AriaProps::new().role(AriaRole::Button).label(label)),
            step,
        )
        .style(move || {
                let p = palette();
                let cur = page.get();
                let at_edge = (delta < 0 && cur == 0) || (delta > 0 && cur == 4);
                interactive_style(
                    row_center(0.0)
                        .width_px(26.0)
                        .height_px(26.0)
                        .radius(999.0)
                        .opacity(if at_edge { 0.32 } else { 1.0 }),
                    p.focus,
                )
            })
            .child(Match::new(is_rtl, move |rtl: &bool| {
                let glyph = if *rtl { rtl_glyph } else { ltr_glyph };
                stroked_icon(24.0, 14.0, 2.2, glyph, move || palette().ink)
            }))
    };

    let numbers = sliding_pill_track(
        "mc-page",
        "Page selector",
        5,
        page,
        SlidingTrackStyle {
            slot_w: 30.0,
            slot_h: 30.0,
            gap: 4.0,
            pill_radius: 10.0,
            spring: SNAP_SPRING,
            elevated_pill: false,
        },
        move |idx| page.set(idx),
        |idx, selected| {
            let label = match idx {
                0 => "1",
                1 => "2",
                2 => "3",
                3 => "4",
                _ => "5",
            };
            Text(label)
                .style(move || {
                    let p = palette();
                    TypedStyle::new()
                        .font_size(12.5)
                        .font_weight(if selected { 600 } else { 500 })
                        .color(if selected { p.pill_ink } else { p.ink_secondary })
                        .tabular_nums()
                })
                .into_any_view()
        },
    );

    Node::new()
        .test_id("mc-pagination")
        .style(move || {
            let p = palette();
            pill_surface_style(&p)
                .radius(20.0)
                .padding_xy(8.0, 7.0)
                .justify_content(FlexJustify::SpaceBetween)
        })
        .child(nav_btn(
            "mc-page-prev",
            "Previous page",
            icons::CHEVRON_LEFT,
            icons::CHEVRON_RIGHT,
            -1,
        ))
        .child(numbers)
        .child(nav_btn(
            "mc-page-next",
            "Next page",
            icons::CHEVRON_RIGHT,
            icons::CHEVRON_LEFT,
            1,
        ))
        .into_any_view()
}

/// 5. Overlapping Photo Strip with spring-in 4th card addition and `+ -> ✓` morph button.
#[must_use]
pub fn photo_strip_card() -> AnyView {
    let added = LocalSignal::new(false);
    let peeked = LocalSignal::new(Option::<usize>::None);
    let add_progress = use_spring_signal(0.0, BOUNCY_SPRING, move || {
        if added.get() { 1.0 } else { 0.0 }
    });

    const SCENES: [PhotoScene; 4] = [
        PhotoScene::TuscanAlley,
        PhotoScene::YellowBalcony,
        PhotoScene::Oranges,
        PhotoScene::AmalfiCove,
    ];

    let cards: Vec<AnyView> = SCENES
        .iter()
        .copied()
        .enumerate()
        .map(|(idx, scene)| {
            let lift = use_spring_signal(0.0, SNAP_SPRING, move || {
                if peeked.get() == Some(idx) { -6.0 } else { 0.0 }
            });
            let is_interactive = move || idx < 3 || added.get();
            let on_peek = move || {
                if !is_interactive() {
                    return;
                }
                let cur = peeked.peek();
                peeked.set(if cur == Some(idx) { None } else { Some(idx) });
            };
            Node::new()
                .test_id(format!("mc-photo-strip-item-{idx}"))
                .aria(
                    AriaProps::new()
                        .role(AriaRole::Button)
                        .label(scene.label())
                        .hidden(move || !is_interactive()),
                )
                .with(table_effect(
                    is_interactive,
                    |tx, id, &enabled| {
                        tx.edit::<Interaction>(id)
                            .focusable(enabled)
                            .tab_index(if enabled { Some(0) } else { Some(-1) });
                    },
                ))
                .on_press(move |_| on_peek())
                .on_key(InteractionEvent::KeyDown, move |cx| {
                    if matches!(cx.event().key(), "Enter" | " ") {
                        cx.stop_propagation();
                        on_peek();
                    }
                })
                .on_pointer(InteractionEvent::PointerDown, |cx| cx.stop_propagation())
                .style(move || {
                    let p = palette();
                    let t = add_progress.get().clamp(0.0, 1.15);
                    let stride = 48.0 - t.clamp(0.0, 1.0) * 12.0;
                    let (x, y, rot, scale, opacity) = if idx < 3 {
                        ((idx as f32) * stride, lift.get(), 0.0, 1.0, 1.0)
                    } else {
                        let k = t;
                        let x = 3.0 * stride + (1.0 - k) * 14.0;
                        let y = lift.get() - (1.0 - k.clamp(0.0, 1.0)) * 10.0;
                        let rot = (1.0 - k) * 14.0;
                        let scale = 0.78 + 0.22 * k.clamp(0.0, 1.05);
                        let op = (k * 1.4).clamp(0.0, 1.0);
                        (x, y, rot, scale, op)
                    };
                    interactive_style(
                        TypedStyle::new()
                            .position_absolute()
                            .inset_left_px(0.0)
                            .inset_top_px(2.0)
                            .width_px(74.0)
                            .height_px(82.0)
                            .radius(13.0)
                            .border(2.5, p.card)
                            .box_shadows([BoxShadow::new(0.0, 3.0, 10.0, p.shadow_ambient.into())])
                            .overflow(Overflow::Hidden)
                            .translate(x, y)
                            .rotate(rot)
                            .scale(scale)
                            .opacity(opacity)
                            .z_index((idx as i32) + 1)
                            .pointer_events(if is_interactive() {
                                PointerEvents::Auto
                            } else {
                                PointerEvents::None
                            }),
                        p.focus,
                    )
                })
                .child(scene.render(74.0, 82.0, 11.0))
                .into_any_view()
        })
        .collect();

    let toggle_add = move || {
        let next = !added.peek();
        added.set(next);
        if !next {
            peeked.set(None);
        }
    };
    let add_btn = wire_button_activation(
        Node::new()
            .test_id("mc-photo-strip-add")
            .aria(AriaProps::new().role(AriaRole::Button).label(move || {
                if added.get() { "Reset added photo" } else { "Add coastal photo to strip" }
            })),
        toggle_add,
    )
    .style(move || {
            let p = palette();
            interactive_style(
                row_center(0.0)
                    .position_relative()
                    .z_index(6)
                    .width_px(46.0)
                    .height_px(84.0)
                    .radius(16.0)
                    .bg(p.inset)
                    .flex_shrink(0.0),
                p.focus,
            )
        })
        .child(
            Node::new()
                .style(move || {
                    let p = palette();
                    let t = add_progress.get().clamp(0.0, 1.0);
                    let scale = 1.0 + (t * (1.0 - t)) * 0.45;
                    row_center(0.0)
                        .width_px(30.0)
                        .height_px(30.0)
                        .radius(999.0)
                        .bg(if p.dark { p.muted_fill } else { p.card })
                        .box_shadows([BoxShadow::new(0.0, 2.0, 6.0, p.shadow_contact.into())])
                        .scale(scale)
                })
                .child(Match::new(
                    move || added.get(),
                    |is_added: &bool| {
                        if *is_added {
                            stroked_icon(24.0, 15.0, 2.6, icons::CHECK, || palette().accent)
                        } else {
                            stroked_icon(24.0, 15.0, 2.2, icons::PLUS, || palette().ink_secondary)
                        }
                    },
                )),
        );

    Node::new()
        .test_id("mc-photo-strip")
        .style(move || {
            let p = palette();
            card_style(&p, 22.0)
                .flex_row()
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::SpaceBetween)
                .padding(10.0)
                .gap(8.0)
                .overflow(Overflow::Hidden)
        })
        .child(
            Node::new()
                .style(
                    TypedStyle::new()
                        .position_relative()
                        .flex_grow(1.0)
                        .height_px(86.0)
                        .overflow(Overflow::Visible),
                )
                .children(cards),
        )
        .child(add_btn)
        .into_any_view()
}
