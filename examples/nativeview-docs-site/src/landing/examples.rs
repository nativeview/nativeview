//! Examples gallery page (`/examples/`): standalone example applications and a master-detail
//! split-rail playground explorer backed by the shared [`LiveDemoView`] frame.

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_docs::tokens::{active_fill, card_radius, quiet_row, surface};
use nativeview_docs::{
    DocsRoute, DocsState, LiveDemoView, SpanGrid, focusable_mod, navigate_to, use_docs_state,
};
use nativeview_island::IslandTrigger;
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::tables::{AriaRole, AriaTriState, FlexWrap, Overflow};
use nativeview_tables::{RowPatch, StylePatchExt};
use nativeview_ui::{accent_indicator, link_href_modifier};
use nativeview_view::{AnyView, AriaProps, Match, Node, Show, Text, View, component};

use crate::landing::{SiteFooter, hard_nav_link_mod, resolve_example_app_href};

struct PlaygroundSpec {
    id: &'static str,
    tab_label: &'static str,
    title: &'static str,
    guide_route: &'static str,
    summary: &'static str,
}

const PLAYGROUND_SPECS: &[PlaygroundSpec] = &[
    PlaygroundSpec {
        id: "ui-components",
        tab_label: "UI components",
        title: "Project settings",
        guide_route: "/docs/guides/ui-components",
        summary: "A settings card with an input, switch, save toast, and delete confirmation dialog.",
    },
    PlaygroundSpec {
        id: "theme-studio",
        tab_label: "Theme studio",
        title: "Theme studio",
        guide_route: "/docs/guides/styling",
        summary: "Adjust skin, polarity, corner radius, accent color, and density with contrast checks and Rust or TOML export.",
    },
    PlaygroundSpec {
        id: "headless-forms",
        tab_label: "Headless forms",
        title: "Headless form primitives",
        guide_route: "/docs/guides/primitives",
        summary: "Unstyled field, number input, PIN, tag, combobox, dropzone, and selection primitives with keyboard navigation.",
    },
    PlaygroundSpec {
        id: "module-context-menu",
        tab_label: "Context menu",
        title: "Context menu",
        guide_route: "/docs/modules/context-menu",
        summary: "Switch presentation policy between custom, adaptive, and native menus with checkmarks and destructive actions.",
    },
    PlaygroundSpec {
        id: "native-controls",
        tab_label: "Native controls",
        title: "Native OS controls",
        guide_route: "/docs/guides/native-controls",
        summary: "Buttons, switches, checkboxes, sliders, progress bars, steppers, selects, segmented controls, and date, time, and color pickers.",
    },
    PlaygroundSpec {
        id: "virtual-list-100k",
        tab_label: "Virtual list",
        title: "Virtual list",
        guide_route: "/docs/guides/ui-components",
        summary: "Windowed scrolling over large datasets with row jump and live severity filtering.",
    },
    PlaygroundSpec {
        id: "router-sandbox",
        tab_label: "Routing",
        title: "Router sandbox",
        guide_route: "/docs/guides/routing",
        summary: "Push and pop history stacks, toggle auth redirect guards, and present modal overlays.",
    },
    PlaygroundSpec {
        id: "canvas-draw1",
        tab_label: "Vector canvas",
        title: "Vector canvas",
        guide_route: "/docs/guides/canvas-draw1",
        summary: "Switch sparkline, bar, and radial scenes, palettes, and stroke widths on a vector drawing surface.",
    },
    PlaygroundSpec {
        id: "crdt-simulator",
        tab_label: "Offline sync",
        title: "Offline sync",
        guide_route: "/docs/guides/local-first-crdt",
        summary: "Edit two peers while offline and merge concurrent changes across registers, counters, and sets.",
    },
    #[cfg(feature = "devtools")]
    PlaygroundSpec {
        id: "devtools-sandbox",
        tab_label: "DevTools",
        title: "DevTools",
        guide_route: "/docs/guides/devtools",
        summary: "Inspect a live app, edit styles, review accessibility audits, and test runtime plugins.",
    },
];

fn spec_for(id: &str) -> &'static PlaygroundSpec {
    PLAYGROUND_SPECS
        .iter()
        .find(|p| p.id == id)
        .unwrap_or(&PLAYGROUND_SPECS[0])
}

