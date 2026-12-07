//! Accessible single-select [`Select`]: the APG select-only combobox (`role="combobox"`,
//! `aria-haspopup="listbox"`, `aria-expanded`, `aria-controls` while open,
//! `aria-activedescendant`) over an `OverlayLayer::Popover` listbox whose options keep focus on
//! the combobox (`keep_focus_on_press`), Unicode typeahead, and a native form field.

use std::borrow::Cow;

use nativeview_abi::{FlexAlign, FlexJustify, InteractionEvent};
use nativeview_reactive::{untrack, Callback, LocalSignal, ReadSignal};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{
    AriaHasPopup, AriaLive, AriaRole, AriaTriState, OverflowWrap, TextAlign,
};
use nativeview_view::{
    component, AriaProps, For, ModifierList, Node, OptProp, OptTextProp, Prop, Show, Text,
    TextProp, View,
};

use crate::components::control_chrome::{
    control_desc_style, control_label_style, join_describedby,
};
use crate::components::form_view::{use_choice_form_value, HiddenInput};
use crate::components::interactive::{
    monotonic_now_ms, use_instance_id, with_pressable_states, InteractionProps,
};
use crate::components::listbox::{
    listbox_option_style, listbox_option_text_style, listbox_popover_mod, listbox_popover_style,
    ListOption,
};
use crate::components::roles::select_colors;
use crate::components::select_state::{enabled_index_of, SelectAction, SelectState};
use crate::components::tooltip::{
    apply_tooltip_disabled_pointer_events, merge_aria_describedby, use_tooltip_trigger,
    TooltipTriggerContext,
};
use crate::surface::{SurfaceStyleExt, TypedSurfaceStyle, TypedTextStyle};
use crate::theme::{use_theme, Theme};

