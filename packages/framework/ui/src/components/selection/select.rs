//! Accessible single-select [`Select`]: the APG select-only combobox (`role="combobox"`,
//! `aria-haspopup="listbox"`, `aria-expanded`, `aria-controls` while open,
//! `aria-activedescendant`) over an `OverlayLayer::Popover` listbox whose options keep focus on
//! the combobox (`keep_focus_on_press`), Unicode typeahead, and a native form field.

use std::borrow::Cow;

use nativeview_abi::InteractionEvent;
use nativeview_reactive::{Callback, LocalSignal, ReadSignal, untrack};
use nativeview_style::{SlotRecipe, StyleSpec, TypedStyle};
use nativeview_tables::tables::{AriaHasPopup, AriaRole, AriaTriState};
use nativeview_view::{
    AnyView, AriaProps, For, ModifierFn, ModifierList, Node, OptProp, OptTextProp, Prop, Show,
    Text, TextProp, View, component,
};

#[cfg(feature = "select")]
use crate::components::native_select::NativeSelect;
use crate::presentation::PresentationPolicy;

use crate::components::form_view::use_choice_form_value;
use crate::components::interactive::InteractionProps;
use crate::components::listbox::{ListOption, listbox_popover_mod};
use crate::components::select_state::{SelectAction, SelectState, enabled_index_of};
use crate::components::tooltip::{
    TooltipTriggerContext, apply_tooltip_disabled_pointer_events, use_tooltip_trigger,
};
#[cfg(feature = "select")]
use crate::parts::select_leaf_presentation;
use crate::parts::{FieldText, field_base_id, field_root, hidden_input_view};
use crate::recipes::{
    SelectRecipe, SelectRecipeProps, SelectSlots, merge_slot_and_class, try_use_recipe_theme,
};

