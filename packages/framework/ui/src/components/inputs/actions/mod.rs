//! Action and display components: [`ControlAction`], [`PressAction`], [`ToggleAction`],
//! [`Button`], [`IconButton`], and [`Badge`].

mod types;

use std::rc::Rc;

use nativeview_abi::{FlexAlign, FlexJustify, InteractionEvent};
use nativeview_reactive::{untrack, Callback, CopyProp};
use nativeview_store::ValidatedEvent;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, AriaTriState, Interaction, TextAlign};
use nativeview_view::{
    component, AnyView, AriaProps, ModifierList, Node, OptProp, OptTextProp, Prop, Show, Text,
    TextProp, TypedEventModifier, View,
};

use crate::components::interactive::{with_pressable_states, InteractionProps};
use crate::components::roles::{badge_colors, badge_subtle_colors, button_colors, ControlColors};
use crate::components::tooltip::{
    apply_tooltip_disabled_pointer_events, merge_aria_describedby, use_tooltip_trigger,
};
use crate::surface::{SurfaceStyleExt, TypedSurfaceStyle, TypedTextStyle};
use crate::theme::{use_theme, Theme};
pub use types::{
    BadgeVariant, ButtonSize, ButtonVariant, ControlAction, PressAction, ToggleAction,
};

fn button_metrics(theme: &Theme, size: ButtonSize) -> (f32, f32, f32, f32, f32) {
    let pad_scale = match theme.density {
        crate::UiDensity::Comfortable => 1.0,
        crate::UiDensity::Compact => 0.8,
        crate::UiDensity::Spacious => 1.15,
    };
    match size {
        ButtonSize::Sm => (
            theme.scaled_control_px(30.0 * pad_scale),
            theme.spacing.sm,
            theme.spacing.xs,
            theme.typography.ui.size,
            theme.typography.ui.line_height,
        ),
        ButtonSize::Md => (
            theme.scaled_control_px(38.0 * pad_scale),
            theme.spacing.lg,
            theme.spacing.sm,
            theme.typography.body.size,
            theme.typography.body.line_height,
        ),
        ButtonSize::Lg => (
            theme.scaled_control_px(46.0 * pad_scale),
            theme.spacing.xl,
            theme.spacing.md,
            theme.typography.title.size,
            theme.typography.title.line_height,
        ),
    }
}

/// Accessible button supporting 5 variants, 3 sizes, loading/disabled guards, focus ring,
/// declarative [`PressAction`] / `with: ModifierList` composition, and `Enter`/`Space` keyboard
/// activation.
///
/// # Examples
///
/// ```
/// use nativeview_ui::{Button, ButtonSize, ButtonVariant};
/// use nativeview_view::{view, IntoAnyView};
///
/// let _btn = view! {
///     Button(variant: ButtonVariant::Primary, size: ButtonSize::Md) {
///         "Save changes"
///     }
/// };
/// ```
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Button(
    #[prop(default)] variant: Prop<ButtonVariant>,
    #[prop(default)] size: Prop<ButtonSize>,
    #[prop(default = false)] loading: Prop<bool>,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(optional, strip_option, into)] on_press: Option<Callback<()>>,
    #[prop(optional, strip_option)] action: Option<PressAction>,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] accessibility_hint: OptTextProp,
    #[prop(default)] aria_expanded: OptProp<AriaTriState>,
    #[prop(default)] aria_controls: OptTextProp,
    #[prop(default)] aria_describedby: OptTextProp,
    #[prop(default)] id: OptTextProp,
    #[prop(default)] button_type: OptTextProp,
    #[prop(default)] name: OptTextProp,
    #[prop(default)] value: OptTextProp,
    #[prop(default)] command: OptTextProp,
    #[prop(default)] commandfor: OptTextProp,
    #[prop(default)] popovertarget: OptTextProp,
    #[prop(default)] popovertargetaction: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let variant = variant.into_copy();
    let size = size.into_copy();
    let loading = loading.into_copy();
    let disabled = disabled.into_copy();
    let nv_style = nv_style.into_copy();
    let blocked = CopyProp::from_derived(move || disabled.get() || loading.get());

    let btn_style = move || {
        let theme = use_theme();
        let is_blocked = blocked.get();
        let ControlColors {
            bg,
            border_width: bw,
            border: bc,
            ..
        } = button_colors(&theme, variant.get(), false, is_blocked);
        let (min_h, pad_x, pad_y, _, _) = button_metrics(&theme, size.get());

        with_pressable_states(
            TypedStyle::new()
                .flex_row()
                .justify_content(FlexJustify::Center)
                .align_items(FlexAlign::Center)
                .gap(theme.spacing.xs)
                .min_width_px(0.0)
                .min_height_px(min_h)
                .padding_xy(pad_x, pad_y)
                .surface(TypedSurfaceStyle {
                    background: bg,
                    border_width: bw,
                    border_color: bc,
                    border_radius: theme.radius.md,
                    opacity: if is_blocked { 0.5 } else { 1.0 },
                    box_shadow: None,
                }),
            &theme,
            bg,
            is_blocked,
        )
        .merge_opt(nv_style.get().as_ref())
    };

    let make_text_style = move || {
        let theme = use_theme();
        let ControlColors { fg, .. } = button_colors(&theme, variant.get(), false, blocked.get());
        let (_, _, _, font_size, line_height) = button_metrics(&theme, size.get());
        TypedStyle::new()
            .flex_shrink(1.0)
            .min_width_px(0.0)
            .line_height_ratio(line_height)
            .text_style(TypedTextStyle {
                color: fg,
                font_size,
                font_weight: 600,
                text_align: TextAlign::Center,
                opacity: 1.0,
            })
    };

    let mut mods = crate::components::html_tables::html_invoker_mod(
        button_type,
        name,
        value,
        command,
        commandfor,
        popovertarget,
        popovertargetaction,
    );
    let action_invoke = if let Some(act) = action {
        let (act_mod, invoke) = act.into_parts();
        mods.push(act_mod);
        invoke
    } else {
        None
    };
    mods.extend_list(with);

    let loading_view = Show::new(loading, move || Text("...").style(make_text_style));
    let label_node = Node::new().style(make_text_style).child(children);

    let mut pressable = ButtonPressable::builder()
        .id(id)
        .test_id(test_id)
        .with(mods)
        .accessibility_label(accessibility_label)
        .accessibility_hint(accessibility_hint)
        .aria_expanded(aria_expanded)
        .aria_controls(aria_controls)
        .aria_describedby(aria_describedby)
        .blocked(blocked)
        .nv_style(btn_style)
        .children((loading_view, label_node));
    if let Some(cb) = on_press {
        pressable = pressable.on_press(cb);
    }
    if let Some(cb) = action_invoke {
        pressable = pressable.action_invoke(cb);
    }
    pressable.build()
}

