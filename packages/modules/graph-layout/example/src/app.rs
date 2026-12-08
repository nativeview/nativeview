//! Interactive `view!` showcase UI exercising `nativeview-graph-layout` across Skia desktop and
//! Web/WASM inline SVG (`nativeview-svg`).

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_reactive::{LocalSignal, Memo};
use nativeview_style::TypedStyle;
use nativeview_svg::Svg;
use nativeview_tables::tables::FlexWrap;
use nativeview_ui::{
    AppBrand, Appearance, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, ThemeConfig,
    ThemeProvider, use_theme,
};
use nativeview_view::{AnyView, AriaProps, For, View, component, table_effect, view};

use crate::render::{
    LabelKind, VIEWPORT_HEIGHT, VIEWPORT_WIDTH, build_rendered_graph,
};
use crate::state::{GraphPreset, ViewMode, compute_snapshot};

/// Root interactive `view!` component for the standalone graph layout showcase.
#[component]
pub fn ShowcaseApp() -> impl View {
    let preset = LocalSignal::new(GraphPreset::EngineDag);
    let view_mode = LocalSignal::new(ViewMode::Overview);
    let hops = LocalSignal::new(2u32);
    let focus_slot = LocalSignal::new(0usize);
    let show_shortest_path = LocalSignal::new(true);

    let snapshot_memo = Memo::new(move || {
        compute_snapshot(
            preset.get(),
            view_mode.get(),
            hops.get(),
            focus_slot.get(),
            show_shortest_path.get(),
        )
    });

    let rendered_memo = Memo::new(move || snapshot_memo.with(build_rendered_graph));

    let picture_modifier = table_effect(
        move || rendered_memo.with(|r| r.picture.clone()),
        |tx, node, pic| {
            tx.edit::<Svg>(node).picture(Some(pic));
        },
    );

    let preset_buttons: Vec<AnyView> = GraphPreset::ALL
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
                    on_press: move |()| {
                        preset.set(item);
                        focus_slot.set(0);
                    },
                ) {
                    Text(item.label())
                }
            })
        })
        .collect();

    let mode_buttons: Vec<AnyView> = ViewMode::ALL
        .into_iter()
        .map(|item| {
            AnyView::new(view! {
                Button(
                    test_id: item.test_id(),
                    size: ButtonSize::Sm,
                    variant: move || {
                        if view_mode.get() == item {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Outline
                        }
                    },
                    on_press: move |()| view_mode.set(item),
                ) {
                    Text(item.label())
                }
            })
        })
        .collect();

    let hop_buttons: Vec<AnyView> = [1u32, 2, 3]
        .into_iter()
        .map(|k| {
            let tid: &'static str = match k {
                1 => "hops-btn-1",
                2 => "hops-btn-2",
                _ => "hops-btn-3",
            };
            let label: &'static str = match k {
                1 => "k=1",
                2 => "k=2",
                _ => "k=3",
            };
            AnyView::new(view! {
                Button(
                    test_id: tid,
                    size: ButtonSize::Sm,
                    variant: move || {
                        if view_mode.get() == ViewMode::Focus && hops.get() == k {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Outline
                        }
                    },
                    on_press: move |()| {
                        hops.set(k);
                        view_mode.set(ViewMode::Focus);
                    },
                ) {
                    Text(label)
                }
            })
        })
        .collect();

    let label_overlays = For::new(
        move || rendered_memo.with(|r| r.labels.clone()),
        |item| item.key.clone(),
        move |item| {
            view! {
                Node(
                    style: move || {
                        let l = item.get();
                        let (bg, border) = match l.kind {
                            LabelKind::Cluster => (
                                ColorRgba::rgba(15, 23, 42, 220),
                                ColorRgba::rgba(148, 163, 184, 150),
                            ),
                            LabelKind::Layer => (
                                ColorRgba::rgba(30, 41, 59, 200),
                                ColorRgba::rgba(100, 116, 139, 130),
                            ),
                            LabelKind::FocusNode => (
                                ColorRgba::rgba(12, 74, 110, 235),
                                ColorRgba::rgb(56, 189, 248),
                            ),
                            LabelKind::PathNode => (
                                ColorRgba::rgba(120, 53, 15, 235),
                                ColorRgba::rgb(251, 191, 36),
                            ),
                            LabelKind::Node => (
                                ColorRgba::rgba(15, 23, 42, 215),
                                ColorRgba::rgba(71, 85, 105, 160),
                            ),
                        };
                        TypedStyle::new()
                            .position_absolute()
                            .inset_left_px(l.x)
                            .inset_top_px(l.y)
                            .padding_xy(5.0, 1.5)
                            .radius(4.0)
                            .bg(bg)
                            .border(1.0, border)
                    },
                ) {
                    Text(
                        move || item.get().text,
                        style: move || {
                            let l = item.get();
                            let (size, weight, color) = match l.kind {
                                LabelKind::Cluster => (10.5, 700, ColorRgba::rgb(241, 245, 249)),
                                LabelKind::Layer => (9.5, 600, ColorRgba::rgb(148, 163, 184)),
                                LabelKind::FocusNode => (10.0, 700, ColorRgba::rgb(224, 242, 254)),
                                LabelKind::PathNode => (10.0, 700, ColorRgba::rgb(254, 243, 199)),
                                LabelKind::Node => (10.0, 500, ColorRgba::rgb(226, 232, 240)),
                            };
                            TypedStyle::new()
                                .font_size(size)
                                .font_weight(weight)
                                .color(color)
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
                // Header & live telemetry badges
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
                            "NativeView Graph Layout Showcase",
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
                                    .font_size(12.0)
                                    .color(theme.text.tertiary)
                            },
                        )
                    }
                    Node(
                        test_id: "telemetry-bar",
                        style: TypedStyle::row()
                            .flex_wrap(FlexWrap::Wrap)
                            .align(FlexAlign::Center)
                            .gap(6.0),
                    ) {
                        Badge(
                            test_id: "badge-counts",
                            variant: BadgeVariant::Accent,
                            label: move || {
                                snapshot_memo.with(|s| {
                                    format!(
                                        "Nodes: {} · Edges: {} · Clusters: {}",
                                        s.preset_graph.graph.node_count(),
                                        s.preset_graph.graph.edge_count(),
                                        s.preset_graph.cluster_count(),
                                    )
                                })
                            },
                        )
                        Badge(
                            test_id: "badge-digest",
                            variant: BadgeVariant::Neutral,
                            label: move || {
                                snapshot_memo.with(|s| format!("Digest: {:016x}", s.cache.digest))
                            },
                        )
                        Badge(
                            test_id: "badge-cache",
                            variant: BadgeVariant::Success,
                            label: move || {
                                snapshot_memo.with(|s| {
                                    let status = if s.cache.roundtrip_ok {
                                        "XXH64 OK"
                                    } else {
                                        "ERR"
                                    };
                                    format!("Cache: {} B ({status})", s.cache.bytes_len)
                                })
                            },
                        )
                    }
                }

                // Row 1: Preset selector (left) + View mode toggle (right)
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
                    Node(style: TypedStyle::row().flex_wrap(FlexWrap::Wrap).gap(6.0)) {
                        {mode_buttons}
                    }
                }

                // Row 2: Focus k-hop selector & focus node cycler (left) + Shortest Path toggle (right)
                Node(
                    style: TypedStyle::row()
                        .width_pct(100.0)
                        .justify(FlexJustify::SpaceBetween)
                        .align(FlexAlign::Center)
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(8.0),
                ) {
                    Node(
                        style: TypedStyle::row()
                            .flex_wrap(FlexWrap::Wrap)
                            .align(FlexAlign::Center)
                            .gap(6.0),
                    ) {
                        {hop_buttons}
                        Button(
                            test_id: "cycle-focus-btn",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Outline,
                            on_press: move |()| focus_slot.set(focus_slot.peek().wrapping_add(1)),
                        ) {
                            Text(move || snapshot_memo.with(|s| format!("Focus: {}", s.focus_name())))
                        }
                    }
                    Button(
                        test_id: "toggle-path-btn",
                        size: ButtonSize::Sm,
                        variant: move || {
                            if show_shortest_path.get() {
                                ButtonVariant::Primary
                            } else {
                                ButtonVariant::Outline
                            }
                        },
                        on_press: move |()| show_shortest_path.set(!show_shortest_path.peek()),
                    ) {
                        Text(move || {
                            let on = show_shortest_path.get();
                            snapshot_memo.with(|s| {
                                let h = s.shortest_path_steps.len().saturating_sub(1);
                                if on {
                                    format!("Shortest Path: On ({h} hops)")
                                } else {
                                    "Shortest Path: Off".to_owned()
                                }
                            })
                        })
                    }
                }

                // Framed SVG graph viewport with positioned overlay labels
                Node(
                    test_id: "showcase-graph-frame",
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .position_relative()
                            .width_px(VIEWPORT_WIDTH + 10.0)
                            .height_px(VIEWPORT_HEIGHT + 10.0)
                            .padding(4.0)
                            .radius(10.0)
                            .border(1.0, theme.border.default)
                            .bg(ColorRgba::rgb(11, 17, 32))
                            .overflow_clip()
                    },
                ) {
                    Node(
                        test_id: "showcase-svg",
                        aria: AriaProps::new().label("Interactive hierarchical graph layout viewport"),
                        with: picture_modifier,
                        style: TypedStyle::new()
                            .width_px(VIEWPORT_WIDTH)
                            .height_px(VIEWPORT_HEIGHT),
                    )
                    Node(
                        test_id: "showcase-label-layer",
                        style: TypedStyle::new()
                            .position_absolute()
                            .inset_left_px(4.0)
                            .inset_top_px(4.0)
                            .width_px(VIEWPORT_WIDTH)
                            .height_px(VIEWPORT_HEIGHT)
                            .overflow_clip(),
                    ) {
                        {label_overlays}
                    }
                }

                // Bottom status strip: active mode metrics + shortest path route
                Node(
                    test_id: "status-strip",
                    style: TypedStyle::row()
                        .width_pct(100.0)
                        .justify(FlexJustify::SpaceBetween)
                        .align(FlexAlign::Center)
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(8.0),
                ) {
                    Text(
                        move || {
                            snapshot_memo.with(|s| match s.view_mode {
                                ViewMode::Overview => format!(
                                    "Overview: {} clusters · {} leaves · {} LOD bundles",
                                    s.preset_graph.cluster_count(),
                                    s.preset_graph.leaf_count(),
                                    s.bundles.len(),
                                ),
                                ViewMode::Focus => format!(
                                    "Focus ({}-hop Sugiyama around `{}`): {} nodes · {} layers · {} edges",
                                    s.hops,
                                    s.focus_name(),
                                    s.focus_layout.nodes.len(),
                                    s.focus_layer_count(),
                                    s.focus_layout.edges.len(),
                                ),
                            })
                        },
                        test_id: "mode-summary",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .font_size(11.5)
                                .color(theme.text.secondary)
                        },
                    )
                    Text(
                        move || {
                            let enabled = show_shortest_path.get();
                            snapshot_memo.with(|s| {
                                if enabled {
                                    format!("Route: {}", s.path_summary())
                                } else {
                                    "Route: hidden".to_owned()
                                }
                            })
                        },
                        test_id: "path-summary",
                        style: move || {
                            let col = if show_shortest_path.get() {
                                ColorRgba::rgb(251, 191, 36)
                            } else {
                                use_theme().text.tertiary
                            };
                            TypedStyle::new().font_size(11.5).color(col)
                        },
                    )
                }
            }
        }
    }
}
