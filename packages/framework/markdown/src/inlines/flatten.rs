//! Flattens an inline `nativeview-mdx` AST into paragraph segments (styled runs) and inline
//! widget boxes (images, rendered math, MDX inline components).

use nativeview_abi::FlexAlign;
use nativeview_mdx::{Inline, is_safe_url};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::tables::{AriaRole, Display, VerticalAlign};
use nativeview_ui::{Image, ImageFit, link_href_modifier, use_theme, with_subtle_nav_states};
use nativeview_view::{AnyView, AriaProps, IntoProp, Match, Node, use_style_env, use_theme_values};
use nativeview_web_html::SemanticElement;

use super::runs::{InlineCx, Piece, Run, RunStyle, code_run, mixed_row, text_view};
use super::{inlines_plain_text, needs_widget_box};
use crate::components::InlineComponentView;
use crate::host::{ResolvedMarkdownImage, ResolvedMarkdownLink, resolve_safe_link};
use crate::html::{data_slot_mod, focusable_mod, html_hard_nav_mod, html_semantic, on_enter};
use crate::math::InlineMathView;
use crate::recipes::{ProseCx, ProseStyles};
use crate::view::{dispatch_markdown_link, dispatch_markdown_link_context};

/// Flattens an inline AST into paragraph segments and widget boxes.
pub(super) struct Flattener {
    cx: InlineCx,
    pieces: Vec<Piece>,
    runs: Vec<Run>,
    hard_break: bool,
}

impl Flattener {
    pub(super) fn new(cx: InlineCx) -> Self {
        Self {
            cx,
            pieces: Vec::new(),
            runs: Vec::new(),
            hard_break: false,
        }
    }

    fn nested(&self) -> Self {
        Self::new(self.cx.clone())
    }

    fn flush(&mut self) {
        if !self.runs.is_empty() {
            self.pieces.push(Piece::Segment {
                runs: std::mem::take(&mut self.runs),
                hard_break: std::mem::take(&mut self.hard_break),
            });
        }
    }

    fn widget(&mut self, view: AnyView) {
        self.flush();
        self.pieces.push(Piece::Widget(view));
    }

    pub(super) fn finish(mut self) -> Vec<Piece> {
        self.flush();
        self.pieces
    }

    fn text_run(&mut self, text: String, st: RunStyle) {
        // Soft line breaks render as spaces; only `HardBreak` forces a new line.
        let text = if text.contains('\n') {
            text.replace('\n', " ")
        } else {
            text
        };
        self.runs.push(Run::Text(text, st));
    }

    pub(super) fn children(&mut self, children: Vec<Inline>, st: RunStyle) {
        for child in children {
            self.inline(child, st);
        }
    }

    fn inline(&mut self, inline: Inline, st: RunStyle) {
        match inline {
            Inline::Text(text) => self.text_run(text, st),
            Inline::Strong(c) => self.children(c, RunStyle { strong: true, ..st }),
            Inline::Emphasis(c) => self.children(c, RunStyle { italic: true, ..st }),
            Inline::Strikethrough(c) => self.children(c, RunStyle { strike: true, ..st }),
            Inline::Underline(c) => self.children(c, RunStyle { underline: true, ..st }),
            Inline::Highlight(c) => self.children(c, RunStyle { highlight: true, ..st }),
            Inline::Kbd(c) => self.kbd_inline(c, st),
            Inline::Subscript(c) => self.children(c, RunStyle { sub: true, sup: false, ..st }),
            Inline::Superscript(c) => self.children(c, RunStyle { sup: true, sub: false, ..st }),
            Inline::Code(code) => self.code(code, st),
            Inline::HardBreak => {
                self.runs.push(Run::Text("\n".to_owned(), st));
                self.hard_break = true;
            }
            Inline::Link {
                text, url, title, ..
            } => self.link_inline(text, url, title, st),
            Inline::Autolink { url, .. } => match resolve_safe_link(self.cx.host.as_ref(), &url) {
                Some(resolved) => {
                    let label = text_view(url.clone(), RunStyle { link: true, ..st }, &self.cx.rt);
                    let link = self.link(url, resolved, None, label, false);
                    self.runs.push(Run::View(link));
                }
                None => self.text_run(url, st),
            },
            Inline::Image {
                alt,
                url,
                title,
                width,
                height,
                ..
            } => match image_view(alt.clone(), url, title, width, height, &self.cx) {
                Some(image) => self.widget(image),
                None if !alt.is_empty() => self.text_run(alt, st),
                None => {}
            },
            Inline::Math(latex) => {
                let font_size = self.cx.font_size_prop;
                let math = AnyView::new(
                    InlineMathView::new(
                        latex,
                        move || font_size.get(),
                        self.cx.rt.color_override,
                        st.link,
                    )
                    .strong(st.strong)
                    .italic(st.italic)
                    .strike(st.strike),
                );
                if cfg!(feature = "math") {
                    self.widget(AnyView::new(
                        Node::new()
                            .style(TypedStyle::new().display(Display::InlineFlex))
                            .child(math),
                    ));
                } else {
                    self.runs.push(Run::View(math));
                }
            }
            Inline::InlineComponent(comp) => {
                self.widget(AnyView::new(InlineComponentView::new(comp)));
            }
        }
    }