#[inline]
fn fire_press(on_press: Option<Callback<()>>, action_invoke: Option<Callback<()>>) {
    if let Some(handler) = on_press {
        let _ = handler.try_call(());
    }
    if let Some(act) = action_invoke {
        let _ = act.try_call(());
    }
}

#[inline]
pub(crate) fn is_activation_key(ev: &ValidatedEvent<'_>) -> bool {
    !ev.is_composing()
        && !ev.meta()
        && !ev.ctrl()
        && !ev.alt()
        && matches!(ev.key(), "Enter" | " " | "Space")
}

/// Shared button `Node` primitive: attaches `on_press`/`on_key` only when an in-process
/// handler (`on_press` or `action_invoke`) exists and `!blocked`, so inert / declarative-action
/// buttons keep `InteractionEvent::Press` unsubscribed, and attaches `KeyDown` (`Enter`/`Space` +
/// `stop_propagation`) strictly on non-WASM targets so `wasm32` relies on native `<button>`.
#[component]
#[allow(clippy::too_many_arguments)]
pub(crate) fn ButtonPressable(
    #[prop(default)] id: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] with: ModifierList,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] accessibility_hint: OptTextProp,
    #[prop(default)] aria_expanded: OptProp<AriaTriState>,
    #[prop(default)] aria_controls: OptTextProp,
    #[prop(default)] aria_describedby: OptTextProp,
    #[prop(default = false)] blocked: Prop<bool>,
    nv_style: Prop<TypedStyle>,
    #[prop(optional, strip_option, into)] on_press: Option<Callback<()>>,
    #[prop(optional, strip_option, into)] action_invoke: Option<Callback<()>>,
    children: AnyView,
) -> impl View {
    let tip_ctx = use_tooltip_trigger();
    let blocked = blocked.into_copy();
    let nv_style = nv_style.into_copy();
    let aria_desc = aria_describedby.into_copy();

    let merged_desc = OptTextProp::Derived(Box::new(move || {
        merge_aria_describedby(aria_desc.get().map(|c| c.into_owned()), tip_ctx)
            .map(std::borrow::Cow::Owned)
    }));

    let has_handler = on_press.is_some() || action_invoke.is_some();

    let mut node = Node::new()
        .debug_id(id)
        .test_id(test_id)
        .aria(
            AriaProps::new()
                .role(AriaRole::Button)
                .label(accessibility_label)
                .hint(accessibility_hint)
                .expanded(aria_expanded)
                .controls(aria_controls)
                .described_by(merged_desc),
        )
        .with(
            InteractionProps::new()
                .disabled(blocked)
                .focusable(true)
                .tab_index(move || Some(if blocked.get() { -1i16 } else { 0i16 })),
        )
        .style(move || {
            let base = nv_style.get();
            apply_tooltip_disabled_pointer_events(base, blocked.get(), tip_ctx)
        })
        .with(with);

    if let Some(tip) = tip_ctx {
        node = node
            .on_blur(move |_| {
                let _ = tip.on_blur.try_call(());
            })
            .when(
                move || !blocked.get(),
                move || TypedEventModifier::<Interaction> {
                    event: InteractionEvent::Focus,
                    listener: Rc::new(move |_| {
                        let _ = tip.on_focus.try_call(());
                    }),
                },
            );
    }

    if has_handler {
        let press_active = Prop::Derived(Box::new(move || !blocked.get()));
        node = node.when(press_active, move || {
            let press_mod = TypedEventModifier::<Interaction> {
                event: InteractionEvent::Press,
                listener: Rc::new(move |_| {
                    if !untrack(|| blocked.get()) {
                        fire_press(on_press, action_invoke);
                    }
                }),
            };
            #[cfg(not(target_arch = "wasm32"))]
            {
                let key_mod = TypedEventModifier::<Interaction> {
                    event: InteractionEvent::KeyDown,
                    listener: Rc::new(move |cx| {
                        if !untrack(|| blocked.get()) && is_activation_key(cx.event()) {
                            cx.stop_propagation();
                            fire_press(on_press, action_invoke);
                        }
                    }),
                };
                (press_mod, key_mod)
            }
            #[cfg(target_arch = "wasm32")]
            {
                press_mod
            }
        });
    }

    node.child(children)
}

