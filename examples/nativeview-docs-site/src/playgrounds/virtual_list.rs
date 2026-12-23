//! Interactive `"virtual-list-100k"` demo showcasing 100,000 virtualized rows powered by
//! `nativeview-virtual-list`'s [`VirtualList`] and [`VirtualListController`], with instant
//! category filtering, jump-to-row controls, live Keyed / Recycled lifecycle switching, and live
//! visible-window telemetry.

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_reactive::{Callback, LocalSignal, Signal};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::FlexWrap;
use nativeview_ui::{
    AriaConfig, Button, ButtonSize, ButtonVariant, LifecycleMode, PositioningMode,
    RecyclePoolConfig, RecycledSlot, ScrollAlign, VirtualList, VirtualListController,
    VirtualListControllerConfig, use_theme,
};
use nativeview_view::{AnyView, Match, Node, Text, View, component};

pub const VIRTUAL_LIST_TOTAL_ROWS: usize = 100_000;
const ROW_HEIGHT_PX: f32 = 34.0;
const VIEWPORT_HEIGHT_PX: f32 = 204.0;

pub const VIRTUAL_LIST_SOURCE: &str = r#"use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_reactive::Signal;
use nativeview_style::TypedStyle;
use nativeview_ui::{
    AriaConfig, LifecycleMode, RecyclePoolConfig, RecycledSlot, ScrollAlign, VirtualList,
    VirtualListController, VirtualListControllerConfig,
};
use nativeview_view::{component, AnyView, Node, Text, View};

#[component]
pub fn VirtualList100kDemo() -> impl View {
    let selected = Signal::new(0usize);
    let ctrl = VirtualListController::new(VirtualListControllerConfig {
        item_count: 100_000,
        fixed_item_size: Some(34.0),
        lifecycle: LifecycleMode::Recycled(RecyclePoolConfig::default()),
        ..VirtualListControllerConfig::default()
    });

    VirtualList::builder()
        .controller(ctrl)
        .viewport_override(204.0f32)
        .selected_index(move || Some(selected.get()))
        .aria(AriaConfig::listbox("100,000 row telemetry list"))
        .on_select(move |idx: usize| selected.set(idx))
        .render_recycled_item(move |slot: RecycledSlot| {
            AnyView::new(
                Node::new()
                    .style(
                        TypedStyle::row()
                            .width_pct(100.0)
                            .height_pct(100.0)
                            .justify(FlexJustify::SpaceBetween)
                            .align(FlexAlign::Center)
                            .padding_x(10.0),
                    )
                    .child(Text(move || {
                        format!("Row #{:05} — Frame Telemetry Event", slot.index.get())
                    }))
                    .child(Text(move || {
                        if selected.get() == slot.index.get() { "Selected" } else { "0.14ms" }
                    })),
            )
        })
        .build()
}"#;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RowFilter {
    All,
    Critical,
    Layout,
    Sync,
}

impl RowFilter {
    fn label(self) -> &'static str {
        match self {
            Self::All => "All (100,000)",
            Self::Critical => "Critical (25,000)",
            Self::Layout => "Layout (25,000)",
            Self::Sync => "Sync (50,000)",
        }
    }

    fn count(self) -> usize {
        match self {
            Self::All => VIRTUAL_LIST_TOTAL_ROWS,
            Self::Critical => 25_000,
            Self::Layout => 25_000,
            Self::Sync => 50_000,
        }
    }

    fn source_index(self, filtered_idx: usize) -> usize {
        match self {
            Self::All => filtered_idx,
            Self::Critical => filtered_idx * 4,
            Self::Layout => filtered_idx * 4 + 1,
            Self::Sync => filtered_idx * 2 + 1,
        }
    }

    fn tag_for(source_idx: usize) -> (&'static str, &'static str) {
        match source_idx % 4 {
            0 => ("CRIT", "frame-budget"),
            1 => ("LAYT", "taffy-pass"),
            2 => ("SYNC", "crdt-delta"),
            _ => ("DRAW", "skia-flush"),
        }
    }
}

fn make_controller(item_count: usize, recycled: bool) -> VirtualListController {
    VirtualListController::new(VirtualListControllerConfig {
        item_count,
        item_size_estimate: ROW_HEIGHT_PX,
        fixed_item_size: Some(ROW_HEIGHT_PX),
        positioning: if recycled {
            PositioningMode::PositionedCanvas
        } else {
            PositioningMode::FlowSpacers
        },
        lifecycle: if recycled {
            LifecycleMode::Recycled(RecyclePoolConfig::default())
        } else {
            LifecycleMode::Keyed
        },
        ..VirtualListControllerConfig::default()
    })
}

