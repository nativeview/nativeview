//! Examples gallery page (`/examples/`): standalone example applications and a master-detail
//! split-rail playground explorer backed by WAI-ARIA tabs and [`LiveDemoView`].

use std::rc::Rc;

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify, InteractionEvent};
use nativeview_docs::tokens::{active_fill, quiet_row, surface};
use nativeview_docs::{
    DocsRoute, DocsState, LiveDemoView, focusable_mod, navigate_to, use_docs_state,
};
use nativeview_island::IslandTrigger;
use nativeview_reactive::LocalSignal;
use nativeview_style::{TypedStyle, tw};
use nativeview_tables::media::MediaQuery;
use nativeview_tables::tables::{AriaRole, Display, FlexWrap, Interaction};
use nativeview_tables::{RowPatch, StylePatchExt};
use nativeview_ui::{
    Orientation, TabList, TabPanel, TabTrigger, TabsRoot, TabsSlots, accent_indicator,
    link_href_modifier,
};
use nativeview_view::{
    AnyView, AriaProps, ModifierList, Node, Show, Text, TypedEventModifier, View, component,
};

use crate::landing::{
    SiteFooter, hairline_grid_frame, hard_nav_link_mod, resolve_example_app_href, typo,
};

struct PlaygroundSpec {
    id: &'static str,
    tab_label: &'static str,
    guide_route: &'static str,
}

const PLAYGROUND_SPECS: &[PlaygroundSpec] = &[
    PlaygroundSpec {
        id: "ui-components",
        tab_label: "UI components",
        guide_route: "/docs/guides/ui-components",
    },
    PlaygroundSpec {
        id: "theme-studio",
        tab_label: "Theme studio",
        guide_route: "/docs/guides/styling",
    },
    PlaygroundSpec {
        id: "headless-forms",
        tab_label: "Headless forms",
        guide_route: "/docs/guides/primitives",
    },
    PlaygroundSpec {
        id: "module-context-menu",
        tab_label: "Context menu",
        guide_route: "/docs/modules/context-menu",
    },
    PlaygroundSpec {
        id: "native-controls",
        tab_label: "Native controls",
        guide_route: "/docs/guides/native-controls",
    },
    PlaygroundSpec {
        id: "virtual-list-100k",
        tab_label: "Virtual list",
        guide_route: "/docs/guides/ui-components",
    },
    PlaygroundSpec {
        id: "router-sandbox",
        tab_label: "Routing",
        guide_route: "/docs/guides/routing",
    },
    PlaygroundSpec {
        id: "canvas-draw1",
        tab_label: "Vector canvas",
        guide_route: "/docs/guides/canvas-draw1",
    },
    PlaygroundSpec {
        id: "crdt-simulator",
        tab_label: "Offline sync",
        guide_route: "/docs/guides/local-first-crdt",
    },
    #[cfg(feature = "devtools")]
    PlaygroundSpec {
        id: "devtools-sandbox",
        tab_label: "DevTools",
        guide_route: "/docs/guides/devtools",
    },
];

struct StandaloneAppSpec {
    card_test_id: &'static str,
    launch_test_id: &'static str,
    app_route: &'static str,
    title: &'static str,
    aria_label: &'static str,
    description: &'static str,
}

const STANDALONE_APPS: [StandaloneAppSpec; 2] = [
    StandaloneAppSpec {
        card_test_id: "example-card-studio",
        launch_test_id: "example-launch-studio",
        app_route: "/examples/studio",
        title: "Workspace",
        aria_label: "Open Workspace example",
        description: "Multi-pane issue tracker, docs workbench, virtualized list, and offline sync.",
    },
    StandaloneAppSpec {
        card_test_id: "example-card-kitchen-sink",
        launch_test_id: "example-launch-kitchen-sink",
        app_route: "/examples/kitchen-sink",
        title: "Component gallery",
        aria_label: "Open Component gallery example",
        description: "Interactive showcase of UI components with theme, density, locale, overlays, canvas, and error recovery.",
    },
];

