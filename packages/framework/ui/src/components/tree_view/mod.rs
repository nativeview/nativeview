//! Virtualized hierarchical `TreeView` component and flat-projection state machine
//! ([`TreeNode`], [`VisibleTreeRow`], [`TreeKeyAction`], [`TreeViewState`]).
//!
//! Built directly on `nativeview-virtual-list`'s `LinearLayout` / `SizeModel` and
//! `ForKeyed::range` so 100,000-node trees render in O(viewport) nodes with full WAI-ARIA APG
//! keyboard navigation and `AriaRole::Tree` / `AriaRole::TreeItem` + `aria-expanded` +
//! `aria-level` + `SetSemantics` (`aria-posinset` / `aria-setsize`) semantics.

pub mod model;
pub mod state;

pub use model::{TreeKeyAction, TreeNode, VisibleTreeRow};
pub use state::TreeViewState;

#[cfg(feature = "virtual-list")]
use std::borrow::Cow;
#[cfg(feature = "virtual-list")]
use std::hash::Hash;

#[cfg(feature = "virtual-list")]
use nativeview_abi::{ColorRgba, FlexAlign, InteractionEvent};
#[cfg(feature = "virtual-list")]
use nativeview_accessibility::SetSemantics;
#[cfg(feature = "virtual-list")]
use nativeview_reactive::{
    Callback, LocalSignal, Memo, ReadSignal, Signal, StoredValue, batch, create_effect, untrack,
};
#[cfg(feature = "virtual-list")]
use nativeview_style::TypedStyle;
#[cfg(feature = "virtual-list")]
use nativeview_tables::tables::{
    AriaRole, AriaTriState, OverflowAnchor, Scroll, ScrollAxes, TextAlign,
};
#[cfg(feature = "virtual-list")]
use nativeview_view::{
    AnyView, AriaProps, ForKeyed, Match, ModifierList, Node, OptProp, OptTextProp, Prop,
    ScrollProps, Show, Text, TextProp, View, component, table_effect,
};

#[cfg(feature = "virtual-list")]
use nativeview_virtual_list::ScrollAlign;

#[cfg(feature = "virtual-list")]
use crate::components::interactive::{InteractionProps, use_instance_id, with_pressable_states};
#[cfg(feature = "virtual-list")]
use crate::parts::{UniformVirtualWindow, clamp_scroll, next_nonzero_seq, sanitize_extent};
#[cfg(feature = "virtual-list")]
use crate::surface::{SurfaceStyleExt, TypedSurfaceStyle, TypedTextStyle};
#[cfg(feature = "virtual-list")]
use crate::theme::use_theme;

/// Callback rendering a single virtualized tree row `(row_meta, is_selected, is_focused)`.
#[cfg(feature = "virtual-list")]
pub type TreeRowRenderer<K> =
    Callback<(VisibleTreeRow<K>, ReadSignal<bool>, ReadSignal<bool>), AnyView>;

