//! Composable [`DiffView`] component rendering Unified and Split diffs using OKLCH [`crate::Theme`]
//! tokens, collapsible context ranges, and hunk-to-hunk navigation.

use std::borrow::Cow;

use nativeview_abi::{FlexAlign, FlexDirection, FlexJustify, InteractionEvent};
use nativeview_interop::traits::UiDensity;
use nativeview_reactive::{create_effect, untrack, Callback, CopyProp};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, CursorKind, Overflow};
use nativeview_view::{
    component, AriaProps, For, IntoAnyView, ModifierList, Node, OptProp, OptTextProp, Prop, Show,
    Text, View,
};

use crate::components::actions::is_activation_key;
use crate::components::interactive::{with_pressable_states, InteractionProps};
use crate::theme::{use_theme, FontStack};

use crate::components::diff_view::engine::{DiffBlock, DiffHunk, DiffRow};
use crate::components::diff_view::rows::{effective_row_pad_y, render_diff_row};
use crate::components::diff_view::state::{
    use_diff_view, DiffViewHandle, DiffViewLabels, DiffViewMode,
};

/// Composable unified and side-by-side split diff viewer with collapsible unchanged context
/// ranges, line numbers, summary stats, and hunk navigation.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn DiffView(
    /// Optional external [`DiffViewHandle`] from [`use_diff_view`]. When omitted, an internal
    /// handle is created from `before`, `after`, and `context_lines`.
    #[prop(optional, strip_option)]
    handle: Option<DiffViewHandle>,
    /// Original text used when `handle` is not supplied (or reactively synced into the internal handle).
    #[prop(default)]
    before: OptTextProp,
    /// Modified text used when `handle` is not supplied (or reactively synced into the internal handle).
    #[prop(default)]
    after: OptTextProp,
    /// Number of unchanged context lines surrounding each hunk (default `3`).
    #[prop(default = 3)]
    context_lines: Prop<usize>,
    /// Optional initial or controlled [`DiffViewMode`].
    #[prop(default)]
    mode: OptProp<DiffViewMode>,
    /// Optional label for the old side header in split view.
    #[prop(default)]
    old_label: OptTextProp,
    /// Optional label for the new side header in split view.
    #[prop(default)]
    new_label: OptTextProp,
    /// Show 1-based line number gutters (default `true`).
    #[prop(default = true)]
    show_line_numbers: Prop<bool>,
    /// Show summary stats, hunk navigation, and mode toggle toolbar (default `true`).
    #[prop(default = true)]
    show_toolbar: Prop<bool>,
    /// Optional density override (`Compact` / `Comfortable` / `Spacious`).
    #[prop(default)]
    density: OptProp<UiDensity>,
    /// Optional localized UI and ARIA labels (defaults to [`DiffViewLabels::default`]).
    #[prop(default)]
    labels: OptProp<DiffViewLabels>,
    /// Accessible label for the diff region (defaults to [`DiffViewLabels::default_aria_label`]).
    #[prop(default)]
    aria_label: OptTextProp,
    /// Invoked whenever hunk navigation moves to a new active hunk.
    #[prop(optional, strip_option, into)]
    on_hunk_change: Option<Callback<usize>>,
    /// Invoked whenever the user switches between `Unified` and `Split` modes.
    #[prop(optional, strip_option, into)]
    on_mode_change: Option<Callback<DiffViewMode>>,
    /// Optional `test_id` for automated tests.
    #[prop(default)]
    test_id: OptTextProp,
    /// Optional inline style overrides.
    #[prop(default)]
    nv_style: OptProp<TypedStyle>,
    /// Optional extra node modifiers.
    #[prop(default)]
    with: ModifierList,
) -> impl View {
    let before_copy = before.into_copy();
    let after_copy = after.into_copy();
    let context_copy = context_lines.into_copy();
    let mode_copy = mode.into_copy();
    let old_label_copy = old_label.into_copy();
    let new_label_copy = new_label.into_copy();
    let show_lines_copy = show_line_numbers.into_copy();
    let show_toolbar_copy = show_toolbar.into_copy();
    let density_copy = density.into_copy();
    let labels_copy = labels.into_copy();
    let aria_label_copy = aria_label.into_copy();
    let nv_style_copy = nv_style.into_copy();

    let owns_handle = handle.is_none();
    let diff_handle = handle.unwrap_or_else(|| {
        untrack(|| {
            let o = before_copy.get().unwrap_or(Cow::Borrowed(""));
            let n = after_copy.get().unwrap_or(Cow::Borrowed(""));
            let h = use_diff_view(&o, &n, context_copy.get());
            if let Some(m) = mode_copy.get() {
                h.set_mode(m);
            }
            h
        })
    });

    if owns_handle && (before_copy.is_reactive() || after_copy.is_reactive()) {
        create_effect(move || {
            let o = before_copy.get().unwrap_or(Cow::Borrowed(""));
            let n = after_copy.get().unwrap_or(Cow::Borrowed(""));
            diff_handle.update_texts(&o, &n);
        });
    }
    if mode_copy.is_reactive() {
        create_effect(move || {
            if let Some(m) = mode_copy.get()
                && untrack(|| diff_handle.mode()) != m
            {
                diff_handle.set_mode(m);
            }
        });
    }

    let region_aria = OptTextProp::Derived(Box::new(move || {
        Some(
            aria_label_copy
                .get()
                .unwrap_or_else(|| resolve_labels(labels_copy).default_aria_label),
        )
    }));

    let toolbar = Show::new(
        move || show_toolbar_copy.get(),
        move || render_toolbar(diff_handle, density_copy, labels_copy, on_hunk_change, on_mode_change),
    );

    let split_headers = Show::new(
        move || {
            diff_handle.mode() == DiffViewMode::Split
                && (old_label_copy.get().is_some() || new_label_copy.get().is_some())
        },
        move || render_split_headers(old_label_copy, new_label_copy, labels_copy),
    );

    let empty_state = Show::new(
        move || {
            diff_handle.stats().hunk_count == 0
                && diff_handle.with_state(|s| s.document().blocks.is_empty())
        },
        move || {
            Node::new()
                .test_id("diff-view-empty")
                .data_slot("diff-view-empty")
                .aria(AriaProps::new().role(AriaRole::Status))
                .style(move || {
                    let t = use_theme();
                    TypedStyle::new()
                        .padding(t.spacing.lg)
                        .color(t.text.tertiary)
                        .font_size(t.typography.ui.size)
                })
                .child(Text(move || resolve_labels(labels_copy).empty))
        },
    );

    let blocks_list = For::new(
        move || {
            diff_handle.with_state(|s| {
                let doc_rev = s.doc_rev();
                s.document()
                    .blocks
                    .iter()
                    .enumerate()
                    .map(|(idx, block)| ((doc_rev, idx), block.clone()))
                    .collect::<Vec<((u64, usize), DiffBlock)>>()
            })
        },
        |(key, _): &((u64, usize), DiffBlock)| *key,
        move |entry_sig| {
            let (_, block) = entry_sig.get();
            match block {
                DiffBlock::Collapsed(range) => render_collapsed_block(
                    diff_handle,
                    range.id,
                    range.rows,
                    show_lines_copy,
                    density_copy,
                    labels_copy,
                )
                .into_any_view(),
                DiffBlock::Hunk(hunk) => {
                    render_hunk_block(diff_handle, hunk, show_lines_copy, density_copy)
                        .into_any_view()
                }
            }
        },
    );

    Node::new()
        .test_id(test_id)
        .data_slot("diff-view")
        .with(with)
        .aria(AriaProps::new().role(AriaRole::Region).label(region_aria))
        .style(move || {
            let t = use_theme();
            TypedStyle::new()
                .flex_direction(FlexDirection::Column)
                .bg(t.surface.base)
                .border(1.0, t.border.default)
                .radius(t.radius.lg)
                .overflow(Overflow::Hidden)
                .merge_opt(nv_style_copy.get().as_ref())
        })
        .child(toolbar)
        .child(split_headers)
        .child(empty_state)
        .child(blocks_list)
}

