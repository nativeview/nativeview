//! Virtualized `CodeEditor` component, reactive controller ([`CodeEditorHandle`],
//! [`use_code_editor`]), piece-table text buffer ([`PieceTable`]), and headless editing engine
//! ([`CodeEditorState`], [`CodeSpan`], [`CodeTokenKind`]).
//!
//! Built directly on `nativeview-virtual-list`'s `LinearLayout` / `SizeModel` and
//! `ForKeyed::range` so 100,000-line source files render in strictly O(viewport) nodes with
//! line-number gutter, active-line highlight, selection highlight, monospace theme font,
//! pluggable syntax token spans, keyboard editing, and Web SSR parity.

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
use nativeview_abi::{ColorRgba, FlexAlign, InteractionEvent};
#[cfg(feature = "virtual-list")]
use nativeview_reactive::{
    batch, create_effect, untrack, Callback, LocalSignal, Memo, Signal, StoredValue,
};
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
use nativeview_virtual_list::ScrollAlign;

#[cfg(feature = "virtual-list")]
use crate::components::interactive::{use_instance_id, InteractionProps};
#[cfg(feature = "virtual-list")]
use crate::components::virtual_window::{
    clamp_scroll, next_nonzero_seq, sanitize_extent, UniformVirtualWindow,
};
#[cfg(feature = "virtual-list")]
use crate::surface::{SurfaceStyleExt, TypedSurfaceStyle, TypedTextStyle};
#[cfg(feature = "virtual-list")]
use crate::theme::{use_theme, FontStack};
#[cfg(feature = "virtual-list")]
use tokens::{build_line_segments_from_spans, RenderedSegment};

#[cfg(feature = "virtual-list")]
#[inline]
fn mono_char_advance_px(font_size: f32) -> f32 {
    (font_size * 0.6).max(1.0)
}

