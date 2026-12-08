//! Interactive `view!` side-by-side Taffy-vs-Yoga layout parity comparator UI.

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_engine::LayoutRect;
use nativeview_reactive::{LocalSignal, Memo};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{Display, FlexWrap};
use nativeview_ui::{
    AppBrand, Appearance, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, ThemeConfig,
    ThemeProvider, use_theme,
};
use nativeview_view::{AnyView, For, View, component, view};

use crate::state::{
    ComparedNode, NodeRole, PARITY_TOLERANCE_PX, ParityPreset, STAGE_HEIGHT, STAGE_WIDTH,
    ScalePreset, YogaEngineStatus, compute_parity,
};

#[derive(Debug, Clone, PartialEq)]
struct VisualBox {
    key: String,
    label: &'static str,
    role: NodeRole,
    rect: LayoutRect,
    delta_px: Option<f32>,
}

fn role_colors(role: NodeRole) -> (ColorRgba, ColorRgba, ColorRgba) {
    match role {
        NodeRole::Container => (
            ColorRgba::rgba(30, 41, 59, 170),
            ColorRgba::rgba(100, 116, 139, 190),
            ColorRgba::rgb(203, 213, 225),
        ),
        NodeRole::SubContainer => (
            ColorRgba::rgba(15, 23, 42, 185),
            ColorRgba::rgba(71, 85, 105, 210),
            ColorRgba::rgb(148, 163, 184),
        ),
        NodeRole::LeafPrimary => (
            ColorRgba::rgba(14, 116, 144, 195),
            ColorRgba::rgb(56, 189, 248),
            ColorRgba::rgb(240, 249, 255),
        ),
        NodeRole::LeafSecondary => (
            ColorRgba::rgba(67, 56, 202, 185),
            ColorRgba::rgb(129, 140, 248),
            ColorRgba::rgb(238, 242, 255),
        ),
        NodeRole::LeafAccent => (
            ColorRgba::rgba(15, 118, 110, 195),
            ColorRgba::rgb(45, 212, 191),
            ColorRgba::rgb(240, 253, 250),
        ),
        NodeRole::OverlayBadge => (
            ColorRgba::rgba(180, 83, 9, 220),
            ColorRgba::rgb(251, 191, 36),
            ColorRgba::rgb(254, 243, 199),
        ),
    }
}

fn fmt_rect(r: LayoutRect) -> String {
    format!("({:.1}, {:.1}) {:.1}x{:.1}", r.x, r.y, r.width, r.height)
}

fn pane_card_style(border: ColorRgba) -> TypedStyle {
    TypedStyle::col()
        .flex_grow(1.0)
        .padding(10.0)
        .gap(6.0)
        .radius(10.0)
        .border(1.0, border)
        .bg(ColorRgba::rgb(13, 20, 36))
}

fn stage_frame_style() -> TypedStyle {
    TypedStyle::new()
        .position_relative()
        .width_px(STAGE_WIDTH)
        .height_px(STAGE_HEIGHT)
        .radius(6.0)
        .border(1.0, ColorRgba::rgba(71, 85, 105, 160))
        .bg(ColorRgba::rgb(8, 13, 24))
        .overflow_clip()
}

fn table_header_style(width: Option<f32>) -> TypedStyle {
    let base = TypedStyle::new()
        .font_size(10.5)
        .font_weight(700)
        .color(ColorRgba::rgb(148, 163, 184));
    match width {
        Some(w) => base.width_px(w),
        None => base.flex_grow(1.0),
    }
}