struct StandaloneAppSpec {
    card_test_id: &'static str,
    launch_test_id: &'static str,
    path_label: &'static str,
    app_route: &'static str,
    title: &'static str,
    aria_label: &'static str,
    description: &'static str,
}

const STANDALONE_APPS: [StandaloneAppSpec; 2] = [
    StandaloneAppSpec {
        card_test_id: "example-card-studio",
        launch_test_id: "example-launch-studio",
        path_label: "/examples/studio/",
        app_route: "/examples/studio",
        title: "Workspace",
        aria_label: "Open Workspace example",
        description: "Multi-pane issue tracker, docs workbench, virtualized list, and offline sync.",
    },
    StandaloneAppSpec {
        card_test_id: "example-card-kitchen-sink",
        launch_test_id: "example-launch-kitchen-sink",
        path_label: "/examples/kitchen-sink/",
        app_route: "/examples/kitchen-sink",
        title: "Component gallery",
        aria_label: "Open Component gallery example",
        description: "Interactive showcase of UI components with theme, density, locale, overlays, canvas, and error recovery.",
    },
];

fn standalone_app_cell(state: DocsState, base_path: &str, spec: &'static StandaloneAppSpec) -> AnyView {
    let href = resolve_example_app_href(base_path, spec.app_route);

    AnyView::new(
        Node::new()
            .test_id(spec.card_test_id)
            .style(move || {
                let theme = state.theme();
                TypedStyle::new()
                    .width_pct(100.0)
                    .min_width_px(0.0)
                    .flex_col()
                    .justify_content(FlexJustify::SpaceBetween)
                    .gap(16.0)
                    .padding(24.0)
                    .bg(surface::elevated(&theme))
            })
            .child(
                Node::new()
                    .style(TypedStyle::new().flex_col().gap(8.0))
                    .child(
                        Node::new()
                            .style(
                                TypedStyle::new()
                                    .width_pct(100.0)
                                    .flex_row()
                                    .justify_content(FlexJustify::SpaceBetween)
                                    .align_items(FlexAlign::Baseline)
                                    .flex_wrap(FlexWrap::Wrap)
                                    .gap(8.0),
                            )
                            .child(Text(spec.title).style(move || {
                                TypedStyle::new()
                                    .font_size(16.0)
                                    .font_weight(600)
                                    .color(state.theme().text.primary)
                            }))
                            .child(Text(spec.path_label).style(move || {
                                let theme = state.theme();
                                TypedStyle::new()
                                    .font_size(12.0)
                                    .font_family(theme.typography.code.family.css())
                                    .color(theme.text.secondary)
                            })),
                    )
                    .child(Text(spec.description).style(move || {
                        TypedStyle::new()
                            .font_size(14.0)
                            .color(state.theme().text.secondary)
                            .line_height_ratio(1.55)
                    })),
            )
            .child(
                Node::new()
                    .style(TypedStyle::new().flex_row().align_items(FlexAlign::Center))
                    .child(
                        Node::new()
                            .test_id(spec.launch_test_id)
                            .aria(AriaProps::new().role(AriaRole::Link).label(spec.aria_label))
                            .with(focusable_mod())
                            .with(hard_nav_link_mod(href))
                            .style(move || {
                                let theme = state.theme();
                                quiet_row(&theme).padding_xy(4.0, 2.0)
                            })
                            .child(Text("Open →").style(move || {
                                TypedStyle::new()
                                    .font_size(13.5)
                                    .font_weight(500)
                                    .color(state.theme().text.link)
                            })),
                    ),
            ),
    )
}

