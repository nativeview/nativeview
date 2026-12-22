//! Action and display components: `Pressable`, `NativeButton`, `Button`, `IconButton`,
//! [`Badge`], [`ControlAction`], [`PressAction`], and [`ToggleAction`].

#[cfg(feature = "button")]
mod native_button;
#[cfg(feature = "button")]
mod pressable;
mod types;

#[cfg(feature = "button")]
use nativeview_abi::{FlexAlign, FlexJustify};
#[cfg(feature = "button")]
use nativeview_reactive::{Callback, CopyProp};
use nativeview_style::{SlotRecipe, StyleSpec, TypedStyle};
#[cfg(feature = "button")]
use nativeview_tables::tables::{AriaTriState, TextAlign};
use nativeview_tables::tables::AriaRole;
#[cfg(feature = "button")]
use nativeview_view::{AnyView, ModifierFn, Show};
use nativeview_view::{component, AriaProps, ModifierList, Node, OptProp, OptTextProp, Prop, Text, TextProp, View};

#[cfg(feature = "button")]
use crate::presentation::PresentationPolicy;
#[cfg(feature = "button")]
use crate::components::interactive::with_pressable_states;
#[cfg(feature = "button")]
use crate::components::roles::{button_colors, ControlColors};
#[cfg(feature = "button")]
use crate::recipes::{ButtonRecipe, ButtonRecipeProps, ButtonSlots};
use crate::recipes::{merge_slot_and_class, try_use_recipe_theme, BadgeRecipe, BadgeRecipeProps, BadgeSlots};
#[cfg(feature = "button")]
use crate::surface::{SurfaceStyleExt, TypedSurfaceStyle, TypedTextStyle};
#[cfg(feature = "button")]
use crate::theme::style_cache::{display_contents_spec, display_none_spec};
#[cfg(feature = "button")]
use crate::theme::{cached_theme_style, ui_preset_key, use_theme};
#[cfg(feature = "button")]
pub use native_button::NativeButton;
#[cfg(feature = "button")]
pub use pressable::Pressable;
pub(crate) use types::is_activation_key;
#[cfg(feature = "checkbox")]
pub(crate) use types::is_space_key;
#[cfg(feature = "button")]
pub use types::{ButtonRole, ButtonSize, ButtonValue, ButtonVariant, PressableValue};
pub use types::{
    BadgeVariant, ControlAction, PressAction, PressActivationKeys, ToggleAction,
};
#[cfg(feature = "toggle")]
pub(crate) use types::PressHapticProp;

