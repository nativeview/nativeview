//! Edge-anchored `Sheet` showcase demonstrating all four logical edges (`Bottom`, `Top`,
//! `Leading`, `Trailing` with live RTL flipping), `SheetPresenter` scale/corner-rounding/dim/blur
//! presets scrubbed 1:1 with drag progress, stacked nested sheets, `SheetVariant::Glass`,
//! scrollable inner content handoff, and reduced motion.

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::FlexWrap;
use nativeview_ui::{
    use_theme, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, PresenterEffectConfig,
    Sheet, SheetDetent, SheetEdge, SheetVariant,
};
use nativeview_view::{component, view, Prop, View};

use crate::i18n_copy::copy;
use crate::sections::{tv_focus_group, DemoStage};
use crate::shell::AppHandle;

#[derive(Clone, Copy, PartialEq, Eq)]
enum PresenterPreset {
    Card,
    FrostedBlur,
    DimOnly,
}

impl PresenterPreset {
    fn config(self) -> PresenterEffectConfig {
        match self {
            Self::Card => PresenterEffectConfig::CARD,
            Self::FrostedBlur => PresenterEffectConfig::blurred(8.0),
            Self::DimOnly => PresenterEffectConfig::NONE,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Card => "Card (0.94x + 16px)",
            Self::FrostedBlur => "Frosted (0.94x + 8px Blur)",
            Self::DimOnly => "Dim Only",
        }
    }
}

