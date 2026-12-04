//! Accessible searchable single-select & multi-select [`Combobox`] component backed by
//! [`ComboboxState`] (`role="combobox"`, `aria-expanded`, `aria-activedescendant`,
//! `role="listbox"`, `role="option"`) with top-layer anchored listbox (`popover="auto"` +
//! `OverlayLayer::Popover`).

use std::borrow::Cow;
use std::rc::Rc;

use nativeview_abi::FlexAlign;
use nativeview_reactive::{create_effect, untrack, Callback, LocalSignal, ReadSignal, StoredValue};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{
    AriaAutoComplete, AriaHasPopup, AriaLive, AriaRole, AriaTriState, FlexWrap, OverflowWrap,
    TextAlign,
};
use nativeview_view::{
    component, AriaProps, For, ForKeyed, ModifierList, Node, OptProp, OptTextProp, Prop, Show,
    Text, TextProp, View,
};

pub use crate::components::combobox_state::{
    default_combobox_filter, ComboboxAction, ComboboxOption, ComboboxState,
};
use crate::components::inputs::text_input::TextInput;
use crate::components::interactive::{
    use_instance_id, with_input_states, with_pressable_states, InteractionProps,
};
use crate::components::listbox::{
    listbox_option_style, listbox_option_text_style, listbox_popover_mod, listbox_popover_style,
};
use crate::surface::{SurfaceStyleExt, TypedSurfaceStyle, TypedTextStyle};
use crate::theme::use_theme;

