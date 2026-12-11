//! Syntax-highlighted code blocks using `nativeview_mdx::highlight_code`, line numbers,
//! highlighted-line accent, theme code font stack, live-region copy feedback, and clipboard copy.

mod ambient;

pub use ambient::{
    AmbientCodeHighlighter, has_ambient_code_highlighter, has_matching_ambient_code_highlighter,
    has_mutable_ambient_code_highlighter, highlight_with_ambient_highlighter,
    provide_ambient_code_highlighter, provide_defer_code_highlighting,
    provide_mutable_ambient_code_highlighter, try_use_ambient_code_highlighter,
};

use nativeview_abi::FlexAlign;
use nativeview_mdx::{
    CodeBlock, HighlightLine, HighlightSpan, LinkedRun, highlight_code, highlighted_source,
    overlay_code_refs,
};
use nativeview_reactive::LocalSignal;
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::tables::{
    AlignSelf, AriaLive, AriaRole, Overflow, ScrollAxes, UserSelect, WhiteSpace,
};
use nativeview_ui::{AttributedText, Separator, use_theme};
use nativeview_view::{
    AnyView, AriaProps, Match, Node, Prop, ScrollProps, Show, Text, View, component,
};

use crate::host::{
    CodeReference, MarkdownHostContext, test_id_prefix, try_use_markdown_host_context,
};
use crate::html::{focusable_mod, html_data_attrs};
use crate::recipes::{CodeBlockSlots, CodeStyles, Resolved, code_block_styles};
use crate::theme::syntax_color;
use crate::view::{MarkdownSelectable, dispatch_standalone_copy};

use ambient::{is_code_highlighting_deferred, resolve_active_highlighter};

/// Renders a compiled [`nativeview_mdx::CodeBlock`] with syntax tokens, optional title bar, line
/// highlights, and Copy button.
#[component]
pub fn CodeBlockView(
    /// Compiled MDX code block AST node.
    block: CodeBlock,
    /// Stable key identifying this block for copy-state and test IDs.
    block_key: String,
    /// Optional utility class overrides applied to the code block root.
    #[prop(default)]
    class: Prop<StyleSpec>,
    /// Optional per-slot recipe overrides.
    #[prop(default)]
    slots: CodeBlockSlots,
) -> impl View {
    let lines = if block.code.is_empty()
        || (is_code_highlighting_deferred() && block.highlighted.is_empty())
    {
        Vec::new()
    } else {
        let (winner, matching_ambient) = resolve_active_highlighter();
        let custom = if let Some(ambient) = matching_ambient {
            if ambient.prehighlighted_at_parse() && !block.highlighted.is_empty() {
                Some(block.highlighted.clone())
            } else {
                ambient.highlight_cached(block.lang.as_deref(), &block.code, &block.highlight_lines)
            }
        } else {
            winner.and_then(|h| {
                h.highlight(block.lang.as_deref(), &block.code, &block.highlight_lines)
            })
        };
        custom.unwrap_or_else(|| {
            if !block.highlighted.is_empty() {
                block.highlighted.clone()
            } else {
                highlight_code(block.lang.as_deref(), &block.code, &block.highlight_lines)
            }
        })
    };

    HighlightedCodeView::new(block.code, lines, block_key)
        .lang(block.lang)
        .title(block.title)
        .show_line_numbers(block.show_line_numbers)
        .class(class)
        .slots(slots)
}

fn is_code_copied(
    host: Option<&MarkdownHostContext>,
    local_copied: LocalSignal<bool>,
    key: &str,
) -> bool {
    host.and_then(|h| h.is_code_copied(key))
        .unwrap_or_else(|| local_copied.get())
}

