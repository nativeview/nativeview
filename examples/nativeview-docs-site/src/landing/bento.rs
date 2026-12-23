//! Three concise factual pillars on `/`: Platform-native views, Opt-in OS modules, and
//! Multi-language SDKs, rendered as one hairline-divided 3-column grid.

use nativeview_docs::tokens::{layer_state, press_ms, surface};
use nativeview_docs::{DocsRoute, focusable_mod, navigate_to, use_docs_state};
use nativeview_style::TypedStyle;
use nativeview_tables::StylePatchExt;
use nativeview_tables::tables::{AriaRole, CursorKind};
use nativeview_ui::link_href_modifier;
use nativeview_view::{AnyView, AriaProps, Node, Text, View, component};

use crate::landing::{hairline_grid_frame, typo};

struct Pillar {
    id: &'static str,
    title: &'static str,
    body: &'static str,
    cta: &'static str,
    route: &'static str,
}

const PILLARS: [Pillar; 3] = [
    Pillar {
        id: "pillar-native-views",
        title: "Platform-native views",
        body: "Renders AppKit, UIKit, Compose, WinUI, GTK, Qt, Skia, and HTML from one declarative Rust component tree.",
        cta: "Explore platforms →",
        route: "/docs/hosts/overview",
    },
    Pillar {
        id: "pillar-modules",
        title: "Opt-in OS modules",
        body: "Add only the crates your app uses: camera, motion, charts, media picker, widgets, haptics, and secure storage.",
        cta: "Browse modules →",
        route: "/docs/modules",
    },
    Pillar {
        id: "pillar-sdks",
        title: "Multi-language SDKs",
        body: "Call the same UI primitives and host modules from Rust, Swift, Kotlin, TypeScript, Dart, or C++.",
        cta: "Explore SDKs →",
        route: "/docs/sdks",
    },
];

/// Three concise factual capability pillars on `/`.
#[component]
pub fn BentoArchitectureGrid() -> impl View {
    let state = use_docs_state();
    let config = state.config();

    let cells: Vec<AnyView> = PILLARS
        .into_iter()
        .map(|p| {
            let href = config.resolve_href(p.route);
            let target = DocsRoute::new(p.route);
            AnyView::new(
                Node::new()
                    .test_id(p.id)
                    .aria(AriaProps::new().role(AriaRole::Link).label(p.title))
                    .with(focusable_mod())
                    .with(link_href_modifier(href))
                    .style(move || {
                        let theme = state.theme();
                        let base = surface::elevated(&theme);
                        let hover = layer_state(&theme, theme.state.hover, base);
                        let active = layer_state(&theme, theme.state.active, base);
                        let focus = theme.border.focus;
                        TypedStyle::new()
                            .width_pct(100.0)
                            .min_width_px(0.0)
                            .flex_col()
                            .gap(8.0)
                            .padding(24.0)
                            .bg(base)
                            .cursor(CursorKind::Pointer)
                            .transition_colors()
                            .duration_ms(press_ms(&theme))
                            .ease_out()
                            .on_hover_with(|s| s.bg(hover))
                            .on_active_with(|s| s.bg(active))
                            .on_focus_visible_with(|s| s.outline(2.0, focus).outline_offset(-2.0))
                    })
                    .on_press(move |_| navigate_to(state, target.clone()))
                    .child(Text(p.title).style(move || {
                        let theme = state.theme();
                        typo::body(&theme)
                            .font_weight(600)
                            .color(theme.text.primary)
                    }))
                    .child(Text(p.body).style(move || {
                        let theme = state.theme();
                        typo::small(&theme).flex_grow(1.0)
                    }))
                    .child(Text(p.cta).style(move || {
                        let theme = state.theme();
                        typo::small(&theme)
                            .padding_top(6.0)
                            .font_weight(500)
                            .color(theme.text.link)
                    })),
            )
        })
        .collect();

    hairline_grid_frame(state, 3, 959, cells).test_id("landing-bento")
}
