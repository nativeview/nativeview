//! Interactive `view!` showcase UI driving `nativeview-inspector` (`InspectorFlags`,
//! `InspectorNodeSnapshot`, `CompactEdges`, `LayoutWarningFlags`, `InspectorHeatTracker`) across
//! Skia desktop (`nativeview-inspector-skia`) and Web/WASM (`nativeview-inspector-web`).

use std::rc::Rc;

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_inspector::{InspectorFlags, InspectorNodeSnapshot, LayoutWarningFlags};
use nativeview_reactive::{LocalSignal, use_shared_signal};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{FlexWrap, Overflow};
use nativeview_ui::{
    AppBrand, Appearance, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, ThemeConfig,
    ThemeProvider, use_theme,
};
use nativeview_view::{AnyView, View, component, view};

use crate::state::{
    BOX_CARD_BORDER, BOX_CARD_MARGIN, BOX_CARD_PADDING, DEFAULT_INSPECTOR_FLAGS, FlagToggle,
    InspectorUiBridge, STACKING_CARD_Z_INDEX, SampleTarget, ShowcaseHeatModel, format_bounds,
    format_edges, format_flags, format_stacking, format_warnings,
};

/// Dark surface backdrop contrasting cleanly with inspector overlay bands and badges.
pub const STAGE_BG: ColorRgba = ColorRgba::rgb(11, 17, 32);
const PANEL_BG: ColorRgba = ColorRgba::rgb(15, 23, 42);
const CARD_BG: ColorRgba = ColorRgba::rgb(23, 33, 52);
const CARD_SELECTED_BORDER: ColorRgba = ColorRgba::rgb(56, 189, 248);
const CARD_BORDER: ColorRgba = ColorRgba::rgb(51, 65, 85);
const SUBTLE_WELL: ColorRgba = ColorRgba::rgb(30, 41, 59);

const MARGIN_SWATCH: ColorRgba = ColorRgba::rgb(249, 115, 22);
const BORDER_SWATCH: ColorRgba = ColorRgba::rgb(250, 204, 21);
const PADDING_SWATCH: ColorRgba = ColorRgba::rgb(34, 197, 94);
const CONTENT_SWATCH: ColorRgba = ColorRgba::rgb(56, 189, 248);
const ROSE_ACCENT: ColorRgba = ColorRgba::rgb(251, 113, 133);
const AMBER_ACCENT: ColorRgba = ColorRgba::rgb(251, 191, 36);
const INDIGO_ACCENT: ColorRgba = ColorRgba::rgb(129, 140, 248);

/// Optional callback notified whenever the user updates active flags or selected node target.
pub type UiSyncCallback = Rc<dyn Fn(InspectorFlags, SampleTarget)>;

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

/// Root interactive `view!` component for the standalone `nativeview-inspector` showcase.
#[component]
pub fn ShowcaseApp() -> impl View {
    showcase_view(InspectorUiBridge::new(), None)
}

