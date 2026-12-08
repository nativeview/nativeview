//! Sample layout stage cards and live telemetry panel views for the inspector showcase.

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_inspector::{InspectorFlags, InspectorNodeSnapshot, LayoutWarningFlags};
use nativeview_reactive::{LocalSignal, SharedSignalHandle};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{FlexWrap, Overflow};
use nativeview_ui::use_theme;
use nativeview_view::{AnyView, view};

use crate::state::{
    BOX_CARD_BORDER, BOX_CARD_MARGIN, BOX_CARD_PADDING, STACKING_CARD_Z_INDEX, SampleTarget,
    ShowcaseHeatModel, format_bounds, format_edges, format_flags, format_stacking, format_warnings,
};

/// Dark surface backdrop contrasting cleanly with inspector overlay bands and badges.
pub const STAGE_BG: ColorRgba = ColorRgba::rgb(11, 17, 32);
pub(crate) const PANEL_BG: ColorRgba = ColorRgba::rgb(15, 23, 42);
pub(crate) const CARD_BG: ColorRgba = ColorRgba::rgb(23, 33, 52);
pub(crate) const CARD_SELECTED_BORDER: ColorRgba = ColorRgba::rgb(56, 189, 248);
pub(crate) const CARD_BORDER: ColorRgba = ColorRgba::rgb(51, 65, 85);
pub(crate) const SUBTLE_WELL: ColorRgba = ColorRgba::rgb(30, 41, 59);

const MARGIN_SWATCH: ColorRgba = ColorRgba::rgb(249, 115, 22);
const BORDER_SWATCH: ColorRgba = ColorRgba::rgb(250, 204, 21);
const PADDING_SWATCH: ColorRgba = ColorRgba::rgb(34, 197, 94);
const CONTENT_SWATCH: ColorRgba = ColorRgba::rgb(56, 189, 248);
const ROSE_ACCENT: ColorRgba = ColorRgba::rgb(251, 113, 133);
const AMBER_ACCENT: ColorRgba = ColorRgba::rgb(251, 191, 36);
const INDIGO_ACCENT: ColorRgba = ColorRgba::rgb(129, 140, 248);

fn telemetry_row(
    label: &'static str,
    test_id: &'static str,
    accent: ColorRgba,
    value_fn: impl Fn() -> String + 'static,
) -> AnyView {
    AnyView::new(view! {
        Node(
            style: TypedStyle::new()
                .flex_col()
                .gap(1.5)
                .padding_xy(10.0, 6.0)
                .radius(7.0)
                .bg(CARD_BG)
                .border(1.0, SUBTLE_WELL),
        ) {
            Text(label, style: move || TypedStyle::new().font_size(10.0).color(use_theme().text.secondary))
            Text(value_fn, test_id: test_id, style: TypedStyle::new().font_size(12.0).font_weight(700).color(accent))
        }
    })
}

fn legend_chip(label: &'static str, color: ColorRgba) -> AnyView {
    AnyView::new(view! {
        Node(
            style: TypedStyle::row()
                .align_items(FlexAlign::Center)
                .gap(5.0)
                .padding_xy(7.0, 3.0)
                .radius(5.0)
                .bg(CARD_BG),
        ) {
            Node(style: TypedStyle::new().width_px(9.0).height_px(9.0).radius(2.0).bg(color))
            Text(label, style: move || TypedStyle::new().font_size(10.5).color(use_theme().text.secondary))
        }
    })
}

fn heat_bars(heat: LocalSignal<ShowcaseHeatModel>) -> Vec<AnyView> {
    SampleTarget::ALL
        .into_iter()
        .enumerate()
        .map(|(idx, card)| {
            AnyView::new(view! {
                Node(style: TypedStyle::col().flex_grow(1.0).align_items(FlexAlign::Center).gap(3.0)) {
                    Node(
                        style: TypedStyle::new()
                            .width_pct(100.0)
                            .height_px(32.0)
                            .flex_col()
                            .justify_content(FlexJustify::FlexEnd)
                            .radius(4.0)
                            .bg(PANEL_BG)
                            .padding(2.0),
                    ) {
                        Node(
                            style: move || {
                                let ratio = heat.get().card_heat_ratios()[idx];
                                let bar_h = (4.0 + ratio * 24.0).clamp(4.0, 28.0);
                                let col = if ratio > 0.45 {
                                    ROSE_ACCENT
                                } else if ratio > 0.01 {
                                    AMBER_ACCENT
                                } else {
                                    SUBTLE_WELL
                                };
                                TypedStyle::new().width_pct(100.0).height_px(bar_h).radius(3.0).bg(col)
                            },
                        ) {}
                    }
                    Text(
                        match card {
                            SampleTarget::BoxCard => "Box",
                            SampleTarget::StackingCard => "SC",
                            SampleTarget::OverflowCard => "Clip",
                            SampleTarget::ChurnCard => "Churn",
                        },
                        style: move || TypedStyle::new().font_size(9.5).color(use_theme().text.secondary),
                    )
                }
            })
        })
        .collect()
}