fn standalone_app_cell(
    state: DocsState,
    base_path: &str,
    spec: &'static StandaloneAppSpec,
) -> AnyView {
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
                    .child(Text(spec.title).style(move || {
                        let theme = state.theme();
                        typo::body(&theme)
                            .font_weight(600)
                            .color(theme.text.primary)
                    }))
                    .child(
                        Text(spec.description)
                            .style(move || typo::small(&state.theme())),
                    ),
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
                                let theme = state.theme();
                                typo::small(&theme)
                                    .font_weight(500)
                                    .color(theme.text.link)
                            })),
                    ),
            ),
    )
}

fn horizontal_arrow_mod(active_pg_id: LocalSignal<&'static str>) -> ModifierList {
    let mut mods = ModifierList::new();
    mods.push(TypedEventModifier::<Interaction> {
        event: InteractionEvent::KeyDown,
        listener: Rc::new(move |cx| {
            let ev = cx.event();
            if ev.is_composing() || ev.meta() || ev.ctrl() || ev.alt() {
                return;
            }
            let delta = match ev.key() {
                "ArrowRight" => 1isize,
                "ArrowLeft" => -1isize,
                _ => return,
            };
            let len = PLAYGROUND_SPECS.len() as isize;
            if len == 0 {
                return;
            }
            let cur = PLAYGROUND_SPECS
                .iter()
                .position(|s| s.id == active_pg_id.peek())
                .unwrap_or(0) as isize;
            let next = (cur + delta).rem_euclid(len) as usize;
            active_pg_id.set(PLAYGROUND_SPECS[next].id);
            cx.stop_propagation();
        }),
    });
    mods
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
        .padding(0.0)
        .bg(ColorRgba::TRANSPARENT)
        .border(0.0, ColorRgba::TRANSPARENT)
        .radius(0.0)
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
                TabTrigger::new(id_val)
                    .test_id(tid)
                    .with(horizontal_arrow_mod(active_pg_id))
                    .nv_style(move || {
                        let theme = state.theme();
                        let active = is_selected();
                        let mut style = quiet_row(&theme)
                            .width_pct(100.0)
                            .justify_content(FlexJustify::FlexStart)
                            .padding_xy(10.0, 7.0)
                            .gap(8.0)
                            .border(0.0, ColorRgba::TRANSPARENT)
                            .bg(if active {
                                active_fill(&theme)
                            } else {
                                ColorRgba::TRANSPARENT
                            })
                            .at(MediaQuery::max_width(959), RowPatch::new().width_auto());
                        if active {
                            let fill = active_fill(&theme);
                            style = style.on_hover_with(|p| p.bg(fill));
                        }
                        Some(style)
                    })
                    .children((
                        Show::new(is_selected, move || {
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
                                    .at(
                                        MediaQuery::max_width(959),
                                        RowPatch::new().display(Display::None),
                                    )
                            })
                        }),
                        Text(spec.tab_label).style(move || {
                            let theme = state.theme();
                            let active = is_selected();
                            typo::small(&theme)
                                .font_weight(if active { 600 } else { 400 })
                                .color(if active {
                                    theme.text.primary
                                } else {
                                    theme.text.secondary
                                })
                        }),
                    )),
            )
        })
        .collect();

    let stage_panels: Vec<AnyView> = PLAYGROUND_SPECS
        .iter()
        .map(|spec| {
            let cfg_stage = config.clone();
            let id_val = spec.id;
            let guide_route = spec.guide_route;
            let tab_label = spec.tab_label;
            AnyView::new(
                TabPanel::new(id_val)
                    .test_id("examples-live-stage")
                    .nv_style(
                        TypedStyle::new()
                            .flex_grow(1.0)
                            .min_width_px(0.0)
                            .width_pct(100.0)
                            .flex_col()
                            .gap(12.0)
                            .padding(0.0)
                            .bg(ColorRgba::TRANSPARENT)
                            .border(0.0, ColorRgba::TRANSPARENT)
                            .radius(0.0),
                    )
                    .children(move || {
                        let meta = state.playground(id_val).map(|e| e.meta);
                        let title = meta
                            .as_ref()
                            .map(|m| m.title.clone())
                            .unwrap_or_else(|| tab_label.to_owned());
                        let summary = meta
                            .as_ref()
                            .and_then(|m| m.description.clone())
                            .unwrap_or_default();
                        let href = cfg_stage.resolve_href(guide_route);
                        let target = DocsRoute::new(guide_route);
                        let aria_guide = format!("Open {title} guide");

                        Node::new()
                            .style(
                                TypedStyle::new()
                                    .width_pct(100.0)
                                    .min_width_px(0.0)
                                    .flex_col()
                                    .gap(12.0),
                            )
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
                                                    .flex_grow(1.0)
                                                    .flex_basis_px(240.0)
                                                    .min_width_px(0.0),
                                            )
                                            .child(Text(title).style(move || {
                                                let theme = state.theme();
                                                typo::body(&theme)
                                                    .font_weight(600)
                                                    .color(theme.text.primary)
                                            }))
                                            .child(
                                                Text(summary)
                                                    .style(move || typo::small(&state.theme())),
                                            ),
                                    )
                                    .child(
                                        Node::new()
                                            .test_id("examples-open-guide-link")
                                            .aria(
                                                AriaProps::new()
                                                    .role(AriaRole::Link)
                                                    .label(aria_guide),
                                            )
                                            .with(focusable_mod())
                                            .with(link_href_modifier(href))
                                            .style(move || {
                                                let theme = state.theme();
                                                quiet_row(&theme)
                                                    .flex_shrink(0.0)
                                                    .padding_xy(6.0, 4.0)
                                            })
                                            .on_press(move |_| {
                                                navigate_to(state, target.clone());
                                            })
                                            .child(Text("Open guide →").style(move || {
                                                let theme = state.theme();
                                                typo::small(&theme)
                                                    .font_weight(500)
                                                    .color(theme.text.link)
                                            })),
                                    ),
                            )
                            .child(LiveDemoView::new(
                                id_val.to_owned(),
                                IslandTrigger::Load,
                                None,
                                None,
                                None,
                                Vec::new(),
                                "examples-gallery".to_owned(),
                            ))
                    }),
            )
        })
        .collect();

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
                                .child(Text("Examples").style(move || typo::h1(&state.theme()))),
                        )
                        .child(
                            Text("Run standalone example applications or try individual components and subsystems inline.")
                                .style(move || typo::body(&state.theme())),
                        ),
                )
                .child(
                    Node::new()
                        .test_id("examples-wasm-apps")
                        .style(TypedStyle::new().width_pct(100.0).flex_col().gap(16.0))
                        .child(
                            Node::new()
                                .aria(AriaProps::new().role(AriaRole::Heading).level(2))
                                .child(
                                    Text("Applications").style(move || typo::h2(&state.theme())),
                                ),
                        )
                        .child(hairline_grid_frame(state, 2, 767, standalone_cells)),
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
                                        .child(
                                            Text("Playgrounds")
                                                .style(move || typo::h2(&state.theme())),
                                        ),
                                )
                                .child(
                                    Text("Pick a playground to interact with it inline or inspect its source code.")
                                        .style(move || typo::small(&state.theme())),
                                ),
                        )
                        .child(
                            TabsRoot::new()
                                .orientation(Orientation::Vertical)
                                .id_prefix("examples-pg")
                                .slots(TabsSlots {
                                    list: tw!("p-0 bg-transparent border-0 rounded-none"),
                                    trigger: tw!("min-h-0 p-0 border-0 bg-transparent focus-visible:ring-0 focus-visible:ring-offset-0"),
                                    trigger_label: tw!("w-full flex flex-row items-center text-start"),
                                    panel: tw!("p-0 bg-transparent border-0 rounded-none"),
                                    ..Default::default()
                                })
                                .value(move || Some(active_pg_id.get()))
                                .default_value("ui-components")
                                .nv_style(split_style)
                                .on_change(move |next: String| {
                                    if let Some(spec) =
                                        PLAYGROUND_SPECS.iter().find(|s| s.id == next)
                                    {
                                        active_pg_id.set(spec.id);
                                    }
                                })
                                .children((
                                    TabList::new()
                                        .accessibility_label("Playgrounds")
                                        .nv_style(rail_style)
                                        .children(tab_views),
                                    stage_panels,
                                )),
                        ),
                )
                .child(SiteFooter::new()),
        )
}