/// Constructs the showcase UI bound to an explicit [`InspectorUiBridge`] and optional host notifier.
pub fn showcase_view(bridge: InspectorUiBridge, on_sync: Option<UiSyncCallback>) -> impl View {
    let flags = use_shared_signal(&bridge.flags_signal());
    let target = use_shared_signal(&bridge.target_signal());
    let live_snapshot = use_shared_signal(&bridge.live_snapshot_signal());
    let heat = LocalSignal::new(ShowcaseHeatModel::new());

    let notify = move |next_flags: InspectorFlags, next_target: SampleTarget| {
        if let Some(cb) = on_sync.as_ref() {
            cb(next_flags, next_target);
        }
    };

    let apply_flags = {
        let (b, f, s, n) = (bridge.clone(), flags.clone(), live_snapshot.clone(), notify.clone());
        move |next: InspectorFlags| {
            f.set(next);
            if !next.is_enabled() {
                s.set(None);
            }
            b.bump_version();
            n(next, b.target());
        }
    };
    let toggle_flag = {
        let (b, apply) = (bridge.clone(), apply_flags.clone());
        move |bit: InspectorFlags| apply(b.flags().toggle(bit))
    };
    let select_target = {
        let (b, t, n) = (bridge.clone(), target.clone(), notify.clone());
        move |next: SampleTarget| {
            t.set(next);
            b.bump_version();
            n(b.flags(), next);
        }
    };
    let reset_all = {
        let (b, f, t, s, n) = (bridge.clone(), flags.clone(), target.clone(), live_snapshot.clone(), notify.clone());
        move || {
            let mut h = heat.peek();
            h.reset();
            heat.set(h);
            f.set(DEFAULT_INSPECTOR_FLAGS);
            t.set(SampleTarget::BoxCard);
            s.set(None);
            b.bump_version();
            n(DEFAULT_INSPECTOR_FLAGS, SampleTarget::BoxCard);
        }
    };
    let trigger_churn = {
        let (b, n) = (bridge.clone(), notify);
        move || {
            let mut h = heat.peek();
            h.record_churn();
            heat.set(h);
            n(b.flags(), b.target());
        }
    };
    let set_all_flags = apply_flags;

    let target_snap = target.clone();
    let live_snap_read = live_snapshot;
    let current_snapshot = move || -> Option<InspectorNodeSnapshot> {
        let t = target_snap.get();
        live_snap_read
            .get()
            .and_then(|(lt, snap)| (lt == t).then_some(snap))
    };

    let flag_buttons: Vec<AnyView> = FlagToggle::ALL
        .into_iter()
        .map(|item| {
            let toggle = toggle_flag.clone();
            let flags_btn = flags.clone();
            AnyView::new(view! {
                Button(
                    test_id: item.test_id(),
                    size: ButtonSize::Sm,
                    variant: move || {
                        if flags_btn.get().contains(item.flag()) {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Outline
                        }
                    },
                    on_press: move |()| toggle(item.flag()),
                ) {
                    Text(item.label())
                }
            })
        })
        .collect();

    let target_buttons: Vec<AnyView> = SampleTarget::ALL
        .into_iter()
        .map(|item| {
            let select = select_target.clone();
            let target_btn = target.clone();
            AnyView::new(view! {
                Button(
                    test_id: item.button_test_id(),
                    size: ButtonSize::Sm,
                    variant: move || {
                        if target_btn.get() == item {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Secondary
                        }
                    },
                    on_press: move |()| select(item),
                ) {
                    Text(item.label())
                }
            })
        })
        .collect();

    let heat_bars: Vec<AnyView> = SampleTarget::ALL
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
        .collect();

    let snap_bounds = current_snapshot.clone();
    let snap_edges = current_snapshot.clone();
    let snap_stack = current_snapshot.clone();
    let snap_warn = current_snapshot.clone();
    let snap_warn_color = current_snapshot;
    let flags_row = flags.clone();
    let flags_warn = flags;
    let target_row = target.clone();
    let target_box = target.clone();
    let target_sc = target.clone();
    let target_ov = target.clone();
    let target_churn = target;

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

    let legend_chips: Vec<AnyView> = vec![
        legend_chip("Margin", MARGIN_SWATCH),
        legend_chip("Border", BORDER_SWATCH),
        legend_chip("Padding", PADDING_SWATCH),
        legend_chip("Content", CONTENT_SWATCH),
    ];

    let set_all_on = set_all_flags.clone();
    let set_all_off = set_all_flags;
    let theme = ThemeConfig::new(AppBrand::Default).resolve(Appearance::DARK);

    view! {
        ThemeProvider(theme: theme) {
            Node(
                test_id: "inspector-showcase-root",
                style: TypedStyle::col()
                    .width_pct(100.0)
                    .height_pct(100.0)
                    .bg(STAGE_BG)
                    .padding_top(38.0)
                    .padding_right(18.0)
                    .padding_bottom(16.0)
                    .padding_left(18.0)
                    .gap(12.0),
            ) {
                // Header (top 38px gutter leaves top-right clear for SkiaInspector HUD pill)
                Node(
                    style: TypedStyle::row()
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::SpaceBetween)
                        .gap(12.0),
                ) {
                    Node(style: TypedStyle::col().gap(2.0)) {
                        Text(
                            "Visual Layout Inspector Showcase",
                            test_id: "showcase-title",
                            style: move || TypedStyle::new().font_size(19.0).font_weight(700).color(use_theme().text.primary),
                        )
                        Text(
                            "nativeview-inspector · Box-model bands, stacking contexts, overflow warnings, and commit heat flashes",
                            style: move || TypedStyle::new().font_size(11.5).color(use_theme().text.secondary),
                        )
                    }
                    Badge(variant: BadgeVariant::Accent, label: "F12 / Cmd+Shift+I")
                }

                // Interactive toolbar: InspectorFlags toggles + target selector + churn/reset actions
                Node(
                    test_id: "inspector-toolbar",
                    style: TypedStyle::col()
                        .gap(8.0)
                        .padding_xy(12.0, 10.0)
                        .radius(10.0)
                        .bg(PANEL_BG)
                        .border(1.0, SUBTLE_WELL),
                ) {
                    Node(
                        style: TypedStyle::row()
                            .align_items(FlexAlign::Center)
                            .flex_wrap(FlexWrap::Wrap)
                            .gap(6.0),
                    ) {
                        Text("Flags", style: move || TypedStyle::new().width_px(48.0).font_size(11.5).font_weight(700).color(use_theme().text.secondary))
                        Node(style: TypedStyle::row().flex_wrap(FlexWrap::Wrap).gap(6.0)) { {flag_buttons} }
                        Button(
                            test_id: "flag-btn-all",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Secondary,
                            on_press: move |()| set_all_on(DEFAULT_INSPECTOR_FLAGS),
                        ) { Text("All") }
                        Button(
                            test_id: "flag-btn-off",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Ghost,
                            on_press: move |()| set_all_off(InspectorFlags::NONE),
                        ) { Text("Off") }
                    }

                    Node(
                        style: TypedStyle::row()
                            .align_items(FlexAlign::Center)
                            .justify_content(FlexJustify::SpaceBetween)
                            .flex_wrap(FlexWrap::Wrap)
                            .gap(8.0),
                    ) {
                        Node(style: TypedStyle::row().align_items(FlexAlign::Center).flex_wrap(FlexWrap::Wrap).gap(6.0)) {
                            Text("Target", style: move || TypedStyle::new().width_px(48.0).font_size(11.5).font_weight(700).color(use_theme().text.secondary))
                            Node(style: TypedStyle::row().flex_wrap(FlexWrap::Wrap).gap(6.0)) { {target_buttons} }
                        }
                        Node(style: TypedStyle::row().align_items(FlexAlign::Center).gap(6.0)) {
                            Button(
                                test_id: "action-churn",
                                size: ButtonSize::Sm,
                                variant: ButtonVariant::Primary,
                                on_press: move |()| trigger_churn(),
                            ) { Text("Trigger Churn") }
                            Button(
                                test_id: "action-reset",
                                size: ButtonSize::Sm,
                                variant: ButtonVariant::Outline,
                                on_press: move |()| reset_all(),
                            ) { Text("Reset") }
                        }
                    }
                }

                // Main 2-column workspace: left Sample Layout Stage + right Telemetry Panel
                Node(
                    style: TypedStyle::row()
                        .flex_grow(1.0)
                        .gap(14.0)
                        .align_items(FlexAlign::Stretch),
                ) {
                    // Left column: Sample layout tree stage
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
                                    {heat_bars}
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

                    // Right column: Live Inspector Telemetry Panel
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
                }
            }
        }
    }
}
