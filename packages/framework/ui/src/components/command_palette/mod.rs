//! Reusable accessible `Cmd+K` / `Ctrl+K` [`CommandPalette`] built on [`crate::Dialog`],
//! [`crate::TextInput`], and `virtual_list`'s [`RowHeights`] / `ForKeyed::range` with
//! zero-allocation fuzzy subsequence scoring ([`fuzzy_score`]), O(viewport) rendering for 1,000+
//! commands, and full WAI-ARIA combobox + controlled listbox semantics.

mod fuzzy;
#[cfg(all(feature = "overlays", feature = "virtual-list"))]
mod list;
mod state;

pub use fuzzy::fuzzy_score;
pub use state::{
    CommandItem, CommandPaletteAction, CommandPaletteState, COMMAND_PALETTE_PAGE_STEP,
};

#[cfg(all(feature = "overlays", feature = "virtual-list"))]
use std::borrow::Cow;
#[cfg(all(feature = "overlays", feature = "virtual-list"))]
use std::rc::Rc;

#[cfg(all(feature = "overlays", feature = "virtual-list"))]
use nativeview_abi::{FlexAlign, FlexJustify};
#[cfg(all(feature = "overlays", feature = "virtual-list"))]
use nativeview_reactive::{
    batch, create_effect, untrack, Callback, LocalSignal, Memo, Signal, StoredValue,
};
#[cfg(all(feature = "overlays", feature = "virtual-list"))]
use nativeview_style::TypedStyle;
#[cfg(all(feature = "overlays", feature = "virtual-list"))]
use nativeview_tables::tables::{
    AriaAutoComplete, AriaHasPopup, AriaRole, AriaTriState, OverflowWrap, TextAlign,
};
#[cfg(all(feature = "overlays", feature = "virtual-list"))]
use nativeview_view::{
    component, AnyView, ChildrenFn, EventListener, ModifierList, Node, OptProp, OptTextProp, Prop,
    Show, Text, TextProp, View,
};

#[cfg(all(feature = "overlays", feature = "virtual-list"))]
use crate::components::inputs::text::TextInput;
#[cfg(all(feature = "overlays", feature = "virtual-list"))]
use crate::components::interactive::{use_instance_id, with_input_states};
#[cfg(all(feature = "overlays", feature = "virtual-list"))]
use crate::components::layout::Separator;
#[cfg(all(feature = "overlays", feature = "virtual-list"))]
use crate::components::overlays::Dialog;
#[cfg(all(feature = "overlays", feature = "virtual-list"))]
use crate::components::virtual_list::{
    next_nonzero_seq, virtual_clamp_scroll, virtual_sanitize_extent, virtual_scroll_to_index,
    RowHeights, ScrollAlign,
};
#[cfg(all(feature = "overlays", feature = "virtual-list"))]
use crate::surface::{SurfaceStyleExt, TypedSurfaceStyle, TypedTextStyle};
#[cfg(all(feature = "overlays", feature = "virtual-list"))]
use crate::theme::use_theme;

