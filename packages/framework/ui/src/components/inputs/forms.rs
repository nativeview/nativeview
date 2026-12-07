//! Accessible form controls: [`Input`], [`Checkbox`], and [`Switch`].

use std::borrow::Cow;
use std::rc::Rc;

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify, InteractionEvent};
use nativeview_reactive::{untrack, Callback};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, AriaTriState, Interaction, TextAlign};
use nativeview_view::{
    component, table_value, AriaProps, ModifierList, Node, OptProp, OptTextProp, Prop, Show, Text,
    TypedEventModifier, View,
};

use crate::components::actions::ToggleAction;
use crate::components::form_view::CheckedFormField;
pub use crate::components::inputs::input::Input;
use crate::components::interactive::{with_pressable_states, InteractionProps};
use crate::components::roles::{checkbox_colors, switch_colors};
use crate::components::tooltip::{
    apply_tooltip_disabled_pointer_events, merge_aria_describedby, use_tooltip_trigger,
};
use crate::surface::{SurfaceStyleExt, TypedSurfaceStyle, TypedTextStyle};
use crate::theme::use_theme;

/// Tri-state value for [`Checkbox`], eliminating invalid `(checked: true, indeterminate: true)`
/// combinations and ensuring `Indeterminate` always toggles to `Checked` (`true`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CheckboxState {
    /// Checkbox is unchecked (`aria-checked="false"`).
    #[default]
    Unchecked,
    /// Checkbox is checked (`aria-checked="true"`).
    Checked,
    /// Checkbox is in a partially selected mixed state (`aria-checked="mixed"`).
    Indeterminate,
}

impl CheckboxState {
    /// Returns `true` only when the state is [`Self::Checked`].
    #[inline]
    pub const fn is_checked(self) -> bool {
        matches!(self, Self::Checked)
    }

    /// Returns `true` only when the state is [`Self::Indeterminate`].
    #[inline]
    pub const fn is_indeterminate(self) -> bool {
        matches!(self, Self::Indeterminate)
    }

    /// Returns the ARIA `aria-checked` attribute token (`"false"`, `"true"`, or `"mixed"`).
    #[inline]
    pub const fn as_aria_str(self) -> &'static str {
        match self {
            Self::Unchecked => "false",
            Self::Checked => "true",
            Self::Indeterminate => "mixed",
        }
    }

    /// Canonical next boolean state on user toggle: `Indeterminate` and `Unchecked` advance to
    /// `true` (`Checked`); `Checked` advances to `false` (`Unchecked`).
    #[inline]
    pub const fn toggled_bool(self) -> bool {
        !matches!(self, Self::Checked)
    }

    /// Canonical next [`CheckboxState`] on user activation.
    #[inline]
    pub const fn toggled(self) -> Self {
        if self.toggled_bool() {
            Self::Checked
        } else {
            Self::Unchecked
        }
    }
}

impl From<bool> for CheckboxState {
    #[inline]
    fn from(v: bool) -> Self {
        if v {
            Self::Checked
        } else {
            Self::Unchecked
        }
    }
}