fn stage_boxes_view(
    boxes_source: impl Fn() -> Vec<VisualBox> + 'static,
    highlight_delta: bool,
) -> impl View {
    For::new(
        boxes_source,
        |item| item.key.clone(),
        move |item| {
            view! {
                Node(
                    style: move || {
                        let b = item.get();
                        let (bg, base_border, _) = role_colors(b.role);
                        let border = if highlight_delta
                            && b.delta_px.is_some_and(|d| d >= PARITY_TOLERANCE_PX)
                        {
                            ColorRgba::rgb(248, 113, 113)
                        } else {
                            base_border
                        };
                        TypedStyle::col()
                            .position_absolute()
                            .inset_left_px(b.rect.x)
                            .inset_top_px(b.rect.y)
                            .width_px(b.rect.width.max(1.0))
                            .height_px(b.rect.height.max(1.0))
                            .padding_xy(4.0, 2.0)
                            .radius(5.0)
                            .bg(bg)
                            .border(1.0, border)
                            .overflow_clip()
                    },
                ) {
                    Text(
                        move || {
                            let b = item.get();
                            match b.role {
                                NodeRole::Container | NodeRole::SubContainer => {
                                    format!("{} ({:.0}x{:.0})", b.label, b.rect.width, b.rect.height)
                                }
                                _ if b.rect.height >= 36.0 && b.rect.width >= 76.0 => {
                                    format!("{}\n{:.0}x{:.0}", b.label, b.rect.width, b.rect.height)
                                }
                                _ => b.label.to_owned(),
                            }
                        },
                        style: move || {
                            let b = item.get();
                            let (_, _, fg) = role_colors(b.role);
                            let size = match b.role {
                                NodeRole::Container | NodeRole::SubContainer => 9.0,
                                _ => 10.0,
                            };
                            TypedStyle::new()
                                .font_size(size)
                                .font_weight(600)
                                .color(fg)
                        },
                    )
                }
            }
        },
    )
}