/// Virtualized code editor rendering 100,000+ line source files in strictly O(viewport) nodes
/// via `nativeview_virtual_list`'s [`LinearLayout`] / [`SizeModel`] and [`ForKeyed::range`].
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
    #[prop(default)] read_only: OptProp<bool>,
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
            let ro = untrack(|| read_only.get()).unwrap_or(false);
            use_code_editor_with(
                init_text,
                CodeEditorConfig { read_only: ro, ..CodeEditorConfig::default() },
            )
        }
    };

    // Only override controller read-only state when the `read_only` prop is explicitly supplied.
    create_effect(move || {
        if let Some(ro) = read_only.get() {
            handle.set_read_only(ro);
        }
    });

    let effective_line_height = Memo::new(move || {
        let theme = use_theme();
        let base_h = line_height.get().max(16) as f32;
        theme.scaled_control_px(base_h).round().max(1.0) as u32
    });

    create_effect(move || {
        let vp = sanitize_extent(f64::from(viewport_height.get()));
        let lh = f64::from(effective_line_height.get().max(1));
        let page = ((vp / lh).floor() as usize).max(1);
        handle.with_state_mut(|s| s.set_page_lines(page));
    });

    let line_count_memo = Memo::new(move || handle.line_count());
    let init_lines = untrack(|| line_count_memo.get());
    let init_lh = untrack(|| effective_line_height.get());
    let window = UniformVirtualWindow::new(init_lines, init_lh);

    let scroll_offset = Signal::new(0.0f64);
    let scroll_left = Signal::new(0.0f64);
    let editor_origin_x = StoredValue::new(0.0f32);
    let requested_scroll = LocalSignal::new((None::<f32>, 0u32));

    let sync_scroll = Callback::new(move |next: f64| {
        batch(|| {
            scroll_offset.set(next);
            let (_, cur_seq) = untrack(|| requested_scroll.get());
            requested_scroll.set((Some(next as f32), next_nonzero_seq(cur_seq)));
        });
    });

    // When document shrink or viewport growth clamps `scroll_offset`, keep `requested_scroll` synced.
    create_effect(move || {
        window.sync(line_count_memo.get(), effective_line_height.get());
        let vp = sanitize_extent(f64::from(viewport_height.get()));
        let cur = untrack(|| scroll_offset.get());
        let clamped = clamp_scroll(cur, window.total_height(), vp);
        if (clamped - cur).abs() > f64::EPSILON {
            let _ = sync_scroll.try_call(clamped);
        }
    });

    let slice_memo = Memo::new(move || {
        window.compute(
            line_count_memo.get(),
            effective_line_height.get(),
            scroll_offset.get(),
            f64::from(viewport_height.get()),
            overscan.get(),
        )
    });

    let active_cursor = Memo::new(move || handle.cursor_line_col());
    let active_line = Memo::new(move || active_cursor.get().0);
    let gutter_width_px = Memo::new(move || {
        let digits = line_count_memo.get().max(1).ilog10() as usize + 1;
        let theme = use_theme();
        theme.scaled_control_px((digits.max(2) as f32) * 9.0 + 18.0)
    });

    let scroll_line_into_view = Callback::new(move |line_idx: usize| {
        let vp = untrack(|| f64::from(viewport_height.get()));
        let cur = untrack(|| scroll_offset.get());
        let len = untrack(|| line_count_memo.get());
        let lh = untrack(|| effective_line_height.get());
        let next = untrack(|| window.scroll_to_index(len, lh, cur, vp, line_idx, ScrollAlign::Nearest));
        if (next - cur).abs() > f64::EPSILON {
            let _ = sync_scroll.try_call(next);
        }
    });

    // Reactively scroll the active line into view on both keyboard and programmatic cursor moves.
    create_effect(move || {
        let (line, _) = active_cursor.get();
        let _ = scroll_line_into_view.try_call(line);
    });

    let row_base_id = base_id.clone();
    let rows = ForKeyed::range(
        move || {
            let w = slice_memo.get();
            w.start..w.end
        },
        move |line_idx| {
            let row_tid = format!("{row_base_id}-line-{line_idx}");
            let gutter_tid = format!("{row_base_id}-gutter-{line_idx}");
            let caret_tid = format!("{row_base_id}-caret-{line_idx}");
            let is_active = Memo::new(move || active_line.get() == line_idx);
            let active_col = Memo::new(move || {
                let (l, c) = active_cursor.get();
                (l == line_idx).then_some(c)
            });

            // Split content tokenization from selection so moving a collapsed cursor NEVER
            // re-tokenizes mounted lines, and invoke `LineTokenizer` strictly outside any
            // `RefCell` borrow so re-entrant handle reads inside the tokenizer never panic.
            let line_text_memo = Memo::new(move || {
                let _ = handle.content_rev.get();
                handle.with_state(|s| s.line_str(line_idx).map(Cow::into_owned).unwrap_or_default())
            });
            let tok_for_line = tokenizer.clone();
            let line_tokens_memo = Memo::new(move || {
                let line = line_text_memo.get();
                let raw = tok_for_line
                    .as_ref()
                    .map(|t| t.tokenize(line_idx, &line))
                    .unwrap_or_default();
                let mut resolved = Vec::new();
                resolve_line_spans(&line, &raw, &mut resolved);
                Rc::new(resolved)
            });
            let line_sel_memo = Memo::new(move || {
                let _ = handle.cursor_rev.get();
                handle.with_state(|s| s.line_selection_bytes(line_idx))
            });
            let segments_memo = Memo::new(move || {
                let line = line_text_memo.get();
                let spans = line_tokens_memo.get();
                let sel = line_sel_memo.get();
                build_line_segments_from_spans(&line, &spans, sel)
            });

            let gutter = Show::new(
                move || show_line_numbers.get(),
                move || {
                    let gtid = gutter_tid.clone();
                    let label_num = (line_idx + 1).to_string();
                    Node::new()
                        .test_id(gtid)
                        .aria(AriaProps::new().hidden(true))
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

            let caret_overlay = Show::new(
                move || active_col.get().is_some(),
                move || {
                    let ctid = caret_tid.clone();
                    Node::new()
                        .test_id(ctid)
                        .aria(AriaProps::new().hidden(true))
                        .style(move || {
                            let theme = use_theme();
                            let col = active_col.get().unwrap_or(0);
                            let adv = mono_char_advance_px(theme.typography.code.size);
                            // The caret spans its line row (inset 2px each side), so it follows
                            // the scaled line height.
                            TypedStyle::new()
                                .position_absolute()
                                .inset_left_px((col as f32) * adv)
                                .inset_top_px(2.0)
                                .inset_bottom_px(2.0)
                                .width_px(2.0)
                                .surface(TypedSurfaceStyle {
                                    background: theme.status.accent.text,
                                    ..TypedSurfaceStyle::default()
                                })
                        })
                },
            );

            let line_content = Node::new()
                .style(
                    TypedStyle::new()
                        .position_relative()
                        .flex_row()
                        .flex_grow(1.0)
                        .white_space(WhiteSpace::Pre),
                )
                .child(Match::new(
                    move || segments_memo.get(),
                    move |segs: &Vec<RenderedSegment>| {
                        let mut container = Node::new()
                            .style(TypedStyle::new().flex_row().white_space(WhiteSpace::Pre));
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
                ))
                .child(caret_overlay);

            Node::new()
                .debug_id(row_tid.clone())
                .test_id(row_tid)
                .style(move || {
                    let theme = use_theme();
                    let row_h = effective_line_height.get() as f32;
                    let active = is_active.get();
                    TypedStyle::new()
                        .width_auto()
                        .min_width_pct(100.0)
                        .min_height_px(row_h)
                        .flex_shrink(0.0)
                        .flex_row()
                        .align_items(FlexAlign::Center)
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
                    let ev = cx.event();
                    let shift = ev.shift();
                    let gutter_w = if untrack(|| show_line_numbers.get()) {
                        untrack(|| gutter_width_px.get())
                    } else {
                        0.0
                    };
                    let local_x = ev.x() - editor_origin_x.get() + scroll_left.peek() as f32;
                    let text_x = (local_x - gutter_w).max(0.0);
                    let adv = untrack(|| mono_char_advance_px(use_theme().typography.code.size));
                    let col = (text_x / adv).round() as usize;
                    if handle.set_cursor_line_col(line_idx, col, shift)
                        && let Some(cb) = on_cursor_change
                    {
                        let _ = cb.try_call(handle.with_state(CodeEditorState::cursor_line_col));
                    }
                })
                .child(gutter)
                .child(line_content)
        },
    );

    let top_spacer = Node::new().test_id(top_spacer_id).style(move || {
        TypedStyle::new()
            .width_pct(100.0)
            .min_height_px(slice_memo.get().top_spacer_px)
            .flex_shrink(0.0)
    });
    let bottom_spacer = Node::new().test_id(bottom_spacer_id).style(move || {
        TypedStyle::new()
            .width_pct(100.0)
            .min_height_px(slice_memo.get().bottom_spacer_px)
            .flex_shrink(0.0)
    });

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
                .multiline(true)
                .read_only(move || handle.is_read_only())
                .label(OptTextProp::Derived(Box::new(move || Some(a11y_label.get())))),
        )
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
            let vp = sanitize_extent(f64::from(viewport_height.get())).max(1.0) as f32;
            let base = TypedStyle::new()
                .width_pct(100.0)
                .flex_basis_px(vp)
                .min_height_px(vp)
                .flex_shrink(0.0)
                .flex_col()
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
            nv_style
                .with(|extra| base.merge_opt(extra.as_ref()))
                .overflow_anchor(OverflowAnchor::None)
        })
        .on_layout(move |cx| {
            let ox = cx.event().x();
            if ox.is_finite() {
                editor_origin_x.set(ox);
            }
        })
        .on_scroll(move |cx| {
            let x = f64::from(cx.event().x()).max(0.0);
            if x.is_finite() && (untrack(|| scroll_left.get()) - x).abs() > f64::EPSILON {
                scroll_left.set(x);
            }
            let y = f64::from(cx.event().y());
            let vp = untrack(|| sanitize_extent(f64::from(viewport_height.get())));
            let next = clamp_scroll(y, untrack(|| window.total_height()), vp);
            if (untrack(|| scroll_offset.get()) - next).abs() > f64::EPSILON {
                scroll_offset.set(next);
            }
        })
        .on_key(InteractionEvent::KeyDown, move |cx| {
            let ev = cx.event();
            if ev.is_composing() {
                return;
            }
            let ts_ms = if ev.timestamp().0 != 0 {
                ev.timestamp().0 / 1_000
            } else {
                nativeview_timer::now_ms().max(0.0) as u64
            };
            let key = ev.key();
            let (shift, ctrl, alt, meta) = (ev.shift(), ev.ctrl(), ev.alt(), ev.meta());
            let action = handle.handle_key_at(key, shift, ctrl, alt, meta, ts_ms);
            if action != CodeEditorAction::None {
                cx.stop_propagation();
                let (line, col) = handle.with_state(CodeEditorState::cursor_line_col);
                if action == CodeEditorAction::ContentChanged
                    && let Some(cb) = on_change
                {
                    let _ = cb.try_call(handle.content_rev.peek());
                }
                if matches!(
                    action,
                    CodeEditorAction::CursorMoved
                        | CodeEditorAction::SelectionChanged
                        | CodeEditorAction::ContentChanged
                ) && let Some(cb) = on_cursor_change
                {
                    let _ = cb.try_call((line, col));
                }
            } else if handle.with_state(|s| s.should_consume_key(key, shift, ctrl, alt, meta)) {
                cx.stop_propagation();
            }
        })
        .child((top_spacer, rows, bottom_spacer))
}
