//! Virtualized [`CodeEditor`] component, reactive controller ([`CodeEditorHandle`],
//! [`use_code_editor`]), piece-table text buffer ([`PieceTable`]), and headless editing engine
//! ([`CodeEditorState`], [`CodeSpan`], [`CodeTokenKind`]).
//!
//! Built directly on `virtual_list`'s [`RowHeights`] and [`ForKeyed::range`] so 100,000-line
//! source files render in strictly O(viewport) nodes with line-number gutter, active-line
//! highlight, selection highlight, monospace theme font, pluggable syntax token spans, keyboard
//! editing, and Web SSR parity.

pub mod handle;
pub mod piece_table;
pub mod state;
pub mod tokens;

pub use handle::{use_code_editor, use_code_editor_with, CodeEditorHandle, LineTokenizer};
pub use piece_table::PieceTable;
pub use state::CodeEditorState;
pub use tokens::{
    resolve_line_spans, CodeEditorAction, CodeEditorConfig, CodeSelection, CodeSpan, CodeTokenKind,
};

#[cfg(feature = "virtual-list")]
use std::borrow::Cow;
#[cfg(feature = "virtual-list")]
use std::rc::Rc;

#[cfg(feature = "virtual-list")]
use nativeview_abi::{ColorRgba, InteractionEvent};
#[cfg(feature = "virtual-list")]
use nativeview_reactive::{batch, create_effect, untrack, Callback, LocalSignal, Memo, Signal};
#[cfg(feature = "virtual-list")]
use nativeview_style::TypedStyle;
#[cfg(feature = "virtual-list")]
use nativeview_tables::tables::{
    AriaRole, CursorKind, OverflowAnchor, Scroll, ScrollAxes, TextAlign, WhiteSpace,
};
#[cfg(feature = "virtual-list")]
use nativeview_view::{
    component, table_effect, AriaProps, ForKeyed, Match, ModifierList, Node, OptProp, OptTextProp,
    Prop, ScrollProps, Show, Text, TextProp, View,
};

#[cfg(feature = "virtual-list")]
use crate::components::html_tables::html_data_attrs_mod;
#[cfg(feature = "virtual-list")]
use crate::components::interactive::{use_instance_id, InteractionProps};
#[cfg(feature = "virtual-list")]
use crate::components::virtual_list::{
    next_nonzero_seq, virtual_clamp_scroll, virtual_row_base_style, virtual_sanitize_extent,
    virtual_scroll_to_index, virtual_spacer_node, virtual_viewport_style, RowHeights, ScrollAlign,
};
#[cfg(feature = "virtual-list")]
use crate::surface::{SurfaceStyleExt, TypedSurfaceStyle, TypedTextStyle};
#[cfg(feature = "virtual-list")]
use crate::theme::{use_theme, FontStack};

#[cfg(feature = "virtual-list")]
#[derive(Clone, PartialEq, Eq)]
struct RenderedSegment {
    text: String,
    kind: CodeTokenKind,
    selected: bool,
}

#[cfg(feature = "virtual-list")]
fn clamp_line_boundary(line: &str, idx: usize) -> usize {
    let mut i = idx.min(line.len());
    while i > 0 && !line.is_char_boundary(i) {
        i -= 1;
    }
    i
}

#[cfg(feature = "virtual-list")]
fn build_line_segments(
    line: &str,
    tokenizer: Option<&LineTokenizer>,
    line_idx: usize,
    sel_range: Option<(usize, usize)>,
) -> Vec<RenderedSegment> {
    if line.is_empty() {
        return Vec::new();
    }
    let raw = tokenizer.map(|t| t.tokenize(line_idx, line)).unwrap_or_default();
    let mut resolved = Vec::new();
    resolve_line_spans(line, &raw, &mut resolved);
    let clamped_sel = sel_range.and_then(|(a, b)| {
        let sa = clamp_line_boundary(line, a);
        let sb = clamp_line_boundary(line, b);
        (sa < sb).then_some((sa, sb))
    });

    let mut out = Vec::with_capacity(resolved.len() + 2);
    for span in resolved {
        match clamped_sel {
            Some((sa, sb)) if sa < span.end_byte && sb > span.start_byte => {
                if span.start_byte < sa {
                    out.push(RenderedSegment {
                        text: line[span.start_byte..sa].to_owned(),
                        kind: span.kind,
                        selected: false,
                    });
                }
                let mid_a = span.start_byte.max(sa);
                let mid_b = span.end_byte.min(sb);
                if mid_a < mid_b {
                    out.push(RenderedSegment {
                        text: line[mid_a..mid_b].to_owned(),
                        kind: span.kind,
                        selected: true,
                    });
                }
                if sb < span.end_byte {
                    out.push(RenderedSegment {
                        text: line[sb..span.end_byte].to_owned(),
                        kind: span.kind,
                        selected: false,
                    });
                }
            }
            _ => {
                out.push(RenderedSegment {
                    text: line[span.start_byte..span.end_byte].to_owned(),
                    kind: span.kind,
                    selected: false,
                });
            }
        }
    }
    out
}