/// Virtualized WAI-ARIA tree view rendering 100,000+ hierarchical nodes in O(viewport) DOM/store
/// nodes via `nativeview_virtual_list`'s [`LinearLayout`] / [`SizeModel`] and [`ForKeyed::range`].
///
/// Emits `AriaRole::Tree` on the scroll container and `AriaRole::TreeItem`, `aria-expanded`,
/// `aria-level`, `aria-selected`, and sparse [`SetSemantics`] (`aria-posinset` / `aria-setsize`)
/// on every mounted row with full WAI-ARIA APG keyboard navigation (`ArrowDown`/`ArrowUp`/
/// `ArrowRight`/`ArrowLeft`/`Home`/`End`/`*`/`Enter`/`Space`).
#[cfg(feature = "virtual-list")]
#[component]
#[allow(clippy::too_many_arguments)]
pub fn TreeView<K: Clone + Eq + Hash + 'static>(
    roots: Prop<Vec<TreeNode<K>>>,
    viewport_height: Prop<f32>,
    #[prop(into)] render_row: TreeRowRenderer<K>,
    #[prop(default = 32u32)] row_height: Prop<u32>,
    #[prop(default = 16.0f32)] indent_px: Prop<f32>,
    #[prop(default = 3usize)] overscan: Prop<usize>,
    #[prop(default = false)] multi_select: bool,
    #[prop(default)] initial_expanded: Vec<K>,
    #[prop(default)] initial_selected: Vec<K>,
    #[prop(optional, strip_option, into)] on_select: Option<Callback<Vec<K>>>,
    #[prop(optional, strip_option, into)] on_activate: Option<Callback<K>>,
    #[prop(optional, strip_option, into)] on_toggle_expand: Option<Callback<(K, bool)>>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default = "Tree")] accessibility_label: TextProp,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let roots_copy = roots.into_copy();
    let viewport_height = viewport_height.into_copy();
    let row_height = row_height.into_copy();
    let indent_px = indent_px.into_copy();
    let overscan = overscan.into_copy();
    let a11y_label = accessibility_label.into_copy();
    let nv_style = nv_style.into_copy();

    let tid_init = untrack(|| test_id.get()).map(Cow::into_owned);
    let base_id: std::rc::Rc<str> = use_instance_id("nv-tree-view", tid_init.as_deref()).into();
    let top_spacer_id = format!("{base_id}-top-spacer");
    let bottom_spacer_id = format!("{base_id}-bottom-spacer");

    let state = LocalSignal::new(untrack(|| {
        let mut s = TreeViewState::new(multi_select)
            .with_expanded(initial_expanded)
            .with_selected(initial_selected);
        roots_copy.with(|r| s.rebuild(r));
        s
    }));
    let structure_rev = Signal::new(0u64);
    let selection_rev = Signal::new(0u64);
    let focus_index = LocalSignal::new(state.with_untracked(TreeViewState::focused_index));
    let scroll_offset = Signal::new(0.0f64);
    let requested_scroll = LocalSignal::new((None::<f32>, 0u32));
    let first_sync = StoredValue::new(true);

    // Re-flatten whenever `roots` changes; skips redundant full rebuild on initial mount.
    create_effect(move || {
        let is_first = first_sync.with_mut(|f| {
            let was = *f;
            *f = false;
            was
        });
        roots_copy.with(|r| {
            if is_first {
                return;
            }
            let (next_focus, sel_changed) = state.with_mut(|s| {
                let prev_sel_len = s.selected_keys().len();
                s.rebuild(r);
                (s.focused_index(), s.selected_keys().len() != prev_sel_len)
            });
            batch(|| {
                structure_rev.set(structure_rev.peek().wrapping_add(1));
                if untrack(|| focus_index.get()) != next_focus {
                    focus_index.set(next_focus);
                }
                if sel_changed {
                    selection_rev.set(selection_rev.peek().wrapping_add(1));
                }
            });
        });
    });

    let effective_row_height = Memo::new(move || {
        let theme = use_theme();
        let base_h = row_height.get().max(24) as f32;
        theme.scaled_control_px(base_h).round().max(1.0) as u32
    });

    let init_len = state.with_untracked(TreeViewState::visible_len);
    let init_row_h = untrack(|| effective_row_height.get());
    let window = UniformVirtualWindow::new(init_len, init_row_h);

    // Clamp scroll offset whenever visible row count or viewport height shrinks.
    create_effect(move || {
        let _ = structure_rev.get();
        let len = state.with_untracked(TreeViewState::visible_len);
        window.sync(len, effective_row_height.get());
        let vp = sanitize_extent(f64::from(viewport_height.get()));
        let cur = untrack(|| scroll_offset.get());
        let clamped = clamp_scroll(cur, window.total_height(), vp);
        if (clamped - cur).abs() > f64::EPSILON {
            scroll_offset.set(clamped);
        }
    });

    let slice_memo = Memo::new(move || {
        let _ = structure_rev.get();
        let len = state.with_untracked(TreeViewState::visible_len);
        window.compute(
            len,
            effective_row_height.get(),
            scroll_offset.get(),
            f64::from(viewport_height.get()),
            overscan.get(),
        )
    });

    let bump_structure = Callback::new(move |()| {
        let next_focus = state.with_untracked(TreeViewState::focused_index);
        batch(|| {
            structure_rev.set(structure_rev.peek().wrapping_add(1));
            if focus_index.peek() != next_focus {
                focus_index.set(next_focus);
            }
        });
    });

    let sync_focus = Callback::new(move |()| {
        let next_focus = state.with_untracked(TreeViewState::focused_index);
        if untrack(|| focus_index.get()) != next_focus {
            focus_index.set(next_focus);
        }
    });

    let bump_selection = Callback::new(move |()| {
        selection_rev.set(selection_rev.peek().wrapping_add(1));
    });

    let scroll_row_into_view = Callback::new(move |row_idx: usize| {
        let vp = untrack(|| f64::from(viewport_height.get()));
        let cur = untrack(|| scroll_offset.get());
        let len = state.with_untracked(TreeViewState::visible_len);
        let rh = untrack(|| effective_row_height.get());
        let next =
            untrack(|| window.scroll_to_index(len, rh, cur, vp, row_idx, ScrollAlign::Nearest));
        if (next - cur).abs() > f64::EPSILON {
            batch(|| {
                scroll_offset.set(next);
                let (_, cur_seq) = untrack(|| requested_scroll.get());
                requested_scroll.set((Some(next as f32), next_nonzero_seq(cur_seq)));
            });
        }
    });

    let emit_selection = Callback::new(move |()| {
        if let Some(cb) = on_select {
            let keys: Vec<K> =
                state.with_untracked(|s| s.selected_keys().iter().cloned().collect());
            let _ = cb.try_call(keys);
        }
    });

    let row_base_id = base_id.clone();
    let rows = ForKeyed::range(
        move || {
            let w = slice_memo.get();
            w.start..w.end
        },
        move |idx| {
            let row_meta = Memo::new(move || {
                let _ = structure_rev.get();
                state.with_untracked(|s| s.visible_rows().get(idx).cloned())
            });
            let is_selected = Memo::new(move || {
                let _ = structure_rev.get();
                let _ = selection_rev.get();
                state.with_untracked(|s| {
                    s.visible_rows()
                        .get(idx)
                        .is_some_and(|r| s.is_selected(&r.key))
                })
            });
            let is_focused = Memo::new(move || focus_index.get() == Some(idx));
            let is_disabled =
                Memo::new(move || row_meta.with(|m| m.as_ref().is_some_and(|r| r.disabled)));

            let row_tid = format!("{row_base_id}-row-{idx}");
            let toggle_tid = format!("{row_base_id}-toggle-{idx}");

            let sel_ro = is_selected.read_only();
            let foc_ro = is_focused.read_only();
            let row_content = Match::new(
                move || row_meta.get(),
                move |opt_row: &Option<VisibleTreeRow<K>>| {
                    if let Some(row) = opt_row.clone() {
                        render_row.render((row, sel_ro, foc_ro))
                    } else {
                        AnyView::new(Node::new())
                    }
                },
            );

            let toggle_view = Show::new(
                move || row_meta.with(|m| m.as_ref().is_some_and(|r| r.has_children)),
                move || {
                    let ttid = toggle_tid.clone();
                    Node::new()
                        .test_id(ttid)
                        .style(move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .flex_shrink(0.0)
                                .min_width_px(theme.scaled_control_px(18.0))
                                .padding_xy(theme.spacing.xs, 0.0)
                        })
                        .on_press(move |cx| {
                            cx.stop_propagation();
                            let toggled = untrack(|| {
                                let row_key = state.with_untracked(|s| {
                                    s.visible_rows()
                                        .get(idx)
                                        .filter(|r| r.has_children && !r.disabled)
                                        .map(|r| r.key.clone())
                                });
                                row_key.map(|k| {
                                    let now_exp = roots_copy.with(|r| {
                                        state.with_mut(|s| s.toggle_expand(k.clone(), r))
                                    });
                                    (k, now_exp)
                                })
                            });
                            if let Some((k, now_exp)) = toggled {
                                let _ = bump_structure.try_call(());
                                if let Some(cb) = on_toggle_expand {
                                    let _ = cb.try_call((k, now_exp));
                                }
                            }
                        })
                        .child(
                            Text(move || {
                                let exp =
                                    row_meta.with(|m| m.as_ref().is_some_and(|r| r.is_expanded));
                                if exp { "▾" } else { "▸" }
                            })
                            .style(move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .line_height_ratio(theme.typography.ui.line_height)
                                    .text_style(TypedTextStyle {
                                        color: theme.text.secondary,
                                        font_size: theme.typography.ui.size,
                                        font_weight: 600,
                                        text_align: TextAlign::Center,
                                        opacity: 1.0,
                                    })
                            }),
                        )
                },
            )
            .fallback(move || {
                Node::new().style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .flex_shrink(0.0)
                        .min_width_px(theme.scaled_control_px(18.0))
                })
            });

            Node::new()
                .debug_id(row_tid.clone())
                .test_id(row_tid)
                .aria(
                    AriaProps::new()
                        .role(AriaRole::TreeItem)
                        .level(move || {
                            row_meta.with(|m| m.as_ref().map(VisibleTreeRow::aria_level))
                        })
                        .expanded(move || {
                            row_meta.with(|m| {
                                m.as_ref().and_then(|r| {
                                    r.has_children.then_some(if r.is_expanded {
                                        AriaTriState::True
                                    } else {
                                        AriaTriState::False
                                    })
                                })
                            })
                        })
                        .selected(move || {
                            Some(if is_selected.get() {
                                AriaTriState::True
                            } else {
                                AriaTriState::False
                            })
                        }),
                )
                .with(table_effect(
                    move || {
                        row_meta.with(|m| {
                            m.as_ref()
                                .map_or((0u32, 0u32), |r| (r.pos_in_set, r.set_size))
                        })
                    },
                    |tx, node, &(pos, size)| {
                        if pos > 0 || size > 0 {
                            tx.edit::<SetSemantics>(node).pos_in_set(pos).set_size(size);
                        } else if tx.store().has::<SetSemantics>(node) {
                            tx.detach::<SetSemantics>(node);
                        }
                    },
                ))
                .with(InteractionProps::new().disabled(move || is_disabled.get()))
                .style(move || {
                    let theme = use_theme();
                    let sel = is_selected.get();
                    let foc = is_focused.get();
                    let dis = is_disabled.get();
                    let depth = row_meta.with(|m| m.as_ref().map_or(0u16, |r| r.depth));
                    let row_h = effective_row_height.get() as f32;
                    let pad_left = theme.spacing.sm + f32::from(depth) * indent_px.get().max(0.0);
                    let row_bg = if sel {
                        theme.status.accent.subtle
                    } else if foc {
                        theme.surface.subtle
                    } else {
                        ColorRgba::TRANSPARENT
                    };
                    with_pressable_states(
                        TypedStyle::new()
                            .width_pct(100.0)
                            .min_height_px(row_h)
                            .flex_shrink(0.0)
                            .flex_row()
                            .align_items(FlexAlign::Center)
                            .padding_left(pad_left)
                            .padding_right(theme.spacing.sm)
                            .gap(theme.spacing.xs)
                            .surface(TypedSurfaceStyle {
                                background: row_bg,
                                border_width: 1.0,
                                border_color: if foc {
                                    theme.border.focus
                                } else {
                                    ColorRgba::TRANSPARENT
                                },
                                border_radius: 0.0,
                                opacity: if dis { 0.45 } else { 1.0 },
                                box_shadow: None,
                            }),
                        &theme,
                        row_bg,
                        dis,
                    )
                })
                .on_press(move |cx| {
                    if untrack(|| is_disabled.get()) {
                        return;
                    }
                    let ev = cx.event();
                    let shift = ev.shift();
                    let ctrl_or_meta = ev.ctrl() || ev.meta();
                    let (changed, next_focus) = untrack(|| {
                        state.with_mut(|s| {
                            let c = s.select_index(idx, shift, ctrl_or_meta);
                            (c, s.focused_index())
                        })
                    });
                    batch(|| {
                        if focus_index.peek() != next_focus {
                            focus_index.set(next_focus);
                        }
                        if changed {
                            selection_rev.set(selection_rev.peek().wrapping_add(1));
                        }
                    });
                    if changed {
                        let _ = emit_selection.try_call(());
                    }
                })
                .child(toggle_view)
                .child(row_content)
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

    let active_prefix = base_id.clone();
    Node::new()
        .debug_id(base_id.to_string())
        .test_id(base_id.to_string())
        .with(InteractionProps::new().tab_index(Some(0i16)))
        .aria(
            AriaProps::new()
                .role(AriaRole::Tree)
                .multiselectable(multi_select)
                .label(OptTextProp::Derived(Box::new(move || {
                    Some(a11y_label.get())
                })))
                .active_descendant(OptTextProp::Derived(Box::new(move || {
                    let fidx = focus_index.get()?;
                    let w = slice_memo.get();
                    let mounted = fidx >= w.start && fidx < w.end;
                    mounted.then(|| Cow::Owned(format!("{active_prefix}-row-{fidx}")))
                }))),
        )
        .with(
            ScrollProps::new()
                .axes(ScrollAxes::Vertical)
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
                .surface(TypedSurfaceStyle {
                    background: theme.surface.base,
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
        .on_scroll(move |cx| {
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
            let key = ev.key();
            let shift = ev.shift();
            let ctrl_or_meta = ev.ctrl() || ev.meta();
            let action = untrack(|| {
                roots_copy.with(|r| state.with_mut(|s| s.handle_key(key, shift, ctrl_or_meta, r)))
            });
            match action {
                TreeKeyAction::None => {}
                TreeKeyAction::FocusChanged(next_idx) => {
                    cx.stop_propagation();
                    let _ = sync_focus.try_call(());
                    let _ = scroll_row_into_view.try_call(next_idx);
                }
                TreeKeyAction::Expanded(k) => {
                    cx.stop_propagation();
                    let _ = bump_structure.try_call(());
                    if let Some(fidx) = state.with_untracked(TreeViewState::focused_index) {
                        let _ = scroll_row_into_view.try_call(fidx);
                    }
                    if let Some(cb) = on_toggle_expand {
                        let _ = cb.try_call((k, true));
                    }
                }
                TreeKeyAction::Collapsed(k) => {
                    cx.stop_propagation();
                    let _ = bump_structure.try_call(());
                    if let Some(fidx) = state.with_untracked(TreeViewState::focused_index) {
                        let _ = scroll_row_into_view.try_call(fidx);
                    }
                    if let Some(cb) = on_toggle_expand {
                        let _ = cb.try_call((k, false));
                    }
                }
                TreeKeyAction::ExpandedSiblings(keys) => {
                    cx.stop_propagation();
                    let _ = bump_structure.try_call(());
                    if let Some(fidx) = state.with_untracked(TreeViewState::focused_index) {
                        let _ = scroll_row_into_view.try_call(fidx);
                    }
                    if let Some(cb) = on_toggle_expand {
                        for k in keys {
                            let _ = cb.try_call((k, true));
                        }
                    }
                }
                TreeKeyAction::SelectionChanged => {
                    cx.stop_propagation();
                    let _ = sync_focus.try_call(());
                    let _ = bump_selection.try_call(());
                    if let Some(fidx) = state.with_untracked(TreeViewState::focused_index) {
                        let _ = scroll_row_into_view.try_call(fidx);
                    }
                    let _ = emit_selection.try_call(());
                }
                TreeKeyAction::Activated(k, sel_changed) => {
                    cx.stop_propagation();
                    let _ = sync_focus.try_call(());
                    if sel_changed {
                        let _ = bump_selection.try_call(());
                        let _ = emit_selection.try_call(());
                    }
                    if let Some(cb) = on_activate {
                        let _ = cb.try_call(k);
                    }
                }
            }
        })
        .child((top_spacer, rows, bottom_spacer))
}