/// Accessible tri-state checkbox (`CheckboxState`, `aria-checked="true"|"false"|"mixed"`,
/// `Space` toggle, draft-safe `FormHiddenField`, and `TooltipTriggerContext` integration).
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Checkbox(
    #[prop(default)] checked: Prop<CheckboxState>,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default)] label: OptTextProp,
    #[prop(optional, strip_option, into)] name: Option<String>,
    #[prop(default)] value: OptTextProp,
    #[prop(optional, strip_option, into)] on_change: Option<Callback<bool>>,
    #[prop(optional, strip_option)] action: Option<ToggleAction>,
    #[prop(default)] id: OptTextProp,
    #[prop(default)] aria_describedby: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let tip_ctx = use_tooltip_trigger();
    let checked = checked.into_copy();
    let disabled = disabled.into_copy();
    let label_copy = label.into_copy();
    let aria_desc = aria_describedby.into_copy();
    let a11y_copy = accessibility_label.into_copy();
    let nv_style = nv_style.into_copy();

    let mut mods = ModifierList::new();
    let action_invoke = if let Some(act) = action {
        let (act_mod, invoke) = act.into_parts();
        mods.push(act_mod);
        invoke
    } else {
        None
    };
    mods.extend_list(with);

    let has_toggle_handler = on_change.is_some() || action_invoke.is_some();

    let a11y_label =
        OptTextProp::Derived(Box::new(move || a11y_copy.get().or_else(|| label_copy.get())));
    let merged_desc = OptTextProp::Derived(Box::new(move || {
        merge_aria_describedby(aria_desc.get().map(Cow::into_owned), tip_ctx).map(Cow::Owned)
    }));

    let checkbox_box = Node::new()
        .style(move || {
            let theme = use_theme();
            let active_fill = !matches!(checked.get(), CheckboxState::Unchecked);
            let boxc = checkbox_colors(&theme, active_fill, false);
            let box_dim = theme
                .scaled_control_px(20.0)
                .max(theme.typography.ui.line_height_px().ceil());
            TypedStyle::new()
                .min_width_px(box_dim)
                .min_height_px(box_dim)
                .flex_shrink(0.0)
                .justify_content(FlexJustify::Center)
                .align_items(FlexAlign::Center)
                .surface(TypedSurfaceStyle {
                    background: boxc.bg,
                    border_width: boxc.border_width,
                    border_color: boxc.border,
                    border_radius: theme.radius.sm,
                    opacity: 1.0,
                    box_shadow: None,
                })
        })
        .child(
            Text(move || match checked.get() {
                CheckboxState::Indeterminate => "\u{2212}",
                CheckboxState::Checked => "\u{2713}",
                CheckboxState::Unchecked => "",
            })
            .style(move || {
                let theme = use_theme();
                let active_fill = !matches!(checked.get(), CheckboxState::Unchecked);
                let boxc = checkbox_colors(&theme, active_fill, false);
                TypedStyle::new()
                    .line_height_ratio(1.0)
                    .text_style(TypedTextStyle {
                        color: boxc.fg,
                        font_size: theme.typography.ui.size,
                        font_weight: 700,
                        text_align: TextAlign::Center,
                        opacity: 1.0,
                    })
            }),
        );

    let label_view = Show::new(
        move || label_copy.get().is_some(),
        move || {
            Text(move || label_copy.get().unwrap_or(Cow::Borrowed(""))).style(move || {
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
            })
        },
    );

    let hidden_field = name.map(|field_name| {
        let mut cf = CheckedFormField::builder()
            .name(field_name)
            .checked(move || checked.get().is_checked())
            .value(value);
        if let Some(cb) = on_change {
            cf = cf.on_change(cb);
        }
        if let Some(cb) = action_invoke {
            cf = cf.action_invoke(cb);
        }
        cf.build()
    });

    let mut node = Node::new()
        .debug_id(id)
        .test_id(test_id)
        .aria(
            AriaProps::new()
                .role(AriaRole::Checkbox)
                .label(a11y_label)
                .checked(move || {
                    Some(match checked.get() {
                        CheckboxState::Unchecked => AriaTriState::False,
                        CheckboxState::Checked => AriaTriState::True,
                        CheckboxState::Indeterminate => AriaTriState::Mixed,
                    })
                })
                .described_by(merged_desc),
        )
        .with(
            InteractionProps::new()
                .disabled(disabled)
                .focusable(true)
                .tab_index(move || Some(if disabled.get() { -1i16 } else { 0i16 })),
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
                )
                .merge_opt(nv_style.get().as_ref()),
                dis,
                tip_ctx,
            )
        })
        .with(mods);

    if let Some(tip) = tip_ctx {
        node = node
            .on_blur(move |_| {
                let _ = tip.on_blur.try_call(());
            })
            .when(
                move || !disabled.get(),
                move || TypedEventModifier::<Interaction> {
                    event: InteractionEvent::Focus,
                    listener: Rc::new(move |_| {
                        let _ = tip.on_focus.try_call(());
                    }),
                },
            );
    }

    if has_toggle_handler {
        let toggle_active = Prop::Derived(Box::new(move || !disabled.get()));
        node = node.when(toggle_active, move || {
            let fire = move || {
                if untrack(|| disabled.get()) {
                    return;
                }
                let next = untrack(|| checked.get()).toggled_bool();
                if let Some(handler) = on_change {
                    let _ = handler.try_call(next);
                }
                if let Some(act) = action_invoke {
                    let _ = act.try_call(next);
                }
            };
            let press_mod = TypedEventModifier::<Interaction> {
                event: InteractionEvent::Press,
                listener: Rc::new(move |_| fire()),
            };
            let key_mod = TypedEventModifier::<Interaction> {
                event: InteractionEvent::KeyDown,
                listener: Rc::new(move |cx| {
                    let ev = cx.event();
                    if !ev.is_composing()
                        && !ev.meta()
                        && !ev.ctrl()
                        && !ev.alt()
                        && matches!(ev.key(), " " | "Space")
                    {
                        cx.stop_propagation();
                        fire();
                    }
                }),
            };
            (press_mod, key_mod)
        });
    }

    node.child(checkbox_box)
        .child(label_view)
        .child(hidden_field)
}

