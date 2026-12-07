//! Accessible data-driven [`RadioGroup`]: WAI-ARIA `radiogroup` / `radio` roles, roving
//! `tabIndex`, wrapping arrow navigation that skips disabled options (RTL-aware), a native radio
//! form field (omitted while nothing is selected, draft restored through `on_change`), and
//! [`TooltipTriggerContext`] integration.

use std::borrow::Cow;

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify, InteractionEvent};
use nativeview_reactive::{untrack, Callback, Memo, ReadSignal};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{
    AriaLive, AriaOrientation, AriaRole, AriaTriState, FlexWrap, TextAlign,
};
use nativeview_tables::LayoutDirection;
use nativeview_view::{
    component, AriaProps, For, ModifierList, Node, OptProp, OptTextProp, Prop, Show, Text,
    TextProp, View,
};

use crate::components::control_chrome::{control_desc_style, control_label_style, use_is_rtl};
use crate::components::form_view::{use_choice_form_value, HiddenInput};
use crate::components::interactive::{use_instance_id, with_pressable_states, InteractionProps};
use crate::components::listbox::{
    first_enabled_index, last_enabled_index, step_enabled_index, ListOption,
};
use crate::components::roles::radio_colors;
use crate::components::tooltip::{
    apply_tooltip_disabled_pointer_events, merge_aria_describedby, use_tooltip_trigger,
    TooltipTriggerContext,
};
use crate::focus::Orientation;
use crate::surface::{SurfaceStyleExt, TypedSurfaceStyle, TypedTextStyle};
use crate::theme::use_theme;

/// Next selected index for a radio-group navigation `key` from `current` (wrapping, skipping
/// disabled; `ArrowLeft` / `ArrowRight` mirrored under RTL). `None` for non-navigation keys.
pub fn radio_nav_index(
    options: &[ListOption],
    current: Option<usize>,
    key: &str,
    is_rtl: bool,
) -> Option<usize> {
    let len = options.len();
    let disabled = |i: usize| options[i].disabled;
    let forward = match key {
        "ArrowDown" => true,
        "ArrowUp" => false,
        "ArrowRight" => !is_rtl,
        "ArrowLeft" => is_rtl,
        "Home" => return first_enabled_index(len, disabled),
        "End" => return last_enabled_index(len, disabled),
        _ => return None,
    };
    step_enabled_index(len, current, forward, true, disabled)
}

/// Index owning the roving tab stop: the checked enabled option, else the first enabled one.
pub fn radio_tab_stop(options: &[ListOption], selected: Option<&str>) -> Option<usize> {
    selected
        .and_then(|sel| options.iter().position(|o| !o.disabled && o.value == sel))
        .or_else(|| first_enabled_index(options.len(), |i| options[i].disabled))
}