#[component]
pub(super) fn EdgeSheetsShowcase(handle: AppHandle, pseudo: Prop<bool>) -> impl View {
    let pseudo = pseudo.into_copy();
    let active_open = LocalSignal::new(false);
    let active_edge = LocalSignal::new(SheetEdge::Bottom);
    let active_glass = LocalSignal::new(false);
    let active_opener = LocalSignal::new("ks-edge-sheet-bottom");
    let stacked_open = LocalSignal::new(false);
    let live_progress = LocalSignal::new(0.0f32);
    let preset = LocalSignal::new(PresenterPreset::Card);

    let set_preset = move |next: PresenterPreset| {
        preset.set(next);
        handle.presenter_effect.set(next.config());
    };

    let open_sheet = move |edge: SheetEdge, glass: bool, opener: &'static str| {
        active_edge.set(edge);
        active_glass.set(glass);
        active_opener.set(opener);
        active_open.set(true);
    };

    view! {
        DemoStage(
            test_id: "ks-edge-sheets-card",
            title: move || Some(copy("Edge-Anchored Sheets & Interactive Presenter", pseudo.get())),
            description: "All 4 RTL-aware edges with spring physics, drag-to-dismiss, scroll handoff, stacked sheets, Liquid Glass, and 1:1 scrubbed presenter scale, corner rounding, dim, and blur.",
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
                    with: tv_focus_group("ks-edge-presenter-presets"),
                    style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(6.0),
                ) {
                    Button(
                        test_id: "ks-presenter-card",
                        variant: move || {
                            if preset.get() == PresenterPreset::Card {
                                ButtonVariant::Primary
                            } else {
                                ButtonVariant::Outline
                            }
                        },
                        size: ButtonSize::Sm,
                        on_press: move |()| set_preset(PresenterPreset::Card),
                    ) {
                        Text("Card Scale")
                    }
                    Button(
                        test_id: "ks-presenter-blur",
                        variant: move || {
                            if preset.get() == PresenterPreset::FrostedBlur {
                                ButtonVariant::Primary
                            } else {
                                ButtonVariant::Outline
                            }
                        },
                        size: ButtonSize::Sm,
                        on_press: move |()| set_preset(PresenterPreset::FrostedBlur),
                    ) {
                        Text("Scale + Blur")
                    }
                    Button(
                        test_id: "ks-presenter-dim",
                        variant: move || {
                            if preset.get() == PresenterPreset::DimOnly {
                                ButtonVariant::Primary
                            } else {
                                ButtonVariant::Outline
                            }
                        },
                        size: ButtonSize::Sm,
                        on_press: move |()| set_preset(PresenterPreset::DimOnly),
                    ) {
                        Text("Dim Only")
                    }
                }
                Badge(
                    label: move || {
                        format!(
                            "{} • {:.0}%",
                            preset.get().label(),
                            live_progress.get() * 100.0
                        )
                    },
                    variant: BadgeVariant::Accent,
                )
            }

            Node(
                with: tv_focus_group("ks-edge-sheets-shelf"),
                style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(8.0),
            ) {
                Button(
                    id: "ks-edge-sheet-bottom",
                    test_id: "ks-edge-sheet-bottom",
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Sm,
                    on_press: move |()| open_sheet(SheetEdge::Bottom, false, "ks-edge-sheet-bottom"),
                ) {
                    Text(move || copy("Bottom Sheet", pseudo.get()))
                }
                Button(
                    id: "ks-edge-sheet-top",
                    test_id: "ks-edge-sheet-top",
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Sm,
                    on_press: move |()| open_sheet(SheetEdge::Top, false, "ks-edge-sheet-top"),
                ) {
                    Text(move || copy("Top Sheet", pseudo.get()))
                }
                Button(
                    id: "ks-edge-sheet-leading",
                    test_id: "ks-edge-sheet-leading",
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Sm,
                    on_press: move |()| open_sheet(SheetEdge::Leading, false, "ks-edge-sheet-leading"),
                ) {
                    Text(move || copy("Leading Sheet", pseudo.get()))
                }
                Button(
                    id: "ks-edge-sheet-trailing",
                    test_id: "ks-edge-sheet-trailing",
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Sm,
                    on_press: move |()| open_sheet(SheetEdge::Trailing, false, "ks-edge-sheet-trailing"),
                ) {
                    Text(move || copy("Trailing Sheet", pseudo.get()))
                }
                Button(
                    id: "ks-edge-sheet-glass",
                    test_id: "ks-edge-sheet-glass",
                    variant: ButtonVariant::Primary,
                    size: ButtonSize::Sm,
                    on_press: move |()| open_sheet(SheetEdge::Bottom, true, "ks-edge-sheet-glass"),
                ) {
                    Text(move || copy("Liquid Glass Sheet", pseudo.get()))
                }
            }
        }

        Sheet(
            test_id: "ks-edge-sheet",
            open: active_open,
            edge: active_edge,
            variant: move || {
                if active_glass.get() {
                    SheetVariant::Glass
                } else {
                    SheetVariant::Surface
                }
            },
            detents: move || match active_edge.get() {
                SheetEdge::Bottom => vec![SheetDetent::Peek, SheetDetent::Half, SheetDetent::Full],
                SheetEdge::Top => vec![SheetDetent::Px(280.0), SheetDetent::Half],
                SheetEdge::Leading | SheetEdge::Trailing => vec![SheetDetent::Px(340.0)],
            },
            initial_detent: move || match active_edge.get() {
                SheetEdge::Bottom => 1usize,
                _ => 0usize,
            },
            show_handle: Some(true),
            previous_focus: move || Some(active_opener.get()),
            title: move || {
                let kind = if active_glass.get() { "Liquid Glass" } else { "Edge" };
                Some(format!("{kind} Sheet ({})", active_edge.get().as_str()))
            },
            close_label: "Close",
            close_test_id: "ks-edge-sheet-close",
            on_open_change: move |next: bool| active_open.set(next),
            on_close: move |()| {
                stacked_open.set(false);
                active_open.set(false);
            },
            on_progress: move |p: f32| live_progress.set(p),
        ) {
            Node(
                style: TypedStyle::new()
                    .flex_col()
                    .gap(10.0)
                    .padding(16.0)
                    .width_pct(100.0),
            ) {
                Node(
                    style: TypedStyle::new()
                        .flex_row()
                        .flex_wrap(FlexWrap::Wrap)
                        .align_items(FlexAlign::Center)
                        .gap(8.0),
                ) {
                    Badge(
                        label: move || format!("Edge: {}", active_edge.get().as_str()),
                        variant: BadgeVariant::Neutral,
                    )
                    Badge(
                        label: move || format!("Progress: {:.0}%", live_progress.get() * 100.0),
                        variant: BadgeVariant::Accent,
                    )
                    Button(
                        test_id: "ks-edge-sheet-stack-btn",
                        variant: ButtonVariant::Primary,
                        size: ButtonSize::Sm,
                        on_press: move |()| stacked_open.set(true),
                    ) {
                        Text("Stack Nested Sheet")
                    }
                }
                Text(
                    "Drag the handle or body along the anchored edge to scrub the presenter scale, corners, dim, and blur live. Scroll the list below first to verify scroll handoff.",
                    class: "text-xs text-muted-foreground",
                )
                for idx in 1u32..=20u32 {
                    Node(
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .width_pct(100.0)
                                .padding_xy(12.0, 10.0)
                                .radius(theme.radius.md)
                                .bg(theme.surface.subtle)
                                .border(1.0, theme.border.subtle)
                        },
                    ) {
                        Text(
                            format!("Scrollable Row #{idx} — inner scroll yields cleanly at the edge"),
                            class: "text-sm text-foreground",
                        )
                    }
                }
            }
        }

        Sheet(
            test_id: "ks-edge-sheet-nested",
            open: stacked_open,
            edge: SheetEdge::Trailing,
            variant: move || {
                if active_glass.get() {
                    SheetVariant::Glass
                } else {
                    SheetVariant::Surface
                }
            },
            detents: vec![SheetDetent::Px(300.0)],
            show_handle: Some(true),
            previous_focus: "ks-edge-sheet-stack-btn",
            title: "Stacked Nested Sheet",
            close_label: "Done",
            close_test_id: "ks-edge-sheet-nested-close",
            on_open_change: move |next: bool| stacked_open.set(next),
            on_close: move |()| stacked_open.set(false),
        ) {
            Node(
                style: TypedStyle::new()
                    .flex_col()
                    .gap(12.0)
                    .padding(16.0),
            ) {
                Text(
                    "Opening a second stacked sheet compounds the SheetPresenter depth smoothly (0.94x -> 0.91x). Dismissing returns smoothly to the first sheet.",
                    class: "text-sm text-foreground",
                )
                Button(
                    test_id: "ks-edge-sheet-nested-dismiss",
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Sm,
                    on_press: move |()| stacked_open.set(false),
                ) {
                    Text("Dismiss Stacked Sheet")
                }
            }
        }
    }
}
