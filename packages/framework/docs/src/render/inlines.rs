//! Inline `nativeview-mdx` AST renderer (text, emphasis, strong, strikethrough, inline code,
//! links, images, components).

use nativeview_abi::{ColorRgba, FlexAlign};
use nativeview_mdx::Inline;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, Display, FlexWrap, FontStyle, OverflowWrap, TextDecoration};
use nativeview_ui::{link_href_modifier, use_theme, with_subtle_nav_states, Image, ImageFit};
use nativeview_view::{component, AnyView, AriaProps, Match, Node, OptProp, Prop, Text, View};
use nativeview_web_html::SemanticElement;

use crate::render::components::InlineComponentView;
use crate::render::{focusable_mod, html_hard_nav_mod, html_semantic};
use crate::route::DocsRoute;
use crate::state::{navigate_to_target, use_docs_state};

/// Flatten inline nodes to plain text (used for accessible labels and link hints).
pub fn inlines_plain_text(inlines: &[Inline]) -> String {
    let mut out = String::new();
    for inline in inlines {
        match inline {
            Inline::Text(s) | Inline::Code(s) => out.push_str(s),
            Inline::Strong(c) | Inline::Emphasis(c) | Inline::Strikethrough(c) => {
                out.push_str(&inlines_plain_text(c));
            }
            Inline::Link { text, .. } => out.push_str(&inlines_plain_text(text)),
            Inline::Image { alt, .. } => out.push_str(alt),
            Inline::Autolink { url, .. } => out.push_str(url),
            Inline::HardBreak => out.push(' '),
            Inline::InlineComponent(comp) => out.push_str(&comp.name),
        }
    }
    out
}

/// Renders a slice of [`Inline`] AST nodes as true inline rich text on Web (and wrapping row on native).
#[component]
pub fn InlinesView(
    inlines: Vec<Inline>,
    #[prop(default = 15)] font_size: Prop<u32>,
    #[prop(default = false)] bold: bool,
    #[prop(default)] color_override: Option<ColorRgba>,
    #[prop(default)] line_height: OptProp<f32>,
) -> impl View {
    let font_size = font_size.into_copy();
    let line_height = line_height.into_copy();
    let base_weight: u16 = if bold { 700 } else { 400 };

    let children: Vec<AnyView> = inlines
        .into_iter()
        .map(|inline| {
            AnyView::new(InlineNodeView::new(
                inline,
                move || font_size.get(),
                base_weight,
                color_override,
                false,
            ))
        })
        .collect();

    Node::new()
        .test_id("docs-inlines")
        .style(move || {
            let fs = font_size.get();
            let lh = line_height.get().unwrap_or(if fs >= 18 {
                1.25
            } else if fs <= 13 {
                1.45
            } else {
                1.65
            });
            TypedStyle::new()
                .display(Display::Block)
                .width_pct(100.0)
                .min_width_px(0.0)
                .flex_row()
                .align_items(FlexAlign::Center)
                .flex_wrap(FlexWrap::Wrap)
                .line_height_ratio(lh)
                .overflow_wrap(OverflowWrap::BreakWord)
        })
        .children(children)
}