/// Accessible WAI-ARIA `radiogroup`. Each option renders as `{base_id}-{value}` (test id and
/// DOM id) so labels, tests and `aria-activedescendant`-style references stay stable.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn RadioGroup(
    options: Prop<Vec<ListOption>>,
    #[prop(default)] value: OptTextProp,
    #[prop(optional, strip_option, into)] on_change: Option<Callback<String>>,
    #[prop(default)] label: OptTextProp,
    #[prop(default)] helper_text: OptTextProp,
    #[prop(default)] error: OptTextProp,
    #[prop(optional, strip_option, into)] name: Option<String>,
    #[prop(default = Orientation::Vertical)] orientation: Prop<Orientation>,
    #[prop(default)] direction: OptProp<LayoutDirection>,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default)] id: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] aria_describedby: OptTextProp,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let options_copy = options.into_copy();
    let value_copy = value.into_copy();
    let label_copy = label.into_copy();
    let helper_copy = helper_text.into_copy();
    let error_copy = error.into_copy();
    let orientation_copy = orientation.into_copy();
    let direction_copy = direction.into_copy();
    let disabled_copy = disabled.into_copy();
    let id_copy = id.into_copy();
    let tid_copy = test_id.into_copy();
    let a11y_copy = accessibility_label.into_copy();
    let aria_desc_copy = aria_describedby.into_copy();
    let nv_style_copy = nv_style.into_copy();

    use_choice_form_value(name.clone(), value_copy, options_copy, on_change);

    let id_init = untrack(|| id_copy.get()).map(Cow::into_owned);
    let tid_init = untrack(|| tid_copy.get()).map(Cow::into_owned);
    let base_id = use_instance_id(
        "nv-radiogroup",
        id_init
            .as_deref()
            .filter(|s| !s.is_empty())
            .or(tid_init.as_deref()),
    );
    let label_id_str = format!("{base_id}-label");
    let error_id_str = format!("{base_id}-error");
    let helper_id_str = format!("{base_id}-helper");

    let on_nav = Callback::new(move |(from, key): (usize, &'static str)| {
        if untrack(|| disabled_copy.get()) {
            return;
        }
        let Some(handler) = on_change else {
            return;
        };
        let is_rtl = untrack(|| use_is_rtl(direction_copy.get()));
        let next_val = untrack(|| {
            let cur = value_copy.get();
            options_copy.with(|opts| {
                radio_nav_index(opts, Some(from), key, is_rtl).and_then(|idx| {
                    let v = opts[idx].value.as_str();
                    (cur.as_deref() != Some(v)).then(|| v.to_owned())
                })
            })
        });
        if let Some(v) = next_val {
            let _ = handler.try_call(v);
        }
    });
    let on_select = Callback::new(move |v: String| {
        if !untrack(|| disabled_copy.get())
            && let Some(handler) = on_change
        {
            let _ = handler.try_call(v);
        }
    });

    let label_id_for_view = label_id_str.clone();
    let label_view = Show::new(
        move || label_copy.get().is_some(),
        move || {
            let lid = label_id_for_view.clone();
            Text(move || label_copy.get().unwrap_or(Cow::Borrowed("")))
                .debug_id(lid.clone())
                .test_id(lid)
                .style(move || {
                    let theme = use_theme();
                    control_label_style(&theme, disabled_copy.get())
                })
        },
    );

    let hidden_field = name.map(|field_name| {
        Show::new(
            move || value_copy.get().is_some(),
            move || {
                HiddenInput::builder()
                    .name(field_name.clone())
                    .value(TextProp::Derived(Box::new(move || {
                        value_copy.get().unwrap_or(Cow::Borrowed(""))
                    })))
                    .build()
            },
        )
    });

    let base_id_items = base_id.clone();
    let items_list = For::new(
        Prop::Derived(Box::new(move || {
            options_copy.with(|opts| opts.iter().cloned().enumerate().collect::<Vec<_>>())
        })),
        |(_, opt)| opt.value.clone(),
        move |row: ReadSignal<(usize, ListOption)>| {
            let opt_val = row.peek().1.value;
            let idx = Memo::new(move || row.with(|(i, _)| *i));
            let item_id = format!("{base_id_items}-{opt_val}");
            let opt_val_checked = opt_val.clone();
            RadioOption::builder()
                .item_id(item_id)
                .index(idx)
                .value(opt_val)
                .label(TextProp::Derived(Box::new(move || {
                    Cow::Owned(row.with(|(_, o)| o.label.clone()))
                })))
                .checked(move || value_copy.get().as_deref() == Some(opt_val_checked.as_str()))
                .tab_stop(move || {
                    let sel = value_copy.get();
                    let stop = options_copy.with(|opts| radio_tab_stop(opts, sel.as_deref()));
                    stop == Some(idx.get())
                })
                .disabled(move || disabled_copy.get() || row.with(|(_, o)| o.disabled))
                .aria_describedby(OptTextProp::Derived(Box::new(move || aria_desc_copy.get())))
                .on_select(on_select)
                .on_nav(on_nav)
                .build()
        },
    );

    let group_id = id_init.unwrap_or_else(|| base_id.clone());
    let group_tid = tid_init.unwrap_or_else(|| base_id.clone());
    let label_id_aria = label_id_str;
    let err_id_aria = error_id_str.clone();
    let help_id_aria = helper_id_str.clone();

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
                .style(move || {
                    let theme = use_theme();
                    control_desc_style(&theme, true)
                })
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
                    .style(move || {
                        let theme = use_theme();
                        control_desc_style(&theme, false)
                    })
            },
        )
    });

    Node::new()
        .with(with)
        .style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .flex_col()
                .gap(theme.spacing.xs)
                .min_width_px(0.0)
                .merge_opt(nv_style_copy.get().as_ref())
        })
        .child(label_view)
        .child(hidden_field)
        .child(
            Node::new()
                .debug_id(group_id)
                .test_id(group_tid)
                .aria(
                    AriaProps::new()
                        .role(AriaRole::RadioGroup)
                        .label(OptTextProp::Derived(Box::new(move || {
                            a11y_copy
                                .get()
                                .filter(|s| !s.is_empty())
                                .or_else(|| label_copy.get())
                        })))
                        .orientation(move || {
                            Some(match orientation_copy.get() {
                                Orientation::Horizontal => AriaOrientation::Horizontal,
                                Orientation::Vertical => AriaOrientation::Vertical,
                            })
                        })
                        .labelled_by(OptTextProp::Derived(Box::new(move || {
                            if a11y_copy.get().is_some_and(|s| !s.is_empty()) {
                                None
                            } else {
                                label_copy
                                    .get()
                                    .map(|_| Cow::Owned(label_id_aria.clone()))
                            }
                        })))
                        .described_by(OptTextProp::Derived(Box::new(move || {
                            if error_copy.get().is_some() {
                                Some(Cow::Owned(err_id_aria.clone()))
                            } else if helper_copy.get().is_some() {
                                Some(Cow::Owned(help_id_aria.clone()))
                            } else {
                                None
                            }
                        })))
                        .invalid(move || error_copy.get().is_some()),
                )
                .with(
                    InteractionProps::new()
                        .disabled(disabled_copy)
                        .roving_focus_group(true),
                )
                .style(move || {
                    let theme = use_theme();
                    match orientation_copy.get() {
                        Orientation::Horizontal => TypedStyle::new()
                            .flex_row()
                            .flex_wrap(FlexWrap::Wrap)
                            .align_items(FlexAlign::Center)
                            .gap(theme.spacing.md),
                        Orientation::Vertical => TypedStyle::new().flex_col().gap(theme.spacing.xs),
                    }
                    .min_width_px(0.0)
                })
                .child(items_list),
        )
        .child(desc_view)
}