/// Root interactive `view!` component for the `nativeview-layout-yoga` parity comparator.
#[component]
pub fn ShowcaseApp() -> impl View {
    let preset = LocalSignal::new(ParityPreset::FlexRowWrap);
    let scale = LocalSignal::new(ScalePreset::OneX);

    let snapshot = Memo::new(move || compute_parity(preset.get(), scale.get()));

    let preset_buttons: Vec<AnyView> = ParityPreset::ALL
        .into_iter()
        .map(|item| {
            AnyView::new(view! {
                Button(
                    test_id: item.test_id(),
                    size: ButtonSize::Sm,
                    variant: move || {
                        if preset.get() == item {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Secondary
                        }
                    },
                    on_press: move |()| preset.set(item),
                ) {
                    Text(item.label())
                }
            })
        })
        .collect();

    let scale_buttons: Vec<AnyView> = ScalePreset::ALL
        .into_iter()
        .map(|item| {
            AnyView::new(view! {
                Button(
                    test_id: item.test_id(),
                    size: ButtonSize::Sm,
                    variant: move || {
                        if scale.get() == item {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Outline
                        }
                    },
                    on_press: move |()| scale.set(item),
                ) {
                    Text(item.label())
                }
            })
        })
        .collect();

    let taffy_boxes = stage_boxes_view(
        move || {
            snapshot.with(|s| {
                s.nodes
                    .iter()
                    .enumerate()
                    .filter_map(|(i, n)| {
                        n.taffy.map(|rect| VisualBox {
                            key: format!("t-{:?}-{i}-{}", s.preset, n.label),
                            label: n.label,
                            role: n.role,
                            rect,
                            delta_px: None,
                        })
                    })
                    .collect()
            })
        },
        false,
    );

    let yoga_boxes = stage_boxes_view(
        move || {
            snapshot.with(|s| {
                s.nodes
                    .iter()
                    .enumerate()
                    .filter_map(|(i, n)| {
                        n.yoga.map(|rect| VisualBox {
                            key: format!("y-{:?}-{i}-{}", s.preset, n.label),
                            label: n.label,
                            role: n.role,
                            rect,
                            delta_px: n.delta_px,
                        })
                    })
                    .collect()
            })
        },
        true,
    );

    let delta_rows = For::new(
        move || {
            snapshot.with(|s| {
                s.nodes
                    .iter()
                    .enumerate()
                    .map(|(i, n)| (format!("r-{:?}-{i}-{}", s.preset, n.label), n.clone()))
                    .collect::<Vec<(String, ComparedNode)>>()
            })
        },
        |(k, _)| k.clone(),
        move |entry| {
            view! {
                Node(
                    style: TypedStyle::row()
                        .width_pct(100.0)
                        .align(FlexAlign::Center)
                        .padding_xy(8.0, 2.5)
                        .radius(4.0)
                        .bg(ColorRgba::rgba(15, 23, 42, 165))
                        .gap(8.0),
                ) {
                    Text(
                        move || entry.get().1.label.to_owned(),
                        style: TypedStyle::new()
                            .width_px(124.0)
                            .font_size(11.0)
                            .font_weight(600)
                            .color(ColorRgba::rgb(226, 232, 240)),
                    )
                    Text(
                        move || match entry.get().1.taffy {
                            Some(r) => fmt_rect(r),
                            None => "missing".to_owned(),
                        },
                        style: TypedStyle::new()
                            .width_px(228.0)
                            .font_size(11.0)
                            .color(ColorRgba::rgb(148, 163, 184)),
                    )
                    Text(
                        move || match entry.get().1.yoga {
                            Some(r) => fmt_rect(r),
                            None => "unavailable".to_owned(),
                        },
                        style: TypedStyle::new()
                            .width_px(228.0)
                            .font_size(11.0)
                            .color(ColorRgba::rgb(148, 163, 184)),
                    )
                    Text(
                        move || match entry.get().1.delta_px {
                            Some(d) => format!("{d:.2} px"),
                            None => "--".to_owned(),
                        },
                        style: move || {
                            let col = match entry.get().1.delta_px {
                                Some(d) if d < PARITY_TOLERANCE_PX => ColorRgba::rgb(74, 222, 128),
                                Some(_) => ColorRgba::rgb(248, 113, 113),
                                None => ColorRgba::rgb(148, 163, 184),
                            };
                            TypedStyle::new()
                                .width_px(88.0)
                                .font_size(11.0)
                                .font_weight(600)
                                .color(col)
                        },
                    )
                    Text(
                        move || match entry.get().1.delta_px {
                            Some(d) if d < PARITY_TOLERANCE_PX => "MATCH".to_owned(),
                            Some(_) => "DIFF".to_owned(),
                            None => "N/A".to_owned(),
                        },
                        style: move || {
                            let col = match entry.get().1.delta_px {
                                Some(d) if d < PARITY_TOLERANCE_PX => ColorRgba::rgb(74, 222, 128),
                                Some(_) => ColorRgba::rgb(248, 113, 113),
                                None => ColorRgba::rgb(251, 191, 36),
                            };
                            TypedStyle::new()
                                .flex_grow(1.0)
                                .font_size(10.5)
                                .font_weight(700)
                                .color(col)
                        },
                    )
                }
            }
        },
    );

    let theme = ThemeConfig::new(AppBrand::Default).resolve(Appearance::DARK);

    view! {
        ThemeProvider(theme: theme) {
            Node(
                test_id: "showcase-root",
                style: move || {
                    let theme = use_theme();
                    TypedStyle::col()
                        .width_pct(100.0)
                        .height_pct(100.0)
                        .padding(16.0)
                        .gap(10.0)
                        .bg(theme.surface.base)
                },
            ) {
                // Header + live telemetry badges
                Node(
                    style: TypedStyle::row()
                        .width_pct(100.0)
                        .justify(FlexJustify::SpaceBetween)
                        .align(FlexAlign::Center)
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(8.0),
                ) {
                    Node(style: TypedStyle::col().gap(2.0)) {
                        Text(
                            "NativeView Layout-Yoga Parity Comparator",
                            test_id: "showcase-title",
                            style: move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .font_size(18.0)
                                    .font_weight(700)
                                    .color(theme.text.primary)
                            },
                        )
                        Text(
                            move || preset.get().description(),
                            test_id: "preset-description",
                            style: move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .font_size(11.5)
                                    .color(theme.text.tertiary)
                            },
                        )
                    }
                    Node(
                        test_id: "telemetry-bar",
                        style: TypedStyle::row()
                            .align(FlexAlign::Center)
                            .gap(6.0),
                    ) {
                        Badge(
                            test_id: "badge-engine",
                            variant: move || {
                                snapshot.with(|s| {
                                    if s.yoga_status.is_available() {
                                        BadgeVariant::Success
                                    } else {
                                        BadgeVariant::Warning
                                    }
                                })
                            },
                            label: move || {
                                snapshot.with(|s| {
                                    if s.yoga_status.is_available() {
                                        "RN Yoga: Active".to_owned()
                                    } else {
                                        "RN Yoga: Unavailable".to_owned()
                                    }
                                })
                            },
                        )
                        Badge(
                            test_id: "badge-max-delta",
                            variant: move || {
                                snapshot.with(|s| match s.max_delta_px {
                                    Some(d) if d < PARITY_TOLERANCE_PX => BadgeVariant::Success,
                                    Some(_) => BadgeVariant::Danger,
                                    None => BadgeVariant::Neutral,
                                })
                            },
                            label: move || {
                                snapshot.with(|s| match s.max_delta_px {
                                    Some(d) => format!("max_delta_px: {d:.2}"),
                                    None => "max_delta_px: N/A".to_owned(),
                                })
                            },
                        )
                        Badge(
                            test_id: "badge-nodes",
                            variant: BadgeVariant::Accent,
                            label: move || {
                                snapshot.with(|s| format!("Nodes: {}", s.nodes.len()))
                            },
                        )
                    }
                }

                // Controls: Preset selector + DPR scale factor toggle
                Node(
                    style: TypedStyle::row()
                        .width_pct(100.0)
                        .justify(FlexJustify::SpaceBetween)
                        .align(FlexAlign::Center)
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(8.0),
                ) {
                    Node(style: TypedStyle::row().flex_wrap(FlexWrap::Wrap).gap(6.0)) {
                        {preset_buttons}
                    }
                    Node(style: TypedStyle::row().gap(6.0)) {
                        {scale_buttons}
                    }
                }

                // Side-by-side comparison stage: TaffyStoreLayout vs YogaLayoutEngine
                Node(
                    test_id: "comparison-stage",
                    style: TypedStyle::row()
                        .width_pct(100.0)
                        .justify(FlexJustify::SpaceBetween)
                        .gap(12.0),
                ) {
                    // Left pane: TaffyStoreLayout
                    Node(
                        test_id: "pane-taffy",
                        style: move || pane_card_style(use_theme().border.default),
                    ) {
                        Node(
                            style: TypedStyle::row()
                                .width_pct(100.0)
                                .justify(FlexJustify::SpaceBetween)
                                .align(FlexAlign::Center),
                        ) {
                            Text(
                                "TaffyStoreLayout (Canonical)",
                                style: TypedStyle::new()
                                    .font_size(12.5)
                                    .font_weight(700)
                                    .color(ColorRgba::rgb(226, 232, 240)),
                            )
                            Text(
                                move || format!("{STAGE_WIDTH:.0}x{STAGE_HEIGHT:.0} @ {}", scale.get().label()),
                                style: TypedStyle::new()
                                    .font_size(10.5)
                                    .color(ColorRgba::rgb(148, 163, 184)),
                            )
                        }
                        Node(test_id: "stage-taffy", style: stage_frame_style()) {
                            {taffy_boxes}
                        }
                    }

                    // Right pane: YogaLayoutEngine (or YogaUnavailableError fallback)
                    Node(
                        test_id: "pane-yoga",
                        style: move || pane_card_style(use_theme().border.default),
                    ) {
                        Node(
                            style: TypedStyle::row()
                                .width_pct(100.0)
                                .justify(FlexJustify::SpaceBetween)
                                .align(FlexAlign::Center),
                        ) {
                            Text(
                                move || {
                                    snapshot.with(|s| {
                                        if s.yoga_status.is_available() {
                                            "YogaLayoutEngine (RN C++20)"
                                        } else {
                                            "YogaLayoutEngine (Fallback)"
                                        }
                                    })
                                },
                                style: TypedStyle::new()
                                    .font_size(12.5)
                                    .font_weight(700)
                                    .color(ColorRgba::rgb(226, 232, 240)),
                            )
                            Text(
                                move || {
                                    snapshot.with(|s| match s.max_delta_px {
                                        Some(d) => format!("Δmax = {d:.2} px (< {PARITY_TOLERANCE_PX:.1} px)"),
                                        None => "YogaUnavailableError".to_owned(),
                                    })
                                },
                                style: move || {
                                    let col = snapshot.with(|s| {
                                        if s.within_tolerance() {
                                            ColorRgba::rgb(74, 222, 128)
                                        } else if s.yoga_status.is_available() {
                                            ColorRgba::rgb(248, 113, 113)
                                        } else {
                                            ColorRgba::rgb(251, 191, 36)
                                        }
                                    });
                                    TypedStyle::new().font_size(10.5).font_weight(600).color(col)
                                },
                            )
                        }
                        Node(test_id: "stage-yoga", style: stage_frame_style()) {
                            {yoga_boxes}
                            Node(
                                test_id: "yoga-unavailable-card",
                                style: move || {
                                    if snapshot.with(|s| s.yoga_status.is_available()) {
                                        TypedStyle::new().display(Display::None)
                                    } else {
                                        TypedStyle::col()
                                            .position_absolute()
                                            .inset_left_px(18.0)
                                            .inset_top_px(36.0)
                                            .width_px(STAGE_WIDTH - 36.0)
                                            .padding(14.0)
                                            .gap(8.0)
                                            .radius(8.0)
                                            .border(1.0, ColorRgba::rgba(251, 191, 36, 160))
                                            .bg(ColorRgba::rgba(30, 27, 16, 235))
                                    }
                                },
                            ) {
                                Text(
                                    "YogaUnavailableError",
                                    style: TypedStyle::new()
                                        .font_size(13.0)
                                        .font_weight(700)
                                        .color(ColorRgba::rgb(251, 191, 36)),
                                )
                                Text(
                                    move || {
                                        snapshot.with(|s| match &s.yoga_status {
                                            YogaEngineStatus::Available => String::new(),
                                            YogaEngineStatus::Unavailable(msg) => msg.clone(),
                                        })
                                    },
                                    style: TypedStyle::new()
                                        .font_size(11.0)
                                        .color(ColorRgba::rgb(226, 232, 240)),
                                )
                            }
                        }
                    }
                }

                // Bottom per-node LayoutRect delta table
                Node(
                    test_id: "delta-table",
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::col()
                            .width_pct(100.0)
                            .flex_grow(1.0)
                            .padding(10.0)
                            .gap(3.0)
                            .radius(10.0)
                            .border(1.0, theme.border.default)
                            .bg(ColorRgba::rgb(13, 20, 36))
                            .overflow_clip()
                    },
                ) {
                    Node(style: TypedStyle::row().width_pct(100.0).padding_xy(8.0, 2.0).gap(8.0)) {
                        Text("Node", style: table_header_style(Some(124.0)))
                        Text("Taffy LayoutRect", style: table_header_style(Some(228.0)))
                        Text("Yoga LayoutRect", style: table_header_style(Some(228.0)))
                        Text("Delta", style: table_header_style(Some(88.0)))
                        Text("Parity", style: table_header_style(None))
                    }
                    {delta_rows}
                }
            }
        }
    }
}