#[component]
pub fn VirtualList100kDemo() -> impl View {
    let filter = LocalSignal::new(RowFilter::All);
    let recycled_mode = Signal::new(true);
    let selected_row = LocalSignal::new(Some(0usize));
    let active_ctrl = LocalSignal::new(make_controller(VIRTUAL_LIST_TOTAL_ROWS, true));

    let filter_buttons: Vec<AnyView> = [
        ("all", RowFilter::All),
        ("critical", RowFilter::Critical),
        ("layout", RowFilter::Layout),
        ("sync", RowFilter::Sync),
    ]
    .into_iter()
    .map(|(fid, variant_f)| {
        AnyView::new(
            Button::new()
                .test_id(format!("pg-vlist-filter-{fid}"))
                .variant(move || {
                    if filter.get() == variant_f {
                        ButtonVariant::Primary
                    } else {
                        ButtonVariant::Secondary
                    }
                })
                .size(ButtonSize::Sm)
                .on_press(move |_| {
                    filter.set(variant_f);
                    selected_row.set(Some(0));
                    let ctrl = active_ctrl.get();
                    ctrl.set_count(variant_f.count());
                    ctrl.scroll_to_start();
                })
                .children(Text(variant_f.label())),
        )
    })
    .collect();

    let jump_buttons: Vec<AnyView> = [
        ("Top", 0usize),
        ("#25k", 25_000usize),
        ("#75k", 75_000usize),
        ("End", 99_999usize),
    ]
    .into_iter()
    .map(|(label, target)| {
        AnyView::new(
            Button::new()
                .test_id(format!("pg-vlist-jump-{target}"))
                .variant(ButtonVariant::Outline)
                .size(ButtonSize::Sm)
                .on_press(move |_| {
                    let clamped = target.min(filter.get().count().saturating_sub(1));
                    selected_row.set(Some(clamped));
                    active_ctrl.get().scroll_to_index(clamped, ScrollAlign::Start);
                })
                .children(Text(format!("Jump {label}"))),
        )
    })
    .collect();

    let mode_toggle = Button::new()
        .test_id("pg-vlist-mode-toggle")
        .variant(ButtonVariant::Secondary)
        .size(ButtonSize::Sm)
        .on_press(move |_| {
            let next_recycled = !recycled_mode.get();
            recycled_mode.set(next_recycled);
            let next_ctrl = make_controller(filter.get().count(), next_recycled);
            active_ctrl.set(next_ctrl);
            if let Some(sel) = selected_row.get() {
                next_ctrl.scroll_to_index(sel, ScrollAlign::Start);
            }
        })
        .children(Text(move || {
            if recycled_mode.get() {
                "Mode: Recycled"
            } else {
                "Mode: Keyed"
            }
        }));

    let list_view = Match::new(
        move || recycled_mode.get(),
        move |&is_recycled: &bool| {
            let ctrl = active_ctrl.get();
            let render_row_view = move |idx: usize| -> AnyView {
                let current_filter = filter.get();
                let src_idx = current_filter.source_index(idx);
                let (kind_tag, subsystem) = RowFilter::tag_for(src_idx);
                let latency_us = 110 + ((src_idx * 37) % 240);

                AnyView::new(
                    Node::new()
                        .style(move || {
                            TypedStyle::row()
                                .width_pct(100.0)
                                .height_pct(100.0)
                                .justify(FlexJustify::SpaceBetween)
                                .align(FlexAlign::Center)
                                .padding_x(10.0)
                                .border(1.0, use_theme().border.default)
                        })
                        .child(
                            Node::new()
                                .style(TypedStyle::row().align(FlexAlign::Center).gap(10.0))
                                .child(Text(format!("[{kind_tag}]")).style(move || {
                                    TypedStyle::new()
                                        .font_size(11.0)
                                        .font_weight(600)
                                        .color(use_theme().text.secondary)
                                }))
                                .child(
                                    Text(format!("Row #{src_idx:05} · {subsystem}")).style(
                                        move || {
                                            let theme = use_theme();
                                            let sel = selected_row.get() == Some(idx);
                                            TypedStyle::new()
                                                .font_size(12.0)
                                                .font_weight(if sel { 600 } else { 500 })
                                                .color(if sel {
                                                    theme.text.link
                                                } else {
                                                    theme.text.primary
                                                })
                                        },
                                    ),
                                ),
                        )
                        .child(Text(format!("{latency_us} µs")).style(move || {
                            TypedStyle::new()
                                .font_size(11.0)
                                .color(use_theme().text.tertiary)
                        })),
                )
            };

            let render_recycled = move |slot: RecycledSlot| -> AnyView {
                AnyView::new(
                    Node::new()
                        .style(move || {
                            TypedStyle::row()
                                .width_pct(100.0)
                                .height_pct(100.0)
                                .justify(FlexJustify::SpaceBetween)
                                .align(FlexAlign::Center)
                                .padding_x(10.0)
                                .border(1.0, use_theme().border.default)
                        })
                        .child(
                            Node::new()
                                .style(TypedStyle::row().align(FlexAlign::Center).gap(10.0))
                                .child(
                                    Text(move || {
                                        let src_idx = filter.get().source_index(slot.index.get());
                                        let (kind_tag, _) = RowFilter::tag_for(src_idx);
                                        format!("[{kind_tag}]")
                                    })
                                    .style(move || {
                                        TypedStyle::new()
                                            .font_size(11.0)
                                            .font_weight(600)
                                            .color(use_theme().text.secondary)
                                    }),
                                )
                                .child(
                                    Text(move || {
                                        let src_idx = filter.get().source_index(slot.index.get());
                                        let (_, subsystem) = RowFilter::tag_for(src_idx);
                                        format!("Row #{src_idx:05} · {subsystem}")
                                    })
                                    .style(move || {
                                        let theme = use_theme();
                                        let sel = selected_row.get() == Some(slot.index.get());
                                        TypedStyle::new()
                                            .font_size(12.0)
                                            .font_weight(if sel { 600 } else { 500 })
                                            .color(if sel {
                                                theme.text.link
                                            } else {
                                                theme.text.primary
                                            })
                                    }),
                                ),
                        )
                        .child(
                            Text(move || {
                                let src_idx = filter.get().source_index(slot.index.get());
                                let latency_us = 110 + ((src_idx * 37) % 240);
                                format!("{latency_us} µs")
                            })
                            .style(move || {
                                TypedStyle::new()
                                    .font_size(11.0)
                                    .color(use_theme().text.tertiary)
                            }),
                        ),
                )
            };

            let mut builder = VirtualList::builder()
                .controller(ctrl)
                .test_id("pg-vlist-list")
                .item_count(move || Some(filter.get().count()))
                .fixed_item_size(ROW_HEIGHT_PX)
                .viewport_override(VIEWPORT_HEIGHT_PX)
                .selected_index(move || selected_row.get())
                .aria(AriaConfig::listbox("100,000 row virtualized telemetry list"))
                .nv_style(move || {
                    let theme = use_theme();
                    Some(
                        TypedStyle::new()
                            .border(1.0, theme.border.default)
                            .radius(theme.radius.md)
                            .bg(theme.surface.base),
                    )
                })
                .on_select(move |idx: usize| selected_row.set(Some(idx)));

            if is_recycled {
                builder = builder.render_recycled_item(Callback::new(render_recycled));
            } else {
                builder = builder.render_item(Callback::new(render_row_view));
            }
            builder.build()
        },
    );

    Node::new()
        .test_id("pg-vlist-root")
        .style(TypedStyle::col().width_pct(100.0).gap(10.0))
        .child(
            Node::new()
                .test_id("pg-vlist-telemetry")
                .style(
                    TypedStyle::row()
                        .width_pct(100.0)
                        .justify(FlexJustify::SpaceBetween)
                        .align(FlexAlign::Center)
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(8.0),
                )
                .child(
                    Node::new()
                        .style(
                            TypedStyle::row()
                                .flex_wrap(FlexWrap::Wrap)
                                .gap(12.0)
                                .align(FlexAlign::Center),
                        )
                        .child(
                            Text(move || format!("Rows: {}", filter.get().count()))
                                .test_id("pg-vlist-total")
                                .style(move || {
                                    let theme = use_theme();
                                    TypedStyle::new()
                                        .font_size(12.0)
                                        .font_family(theme.typography.code.family.css())
                                        .font_weight(600)
                                        .color(theme.text.primary)
                                }),
                        )
                        .child(
                            Text(move || {
                                let range = active_ctrl.get().visible_range().get();
                                let count = range.end.saturating_sub(range.start);
                                format!("Mounted: {count} ({}..{})", range.start, range.end)
                            })
                            .test_id("pg-vlist-window")
                            .style(move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .font_size(12.0)
                                    .font_family(theme.typography.code.family.css())
                                    .color(theme.text.secondary)
                            }),
                        )
                        .child(
                            Text(move || {
                                let f = filter.get();
                                let total_rows = f.count();
                                let lbl = selected_row
                                    .get()
                                    .map(|r| {
                                        format!(
                                            "#{:05}",
                                            f.source_index(r.min(total_rows.saturating_sub(1)))
                                        )
                                    })
                                    .unwrap_or_else(|| "None".to_string());
                                format!("Selected: {lbl}")
                            })
                            .test_id("pg-vlist-selected")
                            .style(move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .font_size(12.0)
                                    .font_family(theme.typography.code.family.css())
                                    .color(theme.text.secondary)
                            }),
                        ),
                )
                .child(
                    Text(move || {
                        if recycled_mode.get() {
                            "Recycled pool · 34px rows"
                        } else {
                            "Keyed rows · 34px rows"
                        }
                    })
                    .style(move || {
                        TypedStyle::new()
                            .font_size(12.0)
                            .color(use_theme().text.secondary)
                    }),
                ),
        )
        .child(
            Node::new()
                .style(
                    TypedStyle::row()
                        .width_pct(100.0)
                        .justify(FlexJustify::SpaceBetween)
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(8.0),
                )
                .child(
                    Node::new()
                        .style(TypedStyle::row().flex_wrap(FlexWrap::Wrap).gap(6.0))
                        .children(filter_buttons),
                )
                .child(
                    Node::new()
                        .style(TypedStyle::row().flex_wrap(FlexWrap::Wrap).gap(6.0))
                        .children(jump_buttons)
                        .child(mode_toggle),
                ),
        )
        .child(list_view)
}