#[component]
#[allow(clippy::too_many_arguments)]
fn RadioOption(
    item_id: String,
    index: Prop<usize>,
    value: String,
    label: TextProp,
    checked: Prop<bool>,
    tab_stop: Prop<bool>,
    disabled: Prop<bool>,
    #[prop(default)] aria_describedby: OptTextProp,
    on_select: Callback<String>,
    on_nav: Callback<(usize, &'static str)>,
) -> impl View {
    let tip_ctx = use_tooltip_trigger();
    let index = index.into_copy();
    let label = label.into_copy();
    let checked = checked.into_copy();
    let tab_stop = tab_stop.into_copy();
    let disabled = disabled.into_copy();
    let aria_desc = aria_describedby.into_copy();

    let press_val = value.clone();
    let key_val = value;

    let merged_desc = OptTextProp::Derived(Box::new(move || {
        merge_aria_describedby(aria_desc.get().map(Cow::into_owned), tip_ctx).map(Cow::Owned)
    }));

    let ring = Node::new()
        .style(move || {
            let theme = use_theme();
            let (ring_c, _) = radio_colors(&theme, checked.get());
            let ring_dim = theme.scaled_control_px(20.0);
            TypedStyle::new()
                .min_width_px(ring_dim)
                .min_height_px(ring_dim)
                .flex_shrink(0.0)
                .justify_content(FlexJustify::Center)
                .align_items(FlexAlign::Center)
                .surface(TypedSurfaceStyle {
                    background: ring_c.bg,
                    border_width: ring_c.border_width,
                    border_color: ring_c.border,
                    border_radius: theme.radius.full,
                    opacity: 1.0,
                    box_shadow: None,
                })
        })
        .child(Show::new(checked, move || {
            Node::new().style(move || {
                let theme = use_theme();
                let (_, dot) = radio_colors(&theme, checked.get());
                let ring_dim = theme.scaled_control_px(20.0);
                let dot_dim = (ring_dim * 0.45).round().max(8.0);
                TypedStyle::new()
                    .min_width_px(dot_dim)
                    .min_height_px(dot_dim)
                    .flex_shrink(0.0)
                    .justify_content(FlexJustify::Center)
                    .align_items(FlexAlign::Center)
                    .surface(TypedSurfaceStyle {
                        background: dot,
                        border_width: 0.0,
                        border_color: ColorRgba::TRANSPARENT,
                        border_radius: theme.radius.full,
                        opacity: 1.0,
                        box_shadow: None,
                    })
            })
        }));

    Node::new()
        .debug_id(item_id.clone())
        .test_id(item_id)
        .aria(
            AriaProps::new()
                .role(AriaRole::Radio)
                .label(OptTextProp::Derived(Box::new(move || Some(label.get()))))
                .checked(move || {
                    Some(if checked.get() {
                        AriaTriState::True
                    } else {
                        AriaTriState::False
                    })
                })
                .described_by(merged_desc),
        )
        .with(
            InteractionProps::new()
                .disabled(disabled)
                .focusable(true)
                .tab_index(move || {
                    Some(if tab_stop.get() && !disabled.get() {
                        0i16
                    } else {
                        -1i16
                    })
                }),
        )
        .style(move || {
            let theme = use_theme();
            let dis = disabled.get();
            apply_tooltip_disabled_pointer_events(
                with_pressable_states(
                    TypedStyle::new()
                        .flex_row()
                        .align_items(FlexAlign::Center)
                        .min_width_px(0.0)
                        .min_height_px(theme.scaled_control_px(28.0))
                        .gap(theme.spacing.sm)
                        .padding_xy(theme.spacing.xs, 2.0)
                        .surface(TypedSurfaceStyle {
                            background: ColorRgba::TRANSPARENT,
                            border_width: 0.0,
                            border_color: ColorRgba::TRANSPARENT,
                            border_radius: theme.radius.sm,
                            opacity: if dis { 0.5 } else { 1.0 },
                            box_shadow: None,
                        }),
                    &theme,
                    ColorRgba::TRANSPARENT,
                    dis,
                ),
                dis,
                tip_ctx,
            )
        })
        .on_focus(move |_| TooltipTriggerContext::notify_focus(tip_ctx, untrack(|| disabled.get())))
        .on_blur(move |_| TooltipTriggerContext::notify_blur(tip_ctx))
        .on_press(move |_| {
            if !untrack(|| disabled.get()) {
                let _ = on_select.try_call(press_val.clone());
            }
        })
        .on_key(InteractionEvent::KeyDown, move |cx| {
            let ev = cx.event();
            if untrack(|| disabled.get())
                || ev.is_composing()
                || ev.meta()
                || ev.ctrl()
                || ev.alt()
            {
                return;
            }
            let nav_key = match ev.key() {
                " " | "Space" => {
                    cx.stop_propagation();
                    let _ = on_select.try_call(key_val.clone());
                    return;
                }
                "ArrowUp" => "ArrowUp",
                "ArrowDown" => "ArrowDown",
                "ArrowLeft" => "ArrowLeft",
                "ArrowRight" => "ArrowRight",
                "Home" => "Home",
                "End" => "End",
                _ => return,
            };
            cx.stop_propagation();
            let _ = on_nav.try_call((untrack(|| index.get()), nav_key));
        })
        .child(ring)
        .child(Text(move || label.get()).style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .flex_shrink(1.0)
                .min_width_px(0.0)
                .line_height_ratio(theme.typography.body.line_height)
                .text_style(TypedTextStyle {
                    color: theme.text.primary,
                    font_size: theme.typography.body.size,
                    font_weight: 400,
                    text_align: TextAlign::Left,
                    opacity: 1.0,
                })
        }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opts() -> Vec<ListOption> {
        vec![
            ListOption::new("a", "A").disabled(true),
            ListOption::new("b", "B"),
            ListOption::new("c", "C"),
        ]
    }

    #[test]
    fn navigation_wraps_skips_disabled_and_mirrors_rtl() {
        let o = opts();
        assert_eq!(radio_nav_index(&o, Some(1), "ArrowDown", false), Some(2));
        assert_eq!(radio_nav_index(&o, Some(2), "ArrowDown", false), Some(1));
        assert_eq!(radio_nav_index(&o, Some(1), "ArrowUp", false), Some(2));
        assert_eq!(radio_nav_index(&o, Some(1), "ArrowLeft", true), Some(2));
        assert_eq!(radio_nav_index(&o, Some(2), "ArrowRight", true), Some(1));
        assert_eq!(radio_nav_index(&o, Some(2), "Home", false), Some(1));
        assert_eq!(radio_nav_index(&o, Some(1), "End", false), Some(2));
        assert_eq!(radio_nav_index(&o, None, "ArrowDown", false), Some(1));
        assert_eq!(radio_nav_index(&o, Some(1), "Enter", false), None);
        assert_eq!(radio_nav_index(&[], None, "Home", false), None);
        let all_off = vec![ListOption::new("x", "X").disabled(true)];
        assert_eq!(radio_nav_index(&all_off, Some(0), "ArrowDown", false), None);
    }

    #[test]
    fn tab_stop_prefers_checked_enabled_else_first_enabled() {
        let o = opts();
        assert_eq!(radio_tab_stop(&o, None), Some(1));
        assert_eq!(radio_tab_stop(&o, Some("c")), Some(2));
        assert_eq!(
            radio_tab_stop(&o, Some("a")),
            Some(1),
            "disabled selection never owns it"
        );
        assert_eq!(radio_tab_stop(&o, Some("zzz")), Some(1));
    }
}