/// Accessible single-select dropdown.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Select(
    options: Prop<Vec<ListOption>>,
    #[prop(default)] value: OptTextProp,
    #[prop(optional, strip_option, into)] on_change: Option<Callback<String>>,
    #[prop(default)] label: OptTextProp,
    #[prop(default = "Select an option")] placeholder: TextProp,
    #[prop(default)] helper_text: OptTextProp,
    #[prop(default)] error: OptTextProp,
    #[prop(optional, strip_option, into)] name: Option<String>,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default)] id: OptTextProp,
    #[prop(default)] aria_describedby: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] slots: SelectSlots,
    #[prop(default)] presentation: OptProp<PresentationPolicy>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default, into)] with: ModifierFn,
) -> impl View {
    let options_copy = options.into_copy();
    let value_copy = value.into_copy();
    let label_copy = label.into_copy();
    let placeholder_copy = placeholder.into_copy();
    let helper_copy = helper_text.into_copy();
    let error_copy = error.into_copy();
    let disabled_copy = disabled.into_copy();
    let aria_desc_copy = aria_describedby.into_copy();
    let a11y_copy = accessibility_label.into_copy();
    let class_copy = class.into_copy();
    let nv_style_copy = nv_style.into_copy();
    let id = id.into_copy();
    let test_id = test_id.into_copy();
    let presentation = presentation.into_copy();

    let recipe_theme = try_use_recipe_theme();
    let resolve_select = move |props: &SelectRecipeProps| match recipe_theme {
        Some(sig) => sig.with(|rt| rt.resolve_select(props)),
        None => SelectRecipe.resolve_slots(props),
    };
    let field_text = move || {
        FieldText::new(
            &field_base_id("nv-select", id, test_id),
            label_copy,
            a11y_copy,
        )
        .with_messages(helper_copy, error_copy)
    };
    let chrome = {
        let slots = slots.clone();
        // `drawn`: the root carries the control's base test id (a native leaf carries it itself).
        move |field: &FieldText, control: AnyView, with: ModifierList, drawn: bool| {
            let SelectSlots {
                root,
                label,
                helper,
                error,
                ..
            } = slots.clone();
            let base = SelectRecipeProps::default;
            field_root(
                "select",
                move || {
                    merge_slot_and_class(
                        resolve_select(&base()).root,
                        root.clone(),
                        class_copy.get(),
                    )
                },
                nv_style_copy,
            )
            .test_id(drawn.then(|| field.base_id().to_owned()))
            .with(with)
            .child(field.label_view(
                "select-label",
                move || {
                    let props = SelectRecipeProps {
                        disabled: disabled_copy.get(),
                        ..base()
                    };
                    resolve_select(&props).label.merge(label.clone())
                },
                None,
            ))
            .child(control)
            .child(field.message_view(
                ["select-error", "select-helper"],
                move || resolve_select(&base()).error.merge(error.clone()),
                move || resolve_select(&base()).helper.merge(helper.clone()),
            ))
        }
    };

    #[cfg(feature = "select")]
    let native = {
        let name = name.clone();
        let with = with.clone();
        let chrome = chrome.clone();
        move || {
            let field = field_text();
            let mut mods = with.call();
            mods.push(field.labelled_by_aria());
            mods.push(AriaProps::new().invalid(move || error_copy.get().is_some()));
            let native_placeholder =
                OptTextProp::Derived(Box::new(move || Some(placeholder_copy.get())));
            let mut native = NativeSelect::builder()
                .options(options_copy)
                .value(value_copy)
                .placeholder(native_placeholder)
                .disabled(disabled_copy)
                .id(id)
                .accessibility_label(field.name())
                .aria_describedby(field.described_by(Some(aria_desc_copy), None))
                .test_id(test_id)
                // The menu button spans its field, as the drawn trigger does.
                .nv_style(TypedStyle::new().width_pct(100.0))
                .with(mods);
            if let Some(n) = name.clone() {
                native = native.name(n);
            }
            if let Some(cb) = on_change {
                native = native.on_change(cb);
            }
            chrome(
                &field,
                AnyView::new(native.build()),
                ModifierList::new(),
                false,
            )
        }
    };

    let drawn = move || {
        let SelectSlots {
            trigger: slot_trigger,
            value: slot_value,
            chevron: slot_chevron,
            popover: slot_popover,
            option: slot_option,
            option_label: slot_option_label,
            indicator: slot_indicator,
            ..
        } = slots.clone();
        let name = name.clone();
        let with = with.call();
        let tip_ctx = use_tooltip_trigger();
        let field = field_text();

        let state = LocalSignal::new(SelectState::new());
        use_choice_form_value(
            name.clone(),
            value_copy,
            options_copy,
            disabled_copy,
            on_change,
        );

        let base_id = field.base_id().to_owned();
        let trigger_id = untrack(|| id.get())
            .filter(|s| !s.is_empty())
            .map_or_else(|| format!("{base_id}-trigger"), Cow::into_owned);
        let listbox_id = format!("{base_id}-listbox");
        let label_id = field.label_id().to_owned();
        let value_tid = format!("{base_id}-value");

        let commit_idx = Callback::new(move |idx: usize| {
            let next_val = untrack(|| {
                options_copy.with(|opts| {
                    let opt = opts.get(idx)?;
                    let cur = value_copy.get();
                    (cur.as_deref() != Some(opt.value.as_str())).then(|| opt.value.clone())
                })
            });
            if let Some(v) = next_val
                && let Some(handler) = on_change
            {
                let _ = handler.try_call(v);
            }
        });

        let base_id_active = base_id.clone();
        let listbox_id_ctrl = listbox_id.clone();
        let merged_desc = field.described_by(Some(aria_desc_copy), tip_ctx);
        let mut focus_mods = nativeview_view::ModifierList::new();
        if let Some(focus) = crate::parts::form_focus_target(name.as_deref()) {
            focus_mods.push(focus);
        }

        let trigger_node = Node::new()
            .with(focus_mods)
            .debug_id(trigger_id.clone())
            .test_id(trigger_id.clone())
            .data_slot("select-trigger")
            .aria(
                AriaProps::new()
                    .role(AriaRole::ComboBox)
                    .label(field.name())
                    .has_popup(AriaHasPopup::Listbox)
                    .expanded(move || {
                        Some(if state.with(|s| s.is_open()) {
                            AriaTriState::True
                        } else {
                            AriaTriState::False
                        })
                    })
                    .controls(OptTextProp::Derived(Box::new(move || {
                        state
                            .with(|s| s.is_open())
                            .then(|| Cow::Owned(listbox_id_ctrl.clone()))
                    })))
                    .active_descendant(OptTextProp::Derived(Box::new(move || {
                        let hl = options_copy.with(|opts| state.with(|s| s.highlighted(opts)));
                        hl.map(|i| Cow::Owned(format!("{base_id_active}-opt{i}")))
                    })))
                    .labelled_by(field.labelled_by())
                    .described_by(merged_desc)
                    .invalid(move || error_copy.get().is_some()),
            )
            .with(
                InteractionProps::new()
                    .disabled(disabled_copy)
                    .focusable(true)
                    .tab_index(move || Some(if disabled_copy.get() { -1i16 } else { 0i16 })),
            )
            .class(move || {
                let props = SelectRecipeProps {
                    open: state.with(|s| s.is_open()),
                    invalid: error_copy.get().is_some(),
                    disabled: disabled_copy.get(),
                    ..SelectRecipeProps::default()
                };
                resolve_select(&props).trigger.merge(slot_trigger.clone())
            })
            .style(move || {
                apply_tooltip_disabled_pointer_events(
                    TypedStyle::new(),
                    disabled_copy.get(),
                    tip_ctx,
                )
            })
            .on_focus({
                let target = Some(trigger_id.clone());
                move |_| {
                    TooltipTriggerContext::notify_focus_target(
                        tip_ctx,
                        untrack(|| disabled_copy.get()),
                        target.clone(),
                    );
                }
            })
            .on_blur(move |_| {
                TooltipTriggerContext::notify_blur(tip_ctx);
                state.with_mut(|s| {
                    let _ = s.close();
                });
            })
            .on_press(move |_| {
                if !untrack(|| disabled_copy.get()) {
                    untrack(|| {
                        let cur = value_copy.get();
                        options_copy.with(|opts| {
                            let selected = enabled_index_of(opts, cur.as_deref());
                            state.with_mut(|s| {
                                let _ = s.toggle(opts, selected);
                            });
                        });
                    });
                }
            })
            .on_key(InteractionEvent::KeyDown, move |cx| {
                let ev = cx.event();
                if untrack(|| disabled_copy.get()) || ev.is_composing() || ev.meta() || ev.ctrl() {
                    return;
                }
                let key = ev.key();
                let alt = ev.alt();
                let act = untrack(|| {
                    let cur = value_copy.get();
                    options_copy.with(|opts| {
                        let selected = enabled_index_of(opts, cur.as_deref());
                        state.with_mut(|s| {
                            s.handle_key(opts, selected, key, alt, crate::parts::now_ms() as u64)
                        })
                    })
                });
                let should_stop = act.consumed() && key != "Tab";
                if should_stop {
                    cx.stop_propagation();
                }
                if let SelectAction::Commit(i) = act {
                    let _ = commit_idx.try_call(i);
                }
            })
            .child(
                Text(move || {
                    let cur = value_copy.get();
                    let selected_label = cur.as_deref().and_then(|v| {
                        options_copy.with(|opts| {
                            opts.iter().find(|o| o.value == v).map(|o| o.label.clone())
                        })
                    });
                    selected_label
                        .map(Cow::Owned)
                        .unwrap_or_else(|| placeholder_copy.get())
                })
                .test_id(value_tid)
                .data_slot("select-value")
                .class(move || {
                    let has_selected = value_copy.get().as_deref().is_some_and(|v| {
                        options_copy.with(|opts| opts.iter().any(|o| o.value == v))
                    });
                    let props = SelectRecipeProps {
                        open: state.with(|s| s.is_open()),
                        invalid: error_copy.get().is_some(),
                        disabled: disabled_copy.get(),
                        placeholder: !has_selected,
                        ..SelectRecipeProps::default()
                    };
                    resolve_select(&props).value.merge(slot_value.clone())
                }),
            )
            .child(
                Text(move || {
                    if state.with(|s| s.is_open()) {
                        "\u{25B4}"
                    } else {
                        "\u{25BE}"
                    }
                })
                .data_slot("select-chevron")
                .class(move || {
                    let props = SelectRecipeProps::default();
                    resolve_select(&props).chevron.merge(slot_chevron.clone())
                }),
            );

        let base_id_pop = base_id.clone();
        let trigger_id_pop = trigger_id;
        let listbox_id_pop = listbox_id;
        let label_id_pop = label_id;

        let popup_view = Show::new(
            move || state.with(|s| s.is_open()),
            move || {
                let b_id = base_id_pop.clone();
                let tid = trigger_id_pop.clone();
                let lbid = listbox_id_pop.clone();
                let lid = label_id_pop.clone();

                let sp = slot_popover.clone();
                let so = slot_option.clone();
                let sol = slot_option_label.clone();
                let si = slot_indicator.clone();

                let options_list = For::new(
                    Prop::Derived(Box::new(move || {
                        options_copy
                            .with(|opts| opts.iter().cloned().enumerate().collect::<Vec<_>>())
                    })),
                    |(_, opt)| opt.value.clone(),
                    move |row: ReadSignal<(usize, ListOption)>| {
                        let opt_val = row.peek().1.value;
                        let idx_get = move || row.with(|(i, _)| *i);
                        let idx_peek = move || untrack(|| row.with(|(i, _)| *i));
                        let is_disabled = move || row.with(|(_, o)| o.disabled);
                        let b_id_opt = b_id.clone();
                        let opt_val_sel = opt_val.clone();
                        let opt_val_sel2 = opt_val.clone();
                        let opt_val_sel3 = opt_val.clone();
                        let opt_tid = format!("{b_id}-option-{opt_val}");
                        let so_row = so.clone();
                        let sol_row = sol.clone();
                        let si_row = si.clone();

                        Node::new()
                            .debug_id(OptTextProp::Derived(Box::new(move || {
                                Some(Cow::Owned(format!("{b_id_opt}-opt{}", idx_get())))
                            })))
                            .test_id(opt_tid)
                            .data_slot("select-option")
                            .aria(AriaProps::new().role(AriaRole::Option).selected(move || {
                                Some(
                                    if value_copy.get().as_deref() == Some(opt_val_sel.as_str()) {
                                        AriaTriState::True
                                    } else {
                                        AriaTriState::False
                                    },
                                )
                            }))
                            .with(
                                InteractionProps::new()
                                    .disabled(is_disabled)
                                    .keep_focus_on_press(true),
                            )
                            .class(move || {
                                let hl =
                                    options_copy.with(|opts| state.with(|s| s.highlighted(opts)));
                                let props = SelectRecipeProps {
                                    highlighted: hl == Some(idx_get()),
                                    option_disabled: is_disabled(),
                                    ..SelectRecipeProps::default()
                                };
                                resolve_select(&props).option.merge(so_row.clone())
                            })
                            .on_pointer(InteractionEvent::PointerEnter, move |_| {
                                if !untrack(|| disabled_copy.get() || is_disabled()) {
                                    let i = idx_peek();
                                    untrack(|| {
                                        options_copy.with(|opts| {
                                            state.with_mut(|s| {
                                                let _ = s.hover(opts, i);
                                            });
                                        });
                                    });
                                }
                            })
                            .on_press(move |_| {
                                if untrack(|| disabled_copy.get() || is_disabled()) {
                                    return;
                                }
                                let i = idx_peek();
                                let act = untrack(|| {
                                    options_copy.with(|opts| state.with_mut(|s| s.commit(opts, i)))
                                });
                                if let SelectAction::Commit(committed) = act {
                                    let _ = commit_idx.try_call(committed);
                                }
                            })
                            .child(
                                Text(move || row.with(|(_, o)| o.label.clone()))
                                    .data_slot("select-option-label")
                                    .class(move || {
                                        let is_sel = value_copy.get().as_deref()
                                            == Some(opt_val_sel2.as_str());
                                        let hl = options_copy
                                            .with(|opts| state.with(|s| s.highlighted(opts)));
                                        let props = SelectRecipeProps {
                                            selected: is_sel,
                                            highlighted: hl == Some(idx_get()),
                                            ..SelectRecipeProps::default()
                                        };
                                        resolve_select(&props).option_label.merge(sol_row.clone())
                                    }),
                            )
                            .child(Show::new(
                                move || value_copy.get().as_deref() == Some(opt_val_sel3.as_str()),
                                move || {
                                    let si_ind = si_row.clone();
                                    Text("\u{2713}").data_slot("select-indicator").class(
                                        move || {
                                            let hl = options_copy
                                                .with(|opts| state.with(|s| s.highlighted(opts)));
                                            let props = SelectRecipeProps {
                                                selected: true,
                                                highlighted: hl == Some(idx_get()),
                                                ..SelectRecipeProps::default()
                                            };
                                            resolve_select(&props).indicator.merge(si_ind.clone())
                                        },
                                    )
                                },
                            ))
                    },
                );

                Node::new()
                    .debug_id(lbid.clone())
                    .test_id(lbid)
                    .data_slot("select-popover")
                    .with(listbox_popover_mod(tid, || true))
                    .aria(AriaProps::new().role(AriaRole::ListBox).labelled_by(
                        OptTextProp::Derived(Box::new(move || {
                            label_copy.get().map(|_| Cow::Owned(lid.clone()))
                        })),
                    ))
                    .class(move || {
                        resolve_select(&SelectRecipeProps::default())
                            .popover
                            .merge(sp.clone())
                    })
                    .on_custom("close", move |_| {
                        state.with_mut(|s| {
                            let _ = s.close();
                        });
                    })
                    .child(options_list)
            },
        );

        let hidden_field = name.map(|field| {
            Show::new(
                move || value_copy.get().is_some(),
                move || {
                    hidden_input_view(
                        field.clone(),
                        TextProp::Derived(Box::new(move || {
                            value_copy.get().unwrap_or(Cow::Borrowed(""))
                        })),
                    )
                },
            )
        });

        AnyView::new(chrome(
            &field,
            AnyView::new((trigger_node, popup_view, hidden_field)),
            with,
            true,
        ))
    };

    #[cfg(feature = "select")]
    return select_leaf_presentation(presentation, native, drawn);
    #[cfg(not(feature = "select"))]
    {
        let _ = presentation;
        drawn()
    }
}