#[component]
fn InlineNodeView(
    inline: Inline,
    font_size: Prop<u32>,
    base_weight: u16,
    color_override: Option<ColorRgba>,
    use_link_color: bool,
) -> impl View {
    let state = use_docs_state();
    let font_size = font_size.into_copy();

    let resolve_color = move || {
        if let Some(c) = color_override {
            c
        } else if use_link_color {
            use_theme().text.link
        } else {
            use_theme().text.primary
        }
    };

    match inline {
        Inline::Text(content) => AnyView::new(Text(content).style(move || {
            TypedStyle::new()
                .display(Display::Inline)
                .font_size(font_size.get() as f32)
                .font_weight(base_weight)
                .color(resolve_color())
        })),
        Inline::Strong(children) => {
            let child_views: Vec<AnyView> = children
                .into_iter()
                .map(|child| {
                    AnyView::new(InlineNodeView::new(
                        child,
                        move || font_size.get(),
                        700,
                        color_override,
                        use_link_color,
                    ))
                })
                .collect();
            AnyView::new(
                Node::new()
                    .with(html_semantic(SemanticElement::Strong))
                    .style(move || {
                        TypedStyle::new()
                            .display(Display::Inline)
                            .font_size(font_size.get() as f32)
                            .font_weight(700)
                            .color(resolve_color())
                    })
                    .children(child_views),
            )
        }
        Inline::Emphasis(children) => {
            let child_views: Vec<AnyView> = children
                .into_iter()
                .map(|child| {
                    AnyView::new(InlineNodeView::new(
                        child,
                        move || font_size.get(),
                        base_weight,
                        color_override,
                        use_link_color,
                    ))
                })
                .collect();
            AnyView::new(
                Node::new()
                    .with(html_semantic(SemanticElement::Em))
                    .style(move || {
                        TypedStyle::new()
                            .display(Display::Inline)
                            .font_size(font_size.get() as f32)
                            .font_weight(base_weight)
                            .font_style(FontStyle::Italic)
                            .color(resolve_color())
                    })
                    .children(child_views),
            )
        }
        Inline::Strikethrough(children) => {
            let child_views: Vec<AnyView> = children
                .into_iter()
                .map(|child| {
                    AnyView::new(InlineNodeView::new(
                        child,
                        move || font_size.get(),
                        base_weight,
                        None,
                        false,
                    ))
                })
                .collect();
            AnyView::new(
                Node::new()
                    .with(html_semantic(SemanticElement::Strike))
                    .style(move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .display(Display::Inline)
                            .font_size(font_size.get() as f32)
                            .font_weight(base_weight)
                            .text_decoration(TextDecoration::LINE_THROUGH)
                            .color(theme.text.secondary)
                    })
                    .children(child_views),
            )
        }
        Inline::Code(code) => AnyView::new(
            Text(code)
                .test_id("docs-inline-code")
                .aria(AriaProps::new().role(AriaRole::Code))
                .style(move || {
                    let theme = use_theme();
                    let code_size = font_size.get().saturating_sub(1).max(11) as f32;
                    let code_font = theme.typography.code.family.css();
                    TypedStyle::new()
                        .display(Display::Inline)
                        .font_size(code_size)
                        .font_family(code_font)
                        .color(theme.text.link)
                        .padding_xy(4.0, 1.0)
                        .radius(4.0)
                        .bg(theme.surface.subtle)
                        .border(1.0, theme.border.default)
                }),
        ),
        Inline::Link {
            text: link_children,
            url,
            title,
            ..
        } => {
            let label = inlines_plain_text(&link_children);
            let display = if label.is_empty() { url.clone() } else { label };
            let config = state.config();
            let internal_target = DocsRoute::parse_link_target(&url).map(|(route, anchor)| {
                let mapped = route.map(|r| config.docs_route_for_content(r.as_str()));
                (mapped, anchor)
            });
            let href = match &internal_target {
                Some((Some(route), Some(anchor))) => {
                    format!("{}#{anchor}", config.resolve_href(route.as_str()))
                }
                Some((Some(route), None)) => config.resolve_href(route.as_str()),
                Some((None, Some(anchor))) => format!("#{anchor}"),
                _ => url.clone(),
            };
            let tid = internal_target.as_ref().and_then(|(route, _)| {
                route.as_ref().map(|r| {
                    format!(
                        "docs-inline-link-{}",
                        crate::shell::route_test_id_slug(r.as_str())
                    )
                })
            });
            let is_hard_nav = internal_target.is_none();
            #[cfg(not(target_arch = "wasm32"))]
            let external_href = is_hard_nav.then(|| href.clone());
            let a11y_label = title.unwrap_or_else(|| display.clone());

            let child_view: AnyView = if !link_children.is_empty() {
                let views: Vec<AnyView> = link_children
                    .into_iter()
                    .map(|child| {
                        AnyView::new(InlineNodeView::new(
                            child,
                            move || font_size.get(),
                            500,
                            None,
                            true,
                        ))
                    })
                    .collect();
                AnyView::new(views)
            } else {
                AnyView::new(Text(display).style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .display(Display::Inline)
                        .font_size(font_size.get() as f32)
                        .font_weight(500)
                        .color(theme.text.link)
                }))
            };

            AnyView::new(
                Node::new()
                    .test_id(tid)
                    .aria(AriaProps::new().role(AriaRole::Link).label(a11y_label))
                    .with(focusable_mod())
                    .with(link_href_modifier(href))
                    .with(html_hard_nav_mod(is_hard_nav))
                    .style(move || {
                        let theme = use_theme();
                        with_subtle_nav_states(
                            TypedStyle::new()
                                .display(Display::Inline)
                                .font_size(font_size.get() as f32)
                                .font_weight(500)
                                .color(theme.text.link)
                                .radius(3.0)
                                .text_decoration(TextDecoration::UNDERLINE),
                            &theme,
                            false,
                        )
                    })
                    .on_press(move |_| {
                        if let Some((route, anchor)) = internal_target.clone() {
                            navigate_to_target(state, route, anchor);
                        } else {
                            #[cfg(not(target_arch = "wasm32"))]
                            if let Some(ref ext_url) = external_href {
                                nativeview_ui::open_external_url(ext_url);
                            }
                        }
                    })
                    .child(child_view),
            )
        }
        Inline::Autolink { url, .. } => {
            let internal_target = DocsRoute::parse_link_target(&url);
            let href = url.clone();
            let is_hard_nav = internal_target.is_none();
            #[cfg(not(target_arch = "wasm32"))]
            let external_href = is_hard_nav.then(|| href.clone());

            AnyView::new(
                Node::new()
                    .aria(AriaProps::new().role(AriaRole::Link))
                    .with(focusable_mod())
                    .with(link_href_modifier(href))
                    .with(html_hard_nav_mod(is_hard_nav))
                    .style(move || {
                        let theme = use_theme();
                        with_subtle_nav_states(
                            TypedStyle::new()
                                .display(Display::Inline)
                                .font_size(font_size.get() as f32)
                                .color(theme.text.link)
                                .radius(3.0)
                                .text_decoration(TextDecoration::UNDERLINE),
                            &theme,
                            false,
                        )
                    })
                    .on_press(move |_| {
                        if let Some((route, anchor)) = internal_target.clone() {
                            navigate_to_target(state, route, anchor);
                        } else {
                            #[cfg(not(target_arch = "wasm32"))]
                            if let Some(ref ext_url) = external_href {
                                nativeview_ui::open_external_url(ext_url);
                            }
                        }
                    })
                    .child(Text(url).style(move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .display(Display::Inline)
                            .font_size(font_size.get() as f32)
                            .color(theme.text.link)
                    })),
            )
        }
        Inline::Image { alt, url, title, .. } => {
            let label = if !alt.is_empty() {
                alt.clone()
            } else {
                title.unwrap_or_else(|| "Embedded image".to_string())
            };
            let base_path = state.with_untracked(|s| s.config.base_path.clone());
            let resolved = resolve_image_url(&base_path, &url);
            if let Some((dark_url, light_url)) = themed_docs_svg_variants(&resolved) {
                return AnyView::new(Match::new(
                    move || use_theme().is_dark(),
                    move |is_dark: &bool| {
                        let src = if *is_dark {
                            dark_url.clone()
                        } else {
                            light_url.clone()
                        };
                        Image::new(src)
                            .alt(alt.clone())
                            .fit(ImageFit::Contain)
                            .accessibility_label(label.clone())
                            .nv_style(move || {
                                let theme = use_theme();
                                Some(
                                    TypedStyle::new()
                                        .max_width_pct(100.0)
                                        .radius(10.0)
                                        .border(1.0, theme.border.default),
                                )
                            })
                    },
                ));
            }
            AnyView::new(
                Image::new(resolved)
                    .alt(alt)
                    .fit(ImageFit::Contain)
                    .accessibility_label(label)
                    .nv_style(move || {
                        let theme = use_theme();
                        Some(
                            TypedStyle::new()
                                .max_width_pct(100.0)
                                .radius(8.0)
                                .border(1.0, theme.border.default),
                        )
                    }),
            )
        }
        Inline::HardBreak => AnyView::new(
            Node::new()
                .with(html_semantic(SemanticElement::Br))
                .style(TypedStyle::new().width_pct(100.0).height_px(4.0)),
        ),
        Inline::InlineComponent(comp) => AnyView::new(InlineComponentView::new(comp)),
    }
}

