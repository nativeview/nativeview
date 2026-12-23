//! Syntax-highlighted declaration signature across SDK languages, with Rust API/std type links
//! and quick-doc hover cards through the shared code-link layer.

use nativeview_mdx::{ApiLanguage, HighlightSpan, MdxTokenKind};
#[cfg(feature = "compile")]
use nativeview_mdx::{highlighted_source, overlay_code_refs};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, Display, OverflowWrap, TextContent, WhiteSpace};
use nativeview_ui::use_theme;
use nativeview_view::{AnyView, AriaProps, Match, Node, Text, View, component, table_fn};

#[cfg(feature = "compile")]
use crate::api_view::code_links::{code_link_view, resolve_code_links};
use crate::render::code_block::highlight_with_ambient_highlighter;
use crate::state::use_docs_state;
use crate::theme::syntax_color;

/// Syntax-highlighted declaration box used for item signatures, members, and hover cards.
#[component]
pub(crate) fn ApiSignatureView(
    signature: String,
    /// Grammar language used for highlighting (defaults to Rust).
    #[prop(default)]
    language: ApiLanguage,
    /// Smaller type and padding (member rows, hover cards).
    #[prop(default = false)]
    compact: bool,
    /// Whether linked identifiers open quick-doc cards on hover (off inside a card).
    #[prop(default = true)]
    quick_doc: bool,
    /// Draw the sunken code box (off for inline use inside Stripe-style hairline rows).
    #[prop(default = true)]
    boxed: bool,
    /// Soften plain/punctuation tokens so bold member names lead visually while linked types pop.
    #[prop(default = false)]
    muted: bool,
) -> impl View {
    let state = use_docs_state();
    Match::new(
        move || {
            (
                state.signals.api_index_rev().get(),
                state.active_content_route(),
            )
        },
        move |_: &(u64, Option<String>)| {
            let lines =
                highlight_with_ambient_highlighter(Some(language.highlight_tag()), &signature, &[]);
            #[cfg(feature = "compile")]
            let line_views: Vec<AnyView> = {
                let links = if language == ApiLanguage::Rust {
                    resolve_code_links(state, &highlighted_source(&lines))
                } else {
                    Vec::new()
                };
                let ranges: Vec<_> = links.iter().map(|l| l.range.clone()).collect();
                overlay_code_refs(&lines, &ranges)
                    .into_iter()
                    .map(|runs| {
                        let spans: Vec<AnyView> = runs
                            .into_iter()
                            .map(|run| {
                                let is_linked = run.link.is_some();
                                let tokens: Vec<AnyView> = run
                                    .spans
                                    .into_iter()
                                    .map(|span| token_view(span, compact, muted && !is_linked))
                                    .collect();
                                let tokens = AnyView::new(tokens);
                                match run.link {
                                    Some(i) => code_link_view(
                                        state,
                                        links[i].target.clone(),
                                        tokens,
                                        quick_doc,
                                    ),
                                    None => tokens,
                                }
                            })
                            .collect();
                        signature_line_node(compact, spans)
                    })
                    .collect()
            };
            #[cfg(not(feature = "compile"))]
            let line_views: Vec<AnyView> = {
                let _ = quick_doc;
                lines
                    .into_iter()
                    .map(|line| {
                        let spans: Vec<AnyView> = line
                            .tokens
                            .into_iter()
                            .map(|span| token_view(span, compact, muted))
                            .collect();
                        signature_line_node(compact, spans)
                    })
                    .collect()
            };
            signature_frame(compact, boxed).children(line_views)
        },
    )
}

fn signature_line_node(compact: bool, spans: Vec<AnyView>) -> AnyView {
    let inline_root_mod = table_fn(|tx, node| {
        tx.edit::<TextContent>(node).text("");
    });
    AnyView::new(
        Node::new()
            .with(inline_root_mod)
            .style(move || {
                let theme = use_theme();
                TypedStyle::new()
                    .display(Display::Block)
                    .width_pct(100.0)
                    .min_width_px(0.0)
                    .font_size(code_font_size(&theme, compact))
                    .font_family(theme.typography.code.family.css())
                    .line_height_ratio(theme.typography.code.line_height)
                    .overflow_wrap(OverflowWrap::BreakWord)
                    .white_space(WhiteSpace::PreWrap)
            })
            .children(spans),
    )
}

fn signature_frame(compact: bool, boxed: bool) -> Node {
    Node::new()
        .aria(AriaProps::new().role(AriaRole::CodeBlock))
        .style(move || {
            let theme = use_theme();
            let base = TypedStyle::new()
                .width_pct(100.0)
                .min_width_px(0.0)
                .flex_col();
            if !boxed {
                return base;
            }
            let (px, py, radius) = if compact {
                (10.0, 8.0, 6.0)
            } else {
                (14.0, 11.0, 8.0)
            };
            let border = if compact {
                theme.border.subtle
            } else {
                theme.border.default
            };
            base.padding_xy(px, py)
                .radius(radius)
                .bg(theme.surface.sunken)
                .border(1.0, border)
        })
}

fn token_view(span: HighlightSpan, compact: bool, soften: bool) -> AnyView {
    let kind = span.kind;
    AnyView::new(Text(span.text).style(move || {
        let theme = use_theme();
        let fs = code_font_size(&theme, compact);
        let color = if soften && matches!(kind, MdxTokenKind::Plain | MdxTokenKind::Punctuation) {
            theme.text.secondary
        } else {
            syntax_color(&theme.syntax, kind)
        };
        TypedStyle::new()
            .display(Display::Inline)
            .font_size(fs)
            .font_family(theme.typography.code.family.css())
            .white_space(WhiteSpace::PreWrap)
            .color(color)
    }))
}

fn code_font_size(theme: &nativeview_ui::Theme, compact: bool) -> f32 {
    if compact {
        theme.typography.label.size
    } else {
        theme.typography.code.size
    }
}