/// Accessible searchable single-select & multi-select combobox component with `role="combobox"`,
/// `aria-expanded`, `aria-activedescendant`, `role="listbox"`, and `role="option"`.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Combobox(
    options: Prop<Vec<ComboboxOption>>,
    #[prop(default)] selected: Prop<Vec<String>>,
    #[prop(default = false)] multi: bool,
    #[prop(default = false)] loading: Prop<bool>,
    #[prop(default = false)] composing: Prop<bool>,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default)] label: OptTextProp,
    #[prop(default)] placeholder: OptTextProp,
    #[prop(default = "No matching options")] empty_message: TextProp,
    #[prop(default = "Loading...")] loading_message: TextProp,
    #[prop(optional, strip_option, into)] on_change: Option<Callback<Vec<String>>>,
    #[prop(optional, strip_option, into)] on_query_change: Option<Callback<String>>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let options_copy = options.into_copy();
    let selected_copy = selected.into_copy();
    let loading_copy = loading.into_copy();
    let composing_copy = composing.into_copy();
    let disabled_copy = disabled.into_copy();
    let label_copy = label.into_copy();
    let empty_msg_copy = empty_message.into_copy();
    let loading_msg_copy = loading_message.into_copy();
    let nv_style_copy = nv_style.into_copy();

    let last_selected_prop = StoredValue::new(untrack(|| selected_copy.get()));
    let pointer_down_on_input = StoredValue::new(false);
    let suppress_next_focus_open = StoredValue::new(false);

    let state = LocalSignal::new(untrack(|| {
        let mut s = ComboboxState::new(options_copy.get(), multi).with_selected(selected_copy.get());
        s.set_loading(loading_copy.get());
        s.set_composing(composing_copy.get());
        s
    }));

    create_effect(move || {
        let next_opts = options_copy.get();
        let next_sel = selected_copy.get();
        let next_load = loading_copy.get();
        let next_comp = composing_copy.get();
        state.with_mut(|s| {
            if s.options() != next_opts.as_slice() {
                s.set_options(next_opts);
            }
            if last_selected_prop.with(|prev| *prev != next_sel) {
                last_selected_prop.set(next_sel.clone());
                s.set_selected(next_sel);
            }
            s.set_loading(next_load);
            s.set_composing(next_comp);
        });
    });

    let tid_init = untrack(|| test_id.get()).map(Cow::into_owned);
    let base_id = use_instance_id("nv-combobox", tid_init.as_deref());
    let input_id = format!("{base_id}-input");
    let listbox_id = format!("{base_id}-listbox");
    let label_id_str = format!("{base_id}-label");
    let tags_tid = format!("{base_id}-tags");

    let label_id_view = label_id_str.clone();
    let label_view = Show::new(
        move || label_copy.get().is_some(),
        move || {
            let lid = label_id_view.clone();
            Text(move || label_copy.get().unwrap_or(Cow::Borrowed("")))
                .debug_id(lid.clone())
                .test_id(lid)
                .style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .min_width_px(0.0)
                        .line_height_ratio(theme.typography.ui.line_height)
                        .text_style(TypedTextStyle {
                            color: theme.text.primary,
                            font_size: theme.typography.ui.size,
                            font_weight: 600,
                            text_align: TextAlign::Left,
                            opacity: 1.0,
                        })
                })
        },
    );

    let base_id_tags = base_id.clone();
    let tags_view = Show::new(
        move || multi && state.with(|s| !s.selected().is_empty()),
        move || {
            let b_id = base_id_tags.clone();
            let t_tid = tags_tid.clone();
            let tags_list = ForKeyed::new(
                move || state.with(|s| s.selected().to_vec()),
                move |val: String| {
                    let tag_tid = format!("{b_id}-tag-{val}");
                    let val_label = val.clone();
                    let val_a11y = val.clone();
                    let remove_val = val;

                    Node::new()
                        .test_id(tag_tid)
                        .aria(
                            AriaProps::new()
                                .role(AriaRole::Button)
                                .label(OptTextProp::Derived(Box::new(move || {
                                    let lbl = options_copy.with(|opts| {
                                        opts.iter()
                                            .find(|o| o.value == val_a11y)
                                            .map(|o| o.label.clone())
                                            .unwrap_or_else(|| val_a11y.clone())
                                    });
                                    Some(Cow::Owned(format!("Remove {lbl}")))
                                }))),
                        )
                        .with(
                            InteractionProps::new()
                                .disabled(disabled_copy)
                                .focusable(true),
                        )
                        .style(move || {
                            let theme = use_theme();
                            with_pressable_states(
                                TypedStyle::new()
                                    .flex_row()
                                    .max_width_pct(100.0)
                                    .min_width_px(0.0)
                                    .align_items(FlexAlign::Center)
                                    .padding_xy(theme.spacing.sm, theme.spacing.xs)
                                    .surface(TypedSurfaceStyle {
                                        background: theme.surface.subtle,
                                        border_width: 1.0,
                                        border_color: theme.border.default,
                                        border_radius: theme.radius.full,
                                        opacity: 1.0,
                                        box_shadow: None,
                                    }),
                                &theme,
                                theme.surface.subtle,
                                disabled_copy.get(),
                            )
                        })
                        .on_press(move |_| {
                            if !untrack(|| disabled_copy.get()) {
                                let removed = state.with_mut(|s| s.remove_selected(&remove_val));
                                if removed
                                    && let Some(handler) = on_change
                                {
                                    let sel = state.with_untracked(|s| s.selected().to_vec());
                                    let _ = handler.try_call(sel);
                                }
                            }
                        })
                        .child(
                            Text(move || {
                                let lbl = options_copy.with(|opts| {
                                    opts.iter()
                                        .find(|o| o.value == val_label)
                                        .map(|o| o.label.clone())
                                        .unwrap_or_else(|| val_label.clone())
                                });
                                format!("{lbl} ×")
                            })
                            .style(move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .flex_shrink(1.0)
                                    .min_width_px(0.0)
                                    .overflow_wrap(OverflowWrap::BreakWord)
                                    .line_height_ratio(theme.typography.caption.line_height)
                                    .text_style(TypedTextStyle {
                                        color: theme.text.primary,
                                        font_size: theme.typography.caption.size,
                                        font_weight: 500,
                                        text_align: TextAlign::Left,
                                        opacity: 1.0,
                                    })
                            }),
                        )
                },
            );

            Node::new()
                .test_id(t_tid)
                .style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .width_pct(100.0)
                        .min_width_px(0.0)
                        .flex_row()
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(theme.spacing.xs)
                        .align_items(FlexAlign::Center)
                })
                .child(tags_list)
        },
    );

    let base_id_active = base_id.clone();
    let label_id_aria = label_id_str;

    let input_node = TextInput::builder()
        .id(input_id.clone())
        .test_id(input_id.clone())
        .value(TextProp::Derived(Box::new(move || {
            Cow::Owned(state.with(|s| {
                if !multi && !s.is_open() {
                    s.selected()
                        .first()
                        .and_then(|v| {
                            options_copy.with(|opts| {
                                opts.iter().find(|o| o.value == *v).map(|o| o.label.clone())
                            })
                        })
                        .unwrap_or_else(|| s.query().to_owned())
                } else {
                    s.query().to_owned()
                }
            }))
        })))
        .placeholder(placeholder)
        .disabled(disabled_copy)
        .tab_index(move || Some(if disabled_copy.get() { -1i16 } else { 0i16 }))
        .accessibility_role(AriaRole::ComboBox)
        .aria_haspopup(AriaHasPopup::Listbox)
        .aria_expanded(move || {
            Some(if state.with(|s| s.is_open()) {
                AriaTriState::True
            } else {
                AriaTriState::False
            })
        })
        .aria_controls(listbox_id.clone())
        .aria_autocomplete(AriaAutoComplete::List)
        .aria_activedescendant(OptTextProp::Derived(Box::new(move || {
            state.with(|s| s.active_option_id(&base_id_active).map(Cow::Owned))
        })))
        .aria_labelledby(OptTextProp::Derived(Box::new(move || {
            label_copy.get().map(|_| Cow::Owned(label_id_aria.clone()))
        })))
        .nv_style(move || {
            let theme = use_theme();
            let dis = disabled_copy.get();
            let input_bg = if dis {
                theme.surface.subtle
            } else {
                theme.surface.base
            };
            with_input_states(
                TypedStyle::new()
                    .width_pct(100.0)
                    .min_width_px(0.0)
                    .min_height_px(theme.scaled_control_px(38.0))
                    .padding_xy(theme.spacing.md, theme.spacing.sm)
                    .line_height_ratio(theme.typography.body.line_height)
                    .surface(TypedSurfaceStyle {
                        background: input_bg,
                        border_width: if theme.is_high_contrast() { 2.0 } else { 1.0 },
                        border_color: theme.border.strong,
                        border_radius: theme.radius.md,
                        opacity: if dis { 0.55 } else { 1.0 },
                        box_shadow: None,
                    })
                    .text_style(TypedTextStyle {
                        color: theme.text.primary,
                        font_size: theme.typography.body.size,
                        font_weight: 400,
                        text_align: TextAlign::Left,
                        opacity: if dis { 0.55 } else { 1.0 },
                    }),
                &theme,
                input_bg,
                false,
                dis,
            )
        })
        .on_pointer_down(Rc::new(move |_| {
            if !untrack(|| disabled_copy.get()) {
                pointer_down_on_input.set(true);
            }
        }))
        .on_pointer_up(Rc::new(move |_| {
            pointer_down_on_input.set(false);
        }))
        .on_pointer_cancel(Rc::new(move |_| {
            pointer_down_on_input.set(false);
        }))
        .on_press(move |()| {
            pointer_down_on_input.set(false);
            suppress_next_focus_open.set(false);
            if !untrack(|| disabled_copy.get()) {
                state.with_mut(|s| s.open());
            }
        })
        .on_focus(move |()| {
            if suppress_next_focus_open.get() {
                suppress_next_focus_open.set(false);
                return;
            }
            if !untrack(|| disabled_copy.get()) && !pointer_down_on_input.get() {
                state.with_mut(|s| s.open());
            }
        })
        .on_blur(move |()| {
            pointer_down_on_input.set(false);
            suppress_next_focus_open.set(false);
        })
        .on_change(move |next_q: String| {
            pointer_down_on_input.set(false);
            if !untrack(|| disabled_copy.get()) {
                state.with_mut(|s| s.set_query(next_q.clone()));
                if let Some(handler) = on_query_change {
                    let _ = handler.try_call(next_q);
                }
            }
        })
        .on_key_down(Rc::new(move |cx| {
            pointer_down_on_input.set(false);
            if untrack(|| disabled_copy.get()) {
                return;
            }
            let key = cx.event().key().to_owned();
            let act = state.with_mut(|s| s.handle_key(&key));
            if act != ComboboxAction::None {
                cx.stop_propagation();
            }
            if matches!(
                act,
                ComboboxAction::Selected(_)
                    | ComboboxAction::Deselected(_)
                    | ComboboxAction::RemovedLastTag(_)
            ) && let Some(handler) = on_change
            {
                let sel = state.with_untracked(|s| s.selected().to_vec());
                let _ = handler.try_call(sel);
            }
        }))
        .build();

    let base_id_pop = base_id.clone();
    let input_id_pop = input_id;
    let listbox_id_pop = listbox_id;

    let muted_style = || {
        let theme = use_theme();
        TypedStyle::new()
            .min_width_px(0.0)
            .line_height_ratio(theme.typography.ui.line_height)
            .padding_xy(theme.spacing.md, theme.spacing.sm)
            .text_style(TypedTextStyle {
                color: theme.text.tertiary,
                font_size: theme.typography.ui.size,
                font_weight: 400,
                text_align: TextAlign::Left,
                opacity: 1.0,
            })
    };

    let popup_view = Show::new(
        move || state.with(|s| s.is_open()),
        move || {
            let b_id = base_id_pop.clone();
            let b_id_load = base_id_pop.clone();
            let b_id_empty = base_id_pop.clone();
            let iid = input_id_pop.clone();
            let lbid = listbox_id_pop.clone();

            let body = Show::new(loading_copy, move || {
                Text(move || loading_msg_copy.get())
                    .test_id(format!("{b_id_load}-loading"))
                    .aria(AriaProps::new().live(AriaLive::Polite))
                    .style(muted_style)
            })
            .fallback(move || {
                let b_id_e = b_id_empty.clone();
                let b_id_list = b_id.clone();
                Show::new(
                    move || state.with(|s| s.is_empty()),
                    move || {
                        Text(move || empty_msg_copy.get())
                            .test_id(format!("{b_id_e}-empty"))
                            .aria(AriaProps::new().live(AriaLive::Polite))
                            .style(muted_style)
                    },
                )
                .fallback(move || {
                    let b_id_opt = b_id_list.clone();
                    For::new(
                        move || {
                            state.with(|s| {
                                s.filtered_options().into_iter().cloned().collect::<Vec<_>>()
                            })
                        },
                        |opt| opt.value.clone(),
                        move |opt_sig: ReadSignal<ComboboxOption>| {
                            let opt_val = opt_sig.peek().value;
                            let opt_tid = format!("{b_id_opt}-option-{opt_val}");
                            let is_disabled = move || opt_sig.with(|o| o.disabled);
                            let opt_val_sel = opt_val.clone();
                            let opt_val_hl = opt_val.clone();
                            let opt_val_txt = opt_val.clone();

                            Node::new()
                                .debug_id(opt_tid.clone())
                                .test_id(opt_tid)
                                .aria(AriaProps::new().role(AriaRole::Option).selected(move || {
                                    let is_sel =
                                        state.with(|s| s.selected().iter().any(|v| v == &opt_val_sel));
                                    Some(if is_sel {
                                        AriaTriState::True
                                    } else {
                                        AriaTriState::False
                                    })
                                }))
                                .with(
                                    InteractionProps::new()
                                        .disabled(is_disabled)
                                        .keep_focus_on_press(true),
                                )
                                .style(move || {
                                    let theme = use_theme();
                                    let opt_disabled = is_disabled();
                                    let is_hl = !opt_disabled
                                        && state.with(|s| {
                                            s.highlighted_option()
                                                .is_some_and(|o| o.value == opt_val_hl)
                                        });
                                    listbox_option_style(&theme, is_hl, opt_disabled)
                                })
                                .on_press(move |_| {
                                    if !untrack(|| disabled_copy.get() || is_disabled()) {
                                        let act = state.with_mut(|s| s.select_value(&opt_val));
                                        if !state.with_untracked(|s| s.is_open()) {
                                            suppress_next_focus_open.set(true);
                                        }
                                        if matches!(
                                            act,
                                            ComboboxAction::Selected(_)
                                                | ComboboxAction::Deselected(_)
                                        ) && let Some(handler) = on_change
                                        {
                                            let sel =
                                                state.with_untracked(|s| s.selected().to_vec());
                                            let _ = handler.try_call(sel);
                                        }
                                    }
                                })
                                .child(Text(move || opt_sig.with(|o| o.label.clone())).style(
                                    move || {
                                        let theme = use_theme();
                                        let opt_disabled = is_disabled();
                                        let (is_sel, is_hl) = state.with(|s| {
                                            let sel = s.selected().iter().any(|v| v == &opt_val_txt);
                                            let hl = !opt_disabled
                                                && s.highlighted_option()
                                                    .is_some_and(|o| o.value == opt_val_txt);
                                            (sel, hl)
                                        });
                                        listbox_option_text_style(&theme, is_sel, is_hl)
                                    },
                                ))
                        },
                    )
                })
            });

            Node::new()
                .debug_id(lbid.clone())
                .test_id(lbid)
                .with(listbox_popover_mod(iid, || true))
                .aria(
                    AriaProps::new()
                        .role(AriaRole::ListBox)
                        .multiselectable(multi),
                )
                .with(InteractionProps::new().focusable(true).tab_index(-1i16))
                .style(move || listbox_popover_style(&use_theme()))
                .on_custom("close", move |_| {
                    state.with_mut(|s| s.close());
                })
                .child(body)
        },
    );

    Node::new()
        .test_id(base_id)
        .with(with)
        .style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .flex_col()
                .gap(theme.spacing.xs)
                .width_pct(100.0)
                .min_width_px(0.0)
                .merge_opt(nv_style_copy.get().as_ref())
        })
        .child(label_view)
        .child(tags_view)
        .child(input_node)
        .child(popup_view)
}
