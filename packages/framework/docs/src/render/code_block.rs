//! Syntax-highlighted code blocks using `nativeview_mdx::highlight_code`, line numbers,
//! highlighted-line accent, theme code font stack, live-region copy feedback, and clipboard copy.

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_mdx::{highlight_code, CodeBlock, HighlightLine};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaLive, AriaRole, Display, Overflow, TextAlign, WhiteSpace};
use nativeview_ui::{accent_indicator, use_theme, with_pressable_states, Separator};
use nativeview_view::{component, AnyView, AriaProps, Node, Show, Text, View};

use crate::hooks::try_use_docs_state;
use crate::render::markdown::{dispatch_standalone_copy, try_use_markdown_callbacks};
use crate::render::{focusable_mod, html_data_attrs, scroll_y};
use crate::theme::syntax_color;

/// Renders a compiled [`nativeview_mdx::CodeBlock`] with syntax tokens, optional title bar, line
/// highlights, and Copy button.
#[component]
pub fn CodeBlockView(block: CodeBlock, block_key: String) -> impl View {
    let custom_lines = try_use_markdown_callbacks()
        .and_then(|c| c.code_highlighter)
        .and_then(|h| h.highlight(block.lang.as_deref(), &block.code, &block.highlight_lines));

    let lines = if let Some(custom) = custom_lines {
        custom
    } else if block.highlighted.is_empty() && !block.code.is_empty() {
        highlight_code(block.lang.as_deref(), &block.code, &block.highlight_lines)
    } else {
        block.highlighted.clone()
    };

    HighlightedCodeView::new(block.code, lines, block_key)
        .lang(block.lang)
        .title(block.title)
        .show_line_numbers(block.show_line_numbers)
}