/// Full-bleed Examples gallery rendered at `/examples/`.
#[component]
pub fn ExamplesGalleryPage() -> impl View {
    let state = use_docs_state();
    let config = state.config();
    let active_pg_id = LocalSignal::new("ui-components");

    let outer_style = TypedStyle::new()
        .width_pct(100.0)
        .max_width_px(1180.0)
        .flex_col()
        .padding_xy(32.0, 48.0)
        .gap(48.0)
        .at(
            MediaQuery::max_width(959),
            RowPatch::new().padding_xy(16.0, 32.0),
        );

    let standalone_cells: Vec<AnyView> = STANDALONE_APPS
        .iter()
        .map(|spec| standalone_app_cell(state, &config.base_path, spec))
        .collect();

    let split_style = TypedStyle::new()
        .width_pct(100.0)
        .min_width_px(0.0)
        .flex_row()
        .align_items(FlexAlign::FlexStart)
        .gap(24.0)
        .at(
            MediaQuery::max_width(959),
            RowPatch::new().flex_col().gap(16.0),
        );

    let rail_style = TypedStyle::new()
        .width_px(212.0)
        .flex_shrink(0.0)
        .flex_col()
        .gap(2.0)
        .at(
            MediaQuery::max_width(959),
            RowPatch::new()
                .width_pct(100.0)
                .flex_row()
                .flex_wrap(FlexWrap::Wrap)
                .gap(4.0),
        );

    let tab_views: Vec<AnyView> = PLAYGROUND_SPECS
        .iter()
        .map(|spec| {
            let id_val = spec.id;
            let tid = format!("examples-pg-tab-{}", spec.id);
            let is_selected = move || active_pg_id.get() == id_val;
            AnyView::new(
                Node::new()
                    .test_id(tid)
                    .aria(AriaProps::new().role(AriaRole::Tab).selected(move || {
                        Some(if is_selected() {
                            AriaTriState::True
                        } else {
                            AriaTriState::False
                        })
                    }))
                    .with(focusable_mod())
                    .style(move || {
                        let theme = state.theme();
                        let active = is_selected();
                        quiet_row(&theme)
                            .padding_xy(10.0, 7.0)
                            .gap(8.0)
                            .bg(if active {
                                active_fill(&theme)
                            } else {
                                ColorRgba::TRANSPARENT
                            })
                    })
                    .on_press(move |_| active_pg_id.set(id_val))
                    .child(Show::new(is_selected, move || {
                        Node::new().style(move || {
                            let theme = state.theme();
                            TypedStyle::new()
                                .position_absolute()
                                .inset_left_px(0.0)
                                .inset_top_px(6.0)
                                .inset_bottom_px(6.0)
                                .width_px(2.0)
                                .radius(1.0)
                                .bg(accent_indicator(&theme))
                        })
                    }))
                    .child(Text(spec.tab_label).style(move || {
                        let theme = state.theme();
                        let active = is_selected();
                        TypedStyle::new()
                            .font_size(13.5)
                            .font_weight(if active { 600 } else { 400 })
                            .color(if active {
                                theme.text.primary
                            } else {
                                theme.text.secondary
                            })
                    })),
            )
        })
        .collect();

    let cfg_stage = config.clone();
    let stage_view = Node::new()
        .test_id("examples-live-stage")
        .style(
            TypedStyle::new()
                .flex_grow(1.0)
                .min_width_px(0.0)
                .width_pct(100.0)
                .flex_col()
                .gap(12.0),
        )
        .child(Match::new(
            move || active_pg_id.get(),
            move |sel_id: &&'static str| {
                let spec = spec_for(sel_id);
                let href = cfg_stage.resolve_href(spec.guide_route);
                let target = DocsRoute::new(spec.guide_route);

                Node::new()
                    .style(TypedStyle::new().width_pct(100.0).min_width_px(0.0).flex_col().gap(12.0))
                    .child(
                        Node::new()
                            .style(
                                TypedStyle::new()
                                    .width_pct(100.0)
                                    .flex_row()
                                    .justify_content(FlexJustify::SpaceBetween)
                                    .align_items(FlexAlign::FlexStart)
                                    .flex_wrap(FlexWrap::Wrap)
                                    .gap(12.0),
                            )
                            .child(
                                Node::new()
                                    .style(
                                        TypedStyle::new()
                                            .flex_col()
                                            .gap(4.0)
                                            .min_width_px(0.0)
                                            .flex_shrink(1.0),
                                    )
                                    .child(Text(spec.title).style(move || {
                                        TypedStyle::new()
                                            .font_size(16.0)
                                            .font_weight(600)
                                            .color(state.theme().text.primary)
                                    }))
                                    .child(Text(spec.summary).style(move || {
                                        TypedStyle::new()
                                            .font_size(13.5)
                                            .color(state.theme().text.secondary)
                                            .line_height_ratio(1.5)
                                    })),
                            )
                            .child(
                                Node::new()
                                    .test_id("examples-open-guide-link")
                                    .aria(
                                        AriaProps::new()
                                            .role(AriaRole::Link)
                                            .label(format!("Open {} guide", spec.title)),
                                    )
                                    .with(focusable_mod())
                                    .with(link_href_modifier(href))
                                    .style(move || {
                                        let theme = state.theme();
                                        quiet_row(&theme).flex_shrink(0.0).padding_xy(6.0, 4.0)
                                    })
                                    .on_press(move |_| navigate_to(state, target.clone()))
                                    .child(Text("Open guide →").style(move || {
                                        TypedStyle::new()
                                            .font_size(13.5)
                                            .font_weight(500)
                                            .color(state.theme().text.link)
                                    })),
                            ),
                    )
                    .child(LiveDemoView::new(
                        (*sel_id).to_owned(),
                        IslandTrigger::Load,
                        None,
                        None,
                        None,
                        Vec::new(),
                        "examples-gallery".to_owned(),
                    ))
            },
        ));

    Node::new()
        .test_id("examples-gallery-page")
        .style(move || {
            let theme = state.theme();
            TypedStyle::new()
                .width_pct(100.0)
                .flex_col()
                .align_items(FlexAlign::Center)
                .bg(theme.surface.canvas)
                .color(theme.text.primary)
        })
        .child(
            Node::new()
                .style(outer_style)
                .child(
                    Node::new()
                        .test_id("examples-hero")
                        .style(
                            TypedStyle::new()
                                .width_pct(100.0)
                                .flex_col()
                                .gap(12.0)
                                .max_width_px(740.0),
                        )
                        .child(
                            Node::new()
                                .test_id("examples-hero-h1")
                                .aria(AriaProps::new().role(AriaRole::Heading).level(1))
                                .child(Text("Examples").style(move || {
                                    TypedStyle::new()
                                        .font_size(32.0)
                                        .font_weight(600)
                                        .letter_spacing(-0.6)
                                        .line_height_ratio(1.15)
                                        .color(state.theme().text.primary)
                                        .at(
                                            MediaQuery::max_width(959),
                                            RowPatch::new().font_size(26.0),
                                        )
                                })),
                        )
                        .child(
                            Text("Run standalone example applications or try individual components and subsystems inline.")
                                .style(move || {
                                    TypedStyle::new()
                                        .font_size(15.5)
                                        .color(state.theme().text.secondary)
                                        .line_height_ratio(1.6)
                                }),
                        ),
                )
                .child(
                    Node::new()
                        .test_id("examples-wasm-apps")
                        .style(TypedStyle::new().width_pct(100.0).flex_col().gap(16.0))
                        .child(
                            Node::new()
                                .aria(AriaProps::new().role(AriaRole::Heading).level(2))
                                .child(Text("Applications").style(move || {
                                    TypedStyle::new()
                                        .font_size(20.0)
                                        .font_weight(600)
                                        .color(state.theme().text.primary)
                                })),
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
                                .child(
                                    SpanGrid::new(2)
                                        .gap(1.0)
                                        .collapse_below(767)
                                        .build(standalone_cells),
                                ),
                        ),
                )
                .child(
                    Node::new()
                        .test_id("examples-playgrounds-section")
                        .style(TypedStyle::new().width_pct(100.0).flex_col().gap(16.0))
                        .child(
                            Node::new()
                                .style(TypedStyle::new().flex_col().gap(4.0))
                                .child(
                                    Node::new()
                                        .aria(AriaProps::new().role(AriaRole::Heading).level(2))
                                        .child(Text("Playgrounds").style(move || {
                                            TypedStyle::new()
                                                .font_size(20.0)
                                                .font_weight(600)
                                                .color(state.theme().text.primary)
                                        })),
                                )
                                .child(
                                    Text("Pick a playground to interact with it inline or inspect its source code.")
                                        .style(move || {
                                            TypedStyle::new()
                                                .font_size(14.0)
                                                .color(state.theme().text.secondary)
                                                .line_height_ratio(1.5)
                                        }),
                                ),
                        )
                        .child(
                            Node::new()
                                .style(split_style)
                                .child(
                                    Node::new()
                                        .aria(
                                            AriaProps::new()
                                                .role(AriaRole::TabList)
                                                .label("Playgrounds"),
                                        )
                                        .style(rail_style)
                                        .children(tab_views),
                                )
                                .child(stage_view),
                        ),
                )
                .child(SiteFooter::new()),
        )
}