/// Reusable highlighted code-block component shared by fenced blocks, `<CodeGroup>`, and
/// host demo code panels.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn HighlightedCodeView(
    /// Raw source code copied when the Copy button is pressed.
    code: String,
    /// Optional language tag displayed in the header badge.
    #[prop(default)]
    lang: Option<String>,
    /// Optional filename or caption displayed in the header.
    #[prop(default)]
    title: Option<String>,
    /// Pre-highlighted lines (falls back to raw `code` when empty).
    lines: Vec<HighlightLine>,
    /// Whether to display right-aligned line numbers.
    #[prop(default = false)]
    show_line_numbers: bool,
    /// Stable key identifying this block for copy-state and test IDs.
    block_key: String,
    /// Optional utility class overrides applied to the root container.
    #[prop(default)]
    class: Prop<StyleSpec>,
    /// Optional per-slot recipe overrides.
    #[prop(default)]
    slots: CodeBlockSlots,
) -> impl View {
    let host = try_use_markdown_host_context();
    let selectable = MarkdownSelectable::ambient();
    let local_copied = LocalSignal::new(false);
    let styles = code_block_styles(slots);
    let prefix = test_id_prefix();

    let copy_tid = format!("{prefix}-code-copy-{block_key}");
    let copy_live_tid = format!("{prefix}-copy-status-{block_key}");
    let frame_tid = format!("{prefix}-code-block-{block_key}");
    let code_for_copy = code.clone();
    let key_for_copy = block_key.clone();
    let host_for_copy = host.clone();
    // Copied state: host-tracked when the host reports one, else local.
    let host_for_refs = host.clone();
    let copied = move || is_code_copied(host.as_ref(), local_copied, &block_key);
    let copied_for_button = copied.clone();
    let copied_for_label = copied.clone();
    let copied_for_text = copied.clone();
    let button_styles = styles.clone();
    let label_styles = styles.clone();

    let lang_badge = lang
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .map(str::to_string);
    let a11y_label = title
        .clone()
        .or_else(|| lang_badge.clone())
        .unwrap_or_else(|| "Code block".to_string());

    let display_line_numbers = show_line_numbers || lines.iter().any(|l| l.highlighted);

    let title_view = title.map(|fname| {
        Text(fname)
            .data_slot("md-code-title")
            .class(styles.class(|s| &s.slots.title))
            .style(move || {
                let theme = use_theme();
                TypedStyle::new()
                    .font_size(theme.typography.label.size)
                    .font_family(theme.typography.code.family.css())
            })
    });

    let lang_view = lang_badge.map(|lang_label| {
        Node::new()
            .data_slot("md-code-lang")
            .class(styles.class(|s| &s.slots.lang_badge))
            .child(Text(lang_label).style(move || {
                let theme = use_theme();
                TypedStyle::new()
                    .font_size(theme.typography.caption.size)
                    .font_weight(600)
                    .color(theme.status.info.text)
            }))
    });

    let body_view: AnyView = if lines.is_empty() {
        AnyView::new(
            Node::new()
                .style(TypedStyle::new().padding_x(14.0))
                .child(Text(code).style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .font_size(theme.typography.code.size)
                        .font_family(theme.typography.code.family.css())
                        .white_space(WhiteSpace::Pre)
                        .color(theme.syntax.plain)
                        .user_select(selectable.user_select())
                })),
        )
    } else {
        let body = CodeLines {
            gutter_digits: lines
                .iter()
                .map(|l| l.line_no)
                .max()
                .unwrap_or(0)
                .to_string()
                .len(),
            line_numbers: display_line_numbers,
            styles: styles.clone(),
            selectable,
            prefix,
        };
        // Host references (e.g. API links) re-resolve when the host's data revision changes.
        match host_for_refs.filter(|_| lang.as_deref().is_some_and(|l| !l.trim().is_empty())) {
            Some(host) => AnyView::new(Match::new(
                {
                    let host = host.clone();
                    move || host.inline_code_revision()
                },
                move |_: &u64| {
                    let refs = host.code_references(lang.as_deref(), &highlighted_source(&lines));
                    body.render(&lines, &refs)
                },
            )),
            None => body.render(&lines, &[]),
        }
    };

    Node::new()
        .test_id(frame_tid)
        .data_slot("md-code-block")
        .aria(AriaProps::new().role(AriaRole::CodeBlock).label(a11y_label))
        .class(styles.class_with(|s| &s.slots.root, class.into_copy()))
        .child(
            Node::new()
                .data_slot("md-code-header")
                .class(styles.class(|s| &s.slots.header))
                .style(TypedStyle::new().user_select(UserSelect::None))
                .child(
                    Node::new()
                        .style(
                            TypedStyle::new()
                                .flex_row()
                                .align_items(FlexAlign::Center)
                                .gap(8.0),
                        )
                        .child(title_view)
                        .child(lang_view),
                )
                .child(
                    Node::new()
                        .style(
                            TypedStyle::new()
                                .flex_row()
                                .align_items(FlexAlign::Center)
                                .gap(4.0),
                        )
                        .child(
                            Node::new()
                                .test_id(copy_tid)
                                .data_slot("md-code-copy")
                                .aria(
                                    AriaProps::new()
                                        .role(AriaRole::Button)
                                        .label("Copy code to clipboard"),
                                )
                                .with(focusable_mod())
                                .with(html_data_attrs(vec![(
                                    "code-copy".to_owned(),
                                    "true".to_owned(),
                                )]))
                                .class(move || {
                                    button_styles.with(|s| {
                                        if copied_for_button() {
                                            s.copied_button.clone()
                                        } else {
                                            s.slots.copy_button.clone()
                                        }
                                    })
                                })
                                .on_press(move |_| {
                                    if host_for_copy
                                        .as_ref()
                                        .is_some_and(|h| h.copy_code(&key_for_copy, &code_for_copy))
                                    {
                                        return;
                                    }
                                    dispatch_standalone_copy(&code_for_copy, local_copied);
                                })
                                .child(
                                    Text(move || {
                                        if copied_for_text() {
                                            "✓ Copied"
                                        } else {
                                            "Copy"
                                        }
                                    })
                                    .data_slot("md-code-copy-label")
                                    .class(move || {
                                        label_styles.with(|s| {
                                            if copied_for_label() {
                                                s.copied_label.clone()
                                            } else {
                                                s.slots.copy_label.clone()
                                            }
                                        })
                                    })
                                    .style(move || {
                                        TypedStyle::new()
                                            .font_size(use_theme().typography.caption.size)
                                    }),
                                ),
                        )
                        .child(
                            Node::new()
                                .test_id(copy_live_tid)
                                .aria(
                                    AriaProps::new()
                                        .role(AriaRole::Status)
                                        .live(AriaLive::Polite),
                                )
                                .style(
                                    TypedStyle::new()
                                        .position_absolute()
                                        .width_px(1.0)
                                        .height_px(1.0)
                                        .overflow_mode(Overflow::Hidden),
                                )
                                .child(Show::new(copied, || {
                                    Text("Copied to clipboard").style(move || {
                                        let theme = use_theme();
                                        TypedStyle::new()
                                            .font_size(theme.typography.caption.size)
                                            .color(theme.text.primary)
                                    })
                                })),
                        ),
                ),
        )
        .child(Separator::new())
        .child(
            Node::new()
                .data_slot("md-code-body")
                .aria(AriaProps::new().role(AriaRole::Code))
                .with(ScrollProps::new().axes(ScrollAxes::Horizontal))
                .class(styles.class(|s| &s.slots.body))
                .style(TypedStyle::new().overflow_x(Overflow::Auto))
                .child(
                    // Content-width column: lines never wrap (`WhiteSpace::Pre`), so the column
                    // grows to the longest line and the body scrolls horizontally, while
                    // `min-width: 100%` keeps short blocks and highlight rows full-width.
                    Node::new()
                        .test_id(format!("{prefix}-code-lines"))
                        .style(
                            TypedStyle::new()
                                .flex_col()
                                .flex_shrink(0.0)
                                .align_self(AlignSelf::FlexStart)
                                .min_width_pct(100.0),
                        )
                        .child(body_view),
                ),
        )
}