#[inline]
fn resolve_labels(labels: CopyProp<Option<DiffViewLabels>>) -> DiffViewLabels {
    labels.get().unwrap_or_default()
}

fn render_toolbar(
    handle: DiffViewHandle,
    density: CopyProp<Option<UiDensity>>,
    labels: CopyProp<Option<DiffViewLabels>>,
    on_hunk_change: Option<Callback<usize>>,
    on_mode_change: Option<Callback<DiffViewMode>>,
) -> impl View {
    let prev_btn = toolbar_pill(
        "diff-prev-hunk",
        move || resolve_labels(labels).prev_aria,
        move || resolve_labels(labels).prev,
        move || handle.stats().hunk_count == 0,
        move || false,
        move || {
            if let Some(idx) = handle.prev_hunk()
                && let Some(cb) = on_hunk_change
            {
                let _ = cb.try_call(idx);
            }
        },
    );
    let next_btn = toolbar_pill(
        "diff-next-hunk",
        move || resolve_labels(labels).next_aria,
        move || resolve_labels(labels).next,
        move || handle.stats().hunk_count == 0,
        move || false,
        move || {
            if let Some(idx) = handle.next_hunk()
                && let Some(cb) = on_hunk_change
            {
                let _ = cb.try_call(idx);
            }
        },
    );
    let unified_btn = toolbar_pill(
        "diff-mode-unified",
        move || resolve_labels(labels).unified_aria,
        move || resolve_labels(labels).unified,
        move || false,
        move || handle.mode() == DiffViewMode::Unified,
        move || {
            handle.set_mode(DiffViewMode::Unified);
            if let Some(cb) = on_mode_change {
                let _ = cb.try_call(DiffViewMode::Unified);
            }
        },
    );
    let split_btn = toolbar_pill(
        "diff-mode-split",
        move || resolve_labels(labels).split_aria,
        move || resolve_labels(labels).split,
        move || false,
        move || handle.mode() == DiffViewMode::Split,
        move || {
            handle.set_mode(DiffViewMode::Split);
            if let Some(cb) = on_mode_change {
                let _ = cb.try_call(DiffViewMode::Split);
            }
        },
    );

    let stats_group = Node::new()
        .data_slot("diff-stats")
        .style(move || {
            let t = use_theme();
            TypedStyle::new()
                .flex_direction(FlexDirection::Row)
                .align_items(FlexAlign::Center)
                .gap(t.spacing.sm)
        })
        .child(
            Node::new()
                .test_id("diff-stat-added")
                .style(move || {
                    let t = use_theme();
                    TypedStyle::new()
                        .padding_xy(6.0, 2.0)
                        .radius(t.radius.sm)
                        .bg(t.status.success.subtle)
                        .color(t.status.success.text)
                        .font_family(FontStack::Mono.css())
                        .font_size(t.typography.caption.size)
                        .font_weight(600)
                })
                .child(Text(move || format!("+{}", handle.stats().added_lines))),
        )
        .child(
            Node::new()
                .test_id("diff-stat-removed")
                .style(move || {
                    let t = use_theme();
                    TypedStyle::new()
                        .padding_xy(6.0, 2.0)
                        .radius(t.radius.sm)
                        .bg(t.status.danger.subtle)
                        .color(t.status.danger.text)
                        .font_family(FontStack::Mono.css())
                        .font_size(t.typography.caption.size)
                        .font_weight(600)
                })
                .child(Text(move || format!("-{}", handle.stats().removed_lines))),
        )
        .child(
            Text(move || {
                let stats = handle.stats();
                resolve_labels(labels).format_hunk_counter(handle.active_hunk(), stats.hunk_count)
            })
            .test_id("diff-hunk-counter")
            .style(move || {
                let t = use_theme();
                TypedStyle::new()
                    .color(t.text.secondary)
                    .font_size(t.typography.caption.size)
            }),
        );

    let controls_group = Node::new()
        .style(move || {
            let t = use_theme();
            TypedStyle::new()
                .flex_direction(FlexDirection::Row)
                .align_items(FlexAlign::Center)
                .gap(t.spacing.xs)
        })
        .child(prev_btn)
        .child(next_btn)
        .child(unified_btn)
        .child(split_btn);

    Node::new()
        .test_id("diff-view-toolbar")
        .data_slot("diff-view-toolbar")
        .aria(
            AriaProps::new()
                .role(AriaRole::Group)
                .label(move || resolve_labels(labels).controls_aria),
        )
        .style(move || {
            let t = use_theme();
            let py = effective_row_pad_y(&t, density.get()) + t.spacing.xs;
            TypedStyle::new()
                .flex_direction(FlexDirection::Row)
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::SpaceBetween)
                .padding_xy(t.spacing.md, py)
                .bg(t.surface.subtle)
                .border_bottom_width(1.0)
                .border_bottom_color(t.border.subtle)
                .gap(t.spacing.sm)
        })
        .child(stats_group)
        .child(controls_group)
}

