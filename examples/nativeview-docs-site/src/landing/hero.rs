//! Split 2-column Hero section with Live Interactive NV Preview Card (`view! Code` | `Live UI` | `Binary IR`).

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_docs::{DocsRoute, navigate_to, use_docs_state};
use nativeview_style::TypedStyle;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::tables::{AriaRole, FlexWrap};
use nativeview_tables::{RowPatch, StylePatchExt};
use nativeview_ui::{link_href_modifier, with_pressable_states};
use nativeview_view::{component, AriaProps, Node, Text, View};

use crate::landing::hero_card::HeroInteractiveCard;
use crate::landing::{hard_nav_link_mod, resolve_example_app_href};

const CLI_DEV_CMD: &str = "cargo run -p nativeview-cli -- dev";

/// Split 2-column Hero on desktop, stacked on mobile (`< 960pt`).
#[component]
pub fn LandingHero() -> impl View {
    let state = use_docs_state();
    let config = state.config();

    let docs_href = config.resolve_href("/docs/getting-started/quickstart");
    let studio_href = resolve_example_app_href(&config.base_path, "/examples/studio");
    let examples_href = config.resolve_href("/examples");

    let hero_style = TypedStyle::new()
        .width_pct(100.0)
        .max_width_px(1180.0)
        .flex_row()
        .align_items(FlexAlign::Center)
        .justify_content(FlexJustify::SpaceBetween)
        .gap(36.0)
        .padding_y(56.0)
        .at(
            MediaQuery::max_width(959),
            RowPatch::new().flex_col().padding_xy(0.0, 28.0),
        );
    let cta_style = TypedStyle::new()
        .flex_row()
        .align_items(FlexAlign::Center)
        .flex_wrap(FlexWrap::Wrap)
        .gap(10.0)
        .padding_top(4.0)
        .at(
            MediaQuery::max_width(959),
            RowPatch::new()
                .width_pct(100.0)
                .flex_col()
                .align_items(FlexAlign::Stretch),
        );

    Node::new()
        .test_id("landing-hero")
        .style(hero_style)
        .child(
            Node::new()
                .test_id("landing-hero-copy")
                .style(
                    TypedStyle::new()
                        .width_pct(100.0)
                        .flex_grow(1.0)
                        .flex_shrink(1.0)
                        .min_width_px(0.0)
                        .max_width_px(560.0)
                        .flex_col()
                        .gap(20.0),
                )
                .child(
                    Node::new()
                        .style(TypedStyle::new().flex_row().align_items(FlexAlign::Center))
                        .child(
                            Node::new()
                                .test_id("landing-status-badge")
                                .style(move || {
                                    let theme = state.theme();
                                    TypedStyle::new()
                                        .flex_row()
                                        .align_items(FlexAlign::Center)
                                        .gap(8.0)
                                        .padding_xy(12.0, 5.0)
                                        .radius(999.0)
                                        .bg(theme.surface.base)
                                        .border(1.0, theme.border.default)
                                })
                                .child(Node::new().style(move || {
                                    TypedStyle::new()
                                        .width_px(7.0)
                                        .height_px(7.0)
                                        .radius(999.0)
                                        .bg(state.theme().status.success.text)
                                }))
                                .child(Text("v0.1").style(move || {
                                    TypedStyle::new()
                                        .font_size(12.0)
                                        .font_weight(600)
                                        .color(state.theme().text.primary)
                                }))
                                .child(
                                    Text("· 10 Native & Web Hosts · Direct Binary ABI").style(
                                        move || {
                                            TypedStyle::new()
                                                .font_size(12.0)
                                                .color(state.theme().text.secondary)
                                        },
                                    ),
                                ),
                        ),
                )
                .child(
                    Node::new()
                        .test_id("landing-hero-h1")
                        .aria(AriaProps::new().role(AriaRole::Heading).level(1))
                        .style(TypedStyle::new().width_pct(100.0).flex_col().gap(4.0))
                        .child(
                            Text("Cross-platform UI in Rust. One binary ABI, 10 hosts.").style(
                                move || {
                                    TypedStyle::new()
                                        .font_size(44.0)
                                        .font_weight(800)
                                        .color(state.theme().text.primary)
                                        .at(
                                            MediaQuery::max_width(959),
                                            RowPatch::new().font_size(32.0),
                                        )
                                },
                            ),
                        ),
                )
                .child(
                    Text("Write declarative UI once with Rust view! and fine-grained signals. Every frame crosses the host boundary as one flat binary CommandBuffer and one zero-copy NvSceneView of 32-byte NvNodeRow rows — zero JS VM, direct binary bridge, sub-second hot reload.")
                        .test_id("landing-hero-subtitle")
                        .style(move || {
                            TypedStyle::new()
                                .font_size(17.0)
                                .color(state.theme().text.secondary)
                                .line_height_ratio(1.55)
                                .at(MediaQuery::max_width(959), RowPatch::new().font_size(15.0))
                        }),
                )
                .child(
                    Node::new()
                        .test_id("landing-cta-row")
                        .style(cta_style)
                        .child(
                            Node::new()
                                .test_id("landing-cta-docs")
                                .aria(
                                    AriaProps::new()
                                        .role(AriaRole::Link)
                                        .label("Read the Docs Quickstart"),
                                )
                                .with(link_href_modifier(docs_href))
                                .style(move || {
                                    let theme = state.theme();
                                    let fill = theme.status.accent.solid;
                                    with_pressable_states(
                                        TypedStyle::new()
                                            .flex_shrink(0.0)
                                            .justify_content(FlexJustify::Center)
                                            .align_items(FlexAlign::Center)
                                            .padding_xy(18.0, 11.0)
                                            .radius(9.0)
                                            .bg(fill)
                                            .border(1.0, ColorRgba::TRANSPARENT),
                                        &theme,
                                        fill,
                                        false,
                                    )
                                })
                                .on_press(move |_| {
                                    navigate_to(
                                        state,
                                        DocsRoute::new("/docs/getting-started/quickstart"),
                                    );
                                })
                                .child(Text("Read the Docs →").style(move || {
                                    TypedStyle::new()
                                        .font_size(14.0)
                                        .font_weight(700)
                                        .color(state.theme().text.on_accent)
                                })),
                        )
                        .child(
                            Node::new()
                                .test_id("landing-cta-studio")
                                .aria(
                                    AriaProps::new()
                                        .role(AriaRole::Link)
                                        .label("Launch Live NV Studio WASM app"),
                                )
                                .with(hard_nav_link_mod(studio_href))
                                .style(move || {
                                    let theme = state.theme();
                                    with_pressable_states(
                                        TypedStyle::new()
                                            .flex_shrink(0.0)
                                            .justify_content(FlexJustify::Center)
                                            .align_items(FlexAlign::Center)
                                            .padding_xy(18.0, 11.0)
                                            .radius(9.0)
                                            .bg(theme.surface.base)
                                            .border(1.0, theme.border.default),
                                        &theme,
                                        theme.surface.base,
                                        false,
                                    )
                                })
                                .child(Text("Launch Live Studio →").style(move || {
                                    TypedStyle::new()
                                        .font_size(14.0)
                                        .font_weight(600)
                                        .color(state.theme().text.primary)
                                })),
                        )
                        .child(
                            Node::new()
                                .test_id("landing-cta-examples")
                                .aria(
                                    AriaProps::new()
                                        .role(AriaRole::Link)
                                        .label("Explore Examples Gallery"),
                                )
                                .with(link_href_modifier(examples_href))
                                .style(move || {
                                    let theme = state.theme();
                                    with_pressable_states(
                                        TypedStyle::new()
                                            .flex_shrink(0.0)
                                            .justify_content(FlexJustify::Center)
                                            .align_items(FlexAlign::Center)
                                            .padding_xy(14.0, 11.0)
                                            .radius(9.0)
                                            .bg(ColorRgba::TRANSPARENT)
                                            .border(1.0, theme.border.default),
                                        &theme,
                                        theme.surface.canvas,
                                        false,
                                    )
                                })
                                .on_press(move |_| {
                                    navigate_to(state, DocsRoute::new("/examples"));
                                })
                                .child(Text("Examples Gallery").style(move || {
                                    TypedStyle::new()
                                        .font_size(14.0)
                                        .font_weight(500)
                                        .color(state.theme().text.secondary)
                                })),
                        ),
                )
                .child(
                    Node::new()
                        .test_id("landing-cli-bar")
                        .style(move || {
                            let theme = state.theme();
                            TypedStyle::new()
                                .width_pct(100.0)
                                .max_width_px(440.0)
                                .flex_row()
                                .align_items(FlexAlign::Center)
                                .justify_content(FlexJustify::SpaceBetween)
                                .gap(10.0)
                                .padding_xy(14.0, 9.0)
                                .radius(10.0)
                                .bg(theme.surface.sunken)
                                .border(1.0, theme.border.default)
                        })
                        .child(
                            Node::new()
                                .style(
                                    TypedStyle::new()
                                        .flex_row()
                                        .align_items(FlexAlign::Center)
                                        .gap(8.0)
                                        .min_width_px(0.0),
                                )
                                .child(Text("$").style(move || {
                                    let theme = state.theme();
                                    TypedStyle::new()
                                        .font_size(13.0)
                                        .font_family(theme.typography.code.family.css())
                                        .font_weight(700)
                                        .color(theme.text.link)
                                }))
                                .child(
                                    Text(CLI_DEV_CMD)
                                        .test_id("landing-cli-text")
                                        .style(move || {
                                            let theme = state.theme();
                                            TypedStyle::new()
                                                .font_size(13.0)
                                                .font_family(theme.typography.code.family.css())
                                                .color(theme.text.primary)
                                        }),
                                ),
                        )
                        .child(
                            Node::new()
                                .test_id("landing-cli-copy")
                                .aria(
                                    AriaProps::new()
                                        .role(AriaRole::Button)
                                        .label("Copy cargo dev command"),
                                )
                                .style(move || {
                                    let theme = state.theme();
                                    let copied = state.is_code_copied("landing-cli");
                                    let copy_bg = if copied {
                                        theme.status.accent.subtle
                                    } else {
                                        theme.surface.subtle
                                    };
                                    let copy_border = if copied {
                                        theme.status.accent.border
                                    } else {
                                        theme.border.default
                                    };
                                    with_pressable_states(
                                        TypedStyle::new()
                                            .flex_shrink(0.0)
                                            .padding_xy(10.0, 4.0)
                                            .radius(6.0)
                                            .bg(copy_bg)
                                            .border(1.0, copy_border),
                                        &theme,
                                        copy_bg,
                                        false,
                                    )
                                })
                                .on_press(move |_| {
                                    let _ = state.copy_code("landing-cli", CLI_DEV_CMD);
                                })
                                .child(
                                    Text(move || {
                                        if state.is_code_copied("landing-cli") {
                                            "✓ Copied"
                                        } else {
                                            "Copy"
                                        }
                                    })
                                    .style(move || {
                                        let theme = state.theme();
                                        let copy_fg = if state.is_code_copied("landing-cli") {
                                            theme.status.accent.text
                                        } else {
                                            theme.text.secondary
                                        };
                                        TypedStyle::new()
                                            .font_size(11.0)
                                            .font_weight(600)
                                            .color(copy_fg)
                                    }),
                                ),
                        ),
                ),
        )
        .child(HeroInteractiveCard::new())
}