fn resolve_image_url(base_path: &str, url: &str) -> String {
    let trimmed = url.trim();
    if trimmed.starts_with('/') && !trimmed.starts_with("//") && !base_path.is_empty() {
        let base = base_path.trim_end_matches('/');
        if !trimmed.starts_with(base) {
            return format!("{base}{trimmed}");
        }
    }
    trimmed.to_string()
}

fn themed_docs_svg_variants(url: &str) -> Option<(String, String)> {
    let (prefix, rest) = if let Some(idx) = url.find("/assets/docs/") {
        (&url[..idx + "/assets/docs/".len()], &url[idx + "/assets/docs/".len()..])
    } else {
        return None;
    };
    let stem = rest.strip_suffix(".svg")?;
    if stem.is_empty()
        || stem.contains('/')
        || stem == "logo"
        || stem == "favicon"
        || stem.ends_with("-dark")
        || stem.ends_with("-light")
    {
        return None;
    }
    Some((
        format!("{prefix}{stem}-dark.svg"),
        format!("{prefix}{stem}-light.svg"),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_themed_docs_svg_pairs() {
        assert_eq!(
            themed_docs_svg_variants("/assets/docs/module-camera.svg"),
            Some((
                "/assets/docs/module-camera-dark.svg".into(),
                "/assets/docs/module-camera-light.svg".into(),
            ))
        );
        assert_eq!(
            themed_docs_svg_variants("https://nativeview.org/assets/docs/module-gauge.svg"),
            Some((
                "https://nativeview.org/assets/docs/module-gauge-dark.svg".into(),
                "https://nativeview.org/assets/docs/module-gauge-light.svg".into(),
            ))
        );
        assert_eq!(themed_docs_svg_variants("/assets/docs/logo.svg"), None);
        assert_eq!(themed_docs_svg_variants("/assets/docs/hero-dark.svg"), None);
    }

    #[test]
    fn resolve_image_url_prefixes_root_relative_with_base_path() {
        assert_eq!(
            resolve_image_url("/nv", "/assets/docs/module-camera.svg"),
            "/nv/assets/docs/module-camera.svg"
        );
        assert_eq!(
            resolve_image_url("", "/assets/docs/module-camera.svg"),
            "/assets/docs/module-camera.svg"
        );
    }
}
