//! Inline `nativeview-mdx` AST renderer (text, emphasis, strong, strikethrough, inline code,
//! links, images, math, components).

use nativeview_abi::{ColorRgba, FlexAlign};
use nativeview_mdx::Inline;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{
    AriaRole, Display, FlexWrap, FontStyle, OverflowWrap, TextDecoration,
};
use nativeview_ui::{link_href_modifier, use_theme, with_subtle_nav_states, Image, ImageFit};
use nativeview_view::{
    component, use_style_env, use_theme_values, AnyView, AriaProps, IntoProp, Match, Node, OptProp,
    Prop, Text, View,
};
use nativeview_web_html::SemanticElement;

use crate::components::InlineComponentView;
use crate::host::{try_use_markdown_host_context, ResolvedMarkdownImage, ResolvedMarkdownLink};
use crate::html::{data_slot_mod, focusable_mod, html_hard_nav_mod, html_semantic};
use crate::math::InlineMathView;
use crate::recipes::{
    resolve_prose_slots, try_use_markdown_recipe_theme, try_use_prose_slot_overrides,
};
use crate::view::{dispatch_markdown_link, dispatch_markdown_link_context};

/// Flatten inline nodes to plain text (used for accessible labels and link hints).
#[must_use]
pub fn inlines_plain_text(inlines: &[Inline]) -> String {
    let mut out = String::new();
    for inline in inlines {
        match inline {
            Inline::Text(s) | Inline::Code(s) | Inline::Math(s) => out.push_str(s),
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

/// Default styled inline code chip shared by standalone rendering and host fallback branches
/// (such as `nativeview-docs` when an inline code token does not match an API symbol).
#[component]
pub fn DefaultInlineCodeView(
    /// Monospace inline code text.
    code: String,
    /// Inherited prose font size in points.
    font_size: Prop<u32>,
    /// Whether the inline code sits inside a link and should adopt link foreground color.
    #[prop(default = false)]
    use_link_color: bool,
) -> impl View {
    let font_size = font_size.into_copy();
    let recipe_theme = try_use_markdown_recipe_theme();
    let slot_overrides = try_use_prose_slot_overrides();

    Text(code)
        .test_id("docs-inline-code")
        .data_slot("md-inline-code")
        .aria(AriaProps::new().role(AriaRole::Code))
        .class(move || resolve_prose_slots(recipe_theme, slot_overrides.as_ref()).inline_code)
        .style(move || {
            let theme = use_theme();
            let code_size = font_size.get().saturating_sub(1).max(11) as f32;
            let code_font = theme.typography.code.family.css();
            let fg = if use_link_color {
                theme.text.link
            } else {
                theme.text.primary
            };
            TypedStyle::new()
                .display(Display::Inline)
                .font_size(code_size)
                .font_family(code_font)
                .color(fg)
        })
}

/// Renders a slice of [`Inline`] AST nodes as true inline rich text on Web (and wrapping row on
/// native).
#[component]
pub fn InlinesView(
    /// Ordered inline AST nodes.
    inlines: Vec<Inline>,
    /// Base font size in points.
    #[prop(default = 15)]
    font_size: Prop<u32>,
    /// Whether text defaults to bold weight (`700`).
    #[prop(default = false)]
    bold: bool,
    /// Optional explicit foreground color override.
    #[prop(default)]
    color_override: Option<ColorRgba>,
    /// Optional explicit line-height ratio.
    #[prop(default)]
    line_height: OptProp<f32>,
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
    let host = try_use_markdown_host_context();
    let recipe_theme = try_use_markdown_recipe_theme();
    let slot_overrides = try_use_prose_slot_overrides();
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
        Inline::Code(code) => {
            if !use_link_color
                && let Some(custom) = host
                    .as_ref()
                    .and_then(|h| h.render_inline_code(&code, (move || font_size.get()).into_prop()))
            {
                return custom;
            }
            AnyView::new(
                DefaultInlineCodeView::new(code, move || font_size.get())
                    .use_link_color(use_link_color),
            )
        }
        Inline::Link {
            text: link_children,
            url,
            title,
            ..
        } => {
            let label = inlines_plain_text(&link_children);
            let display = if label.is_empty() { url.clone() } else { label };
            let resolved = host
                .as_ref()
                .map(|h| h.resolve_link(&url))
                .unwrap_or_else(|| ResolvedMarkdownLink::external(url.clone()));
            let raw_href = url;
            let press_href = resolved.href.clone();
            let ctx_href = resolved.href.clone();
            let a11y_label = title.unwrap_or_else(|| display.clone());
            let ctx_label = a11y_label.clone();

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
                    .test_id(resolved.test_id)
                    .data_slot("md-link")
                    .aria(AriaProps::new().role(AriaRole::Link).label(a11y_label))
                    .with(focusable_mod())
                    .with(link_href_modifier(resolved.href))
                    .with(html_hard_nav_mod(resolved.is_hard_nav))
                    .class(move || resolve_prose_slots(recipe_theme, slot_overrides.as_ref()).link)
                    .style(move || {
                        let theme = use_theme();
                        with_subtle_nav_states(
                            TypedStyle::new()
                                .display(Display::Inline)
                                .font_size(font_size.get() as f32)
                                .font_weight(500)
                                .color(theme.text.link),
                            &theme,
                            false,
                        )
                    })
                    .on_press(move |_| {
                        dispatch_markdown_link(host.as_ref(), &raw_href, &press_href);
                    })
                    .on_context_menu(move |cx| {
                        dispatch_markdown_link_context(
                            &ctx_href,
                            &ctx_label,
                            cx.event().x(),
                            cx.event().y(),
                        );
                    })
                    .child(child_view),
            )
        }
        Inline::Autolink { url, .. } => {
            let resolved = host
                .as_ref()
                .map(|h| h.resolve_link(&url))
                .unwrap_or_else(|| ResolvedMarkdownLink::external(url.clone()));
            let raw_href = url.clone();
            let press_href = resolved.href.clone();
            let ctx_href = resolved.href.clone();
            let ctx_label = url.clone();

            AnyView::new(
                Node::new()
                    .data_slot("md-link")
                    .aria(AriaProps::new().role(AriaRole::Link))
                    .with(focusable_mod())
                    .with(link_href_modifier(resolved.href))
                    .with(html_hard_nav_mod(resolved.is_hard_nav))
                    .class(move || resolve_prose_slots(recipe_theme, slot_overrides.as_ref()).link)
                    .style(move || {
                        let theme = use_theme();
                        with_subtle_nav_states(
                            TypedStyle::new()
                                .display(Display::Inline)
                                .font_size(font_size.get() as f32)
                                .color(theme.text.link),
                            &theme,
                            false,
                        )
                    })
                    .on_press(move |_| {
                        dispatch_markdown_link(host.as_ref(), &raw_href, &press_href);
                    })
                    .on_context_menu(move |cx| {
                        dispatch_markdown_link_context(
                            &ctx_href,
                            &ctx_label,
                            cx.event().x(),
                            cx.event().y(),
                        );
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
        Inline::Image {
            alt, url, title, ..
        } => {
            let label = if !alt.is_empty() {
                alt.clone()
            } else {
                title.unwrap_or_else(|| "Embedded image".to_string())
            };
            let resolved = host
                .as_ref()
                .map(|h| h.resolve_image(&url))
                .unwrap_or_else(|| ResolvedMarkdownImage::single(url.trim().to_owned()));
            if let Some((dark_url, light_url)) = resolved.themed_pair {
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
                            .with(data_slot_mod("md-image"))
                            .nv_style(TypedStyle::new().max_width_pct(100.0))
                    },
                ));
            }
            AnyView::new(
                Image::new(resolved.url)
                    .alt(alt)
                    .fit(ImageFit::Contain)
                    .accessibility_label(label)
                    .with(data_slot_mod("md-image"))
                    .nv_style(move || {
                        let spec = resolve_prose_slots(recipe_theme, slot_overrides.as_ref()).image;
                        let tv = use_theme_values();
                        let env = use_style_env();
                        Some(spec.resolve(&tv, &env))
                    }),
            )
        }
        Inline::HardBreak => AnyView::new(
            Node::new()
                .with(html_semantic(SemanticElement::Br))
                .style(TypedStyle::new().width_pct(100.0).height_px(4.0)),
        ),
        Inline::Math(latex) => AnyView::new(InlineMathView::new(
            latex,
            move || font_size.get(),
            color_override,
            use_link_color,
        )),
        Inline::InlineComponent(comp) => AnyView::new(InlineComponentView::new(comp)),
    }
}
