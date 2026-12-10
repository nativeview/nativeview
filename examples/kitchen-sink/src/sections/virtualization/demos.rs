//! Six interactive `nativeview-virtual-list` engine demos rendered inside `VirtualizationShowcase`.

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_reactive::{untrack, LocalSignal};
use nativeview_style::TypedStyle;
use nativeview_tables::FlexWrap;
use nativeview_ui::{
    use_theme, AnchorConfig, Axis, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant,
    GridColumns, InitialAnchor, ItemKey, LifecycleMode, RecyclePoolConfig, RecycledSlot,
    ScrollAlign, Sliver, SliverScrollView, StickToEndConfig, StickyMode, VirtualList,
    VirtualListController, VirtualListControllerConfig, VirtualMasonry,
};
use nativeview_view::{component, view, AnyView, View};

use crate::sections::{caption_muted_style, ui_bold_style};

#[component]
pub(super) fn AutoMeasuredFeedDemo() -> impl View {
    let expanded_idx = LocalSignal::new(Option::<usize>::None);

    view! {
        Node(test_id: "ks-vl-panel-auto", style: TypedStyle::col().width_pct(100.0).gap(8.0)) {
            Text(
                "Zero fixed item heights — rows auto-measure via .on_layout and reflow on expand.",
                style: caption_muted_style,
            )
            VirtualList(
                item_count: 200usize,
                test_id: "ks-vl-auto-list",
                viewport_override: 220.0f32,
                gap: 6.0f32,
                nv_style: move || {
                    let theme = use_theme();
                    Some(
                        TypedStyle::new()
                            .border(1.0, theme.border.default)
                            .radius(theme.radius.md)
                            .padding(6.0)
                            .bg(theme.surface.sunken),
                    )
                },
                render_item: move |idx: usize| {
                    AnyView::new(view! {
                        Node(
                            on_press: move |_| {
                                let next = if expanded_idx.peek() == Some(idx) { None } else { Some(idx) };
                                expanded_idx.set(next);
                            },
                            style: move || {
                                let theme = use_theme();
                                TypedStyle::col()
                                    .width_pct(100.0)
                                    .padding(10.0)
                                    .gap(4.0)
                                    .radius(6.0)
                                    .bg(theme.surface.base)
                                    .border(1.0, theme.border.subtle)
                            },
                        ) {
                            Text(format!("Feed Card #{idx}"), style: ui_bold_style)
                            Text(
                                move || {
                                    if expanded_idx.get() == Some(idx) {
                                        "Expanded details measured live by on_layout without hardcoding row pixel height. Click again to collapse."
                                    } else if idx.is_multiple_of(3) {
                                        "Multi-line summary card demonstrating dynamic height convergence as items enter the viewport."
                                    } else {
                                        "Compact entry — click to expand."
                                    }
                                },
                                style: caption_muted_style,
                            )
                            if expanded_idx.get() == Some(idx) {
                                Node(style: move || {
                                    let theme = use_theme();
                                    TypedStyle::col()
                                        .width_pct(100.0)
                                        .padding(8.0)
                                        .gap(4.0)
                                        .radius(4.0)
                                        .bg(theme.surface.subtle)
                                }) {
                                    Text(
                                        "Live ResizeObserver / on_layout measurement updated the FenwickSizeTree row height.",
                                        style: caption_muted_style,
                                    )
                                    Text(
                                        "Following cards shift down cleanly with zero overlap and accurate total scroll extent.",
                                        style: caption_muted_style,
                                    )
                                }
                            }
                        }
                    })
                },
            )
        }
    }
}