/// Square icon-only button that **requires** `accessibility_label` for screen-reader clarity.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn IconButton(
    accessibility_label: TextProp,
    #[prop(default)] icon: TextProp,
    #[prop(default = ButtonVariant::Ghost)] variant: Prop<ButtonVariant>,
    #[prop(default)] size: Prop<ButtonSize>,
    #[prop(default = false)] loading: Prop<bool>,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(optional, strip_option, into)] on_press: Option<Callback<()>>,
    #[prop(optional, strip_option)] action: Option<PressAction>,
    #[prop(default)] accessibility_hint: OptTextProp,
    #[prop(default)] aria_expanded: OptProp<AriaTriState>,
    #[prop(default)] aria_controls: OptTextProp,
    #[prop(default)] aria_describedby: OptTextProp,
    #[prop(default)] id: OptTextProp,
    #[prop(default)] button_type: OptTextProp,
    #[prop(default)] name: OptTextProp,
    #[prop(default)] value: OptTextProp,
    #[prop(default)] command: OptTextProp,
    #[prop(default)] commandfor: OptTextProp,
    #[prop(default)] popovertarget: OptTextProp,
    #[prop(default)] popovertargetaction: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    #[prop(optional)] children: Option<AnyView>,
) -> impl View {
    let variant = variant.into_copy();
    let size = size.into_copy();
    let loading = loading.into_copy();
    let disabled = disabled.into_copy();
    let nv_style = nv_style.into_copy();
    let blocked = CopyProp::from_derived(move || disabled.get() || loading.get());

    let btn_style = move || {
        let theme = use_theme();
        let is_blocked = blocked.get();
        let sz = size.get();
        let ControlColors {
            bg,
            border_width: bw,
            border: bc,
            ..
        } = button_colors(&theme, variant.get(), false, is_blocked);
        let base_dim = match sz {
            ButtonSize::Sm => 28.0,
            ButtonSize::Md => 36.0,
            ButtonSize::Lg => 44.0,
        };
        let type_style = match sz {
            ButtonSize::Sm => theme.typography.ui,
            ButtonSize::Md => theme.typography.body,
            ButtonSize::Lg => theme.typography.title,
        };
        let min_dim = theme
            .scaled_control_px(base_dim)
            .max(type_style.line_height_px().ceil() + theme.spacing.xs * 2.0);

        with_pressable_states(
            TypedStyle::new()
                .min_width_px(min_dim)
                .min_height_px(min_dim)
                .flex_shrink(0.0)
                .padding_xy(theme.spacing.xs, theme.spacing.xs)
                .justify_content(FlexJustify::Center)
                .align_items(FlexAlign::Center)
                .surface(TypedSurfaceStyle {
                    background: bg,
                    border_width: bw,
                    border_color: bc,
                    border_radius: theme.radius.md,
                    opacity: if is_blocked { 0.5 } else { 1.0 },
                    box_shadow: None,
                }),
            &theme,
            bg,
            is_blocked,
        )
        .merge_opt(nv_style.get().as_ref())
    };

    let make_text_style = move || {
        let theme = use_theme();
        let sz = size.get();
        let ControlColors { fg, .. } = button_colors(&theme, variant.get(), false, blocked.get());
        let type_style = match sz {
            ButtonSize::Sm => theme.typography.ui,
            ButtonSize::Md => theme.typography.body,
            ButtonSize::Lg => theme.typography.title,
        };
        TypedStyle::new()
            .line_height_ratio(type_style.line_height)
            .text_style(TypedTextStyle {
                color: fg,
                font_size: type_style.size,
                font_weight: 600,
                text_align: TextAlign::Center,
                opacity: 1.0,
            })
    };

    let mut mods = crate::components::html_tables::html_invoker_mod(
        button_type,
        name,
        value,
        command,
        commandfor,
        popovertarget,
        popovertargetaction,
    );
    let action_invoke = if let Some(act) = action {
        let (act_mod, invoke) = act.into_parts();
        mods.push(act_mod);
        invoke
    } else {
        None
    };
    mods.extend_list(with);

    let a11y_label = accessibility_label.into_copy();
    let icon_copy = icon.into_copy();

    let body: AnyView = if let Some(child) = children {
        let loading_text = Show::new(loading, move || Text("...").style(make_text_style));
        let child_wrap = Node::new()
            .style(move || {
                if loading.get() {
                    TypedStyle::new().display(nativeview_tables::tables::Display::None)
                } else {
                    TypedStyle::new().display(nativeview_tables::tables::Display::Contents)
                }
            })
            .child(child);
        AnyView::new((loading_text, child_wrap))
    } else {
        AnyView::new(
            Text(move || {
                if loading.get() {
                    std::borrow::Cow::Borrowed("...")
                } else {
                    icon_copy.get()
                }
            })
            .style(make_text_style),
        )
    };

    let mut pressable = ButtonPressable::builder()
        .id(id)
        .test_id(test_id)
        .with(mods)
        .accessibility_label(OptTextProp::Derived(Box::new(move || Some(a11y_label.get()))))
        .accessibility_hint(accessibility_hint)
        .aria_expanded(aria_expanded)
        .aria_controls(aria_controls)
        .aria_describedby(aria_describedby)
        .blocked(blocked)
        .nv_style(btn_style)
        .children(body);
    if let Some(cb) = on_press {
        pressable = pressable.on_press(cb);
    }
    if let Some(cb) = action_invoke {
        pressable = pressable.action_invoke(cb);
    }
    pressable.build()
}

