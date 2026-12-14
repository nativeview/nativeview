//! Accessible searchable single-select & multi-select [`Combobox`] component backed by
//! [`ComboboxState`] (`role="combobox"`, `aria-expanded`, `aria-activedescendant`,
//! `role="listbox"`, `role="option"`) with top-layer anchored listbox (`popover="auto"` +
//! `OverlayLayer::Popover`).

use std::borrow::Cow;
use std::rc::Rc;

use nativeview_reactive::{create_effect, untrack, Callback, LocalSignal, ReadSignal, StoredValue};
use nativeview_style::{SlotRecipe, StyleSpec, TypedStyle};
use nativeview_tables::tables::{AriaAutoComplete, AriaHasPopup, AriaLive, AriaRole, AriaTriState};
use nativeview_view::{
    component, AriaProps, For, ForKeyed, ModifierList, Node, OptProp, OptTextProp, Prop, Show,
    Text, TextProp, View,
};

pub use crate::components::combobox_state::{
    default_combobox_filter, ComboboxAction, ComboboxOption, ComboboxState,
};
use crate::components::inputs::text::NativeTextInput;
use crate::components::interactive::{use_instance_id, InteractionProps};
use crate::components::listbox::listbox_popover_mod;
use crate::recipes::{
    merge_slot_and_class, try_use_recipe_theme, ComboboxRecipe, ComboboxRecipeProps, ComboboxSlots,
};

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
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] slots: ComboboxSlots,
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
    let class_copy = class.into_copy();
    let nv_style_copy = nv_style.into_copy();
    let recipe_theme = try_use_recipe_theme();
    let ComboboxSlots {
        root: slot_root,
        label: slot_label,
        tags: slot_tags,
        tag: slot_tag,
        tag_label: slot_tag_label,
        input: slot_input,
        popover: slot_popover,
        option: slot_option,
        option_label: slot_option_label,
        empty: slot_empty,
    } = slots;

    let resolve_cb = move |props: &ComboboxRecipeProps| match recipe_theme {
        Some(sig) => sig.with(|rt| rt.resolve_combobox(props)),
        None => ComboboxRecipe.resolve_slots(props),
    };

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
            let sl = slot_label.clone();
            Text(move || label_copy.get().unwrap_or(Cow::Borrowed("")))
                .debug_id(lid.clone())
                .test_id(lid)
                .data_slot("combobox-label")
                .class(move || {
                    let props = ComboboxRecipeProps {
                        disabled: disabled_copy.get(),
                        ..ComboboxRecipeProps::default()
                    };
                    resolve_cb(&props).label.merge(sl.clone())
                })
        },
    );

    let base_id_tags = base_id.clone();
    let tags_view = Show::new(
        move || multi && state.with(|s| !s.selected().is_empty()),
        move || {
            let b_id = base_id_tags.clone();
            let t_tid = tags_tid.clone();
            let stags = slot_tags.clone();
            let stag = slot_tag.clone();
            let stag_lbl = slot_tag_label.clone();
            let tags_list = ForKeyed::new(
                move || state.with(|s| s.selected().to_vec()),
                move |val: String| {
                    let tag_tid = format!("{b_id}-tag-{val}");
                    let val_label = val.clone();
                    let val_a11y = val.clone();
                    let remove_val = val;
                    let stag_row = stag.clone();
                    let stag_lbl_row = stag_lbl.clone();

                    Node::new()
                        .test_id(tag_tid)
                        .data_slot("combobox-tag")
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
                        .class(move || {
                            let props = ComboboxRecipeProps {
                                disabled: disabled_copy.get(),
                                ..ComboboxRecipeProps::default()
                            };
                            resolve_cb(&props).tag.merge(stag_row.clone())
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
                            .data_slot("combobox-tag-label")
                            .class(move || {
                                resolve_cb(&ComboboxRecipeProps::default())
                                    .tag_label
                                    .merge(stag_lbl_row.clone())
                            }),
                        )
                },
            );

            Node::new()
                .test_id(t_tid)
                .data_slot("combobox-tags")
                .class(move || {
                    resolve_cb(&ComboboxRecipeProps::default())
                        .tags
                        .merge(stags.clone())
                })
                .child(tags_list)
        },
    );

    let base_id_active = base_id.clone();
    let label_id_aria = label_id_str;

    let input_node = NativeTextInput::builder()
        .id(input_id.clone())
        .test_id(input_id.clone())
        .data_slot("combobox-input")
        .class(Prop::Derived(Box::new(move || {
            let props = ComboboxRecipeProps {
                disabled: disabled_copy.get(),
                ..ComboboxRecipeProps::default()
            };
            resolve_cb(&props).input.merge(slot_input.clone())
        })))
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

    let popup_view = Show::new(
        move || state.with(|s| s.is_open()),
        move || {
            let b_id = base_id_pop.clone();
            let b_id_load = base_id_pop.clone();
            let b_id_empty = base_id_pop.clone();
            let iid = input_id_pop.clone();
            let lbid = listbox_id_pop.clone();
            let sp = slot_popover.clone();
            let so = slot_option.clone();
            let sol = slot_option_label.clone();
            let se_load = slot_empty.clone();
            let se_empty = slot_empty.clone();

            let body = Show::new(loading_copy, move || {
                let se = se_load.clone();
                Text(move || loading_msg_copy.get())
                    .test_id(format!("{b_id_load}-loading"))
                    .data_slot("combobox-empty")
                    .aria(AriaProps::new().live(AriaLive::Polite))
                    .class(move || {
                        resolve_cb(&ComboboxRecipeProps::default())
                            .empty
                            .merge(se.clone())
                    })
            })
            .fallback(move || {
                let b_id_e = b_id_empty.clone();
                let b_id_list = b_id.clone();
                let se_e = se_empty.clone();
                let so_list = so.clone();
                let sol_list = sol.clone();
                Show::new(
                    move || state.with(|s| s.is_empty()),
                    move || {
                        let se = se_e.clone();
                        Text(move || empty_msg_copy.get())
                            .test_id(format!("{b_id_e}-empty"))
                            .data_slot("combobox-empty")
                            .aria(AriaProps::new().live(AriaLive::Polite))
                            .class(move || {
                                resolve_cb(&ComboboxRecipeProps::default())
                                    .empty
                                    .merge(se.clone())
                            })
                    },
                )
                .fallback(move || {
                    let b_id_opt = b_id_list.clone();
                    let so_f = so_list.clone();
                    let sol_f = sol_list.clone();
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
                            let so_row = so_f.clone();
                            let sol_row = sol_f.clone();

                            Node::new()
                                .debug_id(opt_tid.clone())
                                .test_id(opt_tid)
                                .data_slot("combobox-option")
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
                                .class(move || {
                                    let opt_disabled = is_disabled();
                                    let is_hl = !opt_disabled
                                        && state.with(|s| {
                                            s.highlighted_option()
                                                .is_some_and(|o| o.value == opt_val_hl)
                                        });
                                    let props = ComboboxRecipeProps {
                                        highlighted: is_hl,
                                        option_disabled: opt_disabled,
                                        ..ComboboxRecipeProps::default()
                                    };
                                    resolve_cb(&props).option.merge(so_row.clone())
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
                                .child(
                                    Text(move || opt_sig.with(|o| o.label.clone()))
                                        .data_slot("combobox-option-label")
                                        .class(move || {
                                            let opt_disabled = is_disabled();
                                            let (is_sel, is_hl) = state.with(|s| {
                                                let sel = s.selected().iter().any(|v| v == &opt_val_txt);
                                                let hl = !opt_disabled
                                                    && s.highlighted_option()
                                                        .is_some_and(|o| o.value == opt_val_txt);
                                                (sel, hl)
                                            });
                                            let props = ComboboxRecipeProps {
                                                selected: is_sel,
                                                highlighted: is_hl,
                                                ..ComboboxRecipeProps::default()
                                            };
                                            resolve_cb(&props).option_label.merge(sol_row.clone())
                                        }),
                                )
                        },
                    )
                })
            });

            Node::new()
                .debug_id(lbid.clone())
                .test_id(lbid)
                .data_slot("combobox-popover")
                .with(listbox_popover_mod(iid, || true))
                .aria(
                    AriaProps::new()
                        .role(AriaRole::ListBox)
                        .multiselectable(multi),
                )
                .with(InteractionProps::new().keep_focus_on_press(true))
                .class(move || {
                    resolve_cb(&ComboboxRecipeProps::default())
                        .popover
                        .merge(sp.clone())
                })
                .on_custom("close", move |_| {
                    state.with_mut(|s| s.close());
                })
                .child(body)
        },
    );

    Node::new()
        .test_id(base_id)
        .data_slot("combobox")
        .with(with)
        .class(move || {
            merge_slot_and_class(
                resolve_cb(&ComboboxRecipeProps::default()).root,
                slot_root.clone(),
                class_copy.get(),
            )
        })
        .style(move || TypedStyle::new().merge_opt(nv_style_copy.get().as_ref()))
        .child(label_view)
        .child(tags_view)
        .child(input_node)
        .child(popup_view)
}