#[component]
pub(super) fn HorizontalCarouselDemo() -> impl View {
    let ctrl = VirtualListController::new(VirtualListControllerConfig {
        item_count: 120,
        axis: Axis::Horizontal,
        item_size_estimate: 168.0,
        fixed_item_size: Some(168.0),
        gap: 10.0,
        ..VirtualListControllerConfig::default()
    });

    view! {
        Node(test_id: "ks-vl-panel-carousel", style: TypedStyle::col().width_pct(100.0).gap(8.0)) {
            Node(style: TypedStyle::row().gap(6.0).align(FlexAlign::Center)) {
                Button(size: ButtonSize::Sm, variant: ButtonVariant::Outline, on_press: move |()| ctrl.scroll_to_start()) {
                    Text("Start")
                }
                Button(size: ButtonSize::Sm, variant: ButtonVariant::Outline, on_press: move |()| ctrl.scroll_to_index(60, ScrollAlign::Center)) {
                    Text("Card #60")
                }
                Button(size: ButtonSize::Sm, variant: ButtonVariant::Outline, on_press: move |()| ctrl.scroll_to_end()) {
                    Text("End")
                }
            }
            VirtualList(
                controller: ctrl,
                test_id: "ks-vl-carousel-list",
                axis: Axis::Horizontal,
                nv_style: move || {
                    let theme = use_theme();
                    Some(
                        TypedStyle::new()
                            .width_pct(100.0)
                            .height_px(128.0)
                            .border(1.0, theme.border.default)
                            .radius(theme.radius.md)
                            .padding(8.0)
                            .bg(theme.surface.sunken),
                    )
                },
                render_item: move |idx: usize| {
                    AnyView::new(view! {
                        Node(
                            style: move || {
                                let theme = use_theme();
                                TypedStyle::col()
                                    .width_pct(100.0)
                                    .height_pct(100.0)
                                    .padding(10.0)
                                    .justify(FlexJustify::SpaceBetween)
                                    .radius(8.0)
                                    .bg(theme.surface.raised)
                                    .border(1.0, theme.border.default)
                            },
                        ) {
                            Text(format!("Slide #{idx}"), style: ui_bold_style)
                            Text("Horizontal virtual rail", style: caption_muted_style)
                        }
                    })
                },
            )
        }
    }
}

#[component]
pub(super) fn MasonryWaterfallDemo() -> impl View {
    view! {
        Node(test_id: "ks-vl-panel-masonry", style: TypedStyle::col().width_pct(100.0).gap(8.0)) {
            Text(
                "Responsive shortest-column waterfall (AutoFit >= 140px, up to 4 columns).",
                style: caption_muted_style,
            )
            VirtualMasonry(
                test_id: "ks-vl-masonry",
                item_count: 120usize,
                columns: GridColumns::AutoFit {
                    min_item_width_px: 140.0,
                    max_columns: Some(4),
                },
                main_gap: 8.0f32,
                cross_gap: 8.0f32,
                padding_start: 8.0f32,
                padding_end: 8.0f32,
                cross_padding_start: 8.0f32,
                cross_padding_end: 8.0f32,
                viewport_override: 220.0f32,
                get_item_size: move |idx: usize| 72.0 + ((idx * 29) % 5) as f32 * 22.0,
                nv_style: move || {
                    let theme = use_theme();
                    Some(
                        TypedStyle::new()
                            .border(1.0, theme.border.default)
                            .radius(theme.radius.md)
                            .bg(theme.surface.sunken),
                    )
                },
                render_item: move |idx: usize| {
                    let h = 72.0 + ((idx * 29) % 5) as f32 * 22.0;
                    AnyView::new(view! {
                        Node(
                            style: move || {
                                let theme = use_theme();
                                TypedStyle::col()
                                    .width_pct(100.0)
                                    .height_pct(100.0)
                                    .padding(10.0)
                                    .justify(FlexJustify::SpaceBetween)
                                    .radius(8.0)
                                    .bg(theme.surface.raised)
                                    .border(1.0, theme.border.default)
                            },
                        ) {
                            Text(format!("Tile #{idx}"), style: ui_bold_style)
                            Text(format!("{h:.0}px"), style: caption_muted_style)
                        }
                    })
                },
            )
        }
    }
}

