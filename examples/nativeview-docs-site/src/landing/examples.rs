//! Examples Gallery Page (`/examples/`) showcasing standalone lazy-loaded WASM apps
//! (`/examples/studio/`, `/examples/kitchen-sink/`) and all 6 live interactive docs playgrounds.

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_docs::{DocsRoute, navigate_to, use_docs_state};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::tables::{AriaRole, AriaTriState, FlexWrap, Overflow};
use nativeview_tables::{RowPatch, StylePatchExt};
use nativeview_ui::{
    accent_indicator, link_href_modifier, with_pressable_states, with_subtle_nav_states,
};
use nativeview_view::{component, AnyView, AriaProps, Match, Node, Text, View};

use crate::landing::{PillBadge, SiteFooter, hard_nav_link_mod, resolve_example_app_href};

struct PlaygroundCardSpec {
    id: &'static str,
    tab_label: &'static str,
    title: &'static str,
    guide_route: &'static str,
    summary: &'static str,
    badges: &'static [&'static str],
}

const PLAYGROUND_SPECS: [PlaygroundCardSpec; 6] = [
    PlaygroundCardSpec {
        id: "ui-playground",
        tab_label: "UI Kitchen Sink",
        title: "nativeview-ui Component Kitchen Sink",
        guide_route: "/docs/guides/ui-components",
        summary: "Interactive Button variants, Switch, Checkbox, Input, Tabs, Badge, and Toast notifications driven by nativeview_ui::Theme tokens.",
        badges: &["nativeview-ui", "WAI-ARIA", "Zero CSS"],
    },
    PlaygroundCardSpec {
        id: "native-controls",
        tab_label: "Native Controls",
        title: "All 11 Native OS Controls",
        guide_route: "/docs/guides/native-controls",
        summary: "Live NativeButton, NativeSwitch, NativeCheckbox, NativeSlider, NativeProgress, NativeStepper, NativeSelect, NativeSegmentedControl, NativeDatePicker, NativeTimePicker, and NativeColorPicker.",
        badges: &["11 Controls", "Semantic HTML", "Controlled"],
    },
    PlaygroundCardSpec {
        id: "virtual-list-100k",
        tab_label: "100k VirtualList",
        title: "100,000-Row Fenwick VirtualList",
        guide_route: "/docs/guides/ui-components",
        summary: "O(log N) prefix-sum virtualized scrolling with instant row jump (#75,000) and live severity filtering across 100k items.",
        badges: &["100k Fenwick", "O(log N)", "60fps"],
    },
    PlaygroundCardSpec {
        id: "router-sandbox",
        tab_label: "Router Sandbox",
        title: "nativeview-router Stack, Tabs & Guard Sandbox",
        guide_route: "/docs/guides/routing",
        summary: "Test push/pop history stacks, declarative auth redirect guards, and modal overlays shared across Web History & native.",
        badges: &["nativeview-router", "Auth Guards", "Modals"],
    },
    PlaygroundCardSpec {
        id: "canvas-draw1",
        tab_label: "NV_DRAW1 Canvas",
        title: "NV_DRAW1 Vector Canvas",
        guide_route: "/docs/guides/canvas-draw1",
        summary: "Switch sparkline/bar/radial scenes, color palettes, and stroke widths compiled directly to binary NV_DRAW1 draw op buffers.",
        badges: &["NV_DRAW1", "Binary ABI", "Vector"],
    },
    PlaygroundCardSpec {
        id: "crdt-simulator",
        tab_label: "CRDT Sync",
        title: "Two-Peer Local-First CRDT Simulator",
        guide_route: "/docs/guides/local-first-crdt",
        summary: "Edit Peer A and Peer B offline while partitioned, then merge binary NvCrdtDelta packets across LwwRegister, PnCounter, and OrSet.",
        badges: &["NvCrdtDelta", "Local-First", "Binary Delta"],
    },
];

fn spec_for(id: &str) -> &'static PlaygroundCardSpec {
    PLAYGROUND_SPECS
        .iter()
        .find(|p| p.id == id)
        .unwrap_or(&PLAYGROUND_SPECS[0])
}