pub(crate) fn sample_stage(
    target: SharedSignalHandle<SampleTarget>,
    heat: LocalSignal<ShowcaseHeatModel>,
) -> AnyView {
    let target_box = target.clone();
    let target_sc = target.clone();
    let target_ov = target.clone();
    let target_churn = target;
    let bars = heat_bars(heat);
    let legend_chips: Vec<AnyView> = vec![
        legend_chip("Margin", MARGIN_SWATCH),
        legend_chip("Border", BORDER_SWATCH),
        legend_chip("Padding", PADDING_SWATCH),
        legend_chip("Content", CONTENT_SWATCH),
    ];

    AnyView::new(view! {
        Node(
            test_id: "sample-stage",
            style: TypedStyle::col()
                .flex_grow(1.0)
                .gap(14.0)
                .padding_top(26.0)
                .padding_right(14.0)
                .padding_bottom(14.0)
                .padding_left(14.0)
                .radius(10.0)
                .bg(PANEL_BG)
                .border(1.0, SUBTLE_WELL),
        ) {
            // Row 1: Box-Model Card + Stacking-Context Card
            Node(style: TypedStyle::row().gap(14.0).align_items(FlexAlign::Stretch)) {
                // 1. Explicit Box-Model Card (asymmetric margins, 4px border, 14/18 padding)
                Node(
                    test_id: "sample-box-card",
                    style: move || {
                        let selected = target_box.get() == SampleTarget::BoxCard;
                        let border_col = if selected { CARD_SELECTED_BORDER } else { CARD_BORDER };
                        let churn_tint = if heat.get().churn_count().is_multiple_of(2) {
                            CARD_BG
                        } else {
                            ColorRgba::rgb(27, 40, 62)
                        };
                        TypedStyle::col()
                            .flex_grow(1.0)
                            .flex_basis_px(0.0)
                            .min_width_px(0.0)
                            .gap(8.0)
                            .margin_top(BOX_CARD_MARGIN[0])
                            .margin_right(BOX_CARD_MARGIN[1])
                            .margin_bottom(BOX_CARD_MARGIN[2])
                            .margin_left(BOX_CARD_MARGIN[3])
                            .padding_top(BOX_CARD_PADDING[0])
                            .padding_right(BOX_CARD_PADDING[1])
                            .padding_bottom(BOX_CARD_PADDING[2])
                            .padding_left(BOX_CARD_PADDING[3])
                            .border(BOX_CARD_BORDER, border_col)
                            .radius(8.0)
                            .bg(churn_tint)
                    },
                ) {
                    Text("Box-Model Card", style: move || TypedStyle::new().font_size(13.0).font_weight(700).color(use_theme().text.primary))
                    Text("m:12/10/8/14 · b:4 · p:14/18", style: TypedStyle::new().font_size(11.0).color(CONTENT_SWATCH))
                    Node(style: TypedStyle::row().gap(8.0)) {
                        Node(style: TypedStyle::new().flex_grow(1.0).padding_xy(8.0, 5.0).radius(5.0).bg(SUBTLE_WELL)) {
                            Text("Flex Child A", style: move || TypedStyle::new().font_size(10.5).color(use_theme().text.secondary))
                        }
                        Node(style: TypedStyle::new().flex_grow(1.0).padding_xy(8.0, 5.0).radius(5.0).bg(SUBTLE_WELL)) {
                            Text("Flex Child B", style: move || TypedStyle::new().font_size(10.5).color(use_theme().text.secondary))
                        }
                    }
                }

                // 2. Stacking-Context Card (position: relative + z-index: 4 + opacity: 0.95)
                Node(
                    test_id: "sample-stacking-card",
                    style: move || {
                        let selected = target_sc.get() == SampleTarget::StackingCard;
                        TypedStyle::col()
                            .flex_grow(1.0)
                            .flex_basis_px(0.0)
                            .min_width_px(0.0)
                            .gap(8.0)
                            .position_relative()
                            .z_index(STACKING_CARD_Z_INDEX)
                            .opacity(0.95)
                            .margin(8.0)
                            .padding(14.0)
                            .border(2.0, if selected { CARD_SELECTED_BORDER } else { INDIGO_ACCENT })
                            .radius(8.0)
                            .bg(CARD_BG)
                    },
                ) {
                    Text("Stacking Context Card", style: move || TypedStyle::new().font_size(13.0).font_weight(700).color(use_theme().text.primary))
                    Text("position: relative · z-index: 4 · opacity: 0.95", style: TypedStyle::new().font_size(10.5).color(INDIGO_ACCENT))
                    Text("Emits SC z=4 badge when STACKING_BADGES is active.", style: move || TypedStyle::new().font_size(10.5).color(use_theme().text.secondary))
                }
            }

            // Row 2: Clipped Overflow Warning Card + Layout/Paint Churn Heat Card
            Node(style: TypedStyle::row().gap(14.0).align_items(FlexAlign::Stretch)) {
                // 3. Intentionally overflowing clipped box -> LayoutWarningFlags::OVERFLOW_CLIP (!CLIP)
                Node(
                    test_id: "sample-overflow-card",
                    style: move || {
                        let selected = target_ov.get() == SampleTarget::OverflowCard;
                        TypedStyle::col()
                            .flex_grow(1.0)
                            .flex_basis_px(0.0)
                            .min_width_px(0.0)
                            .height_px(108.0)
                            .overflow(Overflow::Hidden)
                            .margin(6.0)
                            .padding(10.0)
                            .gap(6.0)
                            .border(2.0, if selected { CARD_SELECTED_BORDER } else { ROSE_ACCENT })
                            .radius(8.0)
                            .bg(CARD_BG)
                    },
                ) {
                    Text("Clipped Overflow Card", style: move || TypedStyle::new().font_size(13.0).font_weight(700).color(use_theme().text.primary))
                    Text("overflow: hidden · fixed 108px height", style: TypedStyle::new().font_size(10.5).color(ROSE_ACCENT))
                    Node(
                        test_id: "sample-overflow-child",
                        style: TypedStyle::new()
                            .width_px(380.0)
                            .height_px(124.0)
                            .flex_shrink(0.0)
                            .padding(8.0)
                            .radius(6.0)
                            .bg(SUBTLE_WELL),
                    ) {
                        Text(
                            "Oversized 380x124 non-shrinking child triggering OVERFLOW_CLIP (!CLIP)",
                            style: move || TypedStyle::new().font_size(10.5).color(use_theme().text.secondary),
                        )
                    }
                }

                // 4. Layout & Paint Churn Card lighting up InspectorHeatTracker & PAINT_FLASHES
                Node(
                    test_id: "sample-churn-card",
                    style: move || {
                        let c = heat.get().churn_count();
                        let selected = target_churn.get() == SampleTarget::ChurnCard;
                        let pad = if c.is_multiple_of(2) { 12.0 } else { 18.0 };
                        let bg = if c == 0 {
                            CARD_BG
                        } else if c.is_multiple_of(2) {
                            ColorRgba::rgb(30, 41, 59)
                        } else {
                            ColorRgba::rgb(38, 34, 62)
                        };
                        let border_col = if selected {
                            CARD_SELECTED_BORDER
                        } else if c > 0 {
                            AMBER_ACCENT
                        } else {
                            CARD_BORDER
                        };
                        TypedStyle::col()
                            .flex_grow(1.0)
                            .flex_basis_px(0.0)
                            .min_width_px(0.0)
                            .gap(6.0)
                            .margin(6.0)
                            .padding(pad)
                            .border(2.0, border_col)
                            .radius(8.0)
                            .bg(bg)
                    },
                ) {
                    Node(style: TypedStyle::row().justify_content(FlexJustify::SpaceBetween).align_items(FlexAlign::Center)) {
                        Text("Churn Heat Card", style: move || TypedStyle::new().font_size(13.0).font_weight(700).color(use_theme().text.primary))
                        Text(
                            move || format!("Churn #{}", heat.get().churn_count()),
                            test_id: "churn-counter-badge",
                            style: TypedStyle::new().font_size(11.0).font_weight(700).color(AMBER_ACCENT),
                        )
                    }
                    Node(style: TypedStyle::row().gap(6.0).align_items(FlexAlign::FlexEnd)) {
                        {bars}
                    }
                }
            }

            // Legend footer inside stage
            Node(
                style: TypedStyle::row()
                    .align_items(FlexAlign::Center)
                    .justify_content(FlexJustify::SpaceBetween)
                    .flex_wrap(FlexWrap::Wrap)
                    .gap(6.0),
            ) {
                Node(style: TypedStyle::row().gap(6.0).flex_wrap(FlexWrap::Wrap)) {
                    {legend_chips}
                }
                Text(
                    "Flash colors: Sky=Composite · Amber=Paint · Red=Layout",
                    style: move || TypedStyle::new().font_size(10.0).color(use_theme().text.secondary),
                )
            }
        }
    })
}