fn toolbar_pill(
    tid: &'static str,
    label_aria: impl Fn() -> Cow<'static, str> + 'static,
    text: impl Fn() -> Cow<'static, str> + 'static,
    disabled: impl Fn() -> bool + Copy + 'static,
    active: impl Fn() -> bool + Copy + 'static,
    on_activate: impl Fn() + Copy + 'static,
) -> impl View {
    Node::new()
        .test_id(tid)
        .aria(AriaProps::new().role(AriaRole::Button).label(label_aria))
        .with(
            InteractionProps::new()
                .disabled(disabled)
                .focusable(move || !disabled())
                .tab_index(move || Some(if disabled() { -1i16 } else { 0i16 })),
        )
        .on_press(move |_| {
            if !disabled() {
                on_activate();
            }
        })
        .on_key(InteractionEvent::KeyDown, move |cx| {
            if !disabled() && is_activation_key(cx.event()) {
                cx.stop_propagation();
                on_activate();
            }
        })
        .style(move || {
            let t = use_theme();
            let is_active = active();
            let is_disabled = disabled();
            let bg = if is_active {
                t.status.accent.subtle
            } else {
                t.surface.base
            };
            let fg = if is_active {
                t.status.accent.text
            } else {
                t.text.primary
            };
            let border = if is_active {
                t.status.accent.border
            } else {
                t.border.default
            };
            let base = TypedStyle::new()
                .padding_xy(8.0, 3.0)
                .radius(t.radius.sm)
                .bg(bg)
                .border(1.0, border)
                .color(fg)
                .font_size(t.typography.caption.size)
                .font_weight(500);
            with_pressable_states(base, &t, bg, is_disabled)
        })
        .child(Text(text))
}

