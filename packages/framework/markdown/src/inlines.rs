//! Inline `nativeview-mdx` AST renderer.
//!
//! Text-compatible inlines (text, strong, emphasis, strikethrough, inline code, links, autolinks,
//! hard breaks, and inline math when the `math` feature is off) are flattened into styled
//! `TextContent` runs inside one native `NvParagraphSpan` inline formatting root
//! ([`AttributedText`]), so every host shapes, wraps, hit-tests, and selects them as a single
//! paragraph. Inline widget boxes (images, rendered math, MDX inline components, and host inline
//! code overrides) split a paragraph into contiguous text segments interleaved with the widgets in
//! a wrapping row.

use nativeview_abi::{ColorRgba, FlexAlign};
use nativeview_mdx::Inline;
use nativeview_reactive::{CopyProp, LocalSignal};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{
    AriaRole, Display, FlexWrap, FontStyle, OverflowWrap, TextDecoration, WhiteSpace,
};
use nativeview_ui::{
    AttributedText, Image, ImageFit, link_href_modifier, use_theme, with_subtle_nav_states,
};
use nativeview_view::{
    AnyView, AriaProps, IntoProp, Match, Node, OptProp, Prop, Text, View, component, use_style_env,
    use_theme_values,
};
use nativeview_web_html::SemanticElement;

use crate::components::InlineComponentView;
use crate::host::{
    MarkdownHostContext, ResolvedMarkdownImage, ResolvedMarkdownLink, try_use_markdown_host_context,
};
use crate::html::{data_slot_mod, focusable_mod, html_hard_nav_mod, html_semantic};
use crate::math::InlineMathView;
use crate::recipes::{
    MarkdownProseSlots, MarkdownRecipeTheme, resolve_prose_slots, try_use_markdown_recipe_theme,
    try_use_prose_slot_overrides,
};
use crate::view::{MarkdownSelectable, dispatch_markdown_link, dispatch_markdown_link_context};

use std::rc::Rc;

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

/// Accumulated inline formatting threaded down while flattening nested inlines into runs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct RunStyle {
    strong: bool,
    italic: bool,
    strike: bool,
    link: bool,
}

impl RunStyle {
    /// Innermost-dominant semantic HTML element for a flattened run on Web.
    fn semantic(self) -> Option<SemanticElement> {
        if self.strike {
            Some(SemanticElement::Strike)
        } else if self.strong {
            Some(SemanticElement::Strong)
        } else if self.italic {
            Some(SemanticElement::Em)
        } else {
            None
        }
    }
}

/// Copyable typography inputs shared by every run of one [`InlinesView`].
#[derive(Clone, Copy)]
struct RunTheme {
    font_size: CopyProp<u32>,
    base_weight: u16,
    color_override: Option<ColorRgba>,
}

impl RunTheme {
    fn style(self, st: RunStyle, code: bool) -> TypedStyle {
        let theme = use_theme();
        let fs = self.font_size.get();
        let size = if code {
            fs.saturating_sub(1).max(11)
        } else {
            fs
        };
        let weight = if st.strong {
            700
        } else if st.link {
            self.base_weight.max(500)
        } else {
            self.base_weight
        };
        let color = if st.link {
            theme.text.link
        } else if st.strike {
            theme.text.secondary
        } else {
            self.color_override.unwrap_or(theme.text.primary)
        };
        let mut style = TypedStyle::new()
            .font_size(size as f32)
            .font_weight(weight)
            .color(color);
        if st.italic {
            style = style.font_style(FontStyle::Italic);
        }
        if st.strike {
            style = style.text_decoration(TextDecoration::LINE_THROUGH);
        }
        if code {
            style = style
                .display(Display::Inline)
                .font_family(theme.typography.code.family.css());
        }
        style
    }
}

/// Recipe context captured once per [`InlinesView`] for run classes.
#[derive(Clone)]
struct ProseCx {
    recipe_theme: Option<LocalSignal<MarkdownRecipeTheme>>,
    slot_overrides: Option<Rc<MarkdownProseSlots>>,
}