pub(crate) fn telemetry_panel(
    flags: SharedSignalHandle<InspectorFlags>,
    target: SharedSignalHandle<SampleTarget>,
    live_snapshot: SharedSignalHandle<Option<(SampleTarget, InspectorNodeSnapshot)>>,
    heat: LocalSignal<ShowcaseHeatModel>,
) -> AnyView {
    let target_snap = target.clone();
    let current_snapshot = move || -> Option<InspectorNodeSnapshot> {
        let t = target_snap.get();
        live_snapshot
            .get()
            .and_then(|(lt, snap)| (lt == t).then_some(snap))
    };

    let snap_bounds = current_snapshot.clone();
    let snap_edges = current_snapshot.clone();
    let snap_stack = current_snapshot.clone();
    let snap_warn = current_snapshot.clone();
    let snap_warn_color = current_snapshot;
    let flags_row = flags.clone();
    let flags_warn = flags;
    let target_row = target;

    let telemetry_rows: Vec<AnyView> = vec![
        telemetry_row("Active InspectorFlags", "telemetry-flags", CONTENT_SWATCH, move || {
            format_flags(flags_row.get())
        }),
        telemetry_row("Selected Node", "telemetry-target", ColorRgba::rgb(241, 245, 249), move || {
            let t = target_row.get();
            format!("{} [{}]", t.label(), t.test_id())
        }),
        telemetry_row("Border Box Bounds", "telemetry-bounds", CONTENT_SWATCH, move || {
            snap_bounds().map_or_else(|| "—".to_owned(), |s| format_bounds(s.border_box))
        }),
        telemetry_row("CompactEdges (m / b / p)", "telemetry-edges", PADDING_SWATCH, move || {
            snap_edges().map_or_else(|| "—".to_owned(), |s| format_edges(s.edges))
        }),
        telemetry_row("Stacking Context", "telemetry-stacking", INDIGO_ACCENT, move || {
            snap_stack().map_or_else(|| "—".to_owned(), |s| format_stacking(&s))
        }),
        AnyView::new(view! {
            Node(
                style: TypedStyle::new()
                    .flex_col()
                    .gap(1.5)
                    .padding_xy(10.0, 6.0)
                    .radius(7.0)
                    .bg(CARD_BG)
                    .border(1.0, SUBTLE_WELL),
            ) {
                Text("LayoutWarningFlags", style: move || TypedStyle::new().font_size(10.0).color(use_theme().text.secondary))
                Text(
                    move || match snap_warn() {
                        Some(s) => format_warnings(s.warnings),
                        None if !flags_warn.get().is_enabled() => "NONE (inspector off)".to_owned(),
                        None => "—".to_owned(),
                    },
                    test_id: "telemetry-warnings",
                    style: move || {
                        let color = if snap_warn_color().is_none_or(|s| s.warnings == LayoutWarningFlags::NONE) {
                            PADDING_SWATCH
                        } else {
                            ROSE_ACCENT
                        };
                        TypedStyle::new().font_size(12.0).font_weight(700).color(color)
                    },
                )
            }
        }),
        telemetry_row("InspectorHeatTracker", "telemetry-heat", AMBER_ACCENT, move || {
            let h = heat.get();
            let churn_h = h.heat_of(SampleTarget::ChurnCard);
            format!(
                "churn={} flashes={} dirty={} kind={}",
                h.churn_count(),
                h.active_flash_count(),
                churn_h.dirty_commits,
                h.last_kind().label()
            )
        }),
    ];

    AnyView::new(view! {
        Node(
            test_id: "telemetry-panel",
            style: TypedStyle::col()
                .width_px(300.0)
                .flex_shrink(0.0)
                .gap(7.0)
                .padding(12.0)
                .radius(10.0)
                .bg(PANEL_BG)
                .border(1.0, SUBTLE_WELL),
        ) {
            Text(
                "Live Inspector Telemetry",
                style: move || TypedStyle::new().font_size(13.0).font_weight(700).color(use_theme().text.primary),
            )
            Node(style: TypedStyle::col().gap(5.0)) { {telemetry_rows} }
        }
    })
}