/// Accessible styled button built on [`Pressable`] supporting 5 variants, 3 sizes, loading/disabled
/// guards, focus ring, declarative [`PressAction`] / `with: ModifierList` composition, and
/// `Enter`/`Space` keyboard activation.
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
#[cfg(feature = "button")]
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Button(
    #[prop(default)] label: OptTextProp,
    #[prop(default)] variant: Prop<ButtonVariant>,
    #[prop(default)] size: Prop<ButtonSize>,
    #[prop(default = false)] loading: Prop<bool>,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(optional, strip_option, into)] on_press: Option<Callback<()>>,
    #[prop(optional, strip_option)] action: Option<PressAction>,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] accessibility_hint: OptTextProp,
    #[prop(default)] aria_expanded: OptProp<AriaTriState>,
    #[prop(default)] aria_pressed: OptProp<AriaTriState>,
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
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] slots: ButtonSlots,
    #[prop(default)] presentation: OptProp<PresentationPolicy>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default, into)] with: ModifierFn,
    #[prop(default = AnyView::empty())] children: AnyView,
) -> impl View {
    let label_copy = label.into_copy();
    let variant = variant.into_copy();
    let size = size.into_copy();
    let loading = loading.into_copy();
    let disabled = disabled.into_copy();
    let accessibility_label = accessibility_label.into_copy();
    let accessibility_hint = accessibility_hint.into_copy();
    let aria_expanded = aria_expanded.into_copy();
    let aria_pressed = aria_pressed.into_copy();
    let aria_controls = aria_controls.into_copy();
    let aria_describedby = aria_describedby.into_copy();
    let id = id.into_copy();
    let button_type = button_type.into_copy();
    let name = name.into_copy();
    let value = value.into_copy();
    let command = command.into_copy();
    let commandfor = commandfor.into_copy();
    let popovertarget = popovertarget.into_copy();
    let popovertargetaction = popovertargetaction.into_copy();
    let test_id = test_id.into_copy();
    let class = class.into_copy();
    let presentation = presentation.into_copy();
    let nv_style = nv_style.into_copy();
    let has_children = !children.is_empty();
    let children = std::cell::Cell::new(Some(children));

    let native = {
        let action = action.clone();
        let with = with.clone();
        move || {
            let native_label = TextProp::Derived(Box::new(move || {
                label_copy.get().unwrap_or(std::borrow::Cow::Borrowed(""))
            }));
            let mods = with.call();
            let mut native = NativeButton::builder()
                .label(native_label)
                .variant(variant)
                .size(size)
                .disabled(disabled)
                .loading(loading)
                .accessibility_label(accessibility_label)
                .accessibility_hint(accessibility_hint)
                .aria_expanded(aria_expanded)
                .aria_controls(aria_controls)
                .aria_describedby(aria_describedby)
                .id(id)
                .button_type(button_type)
                .name(name)
                .value(value)
                .command(command)
                .commandfor(commandfor)
                .popovertarget(popovertarget)
                .popovertargetaction(popovertargetaction)
                .test_id(test_id)
                .nv_style(nv_style)
                .with(mods);
            if let Some(cb) = on_press {
                native = native.on_press(cb);
            }
            if let Some(act) = action.clone() {
                native = native.action(act);
            }
            native.build()
        }
    };

    let drawn = move || {
        let slots = slots.clone();
        let action = action.clone();
        let mut with = with.call();
        #[cfg(feature = "glass")]
        with.push(nativeview_glass::glass_modifier(move || {
            (variant.get() == ButtonVariant::Glass)
                .then(|| nativeview_glass::GlassSpec::regular().interactive(true))
        }));
        // Only a childless button can switch modes, so rich children mount exactly once.
        let children = children.take().unwrap_or_else(AnyView::empty);
        let recipe_theme = try_use_recipe_theme();
        let ButtonSlots {
            root: slot_root,
            label: slot_label,
            spinner: slot_spinner,
            ..
        } = slots;

        let resolve_slots = move || {
            let props = ButtonRecipeProps {
                variant: variant.get(),
                size: size.get(),
                loading: loading.get(),
                disabled: disabled.get(),
            };
            match recipe_theme {
                Some(sig) => sig.with(|rt| rt.resolve_button(&props)),
                None => ButtonRecipe.resolve_slots(&props),
            }
        };

        let root_class = Prop::Derived(Box::new(move || {
            let resolved = resolve_slots();
            merge_slot_and_class(resolved.root, slot_root.clone(), class.get())
        }));
        let label_class = Prop::Derived(Box::new(move || {
            let resolved = resolve_slots();
            resolved.label.merge(slot_label.clone())
        }));
        let spinner_class = move || {
            let resolved = resolve_slots();
            resolved.spinner.merge(slot_spinner.clone())
        };

        let loading_view = Show::new(loading, move || {
            let sc = spinner_class.clone();
            Text("...").data_slot("button-spinner").class(sc)
        });
        let label_text = Show::new(
            move || label_copy.get().is_some(),
            move || Text(move || label_copy.get().unwrap_or(std::borrow::Cow::Borrowed(""))),
        );
        let label_node = Node::new()
            .data_slot("button-label")
            .class(label_class)
            .child(label_text)
            .child(children);

        let mut pressable = Pressable::builder()
            .id(id)
            .test_id(test_id)
            .data_slot("button-root")
            .class(root_class)
            .with(with)
            .disabled(disabled)
            .loading(loading)
            .button_type(button_type)
            .name(name)
            .value(value)
            .command(command)
            .commandfor(commandfor)
            .popovertarget(popovertarget)
            .popovertargetaction(popovertargetaction)
            .accessibility_label(accessibility_label)
            .accessibility_hint(accessibility_hint)
            .aria_expanded(aria_expanded)
            .aria_pressed(aria_pressed)
            .aria_controls(aria_controls)
            .aria_describedby(aria_describedby)
            .nv_style(nv_style)
            .children((loading_view, label_node));
        if let Some(cb) = on_press {
            pressable = pressable.on_press(cb);
        }
        if let Some(act) = action {
            pressable = pressable.action(act);
        }
        AnyView::new(pressable.build())
    };

    if has_children {
        return drawn();
    }
    let native_leaf = crate::presentation::native_leaf_when::<nativeview_button::Button>(presentation);
    // The OS button shows a text label: a button without one always draws itself.
    AnyView::new(
        Show::new(move || label_copy.with(Option::is_some) && native_leaf(), native).fallback(drawn),
    )
}