impl ProseCx {
    fn ambient() -> Self {
        Self {
            recipe_theme: try_use_markdown_recipe_theme(),
            slot_overrides: try_use_prose_slot_overrides(),
        }
    }
}

/// Inline code run (`md-inline-code`) styled with the prose `inline_code` slot (chip background
/// + radius) and the theme code font.
fn code_run(code: String, rt: RunTheme, st: RunStyle, prose: ProseCx) -> AnyView {
    AnyView::new(
        Text(code)
            .test_id("docs-inline-code")
            .data_slot("md-inline-code")
            .aria(AriaProps::new().role(AriaRole::Code))
            .class(move || {
                resolve_prose_slots(prose.recipe_theme, prose.slot_overrides.as_ref()).inline_code
            })
            .style(move || rt.style(st, true)),
    )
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
    let rt = RunTheme {
        font_size: font_size.into_copy(),
        base_weight: 400,
        color_override: None,
    };
    let st = RunStyle {
        link: use_link_color,
        ..RunStyle::default()
    };
    code_run(code, rt, st, ProseCx::ambient())
}

/// One flattened output piece: a contiguous paragraph segment or an inline widget box.
enum Piece {
    Segment {
        runs: Vec<AnyView>,
        hard_break: bool,
    },
    Widget(AnyView),
}

/// Flattens an inline AST into paragraph segments and widget boxes.
struct Flattener {
    rt: RunTheme,
    prose: ProseCx,
    host: Option<MarkdownHostContext>,
    pieces: Vec<Piece>,
    runs: Vec<AnyView>,
    hard_break: bool,
}

impl Flattener {
    fn new(rt: RunTheme, prose: ProseCx, host: Option<MarkdownHostContext>) -> Self {
        Self {
            rt,
            prose,
            host,
            pieces: Vec::new(),
            runs: Vec::new(),
            hard_break: false,
        }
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

    fn finish(mut self) -> Vec<Piece> {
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
        let rt = self.rt;
        let mut run = Text(text).style(move || rt.style(st, false));
        if let Some(el) = st.semantic() {
            run = run.with(html_semantic(el));
        }
        self.runs.push(AnyView::new(run));
    }

    fn children(&mut self, children: Vec<Inline>, st: RunStyle) {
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
            Inline::Code(code) => {
                let font_size = self.rt.font_size;
                let custom = (!st.link)
                    .then(|| self.host.as_ref())
                    .flatten()
                    .and_then(|h| {
                        h.render_inline_code(&code, (move || font_size.get()).into_prop())
                    });
                match custom {
                    Some(view) => self.widget(view),
                    None => {
                        let run = code_run(code, self.rt, st, self.prose.clone());
                        self.runs.push(run);
                    }
                }
            }
            Inline::HardBreak => {
                let rt = self.rt;
                self.runs
                    .push(AnyView::new(Text("\n").style(move || rt.style(st, false))));
                self.hard_break = true;
            }
            Inline::Link {
                text, url, title, ..
            } => {
                let label = inlines_plain_text(&text);
                let label = if label.is_empty() { url.clone() } else { label };
                let a11y = title.unwrap_or_else(|| label.clone());
                let link_st = RunStyle { link: true, ..st };
                if text.iter().any(needs_widget_box) {
                    let pieces = {
                        let mut inner = self.nested();
                        inner.children(text, link_st);
                        inner.finish()
                    };
                    let row = mixed_row(pieces, self.rt, None, false);
                    let link = self.link(url, Some(a11y), AnyView::new(row), true);
                    self.widget(link);
                } else {
                    let (runs, hard_break) = {
                        let mut inner = self.nested();
                        if text.is_empty() {
                            inner.text_run(label, link_st);
                        } else {
                            inner.children(text, link_st);
                        }
                        (inner.runs, inner.hard_break)
                    };
                    self.hard_break |= hard_break;
                    let link = self.link(url, Some(a11y), AnyView::new(runs), false);
                    self.runs.push(link);
                }
            }
            Inline::Autolink { url, .. } => {
                let mut inner = self.nested();
                inner.text_run(url.clone(), RunStyle { link: true, ..st });
                let runs = inner.runs;
                let link = self.link(url, None, AnyView::new(runs), false);
                self.runs.push(link);
            }
            Inline::Image {
                alt, url, title, ..
            } => {
                let image = image_view(alt, url, title, self.host.as_ref(), self.prose.clone());
                self.widget(image);
            }
            Inline::Math(latex) => {
                let font_size = self.rt.font_size;
                let math = AnyView::new(InlineMathView::new(
                    latex,
                    move || font_size.get(),
                    self.rt.color_override,
                    st.link,
                ));
                if cfg!(feature = "math") {
                    self.widget(math);
                } else {
                    self.runs.push(math);
                }
            }
            Inline::InlineComponent(comp) => {
                self.widget(AnyView::new(InlineComponentView::new(comp)));
            }
        }
    }

