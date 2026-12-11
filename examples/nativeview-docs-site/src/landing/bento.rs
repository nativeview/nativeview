//! Three concise factual pillars on `/`: Native Controls & Layout, Opt-In OS Modules, and
//! Multi-Language SDKs.

use nativeview_abi::FlexAlign;
use nativeview_docs::{DocsRoute, navigate_to, use_docs_state};
use nativeview_style::TypedStyle;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::tables::AriaRole;
use nativeview_tables::{RowPatch, StylePatchExt};
use nativeview_ui::{link_href_modifier, with_pressable_states};
use nativeview_view::{AnyView, AriaProps, Node, Text, View, component};

struct Pillar {
    id: &'static str,
    eyebrow: &'static str,
    title: &'static str,
    body: &'static str,
    cta: &'static str,
    route: &'static str,
}

const PILLARS: [Pillar; 3] = [
    Pillar {
        id: "pillar-native-views",
        eyebrow: "01 · UI & Layout",
        title: "Platform-native views",
        body: "Renders AppKit, UIKit, Compose, WinUI, GTK, Qt, Skia, and HTML from one declarative Rust component tree.",
        cta: "Read architecture →",
        route: "/docs/architecture/scene-abi",
    },
    Pillar {
        id: "pillar-modules",
        eyebrow: "02 · Capability Crates",
        title: "Opt-in OS modules",
        body: "Add only the crates your app uses: camera, motion, charts, media picker, widgets, haptics, and secure storage.",
        cta: "Browse modules →",
        route: "/docs/modules",
    },
    Pillar {
        id: "pillar-sdks",
        eyebrow: "03 · Polyglot Bindings",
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

    let cards: Vec<AnyView> = PILLARS
        .into_iter()
        .map(|p| {
            let href = config.resolve_href(p.route);
            let target = DocsRoute::new(p.route);
            AnyView::new(
                Node::new()
                    .test_id(p.id)
                    .aria(AriaProps::new().role(AriaRole::Link).label(p.title))
                    .with(link_href_modifier(href))
                    .style(move || {
                        let theme = state.theme();
                        with_pressable_states(
                            TypedStyle::new()
                                .flex_grow(1.0)
                                .flex_shrink(1.0)
                                .min_width_px(0.0)
                                .flex_col()
                                .gap(10.0)
                                .padding(20.0)
                                .radius(12.0)
                                .bg(theme.surface.base)
                                .border(1.0, theme.border.default),
                            &theme,
                            theme.surface.base,
                            false,
                        )
                    })
                    .on_press(move |_| navigate_to(state, target.clone()))
                    .child(Text(p.eyebrow).style(move || {
                        let theme = state.theme();
                        TypedStyle::new()
                            .font_size(11.5)
                            .font_weight(600)
                            .font_family(theme.typography.code.family.css())
                            .color(theme.text.tertiary)
                    }))
                    .child(Text(p.title).style(move || {
                        TypedStyle::new()
                            .font_size(17.0)
                            .font_weight(650)
                            .color(state.theme().text.primary)
                    }))
                    .child(Text(p.body).style(move || {
                        TypedStyle::new()
                            .flex_grow(1.0)
                            .font_size(13.5)
                            .line_height_ratio(1.55)
                            .color(state.theme().text.secondary)
                    }))
                    .child(Text(p.cta).style(move || {
                        TypedStyle::new()
                            .padding_top(4.0)
                            .font_size(13.0)
                            .font_weight(600)
                            .color(state.theme().text.link)
                    })),
            )
        })
        .collect();

    Node::new()
        .test_id("landing-bento")
        .style(
            TypedStyle::new()
                .width_pct(100.0)
                .flex_row()
                .align_items(FlexAlign::Stretch)
                .gap(16.0)
                .at(MediaQuery::max_width(959), RowPatch::new().flex_col()),
        )
        .children(cards)
}
