//! Interactive Examples showcase strip on the landing page.

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_docs::tokens::{card_radius, quiet_row, surface};
use nativeview_docs::{DocsRoute, SpanGrid, focusable_mod, navigate_to, use_docs_state};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, FlexWrap, Overflow};
use nativeview_ui::link_href_modifier;
use nativeview_view::{AnyView, AriaProps, Node, Text, View, component};

use crate::landing::{hard_nav_link_mod, resolve_example_app_href};

/// Examples showcase strip on the landing page.
#[component]
pub fn LiveExamplesStrip() -> impl View {
    let state = use_docs_state();
    let config = state.config();

    let examples_href = config.resolve_href("/examples");
    let studio_href = resolve_example_app_href(&config.base_path, "/examples/studio");
    let kitchen_sink_href = resolve_example_app_href(&config.base_path, "/examples/kitchen-sink");

    let playground_links: [(&str, &str); 4] = [
        ("UI components", "/docs/guides/ui-components"),
        ("Routing", "/docs/guides/routing"),
        ("Vector canvas", "/docs/guides/canvas-draw1"),
        ("Offline sync", "/docs/guides/local-first-crdt"),
    ];

    let pg_link_views: Vec<AnyView> = playground_links
        .into_iter()
        .map(|(label, route)| {
            let href = config.resolve_href(route);
            let target = DocsRoute::new(route);
            AnyView::new(
                Node::new()
                    .aria(AriaProps::new().role(AriaRole::Link).label(label))
                    .with(focusable_mod())
                    .with(link_href_modifier(href))
                    .style(move || {
                        let theme = state.theme();
                        quiet_row(&theme).padding_xy(4.0, 2.0)
                    })
                    .on_press(move |_| navigate_to(state, target.clone()))
                    .child(Text(format!("{label} →")).style(move || {
                        TypedStyle::new()
                            .font_size(13.0)
                            .font_weight(500)
                            .color(state.theme().text.link)
                    })),
            )
        })
        .collect();

    let cell_style = move || {
        let theme = state.theme();
        TypedStyle::new()
            .width_pct(100.0)
            .min_width_px(0.0)
            .flex_col()
            .justify_content(FlexJustify::SpaceBetween)
            .gap(16.0)
            .padding(24.0)
            .bg(surface::elevated(&theme))
    };

    let cells: Vec<AnyView> = vec![
        AnyView::new(
            Node::new()
                .test_id("showcase-card-studio")
                .style(cell_style)
                .child(
                    Node::new()
                        .style(TypedStyle::new().flex_col().gap(8.0))
                        .child(Text("Workspace").style(move || {
                            TypedStyle::new()
                                .font_size(16.0)
                                .font_weight(600)
                                .color(state.theme().text.primary)
                        }))
                        .child(
                            Text("Multi-pane workspace with layout overlays, live scene inspection, and vector canvas drawing.")
                                .style(move || {
                                    TypedStyle::new()
                                        .font_size(13.5)
                                        .color(state.theme().text.secondary)
                                        .line_height_ratio(1.55)
                                }),
                        ),
                )
                .child(
                    Node::new()
                        .style(TypedStyle::new().flex_row().align_items(FlexAlign::Center))
                        .child(
                            Node::new()
                                .test_id("showcase-launch-studio")
                                .aria(AriaProps::new().role(AriaRole::Link).label("Open Workspace example"))
                                .with(focusable_mod())
                                .with(hard_nav_link_mod(studio_href))
                                .style(move || {
                                    let theme = state.theme();
                                    quiet_row(&theme).padding_xy(4.0, 2.0)
                                })
                                .child(Text("Open Workspace →").style(move || {
                                    TypedStyle::new()
                                        .font_size(13.5)
                                        .font_weight(500)
                                        .color(state.theme().text.link)
                                })),
                        ),
                ),
        ),
        AnyView::new(
            Node::new()
                .test_id("showcase-card-kitchen-sink")
                .style(cell_style)
                .child(
                    Node::new()
                        .style(TypedStyle::new().flex_col().gap(8.0))
                        .child(Text("Component gallery").style(move || {
                            TypedStyle::new()
                                .font_size(16.0)
                                .font_weight(600)
                                .color(state.theme().text.primary)
                        }))
                        .child(
                            Text("Interactive showcase of UI components, theme, density, locale switching, virtualized lists, vector canvas, and error recovery.")
                                .style(move || {
                                    TypedStyle::new()
                                        .font_size(13.5)
                                        .color(state.theme().text.secondary)
                                        .line_height_ratio(1.55)
                                }),
                        ),
                )
                .child(
                    Node::new()
                        .style(TypedStyle::new().flex_row().align_items(FlexAlign::Center))
                        .child(
                            Node::new()
                                .test_id("showcase-launch-kitchen-sink")
                                .aria(AriaProps::new().role(AriaRole::Link).label("Open Component gallery example"))
                                .with(focusable_mod())
                                .with(hard_nav_link_mod(kitchen_sink_href))
                                .style(move || {
                                    let theme = state.theme();
                                    quiet_row(&theme).padding_xy(4.0, 2.0)
                                })
                                .child(Text("Open gallery →").style(move || {
                                    TypedStyle::new()
                                        .font_size(13.5)
                                        .font_weight(500)
                                        .color(state.theme().text.link)
                                })),
                        ),
                ),
        ),
        AnyView::new(
            Node::new()
                .test_id("showcase-card-playgrounds")
                .style(cell_style)
                .child(
                    Node::new()
                        .style(TypedStyle::new().flex_col().gap(8.0))
                        .child(Text("Embedded playgrounds").style(move || {
                            TypedStyle::new()
                                .font_size(16.0)
                                .font_weight(600)
                                .color(state.theme().text.primary)
                        }))
                        .child(
                            Text("Interactive demos running inline inside documentation guides for components, routing, canvas, and offline sync.")
                                .style(move || {
                                    TypedStyle::new()
                                        .font_size(13.5)
                                        .color(state.theme().text.secondary)
                                        .line_height_ratio(1.55)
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
                                .gap(8.0),
                        )
                        .children(pg_link_views),
                ),
        ),
    ];

    Node::new()
        .test_id("landing-examples-strip")
        .style(TypedStyle::new().width_pct(100.0).flex_col().gap(16.0))
        .child(
            Node::new()
                .style(
                    TypedStyle::new()
                        .width_pct(100.0)
                        .flex_row()
                        .justify_content(FlexJustify::SpaceBetween)
                        .align_items(FlexAlign::Baseline)
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(12.0),
                )
                .child(
                    Node::new()
                        .aria(AriaProps::new().role(AriaRole::Heading).level(2))
                        .child(Text("Examples").style(move || {
                            TypedStyle::new()
                                .font_size(24.0)
                                .font_weight(600)
                                .color(state.theme().text.primary)
                        })),
                )
                .child(
                    Node::new()
                        .test_id("landing-examples-all-link")
                        .aria(AriaProps::new().role(AriaRole::Link).label("View all examples"))
                        .with(focusable_mod())
                        .with(link_href_modifier(examples_href))
                        .style(move || {
                            let theme = state.theme();
                            quiet_row(&theme).padding_xy(6.0, 4.0)
                        })
                        .on_press(move |_| navigate_to(state, DocsRoute::new("/examples")))
                        .child(Text("View all examples →").style(move || {
                            TypedStyle::new()
                                .font_size(13.5)
                                .font_weight(500)
                                .color(state.theme().text.link)
                        })),
                ),
        )
        .child(
            Node::new()
                .style(move || {
                    let theme = state.theme();
                    TypedStyle::new()
                        .width_pct(100.0)
                        .min_width_px(0.0)
                        .flex_col()
                        .radius(card_radius(&theme))
                        .border(1.0, theme.border.default)
                        .bg(theme.border.subtle)
                        .overflow_mode(Overflow::Hidden)
                })
                .child(SpanGrid::new(3).gap(1.0).collapse_below(899).build(cells)),
        )
}
