//! Virtualization showcase dogfooding `nativeview-virtual-list`:
//! - Primary 1,000-row variable-height `VirtualList` with `VirtualListController`, Jump #0/#250/#500/#999,
//!   and MVCP `Prepend +3` anchoring (preserving all E2E `test_id`s).
//! - Interactive demo switcher for Auto-Measured Feed, Horizontal Carousel, Masonry Waterfall,
//!   Slivers + Sticky Headers, Un-Inverted Streaming Chat, and Recycled 100k List.

mod collection_demo;
mod data_table_demo;
mod demos;
mod grid_demo;
mod sheet_demo;

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_reactive::{untrack, LocalSignal};
use nativeview_style::TypedStyle;
use nativeview_tables::{FlexWrap, OverscrollBehavior};
use nativeview_ui::{
    use_theme, AriaConfig, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, ItemKey,
    OverscanConfig, Px16, ScrollAlign, VirtualList, VirtualListController,
    VirtualListControllerConfig,
};
use nativeview_view::{component, view, AnyView, Match, Prop, View};

use crate::i18n_copy::copy;
use crate::sections::{ui_muted_style, DemoStage};
use collection_demo::CollectionDemo;
use data_table_demo::DataTableDemo;
use demos::{
    AutoMeasuredFeedDemo, HorizontalCarouselDemo, MasonryWaterfallDemo, Recycled100kDemo,
    SliverStickyDemo, StreamingChatDemo,
};
use grid_demo::GridDemo;
use sheet_demo::SheetDemo;

const VIRTUAL_ROW_COUNT: usize = 1_000;
const JUMP_INDICES: [usize; 4] = [0, 250, 500, 999];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DemoTab {
    AutoMeasured,
    Carousel,
    Masonry,
    Slivers,
    StreamingChat,
    Recycled100k,
    Grid,
    DataTable,
    Deals,
    Sheet,
}

impl DemoTab {
    const ALL: [(Self, &'static str, &'static str); 10] = [
        (Self::AutoMeasured, "auto", "Auto-Measured"),
        (Self::Carousel, "carousel", "Carousel"),
        (Self::Masonry, "masonry", "Masonry"),
        (Self::Slivers, "slivers", "Slivers + Sticky"),
        (Self::StreamingChat, "chat", "Streaming Chat"),
        (Self::Recycled100k, "recycled", "Recycled 100k"),
        (Self::Grid, "grid", "Grid 10k×50"),
        (Self::DataTable, "datatable", "DataTable"),
        (Self::Deals, "deals", "Deals"),
        (Self::Sheet, "sheet", "Sheet 10k×50"),
    ];
}

#[derive(Clone, Copy)]
struct PrimaryRow {
    id: u64,
    height_px: f32,
}