/// Reusable modal command palette built on [`Dialog`] + [`TextInput`] (`AriaRole::ComboBox`) +
/// a non-focusable controlled virtualized listbox (`AriaRole::ListBox` / `AriaRole::Option`).
///
/// Handles 1,000+ commands in O(viewport) nodes with live zero-allocation fuzzy filtering,
/// keyboard navigation (`ArrowUp`/`ArrowDown`/`Home`/`End`/`PageUp`/`PageDown`/`Enter`/`Escape`),
/// disabled-item skipping, shortcut/category badges, and empty-state rendering.
#[cfg(all(feature = "overlays", feature = "virtual-list"))]
#[component]
#[allow(clippy::too_many_arguments)]
pub fn CommandPalette(
    open: Prop<bool>,
    items: Prop<Vec<CommandItem>>,
    #[prop(optional, strip_option, into)] on_select: Option<Callback<String>>,
    #[prop(optional, strip_option, into)] on_open_change: Option<Callback<bool>>,
    #[prop(optional, strip_option, into)] on_close: Option<Callback<()>>,
    #[prop(default = "Type a command or search...")] placeholder: TextProp,
    #[prop(default = "No matching commands")] empty_message: TextProp,
    #[prop(default = 320.0f32)] list_height: Prop<f32>,
    #[prop(default = 44u32)] row_height: Prop<u32>,
    #[prop(default)] previous_focus: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default = "Command Palette")] accessibility_label: TextProp,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let open_copy = open.into_copy();
    let items_copy = items.into_copy();
    let placeholder_copy = placeholder.into_copy();
    let empty_copy = empty_message.into_copy();
    let list_height_copy = list_height.into_copy();
    let row_height_copy = row_height.into_copy();
    let prev_focus_copy = previous_focus.into_copy();
    let a11y_copy = accessibility_label.into_copy();
    let nv_style_copy = nv_style.into_copy();

    let tid_init = untrack(|| test_id.get()).map(Cow::into_owned);
    let base_id = use_instance_id("nv-command-palette", tid_init.as_deref());
    let input_id = format!("{base_id}-input");
    let listbox_id = format!("{base_id}-listbox");
    let empty_id = format!("{base_id}-empty");

    let state = LocalSignal::new(untrack(|| {
        let mut s = CommandPaletteState::new();
        items_copy.with(|all| s.reset(all));
        s
    }));
    let query_sig = LocalSignal::new(String::new());
    let scroll_offset = Signal::new(0.0f64);
    let requested_scroll = LocalSignal::new((None::<f32>, 0u32));
    let init_open = untrack(|| open_copy.get());
    let was_open = StoredValue::new(init_open);
    let close_dispatched = StoredValue::new(!init_open);
    let first_sync = StoredValue::new(true);

    let reset_scroll_to_top = Callback::new(move |()| {
        let cur = untrack(|| scroll_offset.get());
        if cur.abs() > f64::from(f32::EPSILON) {
            scroll_offset.set(0.0);
            let (_, cur_seq) = untrack(|| requested_scroll.get());
            requested_scroll.set((Some(0.0), next_nonzero_seq(cur_seq)));
        }
    });

    // Keep filtered list synced when `items` changes or when reopening resets the query.
    // Skips redundant full-dataset rebuild on initial mount (state already initialized above).
    create_effect(move || {
        let is_open = open_copy.get();
        if is_open {
            close_dispatched.set(false);
        }
        let reopened = was_open.with_mut(|prev| {
            let opened_now = is_open && !*prev;
            *prev = is_open;
            opened_now
        });
        let is_first = first_sync.with_mut(|f| {
            let was = *f;
            *f = false;
            was
        });
        items_copy.with(|all| {
            if is_first {
                return;
            }
            if reopened {
                batch(|| {
                    query_sig.set(String::new());
                    state.with_mut(|s| s.reset(all));
                    let _ = reset_scroll_to_top.try_call(());
                });
            } else {
                state.with_mut(|s| s.sync_items(all));
            }
        });
    });

    // Guarded close latch: fires `on_open_change(false)` and `on_close()` at most once per open
    // cycle even when both Escape key handling and Web native `<dialog>` `close` fire together.
    let close_palette = Callback::new(move |()| {
        if !untrack(|| open_copy.get()) {
            return;
        }
        let already_closed = close_dispatched.with_mut(|closed| {
            if *closed {
                true
            } else {
                *closed = true;
                false
            }
        });
        if already_closed {
            return;
        }
        if let Some(cb) = on_open_change {
            let _ = cb.try_call(false);
        }
        if let Some(cb) = on_close {
            let _ = cb.try_call(());
        }
    });

    let execute_orig_index = Callback::new(move |orig_idx: usize| {
        let selected_id = untrack(|| {
            items_copy.with(|all| {
                all.get(orig_idx)
                    .filter(|item| !item.disabled)
                    .map(|item| item.id.clone())
            })
        });
        if let Some(id) = selected_id {
            if let Some(cb) = on_select {
                let _ = cb.try_call(id);
            }
            let _ = close_palette.try_call(());
        }
    });

    let effective_row_height = Memo::new(move || {
        let theme = use_theme();
        let base_h = row_height_copy.get().max(28) as f32;
        theme.scaled_control_px(base_h).round().max(1.0) as u32
    });

    let filtered_len = Memo::new(move || state.with(CommandPaletteState::filtered_len));
    let selected_filtered = Memo::new(move || state.with(CommandPaletteState::selected_filtered));

    let list_heights = Memo::new(move || {
        let len = filtered_len.get();
        let rh = effective_row_height.get();
        RowHeights::uniform(len, rh)
    });

    // Clamp live scroll offset whenever filtered count or viewport height shrinks.
    create_effect(move || {
        let vp = virtual_sanitize_extent(f64::from(list_height_copy.get()));
        let total = list_heights.with(RowHeights::total_height);
        let cur = untrack(|| scroll_offset.get());
        let clamped = virtual_clamp_scroll(cur, total, vp);
        if (clamped - cur).abs() > f64::from(f32::EPSILON) {
            scroll_offset.set(clamped);
        }
    });

    let slice_memo = Memo::new(move || {
        let vp = virtual_sanitize_extent(f64::from(list_height_copy.get()));
        let off = scroll_offset.get();
        list_heights.with(|h| h.slice(off, vp, 3))
    });

    let scroll_selected_into_view = Callback::new(move |filtered_idx: usize| {
        let vp = untrack(|| virtual_sanitize_extent(f64::from(list_height_copy.get())));
        let cur = untrack(|| scroll_offset.get());
        let target = untrack(|| {
            list_heights.with(|h| {
                virtual_scroll_to_index(h, cur, vp, filtered_idx, ScrollAlign::Nearest)
            })
        });
        if (target - cur).abs() > f64::from(f32::EPSILON) {
            batch(|| {
                scroll_offset.set(target);
                let (_, cur_seq) = untrack(|| requested_scroll.get());
                requested_scroll.set((Some(target as f32), next_nonzero_seq(cur_seq)));
            });
        }
    });

    let listbox_id_for_aria = listbox_id.clone();
    let listbox_id_for_active = listbox_id.clone();
    let input_id_for_focus = input_id.clone();

    Dialog::builder()
        .open(open_copy)
        .test_id(base_id.clone())
        .accessibility_label(OptTextProp::Derived(Box::new(move || Some(a11y_copy.get()))))
        .previous_focus(OptTextProp::Derived(Box::new(move || prev_focus_copy.get())))
        .focusable_ids(move || vec![input_id_for_focus.clone()])
        .close_on_escape(true)
        .close_on_backdrop(true)
        .on_open_change(Callback::new(move |next_open: bool| {
            if !next_open {
                let _ = close_palette.try_call(());
            } else if let Some(cb) = on_open_change {
                let _ = cb.try_call(true);
            }
        }))
        .on_close(Callback::new(move |()| {
            let _ = close_palette.try_call(());
        }))
        .nv_style(OptProp::Derived(Box::new(move || {
            let theme = use_theme();
            let base = TypedStyle::new()
                .width_pct(100.0)
                .max_width_px(560.0)
                .padding(theme.spacing.md)
                .gap(theme.spacing.sm);
            Some(base.merge_opt(nv_style_copy.get().as_ref()))
        })))
        .with(with)
        .children(ChildrenFn::new(move || {
            let input_id_node = input_id.clone();
            let listbox_id_ctrl = listbox_id_for_aria.clone();
            let listbox_id_act = listbox_id_for_active.clone();
            let listbox_id_list = listbox_id.clone();
            let empty_id_node = empty_id.clone();

            let key_listener: EventListener = Rc::new(move |cx| {
                let ev = cx.event();
                let key = ev.key();
                let composing = ev.is_composing();
                let action = untrack(|| {
                    items_copy.with(|all| state.with_mut(|s| s.handle_key(all, key, composing)))
                });
                match action {
                    CommandPaletteAction::None => {}
                    CommandPaletteAction::SelectionChanged(next_idx) => {
                        cx.stop_propagation();
                        let _ = scroll_selected_into_view.try_call(next_idx);
                    }
                    CommandPaletteAction::Execute(orig_idx) => {
                        cx.stop_propagation();
                        let _ = execute_orig_index.try_call(orig_idx);
                    }
                    CommandPaletteAction::Close => {
                        cx.stop_propagation();
                        let _ = close_palette.try_call(());
                    }
                }
            });

            let search_input = TextInput::builder()
                .id(input_id_node.clone())
                .test_id(input_id_node)
                .value(TextProp::Derived(Box::new(move || {
                    Cow::Owned(query_sig.get())
                })))
                .placeholder(OptTextProp::Derived(Box::new(move || {
                    Some(placeholder_copy.get())
                })))
                .autofocus(true)
                .accessibility_role(AriaRole::ComboBox)
                .accessibility_label(OptTextProp::Derived(Box::new(move || {
                    Some(a11y_copy.get())
                })))
                .aria_haspopup(AriaHasPopup::Listbox)
                .aria_expanded(OptProp::Derived(Box::new(move || {
                    Some(if open_copy.get() {
                        AriaTriState::True
                    } else {
                        AriaTriState::False
                    })
                })))
                .aria_autocomplete(AriaAutoComplete::List)
                .aria_controls(OptTextProp::Derived(Box::new(move || {
                    (filtered_len.get() > 0).then(|| Cow::Owned(listbox_id_ctrl.clone()))
                })))
                .aria_activedescendant(OptTextProp::Derived(Box::new(move || {
                    selected_filtered
                        .get()
                        .map(|idx| Cow::Owned(format!("{listbox_id_act}-row-{idx}")))
                })))
                .nv_style(OptProp::Derived(Box::new(move || {
                    let theme = use_theme();
                    Some(with_input_states(
                        TypedStyle::new()
                            .width_pct(100.0)
                            .min_width_px(0.0)
                            .min_height_px(theme.scaled_control_px(40.0))
                            .padding_xy(theme.spacing.md, theme.spacing.sm)
                            .line_height_ratio(theme.typography.body.line_height)
                            .surface(TypedSurfaceStyle {
                                background: theme.surface.base,
                                border_width: 1.0,
                                border_color: theme.border.default,
                                border_radius: theme.radius.md,
                                opacity: 1.0,
                                box_shadow: None,
                            })
                            .text_style(TypedTextStyle {
                                color: theme.text.primary,
                                font_size: theme.typography.body.size,
                                font_weight: 400,
                                text_align: TextAlign::Left,
                                opacity: 1.0,
                            }),
                        &theme,
                        theme.surface.base,
                        false,
                        false,
                    ))
                })))
                .on_change(Callback::new(move |next_q: String| {
                    batch(|| {
                        query_sig.set(next_q.clone());
                        untrack(|| {
                            items_copy.with(|all| state.with_mut(|s| s.filter_items(all, &next_q)));
                        });
                        let _ = reset_scroll_to_top.try_call(());
                    });
                }))
                .on_submit(Callback::new(move |_: String| {
                    let action = untrack(|| {
                        items_copy.with(|all| state.with(|s| s.execute_selected(all)))
                    });
                    if let CommandPaletteAction::Execute(orig_idx) = action {
                        let _ = execute_orig_index.try_call(orig_idx);
                    }
                }))
                .on_key_down(key_listener)
                .build();

            let results_view = Show::new(
                move || filtered_len.get() == 0,
                move || {
                    let eid = empty_id_node.clone();
                    Node::new()
                        .debug_id(eid.clone())
                        .test_id(eid)
                        .style(move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .width_pct(100.0)
                                .min_height_px(theme.scaled_control_px(64.0))
                                .padding(theme.spacing.lg)
                                .justify_content(FlexJustify::Center)
                                .align_items(FlexAlign::Center)
                                .surface(TypedSurfaceStyle {
                                    background: theme.surface.subtle,
                                    border_width: 1.0,
                                    border_color: theme.border.default,
                                    border_radius: theme.radius.md,
                                    opacity: 1.0,
                                    box_shadow: None,
                                })
                        })
                        .child(
                            Text(move || empty_copy.get()).style(move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .min_width_px(0.0)
                                    .overflow_wrap(OverflowWrap::BreakWord)
                                    .line_height_ratio(theme.typography.ui.line_height)
                                    .text_style(TypedTextStyle {
                                        color: theme.text.secondary,
                                        font_size: theme.typography.ui.size,
                                        font_weight: 500,
                                        text_align: TextAlign::Center,
                                        opacity: 1.0,
                                    })
                            }),
                        )
                },
            )
            .fallback(move || {
                list::build_palette_listbox(
                    listbox_id_list.clone(),
                    items_copy,
                    state,
                    selected_filtered,
                    effective_row_height,
                    list_height_copy,
                    list_heights,
                    slice_memo,
                    scroll_offset,
                    requested_scroll,
                    execute_orig_index,
                )
            });

            AnyView::new(
                Node::new()
                    .style(move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .width_pct(100.0)
                            .min_width_px(0.0)
                            .flex_col()
                            .gap(theme.spacing.sm)
                    })
                    .child(search_input)
                    .child(Separator::builder().build())
                    .child(results_view),
            )
        }))
        .build()
}