    fn nested(&self) -> Self {
        Self::new(self.rt, self.prose.clone(), self.host.clone())
    }

    /// Inline link node (`AriaRole::Link`, `href`, focusable, hover/active/focus-visible state
    /// rules, press + context-menu) wrapping its flattened runs, or a boxed row when `boxed`.
    fn link(&self, url: String, a11y: Option<String>, child: AnyView, boxed: bool) -> AnyView {
        let host = self.host.clone();
        let resolved = host
            .as_ref()
            .map(|h| h.resolve_link(&url))
            .unwrap_or_else(|| ResolvedMarkdownLink::external(url.clone()));
        let press_href = resolved.href.clone();
        let ctx_href = resolved.href.clone();
        let ctx_label = a11y.clone().unwrap_or_else(|| url.clone());
        let rt = self.rt;
        let prose = self.prose.clone();
        AnyView::new(
            Node::new()
                .test_id(resolved.test_id)
                .data_slot("md-link")
                .aria(AriaProps::new().role(AriaRole::Link).label(a11y))
                .with(focusable_mod())
                .with(link_href_modifier(resolved.href))
                .with(html_hard_nav_mod(resolved.is_hard_nav))
                .class(move || {
                    resolve_prose_slots(prose.recipe_theme, prose.slot_overrides.as_ref()).link
                })
                .style(move || {
                    let theme = use_theme();
                    let base = TypedStyle::new()
                        .font_size(rt.font_size.get() as f32)
                        .color(theme.text.link);
                    let base = if boxed {
                        base.display(Display::InlineFlex)
                    } else {
                        base
                    };
                    with_subtle_nav_states(base, &theme, false)
                })
                .on_press(move |_| {
                    dispatch_markdown_link(host.as_ref(), &url, &press_href);
                })
                .on_context_menu(move |cx| {
                    dispatch_markdown_link_context(
                        &ctx_href,
                        &ctx_label,
                        cx.event().x(),
                        cx.event().y(),
                    );
                })
                .child(child),
        )
    }
}

/// `true` when `inline` (or a descendant) renders as a widget box rather than a text run.
fn needs_widget_box(inline: &Inline) -> bool {
    match inline {
        Inline::Image { .. } | Inline::InlineComponent(_) => true,
        Inline::Math(_) => cfg!(feature = "math"),
        Inline::Strong(c) | Inline::Emphasis(c) | Inline::Strikethrough(c) => {
            c.iter().any(needs_widget_box)
        }
        Inline::Link { text, .. } => text.iter().any(needs_widget_box),
        Inline::Text(_) | Inline::Code(_) | Inline::Autolink { .. } | Inline::HardBreak => false,
    }
}

fn image_view(
    alt: String,
    url: String,
    title: Option<String>,
    host: Option<&MarkdownHostContext>,
    prose: ProseCx,
) -> AnyView {
    let label = if !alt.is_empty() {
        alt.clone()
    } else {
        title.unwrap_or_else(|| "Embedded image".to_string())
    };
    let resolved = host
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
                let spec =
                    resolve_prose_slots(prose.recipe_theme, prose.slot_overrides.as_ref()).image;
                let tv = use_theme_values();
                let env = use_style_env();
                Some(spec.resolve(&tv, &env))
            }),
    )
}