/// Reusable highlighted code-block component shared by fenced blocks, `<CodeGroup>`, and
/// `LiveDemo` Code tabs.
#[component]
pub fn HighlightedCodeView(
    code: String,
    #[prop(default)] lang: Option<String>,
    #[prop(default)] title: Option<String>,
    lines: Vec<HighlightLine>,
    #[prop(default = false)] show_line_numbers: bool,
    block_key: String,
) -> impl View {
    let state = try_use_docs_state();
    let local_copied = LocalSignal::new(false);

    let copy_tid = format!("docs-code-copy-{block_key}");
    let copy_live_tid = format!("docs-copy-status-{block_key}");
    let frame_tid = format!("docs-code-block-{block_key}");
    let code_for_copy = code.clone();
    let key_for_copy = block_key.clone();
    let key_for_style = block_key.clone();
    let key_for_label = block_key.clone();
    let key_for_fg = block_key.clone();
    let key_for_live = block_key.clone();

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
        Text(fname).style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .font_size(theme.typography.label.size)
                .font_weight(600)
                .font_family(theme.typography.code.family.css())
                .color(theme.text.primary)
        })
    });

    let lang_view = lang_badge.map(|lang_label| {
        Node::new()
            .style(move || {
                let theme = use_theme();
                TypedStyle::new()
                    .padding_xy(6.0, 2.0)
                    .radius(4.0)
                    .bg(theme.surface.subtle)
                    .border(1.0, theme.border.default)
            })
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
                })),
        )
    } else {
        let line_views: Vec<AnyView> = lines
            .into_iter()
            .map(|line| {
                let is_highlighted = line.highlighted;
                let line_no_str = line.line_no.to_string();

                let tokens_view: AnyView = if line.tokens.is_empty() {
                    AnyView::new(Text(" ").style(move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .display(Display::Inline)
                            .font_size(theme.typography.code.size)
                            .font_family(theme.typography.code.family.css())
                            .white_space(WhiteSpace::Pre)
                            .color(theme.syntax.plain)
                    }))
                } else {
                    let spans: Vec<AnyView> = line
                        .tokens
                        .into_iter()
                        .map(|span| {
                            let kind = span.kind;
                            let tok_kind: &'static str = kind.as_str();
                            AnyView::new(
                                Text(span.text)
                                    .with(html_data_attrs(vec![(
                                        "data-token".to_owned(),
                                        tok_kind.to_owned(),
                                    )]))
                                    .style(move || {
                                        let theme = use_theme();
                                        TypedStyle::new()
                                            .display(Display::Inline)
                                            .font_size(theme.typography.code.size)
                                            .font_family(theme.typography.code.family.css())
                                            .white_space(WhiteSpace::Pre)
                                            .color(syntax_color(&theme.syntax, kind))
                                    }),
                            )
                        })
                        .collect();
                    AnyView::new(spans)
                };

                let line_no_view = display_line_numbers.then(|| {
                    Text(line_no_str).style(move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .min_width_px(theme.scaled_control_px(26.0))
                            .flex_shrink(0.0)
                            .font_size(theme.typography.label.size)
                            .font_family(theme.typography.code.family.css())
                            .color(theme.text.secondary)
                            .text_align(TextAlign::Right)
                    })
                });

                let mut row = Node::new()
                    .style(move || {
                        let theme = use_theme();
                        let line_bg = if is_highlighted {
                            theme.status.accent.subtle
                        } else {
                            ColorRgba::TRANSPARENT
                        };
                        TypedStyle::new()
                            .width_pct(100.0)
                            .flex_row()
                            .align_items(FlexAlign::Center)
                            .padding_xy(10.0, 2.0)
                            .gap(8.0)
                            .bg(line_bg)
                    })
                    .child(Node::new().style(move || {
                        let theme = use_theme();
                        let marker_color = if is_highlighted {
                            accent_indicator(&theme)
                        } else {
                            ColorRgba::TRANSPARENT
                        };
                        TypedStyle::new()
                            .width_px(2.0)
                            .height_px(16.0)
                            .flex_shrink(0.0)
                            .bg(marker_color)
                            .radius(1.0)
                    }))
                    .child(line_no_view)
                    .child(
                        Node::new()
                            .test_id("docs-code-tokens")
                            .style(move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .display(Display::Block)
                                    .flex_row()
                                    .flex_grow(1.0)
                                    .white_space(WhiteSpace::Pre)
                                    .line_height_ratio(theme.typography.code.line_height)
                            })
                            .child(tokens_view),
                    );
                if is_highlighted {
                    row = row.with(html_data_attrs(vec![(
                        "data-line-highlighted".to_owned(),
                        "true".to_owned(),
                    )]));
                }
                AnyView::new(row)
            })
            .collect();
        AnyView::new(line_views)
    };

    Node::new()
        .test_id(frame_tid)
        .aria(AriaProps::new().role(AriaRole::CodeBlock).label(a11y_label))
        // Containing block for the absolutely positioned live status below: without it the
        // status resolves against the root and escapes `docs-main-scroll`.
        .style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .position_relative()
                .width_pct(100.0)
                .min_width_px(0.0)
                .overflow_mode(Overflow::Hidden)
                .flex_col()
                .radius(10.0)
                .border(1.0, theme.border.default)
                .bg(theme.surface.sunken)
        })
        // Top bar: optional filename title, language pill, Copy button + polite live status
        .child(
            Node::new()
                .style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .width_pct(100.0)
                        .flex_row()
                        .justify_content(FlexJustify::SpaceBetween)
                        .align_items(FlexAlign::Center)
                        .padding_xy(12.0, 8.0)
                        .bg(theme.surface.base)
                })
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
                                .style(move || {
                                    let theme = use_theme();
                                    let copied = state.map_or_else(
                                        || local_copied.get(),
                                        |s| s.is_code_copied(&key_for_style),
                                    );
                                    let copy_bg = if copied {
                                        theme.status.accent.subtle
                                    } else {
                                        theme.surface.subtle
                                    };
                                    let copy_border = if copied {
                                        theme.status.accent.border
                                    } else {
                                        theme.border.default
                                    };
                                    with_pressable_states(
                                        TypedStyle::new()
                                            .padding_xy(9.0, 4.0)
                                            .radius(6.0)
                                            .bg(copy_bg)
                                            .border(1.0, copy_border),
                                        &theme,
                                        copy_bg,
                                        false,
                                    )
                                })
                                .on_press(move |_| {
                                    if let Some(s) = state {
                                        let _ = s.copy_code(&key_for_copy, &code_for_copy);
                                    } else {
                                        dispatch_standalone_copy(&code_for_copy, local_copied);
                                    }
                                })
                                .child(
                                    Text(move || {
                                        let copied = state.map_or_else(
                                            || local_copied.get(),
                                            |s| s.is_code_copied(&key_for_label),
                                        );
                                        if copied {
                                            "✓ Copied"
                                        } else {
                                            "Copy"
                                        }
                                    })
                                    .style(move || {
                                        let theme = use_theme();
                                        let copied = state.map_or_else(
                                            || local_copied.get(),
                                            |s| s.is_code_copied(&key_for_fg),
                                        );
                                        let copy_fg = if copied {
                                            theme.status.accent.text
                                        } else {
                                            theme.text.secondary
                                        };
                                        TypedStyle::new()
                                            .font_size(theme.typography.caption.size)
                                            .font_weight(600)
                                            .color(copy_fg)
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
                                .child(Show::new(
                                    move || {
                                        state.map_or_else(
                                            || local_copied.get(),
                                            |s| s.is_code_copied(&key_for_live),
                                        )
                                    },
                                    || {
                                        Text("Copied to clipboard").style(move || {
                                            let theme = use_theme();
                                            TypedStyle::new()
                                                .font_size(theme.typography.caption.size)
                                                .color(theme.text.primary)
                                        })
                                    },
                                )),
                        ),
                ),
        )
        .child(Separator::new())
        // Highlighted code lines
        .child(
            Node::new()
                .aria(AriaProps::new().role(AriaRole::Code))
                .with(scroll_y())
                .style(
                    TypedStyle::new()
                        .width_pct(100.0)
                        .min_width_px(0.0)
                        .flex_col()
                        .padding_y(10.0),
                )
                .child(body_view),
        )
}