/// Accessible toggle switch (`accessibilityRole="switch"`, `aria-checked`, `Space`/`Enter` toggle)
/// emitting the standalone `nv.toggle` table alongside fallback track/thumb children.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Switch(
    #[prop(default = false)] checked: Prop<bool>,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default)] label: OptTextProp,
    #[prop(optional, strip_option, into)] name: Option<String>,
    #[prop(optional, strip_option, into)] on_change: Option<Callback<bool>>,
    #[prop(optional, strip_option)] action: Option<ToggleAction>,
    #[prop(default)] tint: OptProp<ColorRgba>,
    #[prop(default)] id: OptTextProp,
    #[prop(default)] aria_describedby: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let tip_ctx = use_tooltip_trigger();
    let checked = checked.into_copy();
    let disabled = disabled.into_copy();
    let label_copy = label.into_copy();
    let tint = tint.into_copy();
    let aria_desc = aria_describedby.into_copy();
    let a11y_copy = accessibility_label.into_copy();
    let nv_style = nv_style.into_copy();

    let mut mods = ModifierList::new();
    let toggle_row = Prop::Derived(Box::new(move || nativeview_toggle::ToggleValue {
        checked: checked.get(),
        disabled: disabled.get(),
        label: label_copy.get().map(Cow::into_owned).unwrap_or_default(),
        tint: tint.get().map(nativeview_store::Rgba::from),
    }));
    mods.push(table_value::<nativeview_toggle::ToggleValue, _>(toggle_row));

    let action_invoke = if let Some(act) = action {
        let (act_mod, invoke) = act.into_parts();
        mods.push(act_mod);
        invoke
    } else {
        None
    };

    let has_toggle_handler = on_change.is_some() || action_invoke.is_some();
    if has_toggle_handler {
        // C1 declarative toggle haptics (`ToggleOn` / `ToggleOff` by next state); user `with`
        // modifiers follow so callers can override or customize the style.
        mods.push(nativeview_haptics::press_haptic_modifier(Prop::Derived(Box::new(
            move || {
                if checked.get() {
                    nativeview_haptics::PressHaptic::ToggleOff
                } else {
                    nativeview_haptics::PressHaptic::ToggleOn
                }
            },
        ))));
    }
    mods.extend_list(with);

    let a11y_label =
        OptTextProp::Derived(Box::new(move || a11y_copy.get().or_else(|| label_copy.get())));
    let merged_desc = OptTextProp::Derived(Box::new(move || {
        merge_aria_describedby(aria_desc.get().map(Cow::into_owned), tip_ctx).map(Cow::Owned)
    }));

    let track_view = Node::new()
        .style(move || {
            let theme = use_theme();
            let is_checked = checked.get();
            let (track, _) = switch_colors(&theme, is_checked, false);
            let tint_val = tint.get();
            let track_bg = if is_checked {
                tint_val.unwrap_or(track.bg)
            } else {
                track.bg
            };
            let track_border = if is_checked {
                tint_val.unwrap_or(track.border)
            } else {
                track.border
            };
            let track_w = theme.scaled_control_px(44.0);
            let track_h = theme.scaled_control_px(24.0);
            let track_pad = theme.scaled_control_px(3.0);
            TypedStyle::new()
                .width_px(track_w)
                .min_height_px(track_h)
                .padding(track_pad)
                .flex_shrink(0.0)
                .flex_row()
                .align_items(FlexAlign::Center)
                .justify_content(if is_checked {
                    FlexJustify::FlexEnd
                } else {
                    FlexJustify::FlexStart
                })
                .surface(TypedSurfaceStyle {
                    background: track_bg,
                    border_width: track.border_width,
                    border_color: track_border,
                    border_radius: theme.radius.full,
                    opacity: 1.0,
                    box_shadow: None,
                })
        })
        .child(Node::new().style(move || {
            let theme = use_theme();
            let (_, thumb) = switch_colors(&theme, checked.get(), false);
            let track_h = theme.scaled_control_px(24.0);
            let track_pad = theme.scaled_control_px(3.0);
            let thumb_dim = (track_h - track_pad * 2.0).max(12.0);
            TypedStyle::new()
                .width_px(thumb_dim)
                .min_height_px(thumb_dim)
                .surface(TypedSurfaceStyle {
                    background: thumb,
                    border_width: 2.0,
                    border_color: thumb,
                    border_radius: theme.radius.full,
                    opacity: 1.0,
                    box_shadow: None,
                })
        }));

    let label_view = Show::new(
        move || label_copy.get().is_some(),
        move || {
            Text(move || label_copy.get().unwrap_or(Cow::Borrowed(""))).style(move || {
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
            })
        },
    );

    let hidden_field = name.map(|field_name| {
        let mut cf = CheckedFormField::builder()
            .name(field_name)
            .checked(checked);
        if let Some(cb) = on_change {
            cf = cf.on_change(cb);
        }
        if let Some(cb) = action_invoke {
            cf = cf.action_invoke(cb);
        }
        cf.build()
    });

    let mut node = Node::new()
        .debug_id(id)
        .test_id(test_id)
        .aria(
            AriaProps::new()
                .role(AriaRole::Switch)
                .label(a11y_label)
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
                .tab_index(move || Some(if disabled.get() { -1i16 } else { 0i16 })),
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
                )
                .merge_opt(nv_style.get().as_ref()),
                dis,
                tip_ctx,
            )
        })
        .with(mods);

    if let Some(tip) = tip_ctx {
        node = node
            .on_blur(move |_| {
                let _ = tip.on_blur.try_call(());
            })
            .when(
                move || !disabled.get(),
                move || TypedEventModifier::<Interaction> {
                    event: InteractionEvent::Focus,
                    listener: Rc::new(move |_| {
                        let _ = tip.on_focus.try_call(());
                    }),
                },
            );
    }

    if has_toggle_handler {
        let toggle_active = Prop::Derived(Box::new(move || !disabled.get()));
        node = node.when(toggle_active, move || {
            let fire = move || {
                if untrack(|| disabled.get()) {
                    return;
                }
                let next = !untrack(|| checked.get());
                if let Some(handler) = on_change {
                    let _ = handler.try_call(next);
                }
                if let Some(act) = action_invoke {
                    let _ = act.try_call(next);
                }
            };
            let press_mod = TypedEventModifier::<Interaction> {
                event: InteractionEvent::Press,
                listener: Rc::new(move |_| fire()),
            };
            let key_mod = TypedEventModifier::<Interaction> {
                event: InteractionEvent::KeyDown,
                listener: Rc::new(move |cx| {
                    let ev = cx.event();
                    if !ev.is_composing()
                        && !ev.meta()
                        && !ev.ctrl()
                        && !ev.alt()
                        && matches!(ev.key(), " " | "Space" | "Enter")
                    {
                        cx.stop_propagation();
                        fire();
                    }
                }),
            };
            (press_mod, key_mod)
        });
    }

    // Keep track first child, label second, hidden field last.
    node.child(track_view).child(label_view).child(hidden_field)
}