/// Line-number gutter width fitting `digits` monospace digits (at least the 2-digit default), so
/// 4+ digit snippets stay aligned.
fn gutter_width(theme: &nativeview_ui::Theme, digits: usize) -> f32 {
    let digit_w = theme.typography.label.size * 0.62;
    theme
        .scaled_control_px(26.0)
        .max(digit_w * digits as f32 + theme.scaled_control_px(6.0))
}

/// Line rows of a highlighted code body (gutter, highlight marker, token paragraph).
struct CodeLines {
    gutter_digits: usize,
    line_numbers: bool,
    styles: Resolved<CodeStyles>,
    selectable: MarkdownSelectable,
    prefix: &'static str,
}

impl CodeLines {
    /// Rows of `lines`, wrapping the tokens each of `refs` covers in its host link chrome.
    fn render(&self, lines: &[HighlightLine], refs: &[CodeReference]) -> AnyView {
        let ranges: Vec<_> = refs.iter().map(|r| r.range.clone()).collect();
        let runs = overlay_code_refs(lines, &ranges);
        let rows: Vec<AnyView> = lines
            .iter()
            .zip(runs)
            .map(|(line, runs)| self.row(line, runs, refs))
            .collect();
        AnyView::new(rows)
    }

    fn row(&self, line: &HighlightLine, runs: Vec<LinkedRun>, refs: &[CodeReference]) -> AnyView {
        let styles = &self.styles;
        let tokens_view: AnyView = if runs.is_empty() {
            AnyView::new(Text(" ").style(move || TypedStyle::new().color(use_theme().syntax.plain)))
        } else {
            let spans: Vec<AnyView> = runs
                .into_iter()
                .map(|run| {
                    let tokens: Vec<AnyView> = run.spans.into_iter().map(token_view).collect();
                    let tokens = AnyView::new(tokens);
                    // Every piece of one reference sits inside a single link.
                    match run.link.and_then(|i| refs.get(i)) {
                        Some(reference) => (reference.wrap)(tokens),
                        None => tokens,
                    }
                })
                .collect();
            AnyView::new(spans)
        };
        let gutter_digits = self.gutter_digits;
        let line_no_view = self.line_numbers.then(|| {
            Text(line.line_no.to_string())
                .data_slot("md-code-line-number")
                .class(styles.class(|s| &s.slots.line_number))
                .style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .min_width_px(gutter_width(&theme, gutter_digits))
                        .font_size(theme.typography.label.size)
                        .font_family(theme.typography.code.family.css())
                        .user_select(UserSelect::None)
                })
        });
        let (line_class, marker_class) = if line.highlighted {
            (
                styles.class(|s| &s.highlighted_line),
                styles.class(|s| &s.highlighted_marker),
            )
        } else {
            (
                styles.class(|s| &s.slots.line),
                styles.class(|s| &s.slots.line_marker),
            )
        };
        let mut row = Node::new()
            .data_slot("md-code-line")
            .class(line_class)
            .child(
                Node::new()
                    .data_slot("md-code-line-marker")
                    .class(marker_class)
                    .style(TypedStyle::new().user_select(UserSelect::None)),
            )
            .child(line_no_view)
            .child(code_line_paragraph(
                tokens_view,
                self.selectable,
                self.prefix,
            ));
        if line.highlighted {
            row = row.with(html_data_attrs(vec![(
                "data-line-highlighted".to_owned(),
                "true".to_owned(),
            )]));
        }
        AnyView::new(row)
    }
}

