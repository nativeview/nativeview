//! Interactive `"virtual-list-100k"` demo showcasing 100,000 virtualized rows with O(1) slice
//! math, instant category filtering, jump-to-row controls, and live visible window telemetry.

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_reactive::{LocalSignal, ReadSignal, Signal};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::FlexWrap;
use nativeview_ui::{
    Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, RowHeights, VirtualList,
    VirtualListState, use_theme,
};
use nativeview_view::{component, AnyView, Match, Node, Text, View};

pub const VIRTUAL_LIST_TOTAL_ROWS: usize = 100_000;
const ROW_HEIGHT_PX: u32 = 34;
const VIEWPORT_HEIGHT_PX: f64 = 204.0;
const OVERSCAN_ROWS: usize = 2;

pub const VIRTUAL_LIST_SOURCE: &str = r#"use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_reactive::ReadSignal;
use nativeview_style::TypedStyle;
use nativeview_ui::{RowHeights, VirtualList};
use nativeview_view::{component, AnyView, Node, Text, View};

#[component]
pub fn VirtualList100kDemo() -> impl View {
    let heights = RowHeights::uniform(100_000, 34);
    VirtualList::new(heights, 204.0, move |(idx, selected): (usize, ReadSignal<bool>)| {
        AnyView::new(
            Node::new()
                .style(TypedStyle::row().width_pct(100.0).justify(FlexJustify::SpaceBetween).align(FlexAlign::Center).padding_x(10.0))
                .child(Text(format!("Row #{idx:05} — Frame Telemetry Event")))
                .child(Text(move || if selected.get() { "Selected" } else { "0.14ms" })),
        )
    })
    .overscan(2)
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

#[component]
pub fn VirtualList100kDemo() -> impl View {
    let filter = LocalSignal::new(RowFilter::All);
    let jump_target = Signal::new(0u32);
    let jump_epoch = Signal::new(0u32);
    let selected_row = LocalSignal::new(Some(0usize));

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
                    jump_target.set(0);
                    selected_row.set(Some(0));
                    jump_epoch.update(|e| *e += 1);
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
                    jump_target.set(clamped as u32);
                    selected_row.set(Some(clamped));
                    jump_epoch.update(|e| *e += 1);
                })
                .children(Text(format!("Jump {label}"))),
        )
    })
    .collect();

    let list_view = Match::new(
        move || (filter.get(), jump_epoch.get()),
        move |&(current_filter, _): &(RowFilter, u32)| {
            let total_rows = current_filter.count();
            let clamped_jump = (jump_target.get() as usize).min(total_rows.saturating_sub(1));
            let scroll_offset = (clamped_jump as f64) * f64::from(ROW_HEIGHT_PX);
            let heights = RowHeights::uniform(total_rows, ROW_HEIGHT_PX);

            VirtualList::new(
                heights,
                VIEWPORT_HEIGHT_PX as f32,
                move |(idx, is_selected): (usize, ReadSignal<bool>)| {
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
                                            .font_weight(700)
                                            .color(use_theme().status.accent.text)
                                    }))
                                    .child(
                                        Text(format!("Row #{src_idx:05} · {subsystem}")).style(
                                            move || {
                                                let theme = use_theme();
                                                let sel = is_selected.get();
                                                TypedStyle::new()
                                                    .font_size(12.0)
                                                    .font_weight(if sel { 700 } else { 500 })
                                                    .color(if sel {
                                                        theme.status.accent.text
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
                },
            )
            .test_id("pg-vlist-list")
            .accessibility_label("100,000 row virtualized telemetry list")
            .overscan(OVERSCAN_ROWS)
            .initial_scroll_offset(scroll_offset as f32)
            .initial_selected(move || selected_row.get())
            .on_select(move |idx: usize| selected_row.set(Some(idx)))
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
                                .gap(6.0)
                                .align(FlexAlign::Center),
                        )
                        .child(
                            Badge::new(move || format!("Rows: {}", filter.get().count()))
                                .test_id("pg-vlist-total")
                                .variant(BadgeVariant::Accent),
                        )
                        .child(
                            Badge::new(move || {
                                let total_rows = filter.get().count();
                                let clamped =
                                    (jump_target.get() as usize).min(total_rows.saturating_sub(1));
                                let offset = (clamped as f64) * f64::from(ROW_HEIGHT_PX);
                                let mut preview = VirtualListState::new(
                                    RowHeights::uniform(total_rows, ROW_HEIGHT_PX),
                                    VIEWPORT_HEIGHT_PX,
                                    OVERSCAN_ROWS,
                                );
                                preview.set_scroll_offset(offset);
                                let slice = preview.slice();
                                format!(
                                    "Mounted: {} ({}..{})",
                                    slice.visible_count, slice.start, slice.end
                                )
                            })
                            .test_id("pg-vlist-window")
                            .variant(BadgeVariant::Success),
                        )
                        .child(
                            Badge::new(move || {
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
                            .variant(BadgeVariant::Neutral),
                        ),
                )
                .child(Text("O(1) uniform windowing · 34px rows").style(move || {
                    TypedStyle::new()
                        .font_size(11.0)
                        .color(use_theme().text.tertiary)
                })),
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
                        .children(jump_buttons),
                ),
        )
        .child(list_view)
}
