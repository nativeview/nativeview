//! Clean, human-first Hero section with live interactive Spring & Controls demo.

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_docs::tokens::{card_radius, control_radius};
use nativeview_docs::{DocsRoute, focusable_mod, navigate_to, use_docs_state};
use nativeview_style::TypedStyle;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::tables::{AriaRole, FlexWrap};
use nativeview_tables::{RowPatch, StylePatchExt};
use nativeview_ui::{link_href_modifier, with_pressable_states};
use nativeview_view::{AnyView, AriaProps, Node, Text, View, component};

use crate::landing::hero_card::HeroInteractiveCard;
use crate::landing::typo;

const CLI_DEV_CMD: &str = "cargo nv dev";
const CLI_COPY_KEY: &str = "landing-cli-cmd";

/// Split 2-column Hero on desktop, stacked on mobile (`< 960pt`).
#[component]
pub fn LandingHero() -> impl View {
    let state = use_docs_state();
    let config = state.config();

    let quickstart_href = config.resolve_href("/docs/getting-started/quickstart");
    let modules_href = config.resolve_href("/docs/modules");
    let demos_href = config.resolve_href("/demos");

    let hero_style = TypedStyle::new()
        .width_pct(100.0)
        .max_width_px(1180.0)
        .flex_row()
        .align_items(FlexAlign::Center)
        .justify_content(FlexJustify::SpaceBetween)
        .gap(40.0)
        .padding_y(48.0)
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

    let copied = move || {
        state
            .signals
            .copied_code_key()
            .with(|k| k.as_deref() == Some(CLI_COPY_KEY))
    };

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
                        .max_width_px(540.0)
                        .flex_col()
                        .gap(18.0),
                )
                .child(
                    Node::new()
                        .test_id("landing-hero-h1")
                        .aria(AriaProps::new().role(AriaRole::Heading).level(1))
                        .style(TypedStyle::new().width_pct(100.0).flex_col())
                        .child(
                            Text("Real native views.\nOne Rust codebase.")
                                .style(move || typo::h1(&state.theme())),
                        ),
                )
                .child(
                    Text("Build apps with platform-native controls, GPU canvas, and opt-in OS modules from a single Rust UI tree across Apple, Android, Windows, Linux, and Web.")
                        .test_id("landing-hero-subtitle")
                        .style(move || typo::body(&state.theme())),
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
                                        .label("Get started"),
                                )
                                .with(focusable_mod())
                                .with(link_href_modifier(quickstart_href))
                                .style(move || {
                                    let theme = state.theme();
                                    let fill = theme.status.accent.solid;
                                    with_pressable_states(
                                        TypedStyle::new()
                                            .flex_shrink(0.0)
                                            .justify_content(FlexJustify::Center)
                                            .align_items(FlexAlign::Center)
                                            .padding_xy(16.0, 10.0)
                                            .radius(control_radius(&theme))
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
                                .child(Text("Get started →").style(move || {
                                    let theme = state.theme();
                                    typo::small(&theme)
                                        .font_weight(600)
                                        .color(theme.text.on_accent)
                                })),
                        )
                        .child(
                            Node::new()
                                .test_id("landing-cta-modules")
                                .aria(
                                    AriaProps::new()
                                        .role(AriaRole::Link)
                                        .label("Browse modules"),
                                )
                                .with(focusable_mod())
                                .with(link_href_modifier(modules_href))
                                .style(move || {
                                    let theme = state.theme();
                                    with_pressable_states(
                                        TypedStyle::new()
                                            .flex_shrink(0.0)
                                            .justify_content(FlexJustify::Center)
                                            .align_items(FlexAlign::Center)
                                            .padding_xy(16.0, 10.0)
                                            .radius(control_radius(&theme))
                                            .bg(theme.surface.base)
                                            .border(1.0, theme.border.default),
                                        &theme,
                                        theme.surface.base,
                                        false,
                                    )
                                })
                                .on_press(move |_| {
                                    navigate_to(state, DocsRoute::new("/docs/modules"));
                                })
                                .child(Text("Browse modules").style(move || {
                                    let theme = state.theme();
                                    typo::small(&theme)
                                        .font_weight(600)
                                        .color(theme.text.primary)
                                })),
                        )
                        .child(
                            Node::new()
                                .test_id("landing-cta-demos")
                                .aria(
                                    AriaProps::new()
                                        .role(AriaRole::Link)
                                        .label("Explore demos"),
                                )
                                .with(focusable_mod())
                                .with(link_href_modifier(demos_href))
                                .style(move || {
                                    let theme = state.theme();
                                    with_pressable_states(
                                        TypedStyle::new()
                                            .flex_shrink(0.0)
                                            .justify_content(FlexJustify::Center)
                                            .align_items(FlexAlign::Center)
                                            .padding_xy(14.0, 10.0)
                                            .radius(control_radius(&theme))
                                            .bg(ColorRgba::TRANSPARENT)
                                            .border(1.0, theme.border.default),
                                        &theme,
                                        theme.surface.canvas,
                                        false,
                                    )
                                })
                                .on_press(move |_| {
                                    navigate_to(state, DocsRoute::new("/demos"));
                                })
                                .child(Text("Explore demos").style(move || {
                                    let theme = state.theme();
                                    typo::small(&theme).font_weight(500)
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
                                .max_width_px(320.0)
                                .flex_row()
                                .align_items(FlexAlign::Center)
                                .justify_content(FlexJustify::SpaceBetween)
                                .gap(10.0)
                                .padding_xy(12.0, 8.0)
                                .radius(card_radius(&theme))
                                .bg(theme.surface.sunken)
                                .border(1.0, theme.border.default)
                        })
                        .child(
                            Text(format!("$ {CLI_DEV_CMD}"))
                                .test_id("landing-cli-text")
                                .style(move || {
                                    let theme = state.theme();
                                    typo::small(&theme)
                                        .font_family(theme.typography.code.family.css())
                                        .color(theme.text.primary)
                                }),
                        )
                        .child(AnyView::new(
                            Node::new()
                                .test_id("landing-cli-copy")
                                .aria(
                                    AriaProps::new()
                                        .role(AriaRole::Button)
                                        .label("Copy CLI command"),
                                )
                                .with(focusable_mod())
                                .style(move || {
                                    let theme = state.theme();
                                    with_pressable_states(
                                        TypedStyle::new()
                                            .padding_xy(8.0, 3.0)
                                            .radius(control_radius(&theme))
                                            .bg(theme.surface.base)
                                            .border(1.0, theme.border.default),
                                        &theme,
                                        theme.surface.base,
                                        false,
                                    )
                                })
                                .on_press(move |_| {
                                    state.copy_code(CLI_COPY_KEY, CLI_DEV_CMD);
                                })
                                .child(
                                    Text(move || if copied() { "✓ Copied" } else { "Copy" }).style(
                                        move || {
                                            let theme = state.theme();
                                            typo::small(&theme)
                                                .font_weight(600)
                                                .color(if copied() {
                                                    theme.text.link
                                                } else {
                                                    theme.text.secondary
                                                })
                                        },
                                    ),
                                ),
                        )),
                ),
        )
        .child(HeroInteractiveCard::new())
}
