//! Interactive Live Examples Showcase Strip on the Landing Page.

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_docs::{DocsRoute, navigate_to, use_docs_state};
use nativeview_style::TypedStyle;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::tables::{AriaRole, FlexWrap};
use nativeview_tables::{RowPatch, StylePatchExt};
use nativeview_ui::{link_href_modifier, with_pressable_states, with_subtle_nav_states};
use nativeview_view::{component, AnyView, AriaProps, Node, Text, View};

use crate::landing::{PillBadge, hard_nav_link_mod, resolve_example_app_href};

/// Interactive Live Examples Showcase Strip on the Landing Page.
#[component]
pub fn LiveExamplesStrip() -> impl View {
    let state = use_docs_state();
    let config = state.config();

    let mobile_col_row = TypedStyle::new()
        .width_pct(100.0)
        .flex_row()
        .gap(16.0)
        .at(MediaQuery::max_width(959), RowPatch::new().flex_col());
    let examples_href = config.resolve_href("/examples");
    let studio_href = resolve_example_app_href(&config.base_path, "/examples/studio");
    let kitchen_sink_href = resolve_example_app_href(&config.base_path, "/examples/kitchen-sink");

    let playground_links: [(&str, &str); 4] = [
        ("UI + 100k List", "/docs/guides/ui-components"),
        ("Router Sandbox", "/docs/guides/routing"),
        ("NV_DRAW1 Canvas", "/docs/guides/canvas-draw1"),
        ("CRDT Sync", "/docs/guides/local-first-crdt"),
    ];

    let pg_link_views: Vec<AnyView> = playground_links
        .into_iter()
        .map(|(label, route)| {
            let href = config.resolve_href(route);
            let target = DocsRoute::new(route);
            AnyView::new(
                Node::new()
                    .aria(AriaProps::new().role(AriaRole::Link))
                    .with(link_href_modifier(href))
                    .style(move || {
                        let theme = state.theme();
                        with_subtle_nav_states(
                            TypedStyle::new()
                                .padding_xy(9.0, 5.0)
                                .radius(6.0)
                                .bg(theme.surface.subtle)
                                .border(1.0, theme.border.default),
                            &theme,
                            false,
                        )
                    })
                    .on_press(move |_| navigate_to(state, target.clone()))
                    .child(Text(format!("{label} →")).style(move || {
                        TypedStyle::new()
                            .font_size(12.0)
                            .font_weight(600)
                            .color(state.theme().text.link)
                    })),
            )
        })
        .collect();

    let card_style = move || {
        let theme = state.theme();
        TypedStyle::new()
            .flex_1()
            .min_width_px(0.0)
            .flex_col()
            .justify_content(FlexJustify::SpaceBetween)
            .gap(18.0)
            .padding(22.0)
            .radius(14.0)
            .bg(theme.surface.base)
            .border(1.0, theme.border.default)
    };

    Node::new()
        .test_id("landing-examples-strip")
        .style(TypedStyle::new().width_pct(100.0).flex_col().gap(20.0))
        .child(
            Node::new()
                .style(
                    TypedStyle::new()
                        .width_pct(100.0)
                        .flex_row()
                        .justify_content(FlexJustify::SpaceBetween)
                        .align_items(FlexAlign::FlexEnd)
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(12.0),
                )
                .child(
                    Node::new()
                        .style(TypedStyle::new().flex_col().gap(6.0))
                        .child(Text("LIVE INTERACTIVE DEMOS").style(move || {
                            TypedStyle::new()
                                .font_size(12.0)
                                .font_weight(700)
                                .color(state.theme().text.link)
                        }))
                        .child(
                            Node::new()
                                .aria(AriaProps::new().role(AriaRole::Heading).level(2))
                                .child(
                                    Text("Launch full NV apps — lazy-loaded on demand.").style(
                                        move || {
                                            TypedStyle::new()
                                                .font_size(28.0)
                                                .font_weight(800)
                                                .color(state.theme().text.primary)
                                        },
                                    ),
                                ),
                        ),
                )
                .child(
                    Node::new()
                        .test_id("landing-examples-all-link")
                        .aria(AriaProps::new().role(AriaRole::Link))
                        .with(link_href_modifier(examples_href))
                        .style(move || {
                            let theme = state.theme();
                            with_pressable_states(
                                TypedStyle::new()
                                    .padding_xy(12.0, 7.0)
                                    .radius(8.0)
                                    .bg(theme.surface.base)
                                    .border(1.0, theme.border.default),
                                &theme,
                                theme.surface.base,
                                false,
                            )
                        })
                        .on_press(move |_| navigate_to(state, DocsRoute::new("/examples")))
                        .child(Text("Explore Examples Gallery →").style(move || {
                            TypedStyle::new()
                                .font_size(13.0)
                                .font_weight(600)
                                .color(state.theme().text.link)
                        })),
                ),
        )
        .child(
            Node::new()
                .style(mobile_col_row)
                .child(
                    Node::new()
                        .test_id("showcase-card-studio")
                        .style(card_style)
                        .child(
                            Node::new()
                                .style(TypedStyle::new().flex_col().gap(10.0))
                                .child(
                                    Node::new()
                                        .style(TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(6.0))
                                        .child(PillBadge::new("WASM App".to_string()).accent(true))
                                        .child(PillBadge::new("100k Fenwick".to_string()).secondary(true))
                                        .child(PillBadge::new("NvCrdtDelta".to_string())),
                                )
                                .child(Text("Aether Workspace + NV Studio").style(move || {
                                    TypedStyle::new()
                                        .font_size(18.0)
                                        .font_weight(700)
                                        .color(state.theme().text.primary)
                                }))
                                .child(
                                    Text("Flagship Linear × Notion workspace with live X-Ray layout inspection, time-travel CommandBuffer scrubbing, and NV_DRAW1 telemetry canvas.")
                                        .style(move || {
                                            TypedStyle::new()
                                                .font_size(13.0)
                                                .color(state.theme().text.secondary)
                                                .line_height_ratio(1.5)
                                        }),
                                ),
                        )
                        .child(
                            Node::new()
                                .test_id("showcase-launch-studio")
                                .aria(AriaProps::new().role(AriaRole::Link))
                                .with(hard_nav_link_mod(studio_href))
                                .style(move || {
                                    let theme = state.theme();
                                    let fill = theme.status.accent.solid;
                                    with_pressable_states(
                                        TypedStyle::new()
                                            .width_pct(100.0)
                                            .justify_content(FlexJustify::Center)
                                            .align_items(FlexAlign::Center)
                                            .padding_xy(14.0, 10.0)
                                            .radius(8.0)
                                            .bg(fill)
                                            .border(1.0, fill),
                                        &theme,
                                        fill,
                                        false,
                                    )
                                })
                                .child(Text("Launch Studio WASM →").style(move || {
                                    TypedStyle::new()
                                        .font_size(13.0)
                                        .font_weight(700)
                                        .color(state.theme().text.on_accent)
                                })),
                        ),
                )
                .child(
                    Node::new()
                        .test_id("showcase-card-kitchen-sink")
                        .style(card_style)
                        .child(
                            Node::new()
                                .style(TypedStyle::new().flex_col().gap(10.0))
                                .child(
                                    Node::new()
                                        .style(TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(6.0))
                                        .child(PillBadge::new("WASM App".to_string()).accent(true))
                                        .child(PillBadge::new("All nativeview-ui".to_string()))
                                        .child(PillBadge::new("nativeview-i18n".to_string())),
                                )
                                .child(Text("NV Kitchen Sink Gallery").style(move || {
                                    TypedStyle::new()
                                        .font_size(18.0)
                                        .font_weight(700)
                                        .color(state.theme().text.primary)
                                }))
                                .child(
                                    Text("Interactive showcase of every nativeview-ui component, theme/density/locale switching, 1k VirtualList, Canvas draw lists, and ErrorBoundary recovery.")
                                        .style(move || {
                                            TypedStyle::new()
                                                .font_size(13.0)
                                                .color(state.theme().text.secondary)
                                                .line_height_ratio(1.5)
                                        }),
                                ),
                        )
                        .child(
                            Node::new()
                                .test_id("showcase-launch-kitchen-sink")
                                .aria(AriaProps::new().role(AriaRole::Link))
                                .with(hard_nav_link_mod(kitchen_sink_href))
                                .style(move || {
                                    let theme = state.theme();
                                    with_pressable_states(
                                        TypedStyle::new()
                                            .width_pct(100.0)
                                            .justify_content(FlexJustify::Center)
                                            .align_items(FlexAlign::Center)
                                            .padding_xy(14.0, 10.0)
                                            .radius(8.0)
                                            .bg(theme.surface.subtle)
                                            .border(1.0, theme.border.default),
                                        &theme,
                                        theme.surface.subtle,
                                        false,
                                    )
                                })
                                .child(Text("Launch Kitchen Sink WASM →").style(move || {
                                    TypedStyle::new()
                                        .font_size(13.0)
                                        .font_weight(700)
                                        .color(state.theme().text.primary)
                                })),
                        ),
                )
                .child(
                    Node::new()
                        .test_id("showcase-card-playgrounds")
                        .style(card_style)
                        .child(
                            Node::new()
                                .style(TypedStyle::new().flex_col().gap(10.0))
                                .child(
                                    Node::new()
                                        .style(TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(6.0))
                                        .child(PillBadge::new("5 Live Playgrounds".to_string()).secondary(true))
                                        .child(PillBadge::new("SSR + Hydrate".to_string())),
                                )
                                .child(Text("Embedded Docs Playgrounds").style(move || {
                                    TypedStyle::new()
                                        .font_size(18.0)
                                        .font_weight(700)
                                        .color(state.theme().text.primary)
                                }))
                                .child(
                                    Text("Hydrated directly inside documentation articles with zero mismatches — test components, routing, vector draw lists, and CRDT convergence.")
                                        .style(move || {
                                            TypedStyle::new()
                                                .font_size(13.0)
                                                .color(state.theme().text.secondary)
                                                .line_height_ratio(1.5)
                                        }),
                                ),
                        )
                        .child(
                            Node::new()
                                .style(
                                    TypedStyle::new()
                                        .width_pct(100.0)
                                        .flex_row()
                                        .flex_wrap(FlexWrap::Wrap)
                                        .gap(6.0),
                                )
                                .children(pg_link_views),
                        ),
                ),
        )
}