fn chevron_style(theme: &Theme) -> TypedStyle {
    TypedStyle::new()
        .flex_shrink(0.0)
        .line_height_ratio(1.0)
        .text_style(TypedTextStyle {
            color: theme.text.secondary,
            font_size: theme.typography.ui.size,
            font_weight: 600,
            text_align: TextAlign::Center,
            opacity: 1.0,
        })
}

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
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let tip_ctx = use_tooltip_trigger();
    let options_copy = options.into_copy();
    let value_copy = value.into_copy();
    let label_copy = label.into_copy();
    let placeholder_copy = placeholder.into_copy();
    let helper_copy = helper_text.into_copy();
    let error_copy = error.into_copy();
    let disabled_copy = disabled.into_copy();
    let aria_desc_copy = aria_describedby.into_copy();
    let a11y_copy = accessibility_label.into_copy();
    let nv_style_copy = nv_style.into_copy();

    let state = LocalSignal::new(SelectState::new());
    use_choice_form_value(name.clone(), value_copy, options_copy, on_change);

    let id_init = untrack(|| id.get()).map(Cow::into_owned);
    let tid_init = untrack(|| test_id.get()).map(Cow::into_owned);
    let base_id = use_instance_id(
        "nv-select",
        id_init
            .as_deref()
            .filter(|s| !s.is_empty())
            .or(tid_init.as_deref()),
    );
    let trigger_id = id_init
        .as_deref()
        .filter(|s| !s.is_empty())
        .map_or_else(|| format!("{base_id}-trigger"), str::to_owned);
    let listbox_id = format!("{base_id}-listbox");
    let label_id_str = format!("{base_id}-label");
    let error_id_str = format!("{base_id}-error");
    let helper_id_str = format!("{base_id}-helper");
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
                    control_label_style(&theme, disabled_copy.get())
                })
        },
    );

    let base_id_active = base_id.clone();
    let listbox_id_ctrl = listbox_id.clone();
    let label_id_aria = label_id_str.clone();
    let err_id_aria = error_id_str.clone();
    let help_id_aria = helper_id_str.clone();

    let merged_desc = OptTextProp::Derived(Box::new(move || {
        let desc_id = if error_copy.get().is_some() {
            Some(err_id_aria.clone())
        } else if helper_copy.get().is_some() {
            Some(help_id_aria.clone())
        } else {
            None
        };
        let own = aria_desc_copy.get().map(Cow::into_owned);
        merge_aria_describedby(join_describedby(own, desc_id), tip_ctx).map(Cow::Owned)
    }));

    let trigger_node = Node::new()
        .debug_id(trigger_id.clone())
        .test_id(trigger_id.clone())
        .aria(
            AriaProps::new()
                .role(AriaRole::ComboBox)
                .label(OptTextProp::Derived(Box::new(move || {
                    a11y_copy
                        .get()
                        .filter(|s| !s.is_empty())
                        .or_else(|| label_copy.get())
                })))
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
                .labelled_by(OptTextProp::Derived(Box::new(move || {
                    if a11y_copy.get().is_some_and(|s| !s.is_empty()) {
                        None
                    } else {
                        label_copy
                            .get()
                            .map(|_| Cow::Owned(label_id_aria.clone()))
                    }
                })))
                .described_by(merged_desc)
                .invalid(move || error_copy.get().is_some()),
        )
        .with(
            InteractionProps::new()
                .disabled(disabled_copy)
                .focusable(true)
                .tab_index(move || Some(if disabled_copy.get() { -1i16 } else { 0i16 })),
        )
        .style(move || {
            let theme = use_theme();
            let is_open = state.with(|s| s.is_open());
            let has_error = error_copy.get().is_some();
            let dis = disabled_copy.get();
            let sc = select_colors(&theme, is_open, has_error);
            let trigger_bg = if dis { theme.surface.subtle } else { sc.bg };
            apply_tooltip_disabled_pointer_events(
                with_pressable_states(
                    TypedStyle::new()
                        .flex_row()
                        .width_pct(100.0)
                        .min_width_px(0.0)
                        .min_height_px(theme.scaled_control_px(38.0))
                        .justify_content(FlexJustify::SpaceBetween)
                        .align_items(FlexAlign::Center)
                        .gap(theme.spacing.sm)
                        .padding_xy(theme.spacing.md, theme.spacing.sm)
                        .surface(TypedSurfaceStyle {
                            background: trigger_bg,
                            border_width: sc.border_width,
                            border_color: sc.border,
                            border_radius: theme.radius.md,
                            opacity: if dis { 0.55 } else { 1.0 },
                            box_shadow: None,
                        }),
                    &theme,
                    trigger_bg,
                    dis,
                ),
                dis,
                tip_ctx,
            )
        })
        .on_focus(move |_| {
            TooltipTriggerContext::notify_focus(tip_ctx, untrack(|| disabled_copy.get()));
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
                        s.handle_key(opts, selected, key, alt, monotonic_now_ms() as u64)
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
                    options_copy
                        .with(|opts| opts.iter().find(|o| o.value == v).map(|o| o.label.clone()))
                });
                selected_label
                    .map(Cow::Owned)
                    .unwrap_or_else(|| placeholder_copy.get())
            })
            .test_id(value_tid)
            .style(move || {
                let theme = use_theme();
                let is_open = state.with(|s| s.is_open());
                let has_error = error_copy.get().is_some();
                let sc = select_colors(&theme, is_open, has_error);
                let has_selected = value_copy.get().as_deref().is_some_and(|v| {
                    options_copy.with(|opts| opts.iter().any(|o| o.value == v))
                });
                TypedStyle::new()
                    .flex_shrink(1.0)
                    .min_width_px(0.0)
                    .overflow_wrap(OverflowWrap::BreakWord)
                    .line_height_ratio(theme.typography.body.line_height)
                    .text_style(TypedTextStyle {
                        color: if has_selected {
                            sc.fg
                        } else {
                            theme.text.tertiary
                        },
                        font_size: theme.typography.body.size,
                        font_weight: 400,
                        text_align: TextAlign::Left,
                        opacity: 1.0,
                    })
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
            .style(move || chevron_style(&use_theme())),
        );

    let base_id_pop = base_id.clone();
    let trigger_id_pop = trigger_id;
    let listbox_id_pop = listbox_id;
    let label_id_pop = label_id_str;

    let popup_view = Show::new(
        move || state.with(|s| s.is_open()),
        move || {
            let b_id = base_id_pop.clone();
            let tid = trigger_id_pop.clone();
            let lbid = listbox_id_pop.clone();
            let lid = label_id_pop.clone();

            let options_list = For::new(
                Prop::Derived(Box::new(move || {
                    options_copy.with(|opts| opts.iter().cloned().enumerate().collect::<Vec<_>>())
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

                    Node::new()
                        .debug_id(OptTextProp::Derived(Box::new(move || {
                            Some(Cow::Owned(format!("{b_id_opt}-opt{}", idx_get())))
                        })))
                        .test_id(opt_tid)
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
                        .style(move || {
                            let theme = use_theme();
                            let hl =
                                options_copy.with(|opts| state.with(|s| s.highlighted(opts)));
                            listbox_option_style(&theme, hl == Some(idx_get()), is_disabled())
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
                        .child(Text(move || row.with(|(_, o)| o.label.clone())).style(move || {
                            let theme = use_theme();
                            let is_sel =
                                value_copy.get().as_deref() == Some(opt_val_sel2.as_str());
                            let hl =
                                options_copy.with(|opts| state.with(|s| s.highlighted(opts)));
                            listbox_option_text_style(&theme, is_sel, hl == Some(idx_get()))
                        }))
                        .child(Show::new(
                            move || value_copy.get().as_deref() == Some(opt_val_sel3.as_str()),
                            || Text("\u{2713}").style(move || chevron_style(&use_theme())),
                        ))
                },
            );

            Node::new()
                .debug_id(lbid.clone())
                .test_id(lbid)
                .with(listbox_popover_mod(tid, || true))
                .aria(
                    AriaProps::new()
                        .role(AriaRole::ListBox)
                        .labelled_by(OptTextProp::Derived(Box::new(move || {
                            label_copy.get().map(|_| Cow::Owned(lid.clone()))
                        }))),
                )
                .style(move || listbox_popover_style(&use_theme()))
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
                HiddenInput::builder()
                    .name(field.clone())
                    .value(TextProp::Derived(Box::new(move || {
                        value_copy.get().unwrap_or(Cow::Borrowed(""))
                    })))
                    .build()
            },
        )
    });

    let desc_view = Show::new(
        move || error_copy.get().is_some(),
        move || {
            let eid = error_id_str.clone();
            Text(move || error_copy.get().unwrap_or(Cow::Borrowed("")))
                .debug_id(eid.clone())
                .test_id(eid)
                .aria(
                    AriaProps::new()
                        .role(AriaRole::Alert)
                        .live(AriaLive::Assertive),
                )
                .style(move || control_desc_style(&use_theme(), true))
        },
    )
    .fallback(move || {
        let hid = helper_id_str.clone();
        Show::new(
            move || helper_copy.get().is_some(),
            move || {
                let hid = hid.clone();
                Text(move || helper_copy.get().unwrap_or(Cow::Borrowed("")))
                    .debug_id(hid.clone())
                    .test_id(hid)
                    .style(move || control_desc_style(&use_theme(), false))
            },
        )
    });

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
        .child(trigger_node)
        .child(popup_view)
        .child(hidden_field)
        .child(desc_view)
}
