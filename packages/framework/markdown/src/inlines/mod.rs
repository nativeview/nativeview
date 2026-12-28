//! Inline `nativeview-mdx` AST renderer.
//!
//! Text-compatible inlines (text, strong, emphasis, strikethrough, inline code, links, autolinks,
//! hard breaks, host inline-code overrides, and inline math when the `math` feature is off) are
//! flattened into styled `TextContent` runs inside one native `NvParagraphSpan` inline formatting
//! root ([`nativeview_ui::AttributedText`]), so every host shapes, wraps, hit-tests, and selects
//! them as a single paragraph. Inline widget boxes (images, rendered math, MDX inline components)
//! split a paragraph into contiguous text segments interleaved with the widgets in a wrapping row.

mod flatten;
mod runs;

use nativeview_abi::ColorRgba;
use nativeview_mdx::Inline;
use nativeview_style::{StyleEnv, ThemeValues};
use nativeview_ui::{Theme, use_theme};
use nativeview_view::{
    AnyView, Match, OptProp, Prop, View, component, use_style_env, use_theme_values,
};

use crate::host::{MarkdownHostContext, test_id_prefix, try_use_markdown_host_context};
use crate::recipes::use_prose_cx;
use crate::view::MarkdownSelectable;
use flatten::Flattener;
use runs::{InlineCx, ResolvedRunTheme, RunStyle, render_pieces};

/// Flatten inline nodes to plain text (used for accessible labels and link hints).
#[must_use]
pub fn inlines_plain_text(inlines: &[Inline]) -> String {
    let mut out = String::new();
    for inline in inlines {
        match inline {
            Inline::Text(s) | Inline::Code(s) | Inline::Math(s) => out.push_str(s),
            Inline::Strong(c)
            | Inline::Emphasis(c)
            | Inline::Strikethrough(c)
            | Inline::Underline(c)
            | Inline::Highlight(c)
            | Inline::Kbd(c)
            | Inline::Subscript(c)
            | Inline::Superscript(c) => {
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
        Inline::Image { .. } | Inline::InlineComponent(_) | Inline::Kbd(_) => true,
        Inline::Math(_) => cfg!(feature = "math"),
        Inline::Strong(c)
        | Inline::Emphasis(c)
        | Inline::Strikethrough(c)
        | Inline::Underline(c)
        | Inline::Highlight(c)
        | Inline::Subscript(c)
        | Inline::Superscript(c) => {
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
        Inline::Strong(c)
        | Inline::Emphasis(c)
        | Inline::Strikethrough(c)
        | Inline::Underline(c)
        | Inline::Highlight(c)
        | Inline::Kbd(c)
        | Inline::Subscript(c)
        | Inline::Superscript(c) => {
            c.iter().any(has_overridable_code)
        }
        _ => false,
    }
}

/// `true` when `inline` (or a descendant) references prose slot styles (`inline_code`, `link`,
/// `image`) that depend on `ThemeValues`/`StyleEnv`/`ProseCx`.
fn needs_prose_slots(inline: &Inline) -> bool {
    match inline {
        Inline::Code(_) | Inline::Link { .. } | Inline::Autolink { .. } | Inline::Image { .. } => {
            true
        }
        Inline::Strong(c)
        | Inline::Emphasis(c)
        | Inline::Strikethrough(c)
        | Inline::Underline(c)
        | Inline::Highlight(c)
        | Inline::Kbd(c)
        | Inline::Subscript(c)
        | Inline::Superscript(c) => {
            c.iter().any(needs_prose_slots)
        }
        Inline::Text(_)
        | Inline::HardBreak
        | Inline::Math(_)
        | Inline::InlineComponent(_) => false,
    }
}

#[derive(Clone, PartialEq)]
struct InlineRenderKey {
    theme: Theme,
    font_size: u32,
    line_height_bits: Option<u32>,
    slot_key: Option<(ThemeValues, StyleEnv, usize)>,
    host_rev: u64,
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
    /// Whether text defaults to bold weight (host-controlled: `700` by default, `600` in docs).
    #[prop(default = false)]
    bold: bool,
    /// Optional explicit base font weight overriding `bold` (e.g. `500` or `600`).
    #[prop(default)]
    font_weight: Option<u16>,
    /// Optional explicit foreground color override.
    #[prop(default)]
    color_override: Option<ColorRgba>,
    /// Optional explicit line-height ratio.
    #[prop(default)]
    line_height: OptProp<f32>,
) -> impl View {
    let host = try_use_markdown_host_context();
    let has_slots = inlines.iter().any(needs_prose_slots);
    let has_code = host.is_some() && inlines.iter().any(has_overridable_code);
    let font_size = font_size.into_copy();
    let line_height = line_height.into_copy();
    let strong_weight = host.as_ref().map_or(700, MarkdownHostContext::bold_weight);
    let base_weight = font_weight.unwrap_or(if bold { strong_weight } else { 400 });
    let prose = use_prose_cx();
    let prefix = test_id_prefix();
    let selectable = MarkdownSelectable::ambient();

    // Single theme + font_size + host-revision reactive boundary per paragraph: resolves inline
    // styles once and builds static-styled runs (0 per-span reactive effects).
    let prose_for_key = prose.clone();
    let host_for_key = host.clone();
    Match::new(
        move || InlineRenderKey {
            theme: use_theme(),
            font_size: font_size.get(),
            line_height_bits: line_height.get().map(f32::to_bits),
            slot_key: has_slots.then(|| {
                (
                    use_theme_values(),
                    use_style_env(),
                    prose_for_key.with(|s| core::ptr::from_ref(s) as usize),
                )
            }),
            host_rev: if has_code {
                host_for_key
                    .as_ref()
                    .map_or(0, MarkdownHostContext::inline_code_revision)
            } else {
                0
            },
        },
        move |key: &InlineRenderKey| {
            let (inline_code_slot, link_slot) = match &key.slot_key {
                Some((tv, env, _)) => prose.with(|s| {
                    (
                        Some(s.slots.inline_code.resolve(tv, env)),
                        Some(s.slots.link.resolve(tv, env)),
                    )
                }),
                None => (None, None),
            };
            let cx = InlineCx {
                rt: ResolvedRunTheme {
                    theme: key.theme,
                    font_size: key.font_size,
                    base_weight,
                    strong_weight,
                    color_override,
                    inline_code_slot,
                    link_slot,
                },
                font_size_prop: font_size,
                prose: prose.clone(),
                host: host.clone(),
                line_height: key.line_height_bits.map(f32::from_bits),
                selectable,
                prefix,
            };
            render_inlines(inlines.clone(), &cx)
        },
    )
}
