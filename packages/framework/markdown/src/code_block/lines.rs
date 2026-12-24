//! Single-boundary highlighted code-body renderer (`CodeLines`, `ResolvedCodeLineStyles`, and
//! compact single-`NvParagraphSpan` block mode on non-`web-dom` targets).

#[cfg(not(feature = "web-dom"))]
use nativeview_abi::ColorRgba;
use nativeview_mdx::{
    HighlightLine, HighlightSpan, HighlightedCode, LinkedRun, overlay_code_refs,
};
use nativeview_style::{StyleEnv, ThemeValues, TypedStyle};
use nativeview_tables::tables::{AriaRole, OverflowWrap, TextContent, UserSelect, WhiteSpace};
use nativeview_ui::{Syntax, Theme};
use nativeview_view::{AnyView, AriaProps, Node, Text, table_fn};

use crate::host::CodeReference;
use crate::html::html_data_attrs_static;
use crate::recipes::CodeStyles;
use crate::theme::syntax_color;
use crate::view::MarkdownSelectable;

/// Line-number gutter width fitting `digits` monospace digits (at least the 2-digit default), so
/// 4+ digit snippets stay aligned.
fn gutter_width(theme: &Theme, digits: usize) -> f32 {
    let digit_w = theme.typography.label.size * 0.62;
    theme
        .scaled_control_px(26.0)
        .max(digit_w * digits as f32 + theme.scaled_control_px(6.0))
}

/// Reactive key for the single code-body boundary per [`super::HighlightedCodeView`].
#[derive(Clone, PartialEq)]
pub(super) struct CodeLinesKey {
    pub(super) theme: Theme,
    pub(super) tv: ThemeValues,
    pub(super) env: StyleEnv,
    pub(super) styles_ptr: usize,
    pub(super) host_rev: u64,
}

/// Pre-resolved static styles shared by every line and token of one [`super::HighlightedCodeView`].
pub(super) struct ResolvedCodeLineStyles {
    line: TypedStyle,
    highlighted_line: TypedStyle,
    marker: TypedStyle,
    highlighted_marker: TypedStyle,
    line_number: TypedStyle,
    paragraph: TypedStyle,
    syntax: Syntax,
}

impl ResolvedCodeLineStyles {
    pub(super) fn resolve(
        styles: &CodeStyles,
        theme: &Theme,
        tv: &ThemeValues,
        env: &StyleEnv,
        gutter_digits: usize,
        selectable: MarkdownSelectable,
    ) -> Self {
        let mut marker = styles.slots.line_marker.resolve(tv, env);
        marker = marker.user_select(UserSelect::None);
        let mut highlighted_marker = styles.highlighted_marker.resolve(tv, env);
        highlighted_marker = highlighted_marker.user_select(UserSelect::None);
        let line_number = styles
            .slots
            .line_number
            .resolve(tv, env)
            .min_width_px(gutter_width(theme, gutter_digits))
            .font_size(theme.typography.label.size)
            .font_family(theme.typography.code.family.css())
            .user_select(UserSelect::None);
        let paragraph = TypedStyle::new()
            .color(theme.syntax.plain)
            .font_size(14.0 * theme.text_scale)
            .font_family(theme.typography.code.family.css())
            .line_height_ratio(1.6)
            .font_weight(theme.typography.body.weight)
            .overflow_wrap(OverflowWrap::BreakWord)
            .white_space(WhiteSpace::Pre)
            .flex_grow(1.0)
            .flex_shrink(0.0)
            .user_select(selectable.user_select());
        Self {
            line: styles.slots.line.resolve(tv, env),
            highlighted_line: styles.highlighted_line.resolve(tv, env),
            marker,
            highlighted_marker,
            line_number,
            paragraph,
            syntax: theme.syntax,
        }
    }
}

/// Line rows of a highlighted code body (gutter, highlight marker, token paragraph).
pub(super) struct CodeLines {
    pub(super) gutter_digits: usize,
    pub(super) line_numbers: bool,
    pub(super) selectable: MarkdownSelectable,
    pub(super) prefix: &'static str,
}

impl CodeLines {
    /// Rows of `highlighted`, wrapping the tokens each of `refs` covers in its host link chrome.
    pub(super) fn render(
        &self,
        code: &str,
        highlighted: &HighlightedCode,
        refs: &[CodeReference],
        resolved: &ResolvedCodeLineStyles,
    ) -> AnyView {
        // Fast path on non-`web-dom` targets (native / WASM guest): when a code block has no line
        // numbers, no highlighted lines, and no clickable code references, collapse the entire
        // block into one `NvParagraphSpan` (`WhiteSpace::Pre`) with `\n`-separated, same-color-
        // coalesced runs. This eliminates 3 wrapper `NodeId`s per line plus adjacent same-color
        // token nodes while preserving exact syntax colors, line height, and cross-line selection.
        #[cfg(not(feature = "web-dom"))]
        if !self.line_numbers
            && refs.is_empty()
            && !highlighted.lines.iter().any(|l| l.highlighted)
        {
            return self.render_compact_block(code, highlighted, resolved);
        }

        let ranges: Vec<_> = refs.iter().map(|r| r.range.clone()).collect();
        let runs = overlay_code_refs(highlighted, &ranges);
        let rows: Vec<AnyView> = highlighted
            .lines
            .iter()
            .zip(runs)
            .map(|(line, runs)| self.row(code, line, runs, refs, resolved))
            .collect();
        AnyView::new(rows)
    }

