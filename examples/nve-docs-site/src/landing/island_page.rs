//! Full-bleed NVE Island host pages for `/examples/studio` and `/examples/kitchen-sink`.
//!
//! Replaces the legacy iframe + hand-written HTML Portal Bar with a native NVE page that mounts
//! the example app as a coordinated [`nve_island::Island`] inside the same document.

use nve_dioxus::prelude::*;
use nve_docs::{DocsRoute, navigate_to, use_docs_state};
use nve_island::{IslandProps, IslandTrigger};

#[component]
pub fn ExampleIslandPage(slug: &'static str) -> Element {
    let state = use_docs_state();
    let snap = state.read();
    let theme = snap.theme();
    let base_path = snap.config.base_path.clone();
    drop(snap);

    let mut generation = use_signal(|| 0u32);
    let mut suspended = use_signal(|| false);

    let title = match slug {
        "studio" => "Aether Workspace + NVE Studio",
        "kitchen-sink" => "NVE Kitchen Sink Gallery",
        other => other,
    };

    let base_trimmed = base_path.trim_end_matches('/');
    let src = if base_trimmed.is_empty() {
        format!("/examples/_islands/{slug}/nve_web_shell.js")
    } else {
        format!("{base_trimmed}/examples/_islands/{slug}/nve_web_shell.js")
    };
    let instance = format!("island-{slug}");
    let island_props = IslandProps {
        app: slug.to_string(),
        src,
        instance,
        config: String::new(),
        trigger: IslandTrigger::Load,
        generation: generation(),
        suspended: suspended(),
    };

    let studio_active = slug == "studio";
    let kitchen_sink_active = slug == "kitchen-sink";

    let tab_style = |active: bool| {
        let mut s = TypedStyle::new()
            .padding_xy(10.0, 5.0)
            .radius(6.0)
            .font_size(12.0)
            .font_weight(500);
        if active {
            s = s
                .bg(theme.status.accent.subtle)
                .color(theme.status.accent.text)
                .border(1.0, theme.status.accent.border);
        } else {
            s = s
                .bg(theme.surface.sunken)
                .color(theme.text.secondary)
                .border(1.0, theme.border.default);
        }
        s
    };

    let btn_style = TypedStyle::new()
        .padding_xy(10.0, 5.0)
        .radius(6.0)
        .font_size(12.0)
        .font_weight(500)
        .bg(theme.surface.sunken)
        .color(theme.text.primary)
        .border(1.0, theme.border.default);

    let pause_label = if suspended() { "Resume" } else { "Suspend" };

    rsx! {
        view {
            test_id: "example-island-page",
            nve_style: TypedStyle::new()
                .width_pct(100.0)
                .flex_col()
                .flex_grow(1.0)
                .bg(theme.surface.canvas)
                .color(theme.text.primary),

            // Native NVE toolbar (replaces the legacy HTML Portal Bar)
            view {
                test_id: "island-toolbar",
                nve_style: TypedStyle::new()
                    .width_pct(100.0)
                    .flex_row()
                    .align_items(FlexAlign::Center)
                    .justify_content(FlexJustify::SpaceBetween)
                    .padding_xy(16.0, 10.0)
                    .gap(12.0)
                    .bg(theme.surface.base)
                    .border(1.0, theme.border.default),

                view {
                    nve_style: TypedStyle::new()
                        .flex_row()
                        .align_items(FlexAlign::Center)
                        .gap(10.0),

                    view {
                        test_id: "portal-back-examples",
                        nve_style: btn_style.clone(),
                        onclick: move |_| {
                            navigate_to(state, DocsRoute::new("/examples"));
                        },
                        text { "← Examples" }
                    }

                    text {
                        nve_style: TypedStyle::new()
                            .font_size(13.0)
                            .font_weight(600)
                            .color(theme.text.primary),
                        "{title}"
                    }
                }

                view {
                    nve_style: TypedStyle::new()
                        .flex_row()
                        .align_items(FlexAlign::Center)
                        .gap(8.0),

                    view {
                        test_id: "portal-switch-studio",
                        nve_style: tab_style(studio_active),
                        onclick: move |_| {
                            navigate_to(state, DocsRoute::new("/examples/studio"));
                        },
                        text { "Studio" }
                    }

                    view {
                        test_id: "portal-switch-kitchen-sink",
                        nve_style: tab_style(kitchen_sink_active),
                        onclick: move |_| {
                            navigate_to(state, DocsRoute::new("/examples/kitchen-sink"));
                        },
                        text { "Kitchen Sink" }
                    }

                    view {
                        test_id: "portal-suspend-btn",
                        nve_style: btn_style.clone(),
                        onclick: move |_| {
                            let next = !suspended();
                            suspended.set(next);
                        },
                        text { "{pause_label}" }
                    }

                    view {
                        test_id: "portal-reset-btn",
                        nve_style: btn_style,
                        onclick: move |_| {
                            generation.set(generation().wrapping_add(1));
                        },
                        text { "Reset" }
                    }
                }
            }

            // Coordinated NVE Island mount container (zero store children; owned by IslandWebSystem)
            view {
                test_id: "example-island-host",
                nve_style: TypedStyle::new()
                    .width_pct(100.0)
                    .flex_grow(1.0)
                    .min_height_px(640.0)
                    .bg(theme.surface.canvas),
                nve_table: table_attr_fn(move |tx, node| {
                    island_props.write_to(tx, node);
                }),
            }
        }
    }
}
