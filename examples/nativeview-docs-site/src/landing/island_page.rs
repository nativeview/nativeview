//! Full-bleed NV Island host pages for `/examples/studio` and `/examples/kitchen-sink`.
//!
//! Replaces the legacy iframe + hand-written HTML Portal Bar with a native NV page that mounts
//! the example app as a coordinated [`nativeview_island::Island`] inside the same document.

use std::collections::BTreeMap;
use std::sync::RwLock;

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_docs::tokens::{active_fill, control_radius, quiet_row};
use nativeview_docs::{DocsRoute, focusable_mod, navigate_to, use_docs_state};
use nativeview_island::{IslandTrigger, IslandValue, percent_decode, percent_encode};
use nativeview_reactive::Signal;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::AriaRole;
use nativeview_ui::{link_href_modifier, with_subtle_nav_states};
use nativeview_view::{AriaProps, Node, Text, View, component, table_value};

use crate::landing::typo;

static ISLAND_MODULE_SRCS: RwLock<BTreeMap<String, String>> = RwLock::new(BTreeMap::new());

/// Registers resolved content-hashed island module paths (relative to site root, e.g.
/// `studio -> examples/_islands/studio/<hash>/nativeview_web_shell.js`) shared by SSR and hydration.
pub fn set_island_module_srcs(entries: impl IntoIterator<Item = (String, String)>) {
    let mut map = ISLAND_MODULE_SRCS
        .write()
        .unwrap_or_else(|e| e.into_inner());
    map.clear();
    for (slug, rel) in entries {
        let trimmed = rel.trim_start_matches('/').to_string();
        if !slug.is_empty() && !trimmed.is_empty() {
            map.insert(slug, trimmed);
        }
    }
}

/// Encodes `entries` as a compact `slug=rel&...` query string (zero JSON) for the browser
/// hydration bootstrap script.
pub fn encode_island_srcs(entries: &BTreeMap<String, String>) -> String {
    let mut out = String::new();
    for (idx, (k, v)) in entries.iter().enumerate() {
        if idx > 0 {
            out.push('&');
        }
        percent_encode(k, &mut out);
        out.push('=');
        percent_encode(v, &mut out);
    }
    out
}

/// Decodes a `slug=rel&...` string emitted by [`encode_island_srcs`] and installs it.
pub fn parse_and_set_island_srcs(encoded: &str) {
    if encoded.trim().is_empty() {
        return;
    }
    let mut entries = Vec::new();
    for pair in encoded.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            let slug = percent_decode(k.trim());
            let rel = percent_decode(v.trim());
            if !slug.is_empty() && !rel.is_empty() {
                entries.push((slug, rel));
            }
        }
    }
    if !entries.is_empty() {
        set_island_module_srcs(entries);
    }
}

/// Resolves the browser module URL for `slug` under `base_path`, preferring the content hash
/// staged during `nativeview-docs-site build` (`examples/_islands/<slug>/<hash>/nativeview_web_shell.js`).
pub fn resolve_island_src(slug: &str, base_path: &str) -> String {
    let rel = match ISLAND_MODULE_SRCS
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .get(slug)
        .map(String::as_str)
    {
        Some(val) if val.contains('/') => val.to_string(),
        Some(hash) => format!("examples/_islands/{slug}/{hash}/nativeview_web_shell.js"),
        None => format!("examples/_islands/{slug}/nativeview_web_shell.js"),
    };
    let base_trimmed = base_path.trim_end_matches('/');
    if base_trimmed.is_empty() {
        format!("/{rel}")
    } else {
        format!("{base_trimmed}/{rel}")
    }
}

/// Extracts an optional `?demo=<slug>` query parameter from a browser location search string.
pub fn extract_demo_query_param(search: &str) -> Option<String> {
    for pair in search.trim().trim_start_matches('?').split('&') {
        let Some((k, v)) = pair.split_once('=') else {
            continue;
        };
        if k.trim() == "demo" {
            let decoded = percent_decode(v.trim());
            let slug = decoded.trim();
            if !slug.is_empty() {
                return Some(slug.to_string());
            }
        }
    }
    None
}

/// Builds the percent-encoded `IslandValue.config` string forwarding the docs site's active theme,
/// minimal embedded chrome for single-demo Kitchen Sink embeds (`?demo=<slug>`), and optional
/// `?demo=<slug>` deep link. Browsing `/examples/kitchen-sink` without `?demo=...` preserves full
/// Kitchen Sink v2 chrome (sidebar and Workbench).
pub fn build_island_config(slug: &str, is_dark: bool, demo: Option<&str>) -> String {
    let mut out = String::with_capacity(48);
    out.push_str("theme=");
    out.push_str(if is_dark { "dark" } else { "light" });
    let demo = demo.map(str::trim).filter(|s| !s.is_empty());
    if slug == "kitchen-sink" && demo.is_some() {
        out.push_str("&chrome=minimal");
    }
    if let Some(d) = demo {
        out.push_str("&demo=");
        percent_encode(d, &mut out);
    }
    out
}