#[component]
pub(super) fn SliverStickyDemo() -> impl View {
    let slivers = vec![
        Sliver::box_view(ItemKey(1), 64.0, || {
            AnyView::new(view! {
                Node(style: move || {
                    let theme = use_theme();
                    TypedStyle::col()
                        .width_pct(100.0)
                        .padding(12.0)
                        .radius(8.0)
                        .bg(theme.status.accent.subtle)
                }) {
                    Text("Hero Banner Sliver", style: ui_bold_style)
                    Text("Box + StickyHeader + Grid + List in one unified scroll container.", style: caption_muted_style)
                }
            })
        }),
        Sliver::sticky_header(ItemKey(2), 32.0, StickyMode::Push, || {
            AnyView::new(view! {
                Node(style: move || {
                    let theme = use_theme();
                    TypedStyle::row()
                        .width_pct(100.0)
                        .padding_xy(10.0, 6.0)
                        .bg(theme.surface.raised)
                        .border(1.0, theme.border.default)
                }) {
                    Text("Pinned Section 1 — Featured Grid", style: ui_bold_style)
                }
            })
        }),
        Sliver::grid(ItemKey(3), 8, GridColumns::Fixed(2))
            .main_gap(6.0)
            .cross_gap(6.0)
            .fixed_item_size(52.0)
            .render_item(|idx| {
                AnyView::new(view! {
                    Node(style: move || {
                        let theme = use_theme();
                        TypedStyle::row()
                            .width_pct(100.0)
                            .height_pct(100.0)
                            .align(FlexAlign::Center)
                            .padding_x(10.0)
                            .radius(6.0)
                            .bg(theme.surface.base)
                            .border(1.0, theme.border.subtle)
                    }) {
                        Text(format!("Grid Card #{idx}"), style: caption_muted_style)
                    }
                })
            }),
        Sliver::sticky_header(ItemKey(4), 32.0, StickyMode::Push, || {
            AnyView::new(view! {
                Node(style: move || {
                    let theme = use_theme();
                    TypedStyle::row()
                        .width_pct(100.0)
                        .padding_xy(10.0, 6.0)
                        .bg(theme.surface.raised)
                        .border(1.0, theme.border.default)
                }) {
                    Text("Pinned Section 2 — Linear Feed", style: ui_bold_style)
                }
            })
        }),
        Sliver::list(ItemKey(5), 40)
            .gap(4.0)
            .fixed_item_size(36.0)
            .render_item(|idx| {
                AnyView::new(view! {
                    Node(style: move || {
                        let theme = use_theme();
                        TypedStyle::row()
                            .width_pct(100.0)
                            .height_pct(100.0)
                            .align(FlexAlign::Center)
                            .padding_x(10.0)
                            .bg(theme.surface.base)
                            .border(1.0, theme.border.subtle)
                    }) {
                        Text(format!("Sliver Row #{idx}"), style: caption_muted_style)
                    }
                })
            }),
    ];

    view! {
        Node(test_id: "ks-vl-panel-slivers", style: TypedStyle::col().width_pct(100.0).gap(8.0)) {
            SliverScrollView(
                test_id: "ks-vl-slivers",
                slivers: slivers,
                sliver_gap: 6.0f32,
                viewport_override: 220.0f32,
                nv_style: move || {
                    let theme = use_theme();
                    Some(
                        TypedStyle::new()
                            .border(1.0, theme.border.default)
                            .radius(theme.radius.md)
                            .bg(theme.surface.sunken),
                    )
                },
            )
        }
    }
}

#[component]
pub(super) fn StreamingChatDemo() -> impl View {
    let msgs = LocalSignal::new(
        (1..=24usize)
            .map(|i| (i as u64, format!("Message #{i} — un-inverted streaming timeline")))
            .collect::<Vec<_>>(),
    );
    let next_id = LocalSignal::new(25u64);
    let history_id = LocalSignal::new(10_000u64);

    let ctrl = VirtualListController::new(VirtualListControllerConfig {
        item_count: 24,
        item_size_estimate: 40.0,
        fixed_item_size: Some(40.0),
        gap: 4.0,
        anchor: AnchorConfig {
            initial_anchor: InitialAnchor::End,
            stick_to_end: StickToEndConfig {
                enabled: true,
                ..StickToEndConfig::default()
            },
            align_items_at_end: true,
            ..AnchorConfig::default()
        },
        ..VirtualListControllerConfig::default()
    });

    view! {
        Node(test_id: "ks-vl-panel-chat", style: TypedStyle::col().width_pct(100.0).gap(8.0)) {
            Node(style: TypedStyle::row().flex_wrap(FlexWrap::Wrap).gap(6.0).align(FlexAlign::Center)) {
                Button(
                    test_id: "ks-vl-chat-append",
                    size: ButtonSize::Sm,
                    variant: ButtonVariant::Primary,
                    on_press: move |()| {
                        let id = next_id.peek();
                        next_id.set(id + 1);
                        msgs.with_mut(|m| m.push((id, format!("Streamed reply #{id}"))));
                        ctrl.append(1);
                    },
                ) {
                    Text("+ Append Message")
                }
                Button(
                    test_id: "ks-vl-chat-prepend",
                    size: ButtonSize::Sm,
                    variant: ButtonVariant::Outline,
                    on_press: move |()| {
                        let base = history_id.peek();
                        history_id.set(base + 3);
                        msgs.with_mut(|m| {
                            let older = (0..3u64).map(|k| (base + k, format!("Older history #{}", base + k)));
                            m.splice(0..0, older);
                        });
                        ctrl.prepend(3);
                    },
                ) {
                    Text("+ Prepend History")
                }
                Badge(
                    label: move || if ctrl.is_at_end().get() { "Stuck to End" } else { "Scrolled Up" },
                    variant: BadgeVariant::Neutral,
                )
            }
            VirtualList(
                controller: ctrl,
                test_id: "ks-vl-chat-list",
                viewport_override: 200.0f32,
                get_key: move |idx: usize| {
                    msgs.with_untracked(|m| ItemKey(m.get(idx).map_or(idx as u64, |(id, _)| *id)))
                },
                nv_style: move || {
                    let theme = use_theme();
                    Some(
                        TypedStyle::new()
                            .border(1.0, theme.border.default)
                            .radius(theme.radius.md)
                            .padding(6.0)
                            .bg(theme.surface.sunken),
                    )
                },
                render_item: move |idx: usize| {
                    let label = untrack(|| msgs.with(|m| m.get(idx).map(|(_, s)| s.clone()).unwrap_or_default()));
                    AnyView::new(view! {
                        Node(style: move || {
                            let theme = use_theme();
                            TypedStyle::row()
                                .width_pct(100.0)
                                .height_pct(100.0)
                                .align(FlexAlign::Center)
                                .padding_x(10.0)
                                .radius(6.0)
                                .bg(theme.surface.base)
                                .border(1.0, theme.border.subtle)
                        }) {
                            Text(label, style: caption_muted_style)
                        }
                    })
                },
            )
        }
    }
}