/// One syntax-colored token of a code line.
fn token_view(span: HighlightSpan) -> AnyView {
    let kind = span.kind;
    AnyView::new(
        Text(span.text)
            .with(html_data_attrs(vec![(
                "data-token".to_owned(),
                kind.as_str().to_owned(),
            )]))
            .style(move || TypedStyle::new().color(syntax_color(&use_theme().syntax, kind))),
    )
}

/// One code line as a single `NvParagraphSpan` root: syntax tokens are inline runs sharing the
/// code font, `WhiteSpace::Pre` (no wrapping), and the ambient selection policy.
fn code_line_paragraph(
    tokens: AnyView,
    selectable: MarkdownSelectable,
    prefix: &str,
) -> AttributedText {
    AttributedText::new()
        .test_id(format!("{prefix}-code-tokens"))
        .children(tokens)
        .nv_style(move || {
            let theme = use_theme();
            Some(
                TypedStyle::new()
                    .flex_grow(1.0)
                    .flex_shrink(0.0)
                    .font_size(theme.typography.code.size)
                    .font_family(theme.typography.code.family.css())
                    .line_height_ratio(theme.typography.code.line_height)
                    .white_space(WhiteSpace::Pre)
                    .color(theme.syntax.plain)
                    .user_select(selectable.user_select()),
            )
        })
}