    fn code(&mut self, code: String, st: RunStyle) {
        let font_size = self.cx.font_size_prop;
        let custom = (!st.link)
            .then_some(self.cx.host.as_ref())
            .flatten()
            .and_then(|h| h.render_inline_code(&code, (move || font_size.get()).into_prop()));
        // A host override (e.g. an API link with a hover card) is an inline run of the
        // paragraph, so it wraps word by word with its neighbours; its overlays are out of flow.
        let run = custom.unwrap_or_else(|| code_run(code, &self.cx.rt, st, self.cx.prefix));
        self.runs.push(Run::View(run));
    }

    /// Renders sanitized `<kbd>` as an inline-flex keycap box so border, padding, background, and
    /// radius have parity across native hosts (Skia/AppKit/Compose/etc.) and Web.
    fn kbd_inline(&mut self, children: Vec<Inline>, st: RunStyle) {
        let mut inner = self.nested();
        inner.children(children, RunStyle { kbd: true, ..st });
        let pieces = inner.finish();
        if pieces.is_empty() {
            return;
        }
        let theme = &self.cx.rt.theme;
        let content = mixed_row(pieces, &self.cx, false);
        let box_style = TypedStyle::new()
            .display(Display::InlineFlex)
            .vertical_align(VerticalAlign::Middle)
            .align_items(FlexAlign::Center)
            .padding_xy(6.0, 1.0)
            .radius(4.0)
            .bg(theme.surface.subtle)
            .border(1.0, theme.border.default);
        let node = Node::new()
            .with(html_semantic(SemanticElement::Kbd))
            .with(data_slot_mod("md-kbd"))
            .style(box_style)
            .child(content);
        self.widget(AnyView::new(node));
    }

    fn link_inline(&mut self, text: Vec<Inline>, url: String, title: Option<String>, st: RunStyle) {
        // Unsafe schemes (on programmatic / host-rewritten ASTs) render as plain text.
        let Some(resolved) = resolve_safe_link(self.cx.host.as_ref(), &url) else {
            self.children(text, st);
            return;
        };
        let boxed = text.iter().any(needs_widget_box);
        let text_label = inlines_plain_text(&text);
        let label = if text_label.is_empty() {
            url.clone()
        } else {
            text_label.clone()
        };
        if label.is_empty() && !boxed {
            return;
        }
        let a11y = title.unwrap_or_else(|| label.clone());
        let link_st = RunStyle { link: true, ..st };
        let mut inner = self.nested();
        if text_label.is_empty() && !boxed {
            // Empty or formatting-only text (`[](url)`, `[****](url)`) shows the URL.
            inner.text_run(label, link_st);
        } else {
            inner.children(text, link_st);
        }
        if boxed {
            let row = mixed_row(inner.finish(), &self.cx, false);
            let link = self.link(url, resolved, Some(a11y), AnyView::new(row), true);
            self.widget(link);
        } else {
            self.hard_break |= inner.hard_break;
            let runs: Vec<AnyView> = inner
                .runs
                .into_iter()
                .map(|r| r.into_view(&self.cx.rt))
                .collect();
            let link = self.link(url, resolved, Some(a11y), AnyView::new(runs), false);
            self.runs.push(Run::View(link));
        }
    }