#[component]
pub(super) fn Recycled100kDemo() -> impl View {
    let ctrl = VirtualListController::new(VirtualListControllerConfig {
        item_count: 100_000,
        item_size_estimate: 34.0,
        fixed_item_size: Some(34.0),
        lifecycle: LifecycleMode::Recycled(RecyclePoolConfig::default()),
        ..VirtualListControllerConfig::default()
    });

    view! {
        Node(test_id: "ks-vl-panel-recycled", style: TypedStyle::col().width_pct(100.0).gap(8.0)) {
            Node(style: TypedStyle::row().flex_wrap(FlexWrap::Wrap).gap(6.0).align(FlexAlign::Center)) {
                Button(size: ButtonSize::Sm, variant: ButtonVariant::Outline, on_press: move |()| ctrl.scroll_to_start()) {
                    Text("Jump #0")
                }
                Button(size: ButtonSize::Sm, variant: ButtonVariant::Outline, on_press: move |()| ctrl.scroll_to_index(50_000, ScrollAlign::Start)) {
                    Text("Jump #50k")
                }
                Button(size: ButtonSize::Sm, variant: ButtonVariant::Outline, on_press: move |()| ctrl.scroll_to_index(99_999, ScrollAlign::End)) {
                    Text("Jump #99,999")
                }
                Badge(
                    label: move || {
                        let range = ctrl.visible_range().get();
                        format!("Pool slots: {} · {}..{}", ctrl.active_slot_count(), range.start, range.end)
                    },
                    variant: BadgeVariant::Success,
                )
            }
            VirtualList(
                controller: ctrl,
                test_id: "ks-vl-recycled-list",
                viewport_override: 204.0f32,
                nv_style: move || {
                    let theme = use_theme();
                    Some(
                        TypedStyle::new()
                            .border(1.0, theme.border.default)
                            .radius(theme.radius.md)
                            .bg(theme.surface.base),
                    )
                },
                render_recycled_item: move |slot: RecycledSlot| {
                    AnyView::new(view! {
                        Node(style: move || {
                            let theme = use_theme();
                            TypedStyle::row()
                                .width_pct(100.0)
                                .height_pct(100.0)
                                .justify(FlexJustify::SpaceBetween)
                                .align(FlexAlign::Center)
                                .padding_x(10.0)
                                .border(1.0, theme.border.subtle)
                        }) {
                            Text(
                                move || format!("Recycled Row #{:05} (slot {}, epoch {})", slot.index.get(), slot.slot_id.raw(), slot.epoch.get()),
                                style: caption_muted_style,
                            )
                        }
                    })
                },
            )
        }
    }
}