fn render_split_headers(
    old_label: CopyProp<Option<Cow<'static, str>>>,
    new_label: CopyProp<Option<Cow<'static, str>>>,
    labels: CopyProp<Option<DiffViewLabels>>,
) -> impl View {
    Node::new()
        .data_slot("diff-split-headers")
        .style(move || {
            let t = use_theme();
            TypedStyle::new()
                .flex_direction(FlexDirection::Row)
                .bg(t.surface.sunken)
                .border_bottom_width(1.0)
                .border_bottom_color(t.border.subtle)
        })
        .child(
            Node::new()
                .style(move || {
                    let t = use_theme();
                    TypedStyle::new()
                        .width_pct(50.0)
                        .padding_xy(t.spacing.md, t.spacing.xs)
                        .border_right_width(1.0)
                        .border_right_color(t.border.subtle)
                        .color(t.text.secondary)
                        .font_size(t.typography.caption.size)
                        .font_weight(600)
                })
                .child(Text(move || {
                    old_label
                        .get()
                        .unwrap_or_else(|| resolve_labels(labels).default_old_label)
                })),
        )
        .child(
            Node::new()
                .style(move || {
                    let t = use_theme();
                    TypedStyle::new()
                        .width_pct(50.0)
                        .padding_xy(t.spacing.md, t.spacing.xs)
                        .color(t.text.secondary)
                        .font_size(t.typography.caption.size)
                        .font_weight(600)
                })
                .child(Text(move || {
                    new_label
                        .get()
                        .unwrap_or_else(|| resolve_labels(labels).default_new_label)
                })),
        )
}