fn browser_demo_query() -> Option<String> {
    #[cfg(all(target_arch = "wasm32", feature = "web"))]
    {
        web_sys::window()
            .and_then(|w| w.location().search().ok())
            .and_then(|s| extract_demo_query_param(&s))
    }
    #[cfg(not(all(target_arch = "wasm32", feature = "web")))]
    {
        None
    }
}

#[component]
pub fn ExampleIslandPage(slug: &'static str) -> impl View {
    let state = use_docs_state();
    let config = state.config();

    let generation = Signal::new(0u32);
    let suspended = Signal::new(false);
    let initial_demo = browser_demo_query();

    let title = match slug {
        "studio" => "Workspace",
        "kitchen-sink" => "Component gallery",
        other => other,
    };

    let src = resolve_island_src(slug, &config.base_path);
    let instance = format!("island-{slug}");

    let studio_active = slug == "studio";
    let kitchen_sink_active = slug == "kitchen-sink";
    let examples_href = config.resolve_href("/examples");
    let studio_href = config.resolve_href("/examples/studio");
    let kitchen_sink_href = config.resolve_href("/examples/kitchen-sink");

    let make_tab_style = move |active: bool| {
        move || {
            let theme = state.theme();
            quiet_row(&theme)
                .padding_xy(10.0, 5.0)
                .radius(control_radius(&theme))
                .font_size(13.0 * theme.text_scale)
                .font_weight(if active { 600 } else { 500 })
                .bg(if active {
                    active_fill(&theme)
                } else {
                    ColorRgba::TRANSPARENT
                })
                .color(if active {
                    theme.text.primary
                } else {
                    theme.text.secondary
                })
        }
    };

    let make_btn_style = move || {
        let theme = state.theme();
        with_subtle_nav_states(
            TypedStyle::new()
                .padding_xy(10.0, 5.0)
                .radius(control_radius(&theme))
                .font_size(13.0 * theme.text_scale)
                .font_weight(500)
                .bg(theme.surface.sunken)
                .color(theme.text.primary)
                .border(1.0, theme.border.default),
            &theme,
            false,
        )
    };

    let island_mod = table_value::<IslandValue, _>(move || IslandValue {
        app: slug.to_string(),
        src: src.clone(),
        instance: instance.clone(),
        config: build_island_config(slug, state.theme().is_dark(), initial_demo.as_deref()),
        trigger: IslandTrigger::Load,
        generation: generation.get(),
        suspended: suspended.get(),
    });

    Node::new()
        .test_id("example-island-page")
        .style(move || {
            let theme = state.theme();
            TypedStyle::new()
                .width_pct(100.0)
                .flex_col()
                .flex_grow(1.0)
                .bg(theme.surface.canvas)
                .color(theme.text.primary)
        })
        .child(
            Node::new()
                .test_id("island-toolbar")
                .aria(
                    AriaProps::new()
                        .role(AriaRole::Group)
                        .label("Example application controls"),
                )
                .style(move || {
                    let theme = state.theme();
                    TypedStyle::new()
                        .width_pct(100.0)
                        .flex_row()
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::SpaceBetween)
                        .padding_xy(14.0, 6.0)
                        .gap(10.0)
                        .bg(theme.surface.base)
                        .border(1.0, theme.border.subtle)
                })
                .child(
                    Node::new()
                        .style(
                            TypedStyle::new()
                                .flex_row()
                                .align_items(FlexAlign::Center)
                                .gap(10.0),
                        )
                        .child(
                            Node::new()
                                .test_id("portal-back-examples")
                                .aria(AriaProps::new().role(AriaRole::Link))
                                .with(focusable_mod())
                                .with(link_href_modifier(examples_href))
                                .style(make_btn_style)
                                .on_press(move |_| navigate_to(state, DocsRoute::new("/examples")))
                                .child(Text("← Examples")),
                        )
                        .child(Text(title).style(move || {
                            let theme = state.theme();
                            typo::small(&theme)
                                .font_weight(600)
                                .color(theme.text.primary)
                        })),
                )
                .child(
                    Node::new()
                        .style(
                            TypedStyle::new()
                                .flex_row()
                                .align_items(FlexAlign::Center)
                                .gap(8.0),
                        )
                        .child(
                            Node::new()
                                .test_id("portal-switch-studio")
                                .aria(AriaProps::new().role(AriaRole::Link))
                                .with(focusable_mod())
                                .with(link_href_modifier(studio_href))
                                .style(make_tab_style(studio_active))
                                .on_press(move |_| {
                                    navigate_to(state, DocsRoute::new("/examples/studio"));
                                })
                                .child(Text("Workspace")),
                        )
                        .child(
                            Node::new()
                                .test_id("portal-switch-kitchen-sink")
                                .aria(AriaProps::new().role(AriaRole::Link))
                                .with(focusable_mod())
                                .with(link_href_modifier(kitchen_sink_href))
                                .style(make_tab_style(kitchen_sink_active))
                                .on_press(move |_| {
                                    navigate_to(state, DocsRoute::new("/examples/kitchen-sink"));
                                })
                                .child(Text("Component gallery")),
                        )
                        .child(
                            Node::new()
                                .test_id("portal-suspend-btn")
                                .aria(AriaProps::new().role(AriaRole::Button).label(move || {
                                    Some(if suspended.get() {
                                        "Resume example".to_owned()
                                    } else {
                                        "Suspend example".to_owned()
                                    })
                                }))
                                .with(focusable_mod())
                                .style(make_btn_style)
                                .on_press(move |_| suspended.update(|s| *s = !*s))
                                .child(Text(move || {
                                    if suspended.get() { "Resume" } else { "Suspend" }
                                })),
                        )
                        .child(
                            Node::new()
                                .test_id("portal-reset-btn")
                                .aria(
                                    AriaProps::new()
                                        .role(AriaRole::Button)
                                        .label("Reset example"),
                                )
                                .with(focusable_mod())
                                .style(make_btn_style)
                                .on_press(move |_| {
                                    generation.update(|g| *g = g.wrapping_add(1));
                                })
                                .child(Text("Reset")),
                        ),
                ),
        )
        .child(
            Node::new()
                .test_id("example-island-host")
                .with(island_mod)
                .style(move || {
                    TypedStyle::new()
                        .width_pct(100.0)
                        .flex_grow(1.0)
                        .min_height_px(640.0)
                        .bg(state.theme().surface.canvas)
                }),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_island_config_with_theme_chrome_and_demo() {
        assert_eq!(
            build_island_config("kitchen-sink", true, None),
            "theme=dark"
        );
        assert_eq!(
            build_island_config("kitchen-sink", false, Some("  ")),
            "theme=light"
        );
        assert_eq!(
            build_island_config("kitchen-sink", false, Some("forms")),
            "theme=light&chrome=minimal&demo=forms"
        );
        assert_eq!(
            build_island_config("studio", true, Some("canvas")),
            "theme=dark&demo=canvas"
        );
        assert_eq!(
            build_island_config("studio", false, Some("  ")),
            "theme=light"
        );
    }

    #[test]
    fn extracts_demo_query_param() {
        assert_eq!(
            extract_demo_query_param("?demo=forms&theme=light").as_deref(),
            Some("forms")
        );
        assert_eq!(
            extract_demo_query_param("?foo=1&demo=motion%2Dlab").as_deref(),
            Some("motion-lab")
        );
        assert_eq!(extract_demo_query_param("?theme=dark"), None);
        assert_eq!(extract_demo_query_param("?demo="), None);
    }

    #[test]
    fn resolves_full_relative_hashed_paths_and_legacy_hash_dirs() {
        set_island_module_srcs([
            (
                "studio".to_owned(),
                "examples/_islands/studio/dist/nativeview_web_shell.a1b2c3d4e5f6.js".to_owned(),
            ),
            ("kitchen-sink".to_owned(), "legacy99".to_owned()),
        ]);

        assert_eq!(
            resolve_island_src("studio", ""),
            "/examples/_islands/studio/dist/nativeview_web_shell.a1b2c3d4e5f6.js"
        );
        assert_eq!(
            resolve_island_src("studio", "/"),
            "/examples/_islands/studio/dist/nativeview_web_shell.a1b2c3d4e5f6.js"
        );
        assert_eq!(
            resolve_island_src("studio", "/nv"),
            "/nv/examples/_islands/studio/dist/nativeview_web_shell.a1b2c3d4e5f6.js"
        );
        assert_eq!(
            resolve_island_src("kitchen-sink", ""),
            "/examples/_islands/kitchen-sink/legacy99/nativeview_web_shell.js"
        );
        assert_eq!(
            resolve_island_src("kitchen-sink", "/nv/"),
            "/nv/examples/_islands/kitchen-sink/legacy99/nativeview_web_shell.js"
        );
        assert_eq!(
            resolve_island_src("unregistered", ""),
            "/examples/_islands/unregistered/nativeview_web_shell.js"
        );

        // Round-trip through encode/parse preserves the full hashed filename.
        let mut map = BTreeMap::new();
        map.insert(
            "studio".to_owned(),
            "examples/_islands/studio/dist/nativeview_web_shell.a1b2c3d4e5f6.js".to_owned(),
        );
        let encoded = encode_island_srcs(&map);
        set_island_module_srcs(std::iter::empty());
        parse_and_set_island_srcs(&encoded);
        assert_eq!(
            resolve_island_src("studio", ""),
            "/examples/_islands/studio/dist/nativeview_web_shell.a1b2c3d4e5f6.js"
        );
        set_island_module_srcs(std::iter::empty());
    }
}