/// Virtualized code editor rendering 100,000+ line source files in strictly O(viewport) nodes
/// via [`RowHeights`] and [`ForKeyed::range`].
#[cfg(feature = "virtual-list")]
#[component]
#[allow(clippy::too_many_arguments)]
pub fn CodeEditor(
    #[prop(optional, strip_option)] controller: Option<CodeEditorHandle>,
    #[prop(default)] initial_value: TextProp,
    #[prop(default = 400.0f32)] viewport_height: Prop<f32>,
    #[prop(default = 22u32)] line_height: Prop<u32>,
    #[prop(default = 4usize)] overscan: Prop<usize>,
    #[prop(default = true)] show_line_numbers: Prop<bool>,
    #[prop(default = false)] read_only: Prop<bool>,
    #[prop(optional, strip_option, into)] tokenizer: Option<LineTokenizer>,
    #[prop(optional, strip_option, into)] on_change: Option<Callback<u64>>,
    #[prop(optional, strip_option, into)] on_cursor_change: Option<Callback<(usize, usize)>>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default = "Code editor")] accessibility_label: TextProp,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let viewport_height = viewport_height.into_copy();
    let line_height = line_height.into_copy();
    let overscan = overscan.into_copy();
    let show_line_numbers = show_line_numbers.into_copy();
    let read_only = read_only.into_copy();
    let a11y_label = accessibility_label.into_copy();
    let nv_style = nv_style.into_copy();

    let tid_init = untrack(|| test_id.get()).map(Cow::into_owned);
    let base_id: Rc<str> = use_instance_id("nv-code-editor", tid_init.as_deref()).into();
    let top_spacer_id = format!("{base_id}-top-spacer");
    let bottom_spacer_id = format!("{base_id}-bottom-spacer");

    let handle = match controller {
        Some(existing) => existing,
        None => {
            let init_text = untrack(|| initial_value.get()).into_owned();
            let ro = untrack(|| read_only.get());
            use_code_editor_with(
                init_text,
                CodeEditorConfig { read_only: ro, ..CodeEditorConfig::default() },
            )
        }
    };

    create_effect(move || {
        handle.set_read_only(read_only.get());
    });

    let effective_line_height = Memo::new(move || {
        let theme = use_theme();
        let base_h = line_height.get().max(16) as f32;
        theme.scaled_control_px(base_h).round().max(1.0) as u32
    });

    create_effect(move || {
        let vp = virtual_sanitize_extent(f64::from(viewport_height.get()));
        let lh = f64::from(effective_line_height.get().max(1));
        let page = ((vp / lh).floor() as usize).max(1);
        handle.with_state_mut(|s| s.set_page_lines(page));
    });

    let line_count_memo = Memo::new(move || handle.line_count());
    let heights = Memo::new(move || RowHeights::uniform(line_count_memo.get(), effective_line_height.get()));

    let scroll_offset = Signal::new(0.0f64);
    let requested_scroll = LocalSignal::new((None::<f32>, 0u32));

    create_effect(move || {
        let vp = virtual_sanitize_extent(f64::from(viewport_height.get()));
        let total = heights.with(RowHeights::total_height);
        let cur = untrack(|| scroll_offset.get());
        let clamped = virtual_clamp_scroll(cur, total, vp);
        if (clamped - cur).abs() > f64::EPSILON {
            scroll_offset.set(clamped);
        }
    });

    let slice_memo = Memo::new(move || {
        let vp = virtual_sanitize_extent(f64::from(viewport_height.get()));
        let ov = overscan.get();
        let off = scroll_offset.get();
        heights.with(|h| h.slice(off, vp, ov))
    });

    let active_line = Memo::new(move || handle.cursor_line_col().0);
    let gutter_width_px = Memo::new(move || {
        let digits = line_count_memo.get().max(1).ilog10() as usize + 1;
        let theme = use_theme();
        theme.scaled_control_px((digits.max(2) as f32) * 9.0 + 18.0)
    });

    let scroll_line_into_view = Callback::new(move |line_idx: usize| {
        let vp = untrack(|| virtual_sanitize_extent(f64::from(viewport_height.get())));
        let cur = untrack(|| scroll_offset.get());
        let next = untrack(|| {
            heights.with(|h| virtual_scroll_to_index(h, cur, vp, line_idx, ScrollAlign::Nearest))
        });
        if (next - cur).abs() > f64::EPSILON {
            batch(|| {
                scroll_offset.set(next);
                let (_, cur_seq) = untrack(|| requested_scroll.get());
                requested_scroll.set((Some(next as f32), next_nonzero_seq(cur_seq)));
            });
        }
    });

    let row_base_id = base_id.clone();
    let rows = ForKeyed::range(
        move || {
            let s = slice_memo.get();
            s.start..s.end
        },
        move |line_idx| {
            let row_tid = format!("{row_base_id}-line-{line_idx}");
            let gutter_tid = format!("{row_base_id}-gutter-{line_idx}");
            let is_active = Memo::new(move || active_line.get() == line_idx);
            let tok_for_line = tokenizer.clone();
            let segments_memo = Memo::new(move || {
                let _ = handle.content_rev.get();
                let _ = handle.cursor_rev.get();
                handle.with_state(|s| {
                    let line = s.line_str(line_idx).unwrap_or(Cow::Borrowed(""));
                    let sel = s.line_selection_bytes(line_idx);
                    build_line_segments(&line, tok_for_line.as_ref(), line_idx, sel)
                })
            });

            let gutter = Show::new(
                move || show_line_numbers.get(),
                move || {
                    let gtid = gutter_tid.clone();
                    let label_num = (line_idx + 1).to_string();
                    Node::new()
                        .test_id(gtid)
                        .style(move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .flex_shrink(0.0)
                                .width_px(gutter_width_px.get())
                                .padding_right(theme.spacing.sm)
                                .font_family(FontStack::Mono.css())
                                .white_space(WhiteSpace::Pre)
                        })
                        .child(Text(label_num).style(move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .font_family(FontStack::Mono.css())
                                .text_style(TypedTextStyle {
                                    color: if is_active.get() {
                                        theme.text.primary
                                    } else {
                                        theme.text.tertiary
                                    },
                                    font_size: theme.typography.code.size,
                                    font_weight: 400,
                                    text_align: TextAlign::Right,
                                    opacity: 1.0,
                                })
                        }))
                },
            );

            let line_content = Match::new(
                move || segments_memo.get(),
                move |segs: &Vec<RenderedSegment>| {
                    let mut container = Node::new().style(
                        TypedStyle::new()
                            .flex_row()
                            .flex_grow(1.0)
                            .white_space(WhiteSpace::Pre),
                    );
                    for seg in segs {
                        let kind = seg.kind;
                        let selected = seg.selected;
                        container = container.child(
                            Node::new()
                                .style(move || {
                                    let theme = use_theme();
                                    TypedStyle::new().surface(TypedSurfaceStyle {
                                        background: if selected {
                                            theme.status.accent.subtle
                                        } else {
                                            ColorRgba::TRANSPARENT
                                        },
                                        ..TypedSurfaceStyle::default()
                                    })
                                })
                                .child(Text(seg.text.clone()).style(move || {
                                    let theme = use_theme();
                                    TypedStyle::new()
                                        .font_family(FontStack::Mono.css())
                                        .white_space(WhiteSpace::Pre)
                                        .text_style(TypedTextStyle {
                                            color: kind.color(&theme.syntax),
                                            font_size: theme.typography.code.size,
                                            font_weight: 400,
                                            text_align: TextAlign::Left,
                                            opacity: 1.0,
                                        })
                                })),
                        );
                    }
                    container
                },
            );

            Node::new()
                .debug_id(row_tid.clone())
                .test_id(row_tid)
                .style(move || {
                    let theme = use_theme();
                    let row_h = effective_line_height.get() as f32;
                    let active = is_active.get();
                    virtual_row_base_style(row_h)
                        .padding_right(theme.spacing.sm)
                        .font_family(FontStack::Mono.css())
                        .surface(TypedSurfaceStyle {
                            background: if active {
                                theme.surface.subtle
                            } else {
                                ColorRgba::TRANSPARENT
                            },
                            ..TypedSurfaceStyle::default()
                        })
                })
                .on_press(move |cx| {
                    let shift = cx.event().shift();
                    if handle.set_cursor_line_col(line_idx, 0, shift)
                        && let Some(cb) = on_cursor_change
                    {
                        let _ = cb.try_call(handle.with_state(CodeEditorState::cursor_line_col));
                    }
                })
                .child(gutter)
                .child(line_content)
        },
    );

    let top_spacer = virtual_spacer_node(top_spacer_id, move || {
        slice_memo.with(|s| s.top_spacer_px as f32)
    });
    let bottom_spacer = virtual_spacer_node(bottom_spacer_id, move || {
        slice_memo.with(|s| s.bottom_spacer_px as f32)
    });

    let active_prefix = base_id.clone();
    Node::new()
        .debug_id(base_id.to_string())
        .test_id(base_id.to_string())
        .with(
            InteractionProps::new()
                .tab_index(Some(0i16))
                .captures_text_keys(true),
        )
        .aria(
            AriaProps::new()
                .role(AriaRole::TextBox)
                .label(OptTextProp::Derived(Box::new(move || Some(a11y_label.get()))))
                .active_descendant(OptTextProp::Derived(Box::new(move || {
                    let line = active_line.get();
                    let mounted = slice_memo.with(|s| line >= s.start && line < s.end);
                    mounted.then(|| Cow::Owned(format!("{active_prefix}-line-{line}")))
                }))),
        )
        .with(html_data_attrs_mod(move || {
            let mut pairs = vec![("multiline".to_owned(), "true".to_owned())];
            if read_only.get() {
                pairs.push(("readonly".to_owned(), "true".to_owned()));
            }
            pairs
        }))
        .with(
            ScrollProps::new()
                .axes(ScrollAxes::Both)
                .overflow_anchor(OverflowAnchor::None),
        )
        .with(table_effect(
            move || requested_scroll.get(),
            |tx, node, &(req_y, req_seq)| {
                tx.edit::<Scroll>(node)
                    .requested_scroll_y(req_y)
                    .requested_scroll_seq(req_seq);
            },
        ))
        .with(with)
        .style(move || {
            let theme = use_theme();
            let vp = virtual_sanitize_extent(f64::from(viewport_height.get()));
            let base = virtual_viewport_style(vp, None)
                .font_family(FontStack::Mono.css())
                .cursor(CursorKind::Text)
                .surface(TypedSurfaceStyle {
                    background: theme.surface.sunken,
                    border_width: 1.0,
                    border_color: theme.border.default,
                    border_radius: theme.radius.md,
                    opacity: 1.0,
                    box_shadow: None,
                });
            nv_style.with(|extra| base.merge_opt(extra.as_ref()))
        })
        .on_scroll(move |cx| {
            let y = f64::from(cx.event().y());
            let vp = untrack(|| virtual_sanitize_extent(f64::from(viewport_height.get())));
            let next = untrack(|| heights.with(|h| virtual_clamp_scroll(y, h.total_height(), vp)));
            if (untrack(|| scroll_offset.get()) - next).abs() > f64::EPSILON {
                scroll_offset.set(next);
            }
        })
        .on_key(InteractionEvent::KeyDown, move |cx| {
            let ev = cx.event();
            if ev.is_composing() {
                return;
            }
            let action = handle.handle_key(ev.key(), ev.shift(), ev.ctrl(), ev.alt(), ev.meta());
            if action != CodeEditorAction::None {
                cx.stop_propagation();
                let (line, col) = handle.with_state(CodeEditorState::cursor_line_col);
                let _ = scroll_line_into_view.try_call(line);
                if action == CodeEditorAction::ContentChanged
                    && let Some(cb) = on_change
                {
                    let _ = cb.try_call(handle.content_rev.peek());
                }
                if let Some(cb) = on_cursor_change {
                    let _ = cb.try_call((line, col));
                }
            }
        })
        .child((top_spacer, rows, bottom_spacer))
}