/// Square icon-only button built on [`Pressable`] that **requires** `accessibility_label` for
/// screen-reader clarity.
#[cfg(feature = "button")]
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

    let btn_class = Prop::Derived(Box::new(move || {
        let theme = use_theme();
        let is_blocked = blocked.get();
        let sz = size.get();
        let var = variant.get();
        let key = ui_preset_key(
            "nv.ui.icon_button.root",
            (var as u64) | ((sz as u64) << 4) | ((is_blocked as u64) << 8),
        );
        cached_theme_style(&theme, key, |theme| {
            let ControlColors {
                bg,
                border_width: bw,
                border: bc,
                ..
            } = button_colors(theme, var, false, is_blocked);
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
                theme,
                bg,
                is_blocked,
            )
        })
    }));

    let make_text_class = move || {
        let theme = use_theme();
        let sz = size.get();
        let var = variant.get();
        let is_blocked = blocked.get();
        let key = ui_preset_key(
            "nv.ui.icon_button.text",
            (var as u64) | ((sz as u64) << 4) | ((is_blocked as u64) << 8),
        );
        cached_theme_style(&theme, key, |theme| {
            let ControlColors { fg, .. } = button_colors(theme, var, false, is_blocked);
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
        })
    };

    let a11y_label = accessibility_label.into_copy();
    let icon_copy = icon.into_copy();

    let body: AnyView = if let Some(child) = children {
        let loading_text = Show::new(loading, move || Text("...").class(make_text_class));
        let child_wrap = Node::new()
            .class(move || {
                if loading.get() {
                    display_none_spec()
                } else {
                    display_contents_spec()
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
            .class(make_text_class),
        )
    };

    let mut pressable = Pressable::builder()
        .id(id)
        .test_id(test_id)
        .class(btn_class)
        .with(with)
        .disabled(disabled)
        .loading(loading)
        .button_type(button_type)
        .name(name)
        .value(value)
        .command(command)
        .commandfor(commandfor)
        .popovertarget(popovertarget)
        .popovertargetaction(popovertargetaction)
        .accessibility_label(OptTextProp::Derived(Box::new(move || Some(a11y_label.get()))))
        .accessibility_hint(accessibility_hint)
        .aria_expanded(aria_expanded)
        .aria_controls(aria_controls)
        .aria_describedby(aria_describedby)
        .nv_style(nv_style)
        .children(body);
    if let Some(cb) = on_press {
        pressable = pressable.on_press(cb);
    }
    if let Some(act) = action {
        pressable = pressable.action(act);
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
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] slots: BadgeSlots,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let variant = variant.into_copy();
    let subtle = subtle.into_copy();
    let class = class.into_copy();
    let recipe_theme = try_use_recipe_theme();
    let BadgeSlots {
        root: slot_root,
        label: slot_label,
    } = slots;

    let resolve_slots = move || {
        let props = BadgeRecipeProps {
            variant: variant.get(),
            subtle: subtle.get(),
        };
        match recipe_theme {
            Some(sig) => sig.with(|rt| rt.resolve_badge(&props)),
            None => BadgeRecipe.resolve_slots(&props),
        }
    };

    let root_class = Prop::Derived(Box::new(move || {
        let resolved = resolve_slots();
        merge_slot_and_class(resolved.root, slot_root.clone(), class.get())
    }));
    let label_class = Prop::Derived(Box::new(move || {
        let resolved = resolve_slots();
        resolved.label.merge(slot_label.clone())
    }));

    Node::new()
        .test_id(test_id)
        .data_slot("badge-root")
        .with(with)
        .aria(
            AriaProps::new()
                .role(AriaRole::Status)
                .label(accessibility_label),
        )
        .class(root_class)
        .style_opt(nv_style)
        .child(Text(label).data_slot("badge-label").class(label_class))
}