    /// Inline link node (`AriaRole::Link`, `href`, focusable, hover/active/focus-visible state
    /// rules, press + `Enter` + context-menu) wrapping its flattened runs, or a boxed row when
    /// `boxed`.
    fn link(
        &self,
        url: String,
        resolved: ResolvedMarkdownLink,
        a11y: Option<String>,
        child: AnyView,
        boxed: bool,
    ) -> AnyView {
        let host = self.cx.host.clone();
        let press_href = resolved.href.clone();
        let ctx_href = resolved.href.clone();
        let ctx_label = a11y.clone().unwrap_or_else(|| url.clone());
        let base = TypedStyle::new()
            .font_size(self.cx.rt.font_size as f32)
            .color(self.cx.rt.theme.text.link);
        let base = if boxed {
            base.display(Display::InlineFlex)
        } else {
            base
        };
        let nav_style = with_subtle_nav_states(base, &self.cx.rt.theme, false);
        let link_style = match &self.cx.rt.link_slot {
            Some(slot) => {
                let mut s = slot.clone();
                s.merge(&nav_style);
                s
            }
            None => nav_style,
        };
        let activate = move || dispatch_markdown_link(host.as_ref(), &url, &press_href);
        let press = activate.clone();
        let node = Node::new()
            .test_id(resolved.test_id)
            .data_slot("md-link")
            .aria(AriaProps::new().role(AriaRole::Link).label(a11y))
            .with(focusable_mod())
            .with(link_href_modifier(resolved.href))
            .with(html_hard_nav_mod(resolved.is_hard_nav))
            .style(link_style)
            .on_press(move |cx| {
                cx.stop_propagation();
                press();
            })
            .on_context_menu(move |cx| {
                dispatch_markdown_link_context(
                    &ctx_href,
                    &ctx_label,
                    cx.event().x(),
                    cx.event().y(),
                );
            })
            .child(child);
        AnyView::new(on_enter(node, activate))
    }
}

/// Resolved `image` slot style of `prose` (themed images use the `themed_image` variant),
/// optionally constrained by explicit sanitized `<img width=... height=...>` dimensions.
fn image_style(
    prose: ProseCx,
    pick: fn(&ProseStyles) -> &StyleSpec,
    width: Option<u32>,
    height: Option<u32>,
) -> impl Fn() -> Option<TypedStyle> + 'static {
    move || {
        let tv = use_theme_values();
        let env = use_style_env();
        let mut style = prose.with(|s| pick(s).resolve(&tv, &env));
        style = style.display(Display::InlineBlock);
        if let Some(w) = width {
            style = style.width_px(w as f32).max_width_pct(100.0);
        }
        if let Some(h) = height {
            style = style.height_px(h as f32);
        }
        Some(style)
    }
}

/// Image widget, or `None` when the (host-resolved) URL uses an unsafe scheme.
fn image_view(
    alt: String,
    url: String,
    title: Option<String>,
    width: Option<u32>,
    height: Option<u32>,
    cx: &InlineCx,
) -> Option<AnyView> {
    let label = if !alt.is_empty() {
        alt.clone()
    } else {
        title.unwrap_or_else(|| "Embedded image".to_string())
    };
    if !is_safe_url(&url) {
        return None;
    }
    let resolved = cx
        .host
        .as_ref()
        .map(|h| h.resolve_image(&url))
        .unwrap_or_else(|| ResolvedMarkdownImage::single(url.trim().to_owned()));
    let safe_pair = resolved
        .themed_pair
        .as_ref()
        .is_none_or(|(dark, light)| is_safe_url(dark) && is_safe_url(light));
    if !is_safe_url(&resolved.url) || !safe_pair {
        return None;
    }
    let prose = cx.prose.clone();
    if let Some((dark_url, light_url)) = resolved.themed_pair {
        return Some(AnyView::new(Match::new(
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
                    .nv_style(image_style(prose.clone(), |s| &s.themed_image, width, height))
            },
        )));
    }
    Some(AnyView::new(
        Image::new(resolved.url)
            .alt(alt)
            .fit(ImageFit::Contain)
            .accessibility_label(label)
            .with(data_slot_mod("md-image"))
            .nv_style(image_style(prose, |s| &s.slots.image, width, height)),
    ))
}
