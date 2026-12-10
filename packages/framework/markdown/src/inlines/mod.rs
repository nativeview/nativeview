//! Inline `nativeview-mdx` AST renderer.
//!
//! Text-compatible inlines (text, strong, emphasis, strikethrough, inline code, links, autolinks,
//! hard breaks, and inline math when the `math` feature is off) are flattened into styled
//! `TextContent` runs inside one native `NvParagraphSpan` inline formatting root
//! ([`nativeview_ui::AttributedText`]), so every host shapes, wraps, hit-tests, and selects them
//! as a single paragraph. Inline widget boxes (images, rendered math, MDX inline components, and host inline
//! code overrides) split a paragraph into contiguous text segments interleaved with the widgets in
//! a wrapping row.

mod flatten;
mod runs;

use nativeview_abi::ColorRgba;
use nativeview_mdx::Inline;
use nativeview_view::{AnyView, Match, OptProp, Prop, View, component};

use crate::host::{test_id_prefix, try_use_markdown_host_context};
use crate::recipes::use_prose_cx;
use crate::view::MarkdownSelectable;
use flatten::Flattener;
use runs::{InlineCx, RunStyle, RunTheme, render_pieces};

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

/// `true` when `inline` holds inline code eligible for a host `render_inline_code` override
/// (code inside links always renders as a plain run).
fn has_overridable_code(inline: &Inline) -> bool {
    match inline {
        Inline::Code(_) => true,
        Inline::Strong(c) | Inline::Emphasis(c) | Inline::Strikethrough(c) => {
            c.iter().any(has_overridable_code)
        }
        _ => false,
    }
}

fn render_inlines(inlines: Vec<Inline>, cx: &InlineCx) -> AnyView {
    let mut flat = Flattener::new(cx.clone());
    flat.children(inlines, RunStyle::default());
    render_pieces(flat.finish(), cx)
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
    let host = try_use_markdown_host_context();
    let cx = InlineCx {
        rt: RunTheme {
            font_size: font_size.into_copy(),
            base_weight: if bold { 700 } else { 400 },
            color_override,
        },
        prose: use_prose_cx(),
        prefix: test_id_prefix(),
        host: host.clone(),
        line_height: line_height.into_copy(),
        selectable: MarkdownSelectable::ambient(),
    };
    // Paragraphs with overridable inline code re-render when the host's override inputs change
    // (e.g. an API index loading after mount); all others render once.
    match host.filter(|_| inlines.iter().any(has_overridable_code)) {
        Some(host) => AnyView::new(Match::new(
            move || host.inline_code_revision(),
            move |_: &u64| render_inlines(inlines.clone(), &cx),
        )),
        None => render_inlines(inlines, &cx),
    }
}