/// Compact semantic pill or quiet hairline badge (`Neutral`, `Accent`, `Success`, `Warning`,
/// `Danger`, `Hairline`, with optional `subtle` hairline presentation).
#[component]
pub fn Badge(
    label: TextProp,
    #[prop(default)] variant: Prop<BadgeVariant>,
    #[prop(default = false)] subtle: Prop<bool>,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let variant = variant.into_copy();
    let subtle = subtle.into_copy();
    let nv_style = nv_style.into_copy();

    Node::new()
        .test_id(test_id)
        .with(with)
        .aria(
            AriaProps::new()
                .role(AriaRole::Status)
                .label(accessibility_label),
        )
        .style(move || {
            let theme = use_theme();
            let v = variant.get();
            let is_hairline = subtle.get() || matches!(v, BadgeVariant::Hairline);
            let colors = if is_hairline { badge_subtle_colors(&theme, v) } else { badge_colors(&theme, v) };
            TypedStyle::new()
                .flex_row()
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::Center)
                .max_width_pct(100.0)
                .min_width_px(0.0)
                .padding_xy(theme.spacing.sm, theme.spacing.xs)
                .surface(TypedSurfaceStyle {
                    background: colors.bg,
                    border_width: 1.0,
                    border_color: colors.border,
                    border_radius: if is_hairline { theme.radius.sm } else { theme.radius.full },
                    opacity: 1.0,
                    box_shadow: None,
                })
                .merge_opt(nv_style.get().as_ref())
        })
        .child(Text(label).style(move || {
            let theme = use_theme();
            let v = variant.get();
            let is_hairline = subtle.get() || matches!(v, BadgeVariant::Hairline);
            let fg = if is_hairline { badge_subtle_colors(&theme, v).fg } else { badge_colors(&theme, v).fg };
            let sb = TypedStyle::new()
                .flex_shrink(1.0)
                .min_width_px(0.0)
                .line_height_ratio(theme.typography.caption.line_height)
                .text_style(TypedTextStyle {
                    color: fg,
                    font_size: theme.typography.caption.size,
                    font_weight: if is_hairline { 500 } else { 600 },
                    text_align: TextAlign::Center,
                    opacity: 1.0,
                });
            if is_hairline { sb.letter_spacing(0.8) } else { sb }
        }))
}
