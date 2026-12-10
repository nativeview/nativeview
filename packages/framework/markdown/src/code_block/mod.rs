//! Syntax-highlighted code blocks using `nativeview_mdx::highlight_code`, line numbers,
//! highlighted-line accent, theme code font stack, live-region copy feedback, and clipboard copy.

mod ambient;

pub use ambient::{
    has_ambient_code_highlighter, has_matching_ambient_code_highlighter,
    has_mutable_ambient_code_highlighter, highlight_with_ambient_highlighter,
    provide_ambient_code_highlighter, provide_defer_code_highlighting,
    provide_mutable_ambient_code_highlighter, try_use_ambient_code_highlighter,
    AmbientCodeHighlighter,
};

use nativeview_abi::{ColorRgba, FlexAlign};
use nativeview_mdx::{highlight_code, CodeBlock, HighlightLine};
use nativeview_reactive::LocalSignal;
use nativeview_style::{SlotRecipe, StyleSpec, TypedStyle};
use nativeview_tables::tables::{AriaLive, AriaRole, Display, Overflow, WhiteSpace};
use nativeview_ui::{accent_indicator, use_theme, with_pressable_states, Separator};
use nativeview_view::{component, AnyView, AriaProps, Node, Prop, Show, Text, View};

use crate::host::{try_use_markdown_host_context, MarkdownHostContext};
use crate::html::{focusable_mod, html_data_attrs, scroll_y};
use crate::recipes::{
    merge_slot_and_class, try_use_markdown_recipe_theme, CodeBlockRecipe, CodeBlockRecipeProps,
    CodeBlockSlots,
};
use crate::theme::syntax_color;
use crate::view::dispatch_standalone_copy;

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
                ambient.highlight_cached(
                    block.lang.as_deref(),
                    &block.code,
                    &block.highlight_lines,
                )
            }
        } else {
            winner.and_then(|h| {
                h.highlight(
                    block.lang.as_deref(),
                    &block.code,
                    &block.highlight_lines,
                )
            })
        };
        custom.unwrap_or_else(|| {
            if !block.highlighted.is_empty() {
                block.highlighted.clone()
            } else {
                highlight_code(
                    block.lang.as_deref(),
                    &block.code,
                    &block.highlight_lines,
                )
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
    let local_copied = LocalSignal::new(false);
    let class_copy = class.into_copy();
    let recipe_theme = try_use_markdown_recipe_theme();
    let CodeBlockSlots {
        root: slot_root,
        header: slot_header,
        title: slot_title,
        lang_badge: slot_lang_badge,
        copy_button: slot_copy_button,
        copy_label: slot_copy_label,
        body: slot_body,
        line: slot_line,
        line_marker: slot_line_marker,
        line_number: slot_line_number,
    } = slots;

    let resolve_cb = move || {
        let props = CodeBlockRecipeProps::default();
        match recipe_theme {
            Some(sig) => sig.with(|rt| (rt.code_block)(&props)),
            None => CodeBlockRecipe.resolve_slots(&props),
        }
    };

    let copy_tid = format!("docs-code-copy-{block_key}");
    let copy_live_tid = format!("docs-copy-status-{block_key}");
    let frame_tid = format!("docs-code-block-{block_key}");
    let code_for_copy = code.clone();
    let key_for_copy = block_key.clone();
    let key_for_style = block_key.clone();
    let key_for_label = block_key.clone();
    let key_for_fg = block_key.clone();
    let key_for_live = block_key.clone();
    let host_for_style = host.clone();
    let host_for_copy = host.clone();
    let host_for_label = host.clone();
    let host_for_fg = host.clone();
    let host_for_live = host;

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
        let st = slot_title.clone();
        Text(fname)
            .data_slot("md-code-title")
            .class(move || resolve_cb().title.merge(st.clone()))
            .style(move || {
                let theme = use_theme();
                TypedStyle::new()
                    .font_size(theme.typography.label.size)
                    .font_family(theme.typography.code.family.css())
            })
    });

    let lang_view = lang_badge.map(|lang_label| {
        let sl = slot_lang_badge.clone();
        Node::new()
            .data_slot("md-code-lang")
            .class(move || resolve_cb().lang_badge.merge(sl.clone()))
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
                let sl_line = slot_line.clone();
                let sl_marker = slot_line_marker.clone();
                let sl_num = slot_line_number.clone();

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
                    Text(line_no_str)
                        .data_slot("md-code-line-number")
                        .class(move || resolve_cb().line_number.merge(sl_num.clone()))
                        .style(move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .min_width_px(theme.scaled_control_px(26.0))
                                .font_size(theme.typography.label.size)
                                .font_family(theme.typography.code.family.css())
                        })
                });

                let mut row = Node::new()
                    .data_slot("md-code-line")
                    .class(move || resolve_cb().line.merge(sl_line.clone()))
                    .style(move || {
                        if is_highlighted {
                            TypedStyle::new().bg(use_theme().status.accent.subtle)
                        } else {
                            TypedStyle::new()
                        }
                    })
                    .child(
                        Node::new()
                            .data_slot("md-code-line-marker")
                            .class(move || resolve_cb().line_marker.merge(sl_marker.clone()))
                            .style(move || {
                                let theme = use_theme();
                                let marker_color = if is_highlighted {
                                    accent_indicator(&theme)
                                } else {
                                    ColorRgba::TRANSPARENT
                                };
                                TypedStyle::new().bg(marker_color)
                            }),
                    )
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
        .data_slot("md-code-block")
        .aria(AriaProps::new().role(AriaRole::CodeBlock).label(a11y_label))
        .class(move || {
            merge_slot_and_class(resolve_cb().root, slot_root.clone(), class_copy.get())
        })
        .child(
            Node::new()
                .data_slot("md-code-header")
                .class(move || resolve_cb().header.merge(slot_header.clone()))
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
                                    resolve_cb().copy_button.merge(slot_copy_button.clone())
                                })
                                .style(move || {
                                    let theme = use_theme();
                                    let copied = is_code_copied(
                                        host_for_style.as_ref(),
                                        local_copied,
                                        &key_for_style,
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
                                            .bg(copy_bg)
                                            .border(1.0, copy_border),
                                        &theme,
                                        copy_bg,
                                        false,
                                    )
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
                                        if is_code_copied(
                                            host_for_label.as_ref(),
                                            local_copied,
                                            &key_for_label,
                                        ) {
                                            "✓ Copied"
                                        } else {
                                            "Copy"
                                        }
                                    })
                                    .data_slot("md-code-copy-label")
                                    .class(move || {
                                        resolve_cb().copy_label.merge(slot_copy_label.clone())
                                    })
                                    .style(move || {
                                        let theme = use_theme();
                                        let copy_fg = if is_code_copied(
                                            host_for_fg.as_ref(),
                                            local_copied,
                                            &key_for_fg,
                                        ) {
                                            theme.status.accent.text
                                        } else {
                                            theme.text.secondary
                                        };
                                        TypedStyle::new()
                                            .font_size(theme.typography.caption.size)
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
                                        is_code_copied(
                                            host_for_live.as_ref(),
                                            local_copied,
                                            &key_for_live,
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
        .child(
            Node::new()
                .data_slot("md-code-body")
                .aria(AriaProps::new().role(AriaRole::Code))
                .with(scroll_y())
                .class(move || resolve_cb().body.merge(slot_body.clone()))
                .child(body_view),
        )
}