#[component]
pub fn VirtualizationShowcase(pseudo: Prop<bool>) -> impl View {
    let pseudo = pseudo.into_copy();
    let initial_rows: Vec<PrimaryRow> = (0..VIRTUAL_ROW_COUNT)
        .map(|i| PrimaryRow {
            id: (i as u64) + 1_000,
            height_px: match i % 4 {
                0 => 38.0,
                1 => 48.0,
                2 => 58.0,
                _ => 44.0,
            },
        })
        .collect();

    let rows_data = LocalSignal::new(initial_rows);
    let next_prepend_id = LocalSignal::new(999u64);
    let prepended_total = LocalSignal::new(0usize);
    let selected_row = LocalSignal::new(Some(0usize));

    let primary_ctrl = VirtualListController::new(VirtualListControllerConfig {
        item_count: VIRTUAL_ROW_COUNT,
        item_size_estimate: 47.0,
        overscan: OverscanConfig {
            base_px16: Px16::from_px_u32(160),
            trailing_px16: Px16::from_px_u32(160),
            max_leading_px16: Px16::from_px_u32(160),
            lookahead_secs: 0.0,
        },
        ..VirtualListControllerConfig::default()
    });

    let active_demo = LocalSignal::new(DemoTab::AutoMeasured);

    let demo_panel = Match::new(
        move || active_demo.get(),
        move |&tab: &DemoTab| match tab {
            DemoTab::AutoMeasured => AnyView::new(AutoMeasuredFeedDemo::new()),
            DemoTab::Carousel => AnyView::new(HorizontalCarouselDemo::new()),
            DemoTab::Masonry => AnyView::new(MasonryWaterfallDemo::new()),
            DemoTab::Slivers => AnyView::new(SliverStickyDemo::new()),
            DemoTab::StreamingChat => AnyView::new(StreamingChatDemo::new()),
            DemoTab::Recycled100k => AnyView::new(Recycled100kDemo::new()),
            DemoTab::Grid => AnyView::new(GridDemo::new()),
            DemoTab::DataTable => AnyView::new(DataTableDemo::new()),
            DemoTab::Deals => AnyView::new(CollectionDemo::new()),
            DemoTab::Sheet => AnyView::new(SheetDemo::new()),
        },
    );

    view! {
        Node(style: TypedStyle::new().width_pct(100.0).flex_col().gap(16.0)) {
            // 1,000 Variable-Height Rows VirtualList (FenwickSizeTree + MVCP Prepend)
            DemoStage(
                test_id: "ks-virtual-list-card",
                title: move || Some(copy("VirtualList — 1,000 Variable-Height Rows", pseudo.get())),
            ) {
                Node(
                    style: TypedStyle::new()
                        .flex_row()
                        .flex_wrap(FlexWrap::Wrap)
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::SpaceBetween)
                        .gap(8.0),
                ) {
                    Text(
                        "FenwickSizeTree variable-height indexing with prepend anchor preservation.",
                        style: ui_muted_style,
                    )
                    Badge(
                        label: move || {
                            let total = primary_ctrl.total_extent().get().round() as u64;
                            let range = primary_ctrl.visible_range().get();
                            format!("FenwickSizeTree · {total}px total · {}..{}", range.start, range.end)
                        },
                        variant: BadgeVariant::Success,
                    )
                }
                Node(
                    style: TypedStyle::new()
                        .flex_row()
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(6.0)
                        .align_items(FlexAlign::Center),
                ) {
                    for idx_sig in JUMP_INDICES key |&idx| idx {
                        Button(
                            test_id: format!("ks-vl-jump-{}", idx_sig.peek()),
                            variant: move || {
                                if selected_row.get() == Some(idx_sig.peek()) {
                                    ButtonVariant::Primary
                                } else {
                                    ButtonVariant::Outline
                                }
                            },
                            size: ButtonSize::Sm,
                            on_press: move |()| {
                                let target_idx = idx_sig.peek();
                                selected_row.set(Some(target_idx));
                                primary_ctrl.scroll_to_index(target_idx, ScrollAlign::Start);
                            },
                        ) {
                            Text(format!("Jump #{}", idx_sig.peek()))
                        }
                    }
                    Button(
                        test_id: "ks-vl-prepend-3",
                        variant: ButtonVariant::Secondary,
                        size: ButtonSize::Sm,
                        on_press: move |()| {
                            let mut id_cursor = next_prepend_id.peek();
                            let added_rows = [40.0f32, 56.0, 64.0].map(|h| {
                                let id = id_cursor;
                                id_cursor = id_cursor.saturating_sub(1);
                                PrimaryRow { id, height_px: h }
                            });
                            next_prepend_id.set(id_cursor);
                            rows_data.with_mut(|list| {
                                list.splice(0..0, added_rows);
                            });
                            prepended_total.set(prepended_total.peek() + 3);
                            primary_ctrl.prepend(3);
                        },
                    ) {
                        Text("Prepend +3")
                    }
                    Text(
                        move || {
                            let lbl = selected_row
                                .get()
                                .map_or_else(|| "None".to_owned(), |i| format!("#{i}"));
                            format!("Selected row: {lbl}")
                        },
                        test_id: "ks-vl-selected",
                        style: ui_muted_style,
                    )
                }

                VirtualList(
                    controller: primary_ctrl,
                    test_id: "ks-virtual-list",
                    viewport_override: 240.0f32,
                    selected_index: move || selected_row.get(),
                    aria: AriaConfig::listbox("Variable-height telemetry list"),
                    get_key: move |idx: usize| {
                        rows_data.with_untracked(|list| {
                            ItemKey(list.get(idx).map_or(idx as u64, |r| r.id))
                        })
                    },
                    get_item_size: move |idx: usize| {
                        rows_data.with_untracked(|list| {
                            list.get(idx).map_or(44.0, |r| r.height_px)
                        })
                    },
                    nv_style: move || {
                        let theme = use_theme();
                        Some(
                            TypedStyle::new()
                                .overscroll_behavior_y(OverscrollBehavior::Contain)
                                .border(1.0, theme.border.default)
                                .radius(theme.radius.md)
                                .bg(theme.surface.base),
                        )
                    },
                    on_select: move |idx: usize| selected_row.set(Some(idx)),
                    render_item: move |init_idx: usize| {
                        let created_at = untrack(|| prepended_total.get());
                        let row_h = untrack(|| {
                            rows_data.with(|list| list.get(init_idx).map_or(44.0, |r| r.height_px))
                        });
                        let live_idx = move || {
                            init_idx.saturating_add(prepended_total.get().saturating_sub(created_at))
                        };
                        AnyView::new(view! {
                            Node(
                                test_id: move || format!("ks-virtual-list-row-{}", live_idx()),
                                style: move || {
                                    let theme = use_theme();
                                    let is_sel = selected_row.get() == Some(live_idx());
                                    TypedStyle::new()
                                        .width_pct(100.0)
                                        .height_pct(100.0)
                                        .flex_row()
                                        .align_items(FlexAlign::Center)
                                        .justify_content(FlexJustify::SpaceBetween)
                                        .padding_x(12.0)
                                        .gap(8.0)
                                        .bg(if is_sel {
                                            theme.status.accent.subtle
                                        } else {
                                            theme.surface.base
                                        })
                                },
                            ) {
                                Text(
                                    move || format!("Row #{} — Variable Height Telemetry Entry", live_idx()),
                                    style: move || {
                                        let theme = use_theme();
                                        let label_col = if selected_row.get() == Some(live_idx()) {
                                            theme.status.accent.text
                                        } else {
                                            theme.text.primary
                                        };
                                        TypedStyle::new()
                                            .font_size(13.0)
                                            .font_weight(600)
                                            .color(label_col)
                                    },
                                )
                                Text(
                                    format!("{row_h:.0}px"),
                                    style: move || {
                                        TypedStyle::new()
                                            .font_size(11.0)
                                            .color(use_theme().text.tertiary)
                                    },
                                )
                            }
                        })
                    },
                )
            }

            // Interactive Virtualization Modes Showcase
            DemoStage(
                test_id: "ks-vlist-demos-card",
                title: "Virtualization Modes — nativeview-virtual-list",
            ) {
                Node(
                    style: TypedStyle::new()
                        .flex_row()
                        .flex_wrap(FlexWrap::Wrap)
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::SpaceBetween)
                        .gap(8.0),
                ) {
                    Node(
                        style: TypedStyle::new()
                            .flex_row()
                            .flex_wrap(FlexWrap::Wrap)
                            .gap(6.0),
                    ) {
                        for tab_sig in DemoTab::ALL key |&(t, _, _)| t as u8 {
                            Button(
                                test_id: format!("ks-vl-demo-{}", tab_sig.peek().1),
                                variant: move || {
                                    if active_demo.get() == tab_sig.peek().0 {
                                        ButtonVariant::Primary
                                    } else {
                                        ButtonVariant::Outline
                                    }
                                },
                                size: ButtonSize::Sm,
                                on_press: move |()| active_demo.set(tab_sig.peek().0),
                            ) {
                                Text(tab_sig.peek().2)
                            }
                        }
                    }
                    Badge(label: format!("{} modes", DemoTab::ALL.len()), variant: BadgeVariant::Accent)
                }
                {demo_panel}
            }
        }
    }
}