fn render_collapsed_block(
    handle: DiffViewHandle,
    range_id: usize,
    rows: Vec<DiffRow>,
    show_lines: CopyProp<bool>,
    density: CopyProp<Option<UiDensity>>,
    labels: CopyProp<Option<DiffViewLabels>>,
) -> impl View {
    let line_count = rows.len();
    let expanded_rows = rows;

    let toggle_label = move || {
        let l = resolve_labels(labels);
        if handle.is_range_expanded(range_id) {
            l.format_collapse(line_count)
        } else {
            l.format_expand(line_count)
        }
    };

    let toggle_bar = Node::new()
        .test_id(format!("diff-expand-{range_id}"))
        .data_slot("diff-collapsed-toggle")
        .aria(AriaProps::new().role(AriaRole::Button).label(toggle_label))
        .with(InteractionProps::new().focusable(true).tab_index(0i16))
        .on_press(move |_| {
            let _ = handle.toggle_range(range_id);
        })
        .on_key(InteractionEvent::KeyDown, move |cx| {
            if is_activation_key(cx.event()) {
                cx.stop_propagation();
                let _ = handle.toggle_range(range_id);
            }
        })
        .style(move || {
            let t = use_theme();
            let base = TypedStyle::new()
                .flex_direction(FlexDirection::Row)
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::Center)
                .padding_xy(t.spacing.md, t.spacing.xs)
                .bg(t.surface.sunken)
                .border_bottom_width(1.0)
                .border_bottom_color(t.border.subtle)
                .color(t.text.secondary)
                .font_size(t.typography.caption.size)
                .cursor(CursorKind::Pointer);
            with_pressable_states(base, &t, t.surface.sunken, false)
        })
        .child(Text(toggle_label));

    let revealed = Show::new(
        move || handle.is_range_expanded(range_id),
        move || {
            let list = expanded_rows.clone();
            For::new(
                move || {
                    list.iter()
                        .enumerate()
                        .map(|(i, r)| (i, r.clone()))
                        .collect::<Vec<(usize, DiffRow)>>()
                },
                |(i, _): &(usize, DiffRow)| *i,
                move |row_sig| {
                    let (_, row) = row_sig.get();
                    render_diff_row(handle, row, show_lines, density)
                },
            )
        },
    );

    Node::new()
        .data_slot("diff-collapsed-block")
        .style(TypedStyle::new().flex_direction(FlexDirection::Column))
        .child(toggle_bar)
        .child(revealed)
}

fn render_hunk_block(
    handle: DiffViewHandle,
    hunk: DiffHunk,
    show_lines: CopyProp<bool>,
    density: CopyProp<Option<UiDensity>>,
) -> impl View {
    let hunk_index = hunk.index;
    let header_text = format!(
        "@@ -{},{} +{},{} @@",
        hunk.old_start, hunk.old_count, hunk.new_start, hunk.new_count
    );
    let rows = hunk.rows;

    let header = Node::new()
        .test_id(format!("diff-hunk-header-{hunk_index}"))
        .data_slot("diff-hunk-header")
        .style(move || {
            let t = use_theme();
            let active = handle.active_hunk() == Some(hunk_index);
            let bg = if active {
                t.status.accent.subtle
            } else {
                t.surface.subtle
            };
            let fg = if active {
                t.status.accent.text
            } else {
                t.text.tertiary
            };
            TypedStyle::new()
                .padding_xy(t.spacing.md, t.spacing.xs)
                .bg(bg)
                .border_bottom_width(1.0)
                .border_bottom_color(t.border.subtle)
                .color(fg)
                .font_family(FontStack::Mono.css())
                .font_size(t.typography.caption.size)
        })
        .child(Text(header_text));

    let row_views = For::new(
        move || {
            rows.iter()
                .enumerate()
                .map(|(i, r)| (i, r.clone()))
                .collect::<Vec<(usize, DiffRow)>>()
        },
        |(i, _): &(usize, DiffRow)| *i,
        move |row_sig| {
            let (_, row) = row_sig.get();
            render_diff_row(handle, row, show_lines, density)
        },
    );

    Node::new()
        .test_id(format!("diff-hunk-{hunk_index}"))
        .data_slot("diff-hunk")
        .style(TypedStyle::new().flex_direction(FlexDirection::Column))
        .child(header)
        .child(row_views)
}
