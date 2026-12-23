//! Clean, human-first Hero section with live interactive Spring & Controls demo.

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_docs::tokens::{card_radius, control_radius};
use nativeview_docs::{DocsRoute, navigate_to, use_docs_state};
use nativeview_style::TypedStyle;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::tables::{AriaRole, FlexWrap};
use nativeview_tables::{RowPatch, StylePatchExt};
use nativeview_ui::{link_href_modifier, with_pressable_states};
use nativeview_view::{AnyView, AriaProps, Node, Text, View, component};

use crate::landing::hero_card::HeroInteractiveCard;
use crate::landing::{hard_nav_link_mod, resolve_example_app_href};

const CLI_DEV_CMD: &str = "cargo nv dev";
const CLI_COPY_KEY: &str = "landing-cli-cmd";

/// Split 2-column Hero on desktop, stacked on mobile (`< 960pt`).
#[component]
pub fn LandingHero() -> impl View {
    let state = use_docs_state();
    let config = state.config();

    let camera_href = config.resolve_href("/docs/modules/camera");
    let modules_href = config.resolve_href("/docs/modules");
    let shell_href = resolve_example_app_href(&config.base_path, "/examples/studio");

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
                        .child(Text("Real native views.\nOne Rust codebase.").style(move || {
                            TypedStyle::new()
                                .font_size(44.0)
                                .font_weight(600)
                                .letter_spacing(-1.0)
                                .line_height_ratio(1.08)
                                .color(state.theme().text.primary)
                                .at(
                                    MediaQuery::max_width(959),
                                    RowPatch::new().font_size(34.0),
                                )
                        })),
                )
                .child(
                    Text("Build apps with platform-native controls, GPU canvas, and opt-in OS modules from a single Rust UI tree across Apple, Android, Windows, Linux, and Web.")
                        .test_id("landing-hero-subtitle")
                        .style(move || {
                            TypedStyle::new()
                                .font_size(16.0)
                                .color(state.theme().text.secondary)
                                .line_height_ratio(1.6)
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
                                        .label("Explore Camera Guide"),
                                )
                                .with(link_href_modifier(camera_href))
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
                                    navigate_to(state, DocsRoute::new("/docs/modules/camera"));
                                })
                                .child(Text("Explore Camera Guide →").style(move || {
                                    TypedStyle::new()
                                        .font_size(14.0)
                                        .font_weight(600)
                                        .color(state.theme().text.on_accent)
                                })),
                        )
                        .child(
                            Node::new()
                                .test_id("landing-cta-modules")
                                .aria(
                                    AriaProps::new()
                                        .role(AriaRole::Link)
                                        .label("Browse Modules"),
                                )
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
                                .child(Text("Browse Modules").style(move || {
                                    TypedStyle::new()
                                        .font_size(14.0)
                                        .font_weight(600)
                                        .color(state.theme().text.primary)
                                })),
                        )
                        .child(
                            Node::new()
                                .test_id("landing-cta-studio")
                                .aria(
                                    AriaProps::new()
                                        .role(AriaRole::Link)
                                        .label("Open Native Shell Studio"),
                                )
                                .with(hard_nav_link_mod(shell_href))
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
                                .child(Text("Native Shell").style(move || {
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
                                    TypedStyle::new()
                                        .font_size(12.5)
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
                                            TypedStyle::new()
                                                .font_size(11.5)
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