    #[cfg(not(feature = "web-dom"))]
    fn render_compact_block(
        &self,
        code: &str,
        highlighted: &HighlightedCode,
        resolved: &ResolvedCodeLineStyles,
    ) -> AnyView {
        let mut coalesced: Vec<(String, ColorRgba)> = Vec::new();
        for (idx, (_, line_spans)) in highlighted.iter_lines().enumerate() {
            if idx > 0 {
                if let Some((prev_text, _)) = coalesced.last_mut() {
                    prev_text.push('\n');
                } else {
                    coalesced.push(("\n".to_owned(), resolved.syntax.plain));
                }
            }
            if line_spans.is_empty() {
                if let Some((prev_text, prev_color)) = coalesced.last_mut()
                    && *prev_color == resolved.syntax.plain
                {
                    prev_text.push(' ');
                } else {
                    coalesced.push((" ".to_owned(), resolved.syntax.plain));
                }
            } else {
                for span in line_spans {
                    let color = syntax_color(&resolved.syntax, span.kind);
                    let text = span.text(code);
                    if let Some((prev_text, prev_color)) = coalesced.last_mut()
                        && *prev_color == color
                    {
                        prev_text.push_str(text);
                    } else {
                        coalesced.push((text.to_owned(), color));
                    }
                }
            }
        }
        let tokens: Vec<AnyView> = coalesced
            .into_iter()
            .map(|(text, color)| AnyView::new(Text(text).style(TypedStyle::new().color(color))))
            .collect();
        let style = resolved.paragraph.clone().padding_x(14.0);
        AnyView::new(code_line_paragraph(
            AnyView::new(tokens),
            style,
            self.prefix,
        ))
    }

    fn row(
        &self,
        code: &str,
        line: &HighlightLine,
        runs: Vec<LinkedRun>,
        refs: &[CodeReference],
        resolved: &ResolvedCodeLineStyles,
    ) -> AnyView {
        let tokens_view: AnyView = if runs.is_empty() {
            AnyView::new(Text(" ").style(TypedStyle::new().color(resolved.syntax.plain)))
        } else {
            let spans: Vec<AnyView> = runs
                .into_iter()
                .map(|run| {
                    let tokens = render_run_tokens(code, run.spans, &resolved.syntax);
                    // Every piece of one reference sits inside a single link.
                    match run.link.and_then(|i| refs.get(i)) {
                        Some(reference) => (reference.wrap)(tokens),
                        None => tokens,
                    }
                })
                .collect();
            AnyView::new(spans)
        };
        let line_no_view = self.line_numbers.then(|| {
            Text(line.line_no.to_string())
                .data_slot("md-code-line-number")
                .style(resolved.line_number.clone())
        });
        let (line_style, marker_style) = if line.highlighted {
            (&resolved.highlighted_line, &resolved.highlighted_marker)
        } else {
            (&resolved.line, &resolved.marker)
        };
        let mut row = Node::new()
            .data_slot("md-code-line")
            .style(line_style.clone())
            .child(
                Node::new()
                    .data_slot("md-code-line-marker")
                    .style(marker_style.clone()),
            )
            .child(line_no_view)
            .child(code_line_paragraph(
                tokens_view,
                resolved.paragraph.clone(),
                self.prefix,
            ));
        if line.highlighted {
            row = row.with(html_data_attrs_static(&[("data-line-highlighted", "true")]));
        }
        AnyView::new(row)
    }
}

/// Renders one `LinkedRun`'s syntax tokens using static pre-resolved colors (zero reactive
/// effects). On non-`web-dom` targets (where `data-token` attributes are not emitted), adjacent
/// tokens sharing the same resolved color are coalesced into a single `Text` run to cut `NodeId`
/// count.
fn render_run_tokens(code: &str, spans: Vec<HighlightSpan>, syntax: &Syntax) -> AnyView {
    #[cfg(feature = "web-dom")]
    {
        let tokens: Vec<AnyView> = spans
            .into_iter()
            .map(|span| {
                let kind = span.kind;
                let color = syntax_color(syntax, kind);
                AnyView::new(
                    Text(span.text(code).to_owned())
                        .with(html_data_attrs_static(&[("data-token", kind.as_str())]))
                        .style(TypedStyle::new().color(color)),
                )
            })
            .collect();
        AnyView::new(tokens)
    }
    #[cfg(not(feature = "web-dom"))]
    {
        let mut coalesced: Vec<(String, ColorRgba)> = Vec::with_capacity(spans.len());
        for span in spans {
            let color = syntax_color(syntax, span.kind);
            let text = span.text(code);
            if let Some((prev_text, prev_color)) = coalesced.last_mut()
                && *prev_color == color
            {
                prev_text.push_str(text);
            } else {
                coalesced.push((text.to_owned(), color));
            }
        }
        let tokens: Vec<AnyView> = coalesced
            .into_iter()
            .map(|(text, color)| AnyView::new(Text(text).style(TypedStyle::new().color(color))))
            .collect();
        AnyView::new(tokens)
    }
}

/// One code line as a single `NvParagraphSpan` root with pre-resolved static style (zero reactive
/// effects per line).
fn code_line_paragraph(tokens: AnyView, style: TypedStyle, prefix: &str) -> Node {
    let inline_root_mod = table_fn(|tx, node| {
        tx.edit::<TextContent>(node).text("");
    });
    Node::new()
        .test_id(format!("{prefix}-code-tokens"))
        .with(inline_root_mod)
        .aria(AriaProps::new().role(AriaRole::Text))
        .style(style)
        .child(tokens)
}