fn default_line_height(fs: u32) -> f32 {
    if fs >= 18 {
        1.25
    } else if fs <= 13 {
        1.45
    } else {
        1.65
    }
}

/// One `NvParagraphSpan` inline formatting root holding `runs`.
fn paragraph_segment(
    runs: Vec<AnyView>,
    hard_break: bool,
    rt: RunTheme,
    line_height: Option<CopyProp<Option<f32>>>,
    fill: bool,
) -> AttributedText {
    let selectable = MarkdownSelectable::ambient();
    let font_size = rt.font_size;
    let test_id = if fill {
        "docs-inlines"
    } else {
        "docs-inline-segment"
    };
    AttributedText::new()
        .test_id(test_id)
        .children(AnyView::new(runs))
        .with(data_slot_mod("md-inline-text"))
        .font_size(move || Some(font_size.get() as f32))
        .line_height_ratio(move || {
            Some(
                line_height
                    .and_then(|lh| lh.get())
                    .unwrap_or_else(|| default_line_height(font_size.get())),
            )
        })
        .nv_style(move || {
            let mut st = TypedStyle::new()
                .min_width_px(0.0)
                .overflow_wrap(OverflowWrap::BreakWord)
                .user_select(selectable.user_select());
            if let Some(c) = rt.color_override {
                st = st.color(c);
            }
            if hard_break {
                st = st.white_space(WhiteSpace::PreWrap);
            }
            if fill {
                st = st.width_pct(100.0);
            } else {
                st = st.flex_shrink(1.0);
            }
            Some(st)
        })
}

/// Wrapping row interleaving paragraph segments with inline widget boxes.
fn mixed_row(
    pieces: Vec<Piece>,
    rt: RunTheme,
    line_height: Option<CopyProp<Option<f32>>>,
    fill: bool,
) -> Node {
    let children: Vec<AnyView> = pieces
        .into_iter()
        .map(|piece| match piece {
            Piece::Segment { runs, hard_break } => {
                AnyView::new(paragraph_segment(runs, hard_break, rt, line_height, false))
            }
            Piece::Widget(view) => view,
        })
        .collect();
    let selectable = MarkdownSelectable::ambient();
    Node::new()
        .test_id(fill.then(|| "docs-inlines".to_owned()))
        .style(move || {
            let st = TypedStyle::new()
                .min_width_px(0.0)
                .flex_row()
                .align_items(FlexAlign::Center)
                .flex_wrap(FlexWrap::Wrap)
                .user_select(selectable.user_select());
            if fill { st.width_pct(100.0) } else { st }
        })
        .children(children)
}

/// Renders a slice of [`Inline`] AST nodes as native inline rich text.
///
/// Text-compatible inlines compile to one `NvParagraphSpan` paragraph root (cross-run selection,
/// wrapping, and per-run link hit-testing on every host). Paragraphs containing inline widget
/// boxes render contiguous text segments interleaved with the widgets in a wrapping row.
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
    let rt = RunTheme {
        font_size: font_size.into_copy(),
        base_weight: if bold { 700 } else { 400 },
        color_override,
    };
    let line_height = Some(line_height.into_copy());
    let mut flat = Flattener::new(rt, ProseCx::ambient(), try_use_markdown_host_context());
    flat.children(inlines, RunStyle::default());
    let mut pieces = flat.finish();

    match pieces.as_slice() {
        [] | [Piece::Segment { .. }] => {
            let (runs, hard_break) = match pieces.pop() {
                Some(Piece::Segment { runs, hard_break }) => (runs, hard_break),
                _ => (Vec::new(), false),
            };
            AnyView::new(paragraph_segment(runs, hard_break, rt, line_height, true))
        }
        _ => AnyView::new(mixed_row(pieces, rt, line_height, true)),
    }
}
