//! Syntax-highlighted code blocks using `nativeview_mdx::highlight_code`, line numbers, highlighted-line
//! accent, theme code font stack, live-region copy feedback, and clipboard copy.

use dioxus_core_macro::Props;
use nativeview_dioxus::prelude::*;
use nativeview_mdx::{CodeBlock, HighlightLine, highlight_code};
use nativeview_ui::{accent_indicator, with_pressable_states, Separator};

use crate::state::use_docs_state;
use crate::theme::syntax_color;

/// Renders a compiled [`nativeview_mdx::CodeBlock`] with syntax tokens, optional title bar, line highlights, and Copy button.
#[component]
pub fn CodeBlockView(block: CodeBlock, block_key: String) -> Element {
    let lines = if block.highlighted.is_empty() && !block.code.is_empty() {
        highlight_code(block.lang.as_deref(), &block.code, &block.highlight_lines)
    } else {
        block.highlighted.clone()
    };

    rsx! {
        HighlightedCodeView {
            code: block.code,
            lang: block.lang,
            title: block.title,
            lines: lines,
            show_line_numbers: block.show_line_numbers,
            block_key: block_key,
        }
    }
}

/// Reusable highlighted code-block component shared by fenced blocks, `<CodeGroup>`, and `LiveDemo` Code tabs.
#[component]
pub fn HighlightedCodeView(
    code: String,
    #[props(default)] lang: Option<String>,
    #[props(default)] title: Option<String>,
    lines: Vec<HighlightLine>,
    #[props(default = false)] show_line_numbers: bool,
    block_key: String,
) -> Element {
    let mut state = use_docs_state();
    let theme = nativeview_ui::use_theme();
    let snap = state.read();
    let is_copied = snap.is_code_copied(&block_key);
    drop(snap);

    let code_font = theme.typography.code.family.css();
    let copy_label = if is_copied { "✓ Copied" } else { "Copy" };
    let copy_bg = if is_copied {
        theme.status.accent.subtle
    } else {
        theme.surface.subtle
    };
    let copy_fg = if is_copied {
        theme.status.accent.text
    } else {
        theme.text.secondary
    };
    let copy_border = if is_copied {
        theme.status.accent.border
    } else {
        theme.border.default
    };
    let copy_style = with_pressable_states(
        TypedStyle::new()
            .padding_xy(9.0, 4.0)
            .radius(6.0)
            .bg(copy_bg)
            .border(1.0, copy_border),
        &theme,
        copy_bg,
        false,
    );
    let copy_tid = format!("docs-code-copy-{block_key}");
    let copy_live_tid = format!("docs-copy-status-{block_key}");
    let frame_tid = format!("docs-code-block-{block_key}");
    let code_for_copy = code.clone();
    let key_for_copy = block_key.clone();
    let lang_badge = lang
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .map(str::to_string);

    let display_line_numbers = show_line_numbers || lines.iter().any(|l| l.highlighted);

    rsx! {
        view {
            test_id: "{frame_tid}",
            accessibility_role: "codeblock",
            accessibility_label: title.clone().or_else(|| lang_badge.clone()).unwrap_or_else(|| "Code block".to_string()),
            // Containing block for the absolutely positioned live status below: without it the
            // status resolves against the root and escapes `docs-main-scroll`, growing the
            // document so the whole page scrolls alongside the content pane.
            nv_style: TypedStyle::new()
                .position_relative()
                .width_pct(100.0)
                .min_width_px(0.0)
                .overflow_mode(Overflow::Hidden)
                .flex_col()
                .radius(10.0)
                .border(1.0, theme.border.default)
                .bg(theme.surface.sunken),

            // Top bar: optional filename title, language pill, Copy button + polite live status
            view {
                nv_style: TypedStyle::new()
                    .width_pct(100.0)
                    .flex_row()
                    .justify_content(FlexJustify::SpaceBetween)
                    .align_items(FlexAlign::Center)
                    .padding_xy(12.0, 8.0)
                    .bg(theme.surface.base),

                view {
                    nv_style: TypedStyle::new().flex_row().align_items(FlexAlign::Center).gap(8.0),
                    if let Some(ref fname) = title {
                        text {
                            nv_style: TypedStyle::new()
                                .font_size(theme.typography.label.size)
                                .font_weight(600)
                                .font_family(code_font)
                                .color(theme.text.primary),
                            "{fname}"
                        }
                    }
                    if let Some(ref lang_label) = lang_badge {
                        view {
                            nv_style: TypedStyle::new()
                                .padding_xy(6.0, 2.0)
                                .radius(4.0)
                                .bg(theme.surface.subtle)
                                .border(1.0, theme.border.default),
                            text {
                                nv_style: TypedStyle::new().font_size(theme.typography.caption.size).font_weight(600).color(theme.status.info.text),
                                "{lang_label}"
                            }
                        }
                    }
                }

                view {
                    nv_style: TypedStyle::new().flex_row().align_items(FlexAlign::Center).gap(4.0),
                    pressable {
                        test_id: "{copy_tid}",
                        accessibility_role: "button",
                        accessibility_label: "Copy code to clipboard",
                        nv_table: crate::render::html_data_attrs(vec![(
                            "code-copy".to_owned(),
                            "true".to_owned(),
                        )]),
                        nv_style: copy_style,
                        onpress: move |_| {
                            let _ = state.write().copy_code(&key_for_copy, &code_for_copy);
                        },
                        text {
                            nv_style: TypedStyle::new().font_size(theme.typography.caption.size).font_weight(600).color(copy_fg),
                            "{copy_label}"
                        }
                    }
                    view {
                        test_id: "{copy_live_tid}",
                        accessibility_role: "status",
                        aria_live: "polite",
                        nv_style: TypedStyle::new()
                            .position_absolute()
                            .width_px(1.0)
                            .height_px(1.0)
                            .overflow_mode(Overflow::Hidden),
                        if is_copied {
                            text {
                                nv_style: TypedStyle::new().font_size(theme.typography.caption.size).color(theme.text.primary),
                                "Copied to clipboard"
                            }
                        }
                    }
                }
            }

            Separator {}

            // Highlighted code lines
            scrollview {
                accessibility_role: "code",
                nv_style: TypedStyle::new().width_pct(100.0).min_width_px(0.0).flex_col().padding_y(10.0),
                if lines.is_empty() {
                    view {
                        nv_style: TypedStyle::new().padding_x(14.0),
                        text {
                            nv_style: TypedStyle::new()
                                .font_size(theme.typography.code.size)
                                .font_family(code_font)
                                .white_space(WhiteSpace::Pre)
                                .color(theme.syntax.plain),
                            "{code}"
                        }
                    }
                } else {
                    for line in lines {
                        {
                            let line_bg = if line.highlighted {
                                theme.status.accent.subtle
                            } else {
                                ColorRgba::TRANSPARENT
                            };
                            let marker_color = if line.highlighted {
                                accent_indicator(&theme)
                            } else {
                                ColorRgba::TRANSPARENT
                            };
                            let line_no_str = line.line_no.to_string();
                            let is_highlighted = line.highlighted;

                            rsx! {
                                view {
                                    key: "{block_key}-ln-{line.line_no}",
                                    nv_table: nativeview_dioxus::table_attr_fn_with_clear(
                                        move |tx, node| {
                                            if is_highlighted {
                                                tx.edit::<nativeview_web_html::HtmlDataAttrs>(node)
                                                    .entries(Some(
                                                        &nativeview_web_html::DataAttrList::from_pairs(
                                                            vec![(
                                                                "data-line-highlighted".to_owned(),
                                                                "true".to_owned(),
                                                            )],
                                                        ),
                                                    ));
                                            } else if tx
                                                .store()
                                                .has::<nativeview_web_html::HtmlDataAttrs>(node)
                                            {
                                                tx.detach::<nativeview_web_html::HtmlDataAttrs>(node);
                                            }
                                        },
                                        |tx, node| {
                                            tx.detach::<nativeview_web_html::HtmlDataAttrs>(node);
                                        },
                                    ),
                                    nv_style: TypedStyle::new()
                                        .width_pct(100.0)
                                        .flex_row()
                                        .align_items(FlexAlign::Center)
                                        .padding_xy(10.0, 2.0)
                                        .gap(8.0)
                                        .bg(line_bg),

                                    view {
                                        nv_style: TypedStyle::new()
                                            .width_px(2.0)
                                            .height_px(16.0)
                                            .flex_shrink(0.0)
                                            .bg(marker_color)
                                            .radius(1.0),
                                    }

                                    if display_line_numbers {
                                        text {
                                            nv_style: TypedStyle::new()
                                                .min_width_px(theme.scaled_control_px(26.0))
                                                .flex_shrink(0.0)
                                                .font_size(theme.typography.label.size)
                                                .font_family(code_font)
                                                .color(theme.text.secondary)
                                                .text_align(TextAlign::Right),
                                            "{line_no_str}"
                                        }
                                    }

                                    view {
                                        test_id: "docs-code-tokens",
                                        nv_style: TypedStyle::new()
                                            .display(Display::Block)
                                            .flex_row()
                                            .flex_grow(1.0)
                                            .white_space(WhiteSpace::Pre)
                                            .line_height_ratio(theme.typography.code.line_height),
                                        if line.tokens.is_empty() {
                                            text {
                                                nv_style: TypedStyle::new()
                                                    .display(Display::Inline)
                                                    .font_size(theme.typography.code.size)
                                                    .font_family(code_font)
                                                    .white_space(WhiteSpace::Pre)
                                                    .color(theme.syntax.plain),
                                                " "
                                            }
                                        } else {
                                            for (tok_idx, span) in line.tokens.into_iter().enumerate() {
                                                {
                                                    let tok_color = syntax_color(&theme.syntax, span.kind);
                                                    let tok_kind: &'static str = span.kind.as_str();
                                                    rsx! {
                                                        text {
                                                            key: "{block_key}-ln-{line.line_no}-tok-{tok_idx}",
                                                            nv_table: nativeview_dioxus::table_attr_fn_with_clear(
                                                                move |tx, node| {
                                                                    tx.edit::<nativeview_web_html::HtmlDataAttrs>(node)
                                                                        .entries(Some(
                                                                            &nativeview_web_html::DataAttrList::from_pairs(
                                                                                vec![(
                                                                                    "data-token".to_owned(),
                                                                                    tok_kind.to_owned(),
                                                                                )],
                                                                            ),
                                                                        ));
                                                                },
                                                                |tx, node| {
                                                                    tx.detach::<nativeview_web_html::HtmlDataAttrs>(node);
                                                                },
                                                            ),
                                                            nv_style: TypedStyle::new()
                                                                .display(Display::Inline)
                                                                .font_size(theme.typography.code.size)
                                                                .font_family(code_font)
                                                                .white_space(WhiteSpace::Pre)
                                                                .color(tok_color),
                                                            "{span.text}"
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