/// Full-bleed Examples Gallery rendered at `/examples/`.
#[component]
pub fn ExamplesGalleryPage() -> impl View {
    let state = use_docs_state();
    let config = state.config();
    let active_pg_id = LocalSignal::new("ui-playground");

    let outer_style = TypedStyle::new()
        .width_pct(100.0)
        .max_width_px(1180.0)
        .flex_col()
        .padding_xy(32.0, 40.0)
        .gap(44.0)
        .at(
            MediaQuery::max_width(959),
            RowPatch::new().padding_xy(16.0, 40.0),
        );
    let mobile_col_row = TypedStyle::new()
        .width_pct(100.0)
        .flex_row()
        .gap(18.0)
        .at(MediaQuery::max_width(959), RowPatch::new().flex_col());
    let app_card_style = move || {
        let theme = state.theme();
        TypedStyle::new()
            .flex_1()
            .min_width_px(0.0)
            .flex_col()
            .justify_content(FlexJustify::SpaceBetween)
            .gap(20.0)
            .padding(24.0)
            .radius(14.0)
            .bg(theme.surface.base)
            .border(1.0, theme.border.default)
    };

    let studio_href = resolve_example_app_href(&config.base_path, "/examples/studio");
    let kitchen_sink_href = resolve_example_app_href(&config.base_path, "/examples/kitchen-sink");

    let tab_views: Vec<AnyView> = PLAYGROUND_SPECS
        .iter()
        .map(|spec| {
            let id_val = spec.id;
            let tid = format!("examples-pg-tab-{}", spec.id);
            AnyView::new(
                Node::new()
                    .test_id(tid)
                    .aria(AriaProps::new().role(AriaRole::Tab).selected(move || {
                        Some(if active_pg_id.get() == id_val {
                            AriaTriState::True
                        } else {
                            AriaTriState::False
                        })
                    }))
                    .style(move || {
                        let theme = state.theme();
                        let is_sel = active_pg_id.get() == id_val;
                        let bg = if is_sel {
                            theme.status.accent.subtle
                        } else {
                            theme.surface.base
                        };
                        let bc = if is_sel {
                            accent_indicator(&theme)
                        } else {
                            theme.border.default
                        };
                        with_subtle_nav_states(
                            TypedStyle::new()
                                .flex_shrink(0.0)
                                .padding_xy(14.0, 8.0)
                                .radius(8.0)
                                .bg(bg)
                                .border(1.0, bc),
                            &theme,
                            is_sel,
                        )
                    })
                    .on_press(move |_| active_pg_id.set(id_val))
                    .child(Text(spec.tab_label).style(move || {
                        let theme = state.theme();
                        let is_sel = active_pg_id.get() == id_val;
                        TypedStyle::new()
                            .font_size(13.0)
                            .font_weight(600)
                            .color(if is_sel {
                                theme.text.link
                            } else {
                                theme.text.secondary
                            })
                    })),
            )
        })
        .collect();

    let cfg_guide = config.clone();
    let guide_link = Match::new(
        move || active_pg_id.get(),
        move |sel_id: &&'static str| {
            let spec = spec_for(sel_id);
            let href = cfg_guide.resolve_href(spec.guide_route);
            let target = DocsRoute::new(spec.guide_route);
            Node::new()
                .test_id("examples-open-guide-link")
                .aria(AriaProps::new().role(AriaRole::Link))
                .with(link_href_modifier(href))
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
                .on_press(move |_| navigate_to(state, target.clone()))
                .child(Text("Open Full Guide →").style(move || {
                    TypedStyle::new()
                        .font_size(13.0)
                        .font_weight(600)
                        .color(state.theme().text.link)
                }))
        },
    );

    let stage_view = Match::new(
        move || active_pg_id.get(),
        move |sel_id: &&'static str| {
            let spec = spec_for(sel_id);
            let badge_views: Vec<AnyView> = spec
                .badges
                .iter()
                .map(|b| AnyView::new(PillBadge::new((*b).to_string())))
                .collect();
            let entry_view = state.playground(spec.id).map(|entry| (entry.render)());

            Node::new()
                .test_id("examples-live-stage")
                .style(move || {
                    let theme = state.theme();
                    TypedStyle::new()
                        .width_pct(100.0)
                        .flex_col()
                        .radius(14.0)
                        .bg(theme.surface.base)
                        .border(1.0, theme.border.default)
                        .overflow_mode(Overflow::Hidden)
                })
                .child(
                    Node::new()
                        .style(move || {
                            let theme = state.theme();
                            TypedStyle::new()
                                .width_pct(100.0)
                                .flex_row()
                                .justify_content(FlexJustify::SpaceBetween)
                                .align_items(FlexAlign::Center)
                                .flex_wrap(FlexWrap::Wrap)
                                .gap(8.0)
                                .padding_xy(18.0, 12.0)
                                .bg(theme.surface.subtle)
                                .border(1.0, theme.border.default)
                        })
                        .child(
                            Node::new()
                                .style(TypedStyle::new().flex_col().gap(2.0))
                                .child(Text(spec.title).style(move || {
                                    TypedStyle::new()
                                        .font_size(14.0)
                                        .font_weight(700)
                                        .color(state.theme().text.primary)
                                }))
                                .child(Text(spec.summary).style(move || {
                                    TypedStyle::new()
                                        .font_size(12.0)
                                        .color(state.theme().text.secondary)
                                })),
                        )
                        .child(
                            Node::new()
                                .style(
                                    TypedStyle::new()
                                        .flex_row()
                                        .flex_wrap(FlexWrap::Wrap)
                                        .gap(6.0),
                                )
                                .children(badge_views),
                        ),
                )
                .child(
                    Node::new()
                        .style(move || {
                            TypedStyle::new()
                                .width_pct(100.0)
                                .padding(20.0)
                                .bg(state.theme().surface.canvas)
                        })
                        .child(entry_view),
                )
        },
    );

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
                                .gap(14.0)
                                .max_width_px(780.0),
                        )
                        .child(
                            Node::new()
                                .style(
                                    TypedStyle::new()
                                        .flex_row()
                                        .align_items(FlexAlign::Center)
                                        .gap(8.0)
                                        .flex_wrap(FlexWrap::Wrap),
                                )
                                .child(PillBadge::new("Lazy-Loaded WASM Apps".to_string()).accent(true))
                                .child(
                                    PillBadge::new(format!(
                                        "{} Live Embedded Playgrounds",
                                        PLAYGROUND_SPECS.len()
                                    ))
                                    .secondary(true),
                                ),
                        )
                        .child(
                            Node::new()
                                .test_id("examples-hero-h1")
                                .aria(AriaProps::new().role(AriaRole::Heading).level(1))
                                .child(Text("Interactive Examples & Live Playgrounds").style(
                                    move || {
                                        TypedStyle::new()
                                            .font_size(40.0)
                                            .font_weight(800)
                                            .color(state.theme().text.primary)
                                            .at(
                                                MediaQuery::max_width(959),
                                                RowPatch::new().font_size(30.0),
                                            )
                                    },
                                )),
                        )
                        .child(
                            Text("Run full NV applications compiled to WebAssembly on demand — keeping the landing page and documentation ultra-fast — or experiment directly inside the live embedded playgrounds below.")
                                .style(move || {
                                    TypedStyle::new()
                                        .font_size(16.0)
                                        .color(state.theme().text.secondary)
                                        .line_height_ratio(1.55)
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
                                .child(Text("Standalone Live WASM Applications").style(move || {
                                    TypedStyle::new()
                                        .font_size(20.0)
                                        .font_weight(700)
                                        .color(state.theme().text.primary)
                                })),
                        )
                        .child(
                            Node::new()
                                .style(mobile_col_row)
                                .child(
                                    Node::new()
                                        .test_id("example-card-studio")
                                        .style(app_card_style)
                                        .child(
                                            Node::new()
                                                .style(TypedStyle::new().flex_col().gap(12.0))
                                                .child(
                                                    Node::new()
                                                        .style(
                                                            TypedStyle::new()
                                                                .flex_row()
                                                                .justify_content(FlexJustify::SpaceBetween)
                                                                .align_items(FlexAlign::Center)
                                                                .flex_wrap(FlexWrap::Wrap)
                                                                .gap(8.0),
                                                        )
                                                        .child(Text("WORKSPACE EXAMPLE").style(move || {
                                                            TypedStyle::new()
                                                                .font_size(11.0)
                                                                .font_weight(700)
                                                                .color(state.theme().text.link)
                                                        }))
                                                        .child(Text("/examples/studio/").style(move || {
                                                            TypedStyle::new()
                                                                .font_size(11.0)
                                                                .font_family("monospace")
                                                                .color(state.theme().text.secondary)
                                                        })),
                                                )
                                                .child(Text("Aether Workspace + NV Studio").style(move || {
                                                    TypedStyle::new()
                                                        .font_size(22.0)
                                                        .font_weight(800)
                                                        .color(state.theme().text.primary)
                                                }))
                                                .child(
                                                    Text("Full multi-pane issue tracker, docs workbench, live X-Ray layout & FFI inspector, 100,000-row virtualized table, binary NvCrdtDelta sync, and NV_DRAW1 telemetry canvas running in WebAssembly.")
                                                        .style(move || {
                                                            TypedStyle::new()
                                                                .font_size(14.0)
                                                                .color(state.theme().text.secondary)
                                                                .line_height_ratio(1.55)
                                                        }),
                                                )
                                                .child(
                                                    Node::new()
                                                        .style(TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(6.0).padding_top(2.0))
                                                        .child(PillBadge::new("WASM".to_string()).accent(true))
                                                        .child(PillBadge::new("Native Desktop".to_string()))
                                                        .child(PillBadge::new("100k Fenwick".to_string()).secondary(true))
                                                        .child(PillBadge::new("NvCrdtDelta".to_string()).secondary(true))
                                                        .child(PillBadge::new("NV_DRAW1".to_string())),
                                                ),
                                        )
                                        .child(
                                            Node::new()
                                                .style(
                                                    TypedStyle::new()
                                                        .flex_row()
                                                        .align_items(FlexAlign::Center)
                                                        .justify_content(FlexJustify::SpaceBetween)
                                                        .flex_wrap(FlexWrap::Wrap)
                                                        .gap(10.0),
                                                )
                                                .child(
                                                    Node::new()
                                                        .test_id("example-launch-studio")
                                                        .aria(AriaProps::new().role(AriaRole::Link))
                                                        .with(hard_nav_link_mod(studio_href))
                                                        .style(move || {
                                                            let theme = state.theme();
                                                            let fill = theme.status.accent.solid;
                                                            with_pressable_states(
                                                                TypedStyle::new()
                                                                    .padding_xy(18.0, 10.0)
                                                                    .radius(9.0)
                                                                    .bg(fill)
                                                                    .border(1.0, fill),
                                                                &theme,
                                                                fill,
                                                                false,
                                                            )
                                                        })
                                                        .child(Text("Launch Live Studio →").style(move || {
                                                            TypedStyle::new()
                                                                .font_size(14.0)
                                                                .font_weight(700)
                                                                .color(state.theme().text.on_accent)
                                                        })),
                                                )
                                                .child(Text("Lazy-loaded · Portal Bar").style(move || {
                                                    TypedStyle::new()
                                                        .font_size(12.0)
                                                        .font_family("monospace")
                                                        .color(state.theme().text.secondary)
                                                })),
                                        ),
                                )
                                .child(
                                    Node::new()
                                        .test_id("example-card-kitchen-sink")
                                        .style(app_card_style)
                                        .child(
                                            Node::new()
                                                .style(TypedStyle::new().flex_col().gap(12.0))
                                                .child(
                                                    Node::new()
                                                        .style(
                                                            TypedStyle::new()
                                                                .flex_row()
                                                                .justify_content(FlexJustify::SpaceBetween)
                                                                .align_items(FlexAlign::Center)
                                                                .flex_wrap(FlexWrap::Wrap)
                                                                .gap(8.0),
                                                        )
                                                        .child(Text("COMPONENT GALLERY").style(move || {
                                                            TypedStyle::new()
                                                                .font_size(11.0)
                                                                .font_weight(700)
                                                                .color(state.theme().status.info.text)
                                                        }))
                                                        .child(Text("/examples/kitchen-sink/").style(move || {
                                                            TypedStyle::new()
                                                                .font_size(11.0)
                                                                .font_family("monospace")
                                                                .color(state.theme().text.secondary)
                                                        })),
                                                )
                                                .child(Text("NV Kitchen Sink Gallery").style(move || {
                                                    TypedStyle::new()
                                                        .font_size(22.0)
                                                        .font_weight(800)
                                                        .color(state.theme().text.primary)
                                                }))
                                                .child(
                                                    Text("Interactive showcase of every nativeview-ui component and engine primitive: Dark/Light themes, UiDensity, live nativeview-i18n locales & RTL, overlays, 1k VirtualList, NV_DRAW1 Canvas, and UiErrorBoundary recovery.")
                                                        .style(move || {
                                                            TypedStyle::new()
                                                                .font_size(14.0)
                                                                .color(state.theme().text.secondary)
                                                                .line_height_ratio(1.55)
                                                        }),
                                                )
                                                .child(
                                                    Node::new()
                                                        .style(TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(6.0).padding_top(2.0))
                                                        .child(PillBadge::new("All nativeview-ui".to_string()).accent(true))
                                                        .child(PillBadge::new("nativeview-i18n + RTL".to_string()))
                                                        .child(PillBadge::new("Binary ABI".to_string()).secondary(true))
                                                        .child(PillBadge::new("ErrorBoundary".to_string())),
                                                ),
                                        )
                                        .child(
                                            Node::new()
                                                .style(
                                                    TypedStyle::new()
                                                        .flex_row()
                                                        .align_items(FlexAlign::Center)
                                                        .justify_content(FlexJustify::SpaceBetween)
                                                        .flex_wrap(FlexWrap::Wrap)
                                                        .gap(10.0),
                                                )
                                                .child(
                                                    Node::new()
                                                        .test_id("example-launch-kitchen-sink")
                                                        .aria(AriaProps::new().role(AriaRole::Link))
                                                        .with(hard_nav_link_mod(kitchen_sink_href))
                                                        .style(move || {
                                                            let theme = state.theme();
                                                            with_pressable_states(
                                                                TypedStyle::new()
                                                                    .padding_xy(18.0, 10.0)
                                                                    .radius(9.0)
                                                                    .bg(theme.surface.subtle)
                                                                    .border(1.0, theme.border.default),
                                                                &theme,
                                                                theme.surface.subtle,
                                                                false,
                                                            )
                                                        })
                                                        .child(Text("Launch Kitchen Sink →").style(move || {
                                                            TypedStyle::new()
                                                                .font_size(14.0)
                                                                .font_weight(700)
                                                                .color(state.theme().text.primary)
                                                        })),
                                                )
                                                .child(Text("Lazy-loaded · Portal Bar").style(move || {
                                                    TypedStyle::new()
                                                        .font_size(12.0)
                                                        .font_family("monospace")
                                                        .color(state.theme().text.secondary)
                                                })),
                                        ),
                                ),
                        ),
                )
                .child(
                    Node::new()
                        .test_id("examples-playgrounds-section")
                        .style(TypedStyle::new().width_pct(100.0).flex_col().gap(16.0))
                        .child(
                            Node::new()
                                .style(
                                    TypedStyle::new()
                                        .width_pct(100.0)
                                        .flex_row()
                                        .justify_content(FlexJustify::SpaceBetween)
                                        .align_items(FlexAlign::FlexEnd)
                                        .flex_wrap(FlexWrap::Wrap)
                                        .gap(10.0),
                                )
                                .child(
                                    Node::new()
                                        .style(TypedStyle::new().flex_col().gap(4.0))
                                        .child(
                                            Node::new()
                                                .aria(AriaProps::new().role(AriaRole::Heading).level(2))
                                                .child(Text("Live Embedded Playgrounds").style(move || {
                                                    TypedStyle::new()
                                                        .font_size(20.0)
                                                        .font_weight(700)
                                                        .color(state.theme().text.primary)
                                                })),
                                        )
                                        .child(
                                            Text("Select any subsystem below to interact immediately in-page, or open its full technical guide.")
                                                .style(move || {
                                                    TypedStyle::new()
                                                        .font_size(13.0)
                                                        .color(state.theme().text.secondary)
                                                }),
                                        ),
                                )
                                .child(guide_link),
                        )
                        .child(
                            Node::new()
                                .aria(AriaProps::new().role(AriaRole::TabList))
                                .style(
                                    TypedStyle::new()
                                        .width_pct(100.0)
                                        .flex_row()
                                        .flex_wrap(FlexWrap::Wrap)
                                        .gap(8.0),
                                )
                                .children(tab_views),
                        )
                        .child(stage_view),
                )
                .child(SiteFooter::new()),
        )
}
