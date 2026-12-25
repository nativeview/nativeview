//! Unstyled native `Pressable` primitive (`nv.pressable`) providing semantic `<button>`
//! behavior on Web and native button accessibility, focusability, `Enter`/`Space` activation,
//! and optional haptics across all hosts — with zero visual opinions.

#[cfg(feature = "button")]
use std::rc::Rc;

#[cfg(feature = "button")]
use nativeview_abi::InteractionEvent;
#[cfg(feature = "button")]
use nativeview_button::{ButtonRole, PressableValue};
#[cfg(all(feature = "button", feature = "haptics"))]
use nativeview_haptics::PressHaptic;
#[cfg(feature = "button")]
use nativeview_reactive::{untrack, Callback, CopyProp};
use nativeview_store::ValidatedEvent;
#[cfg(feature = "button")]
use nativeview_style::{StyleSpec, TypedStyle};
#[cfg(feature = "button")]
use nativeview_tables::tables::{AriaHasPopup, AriaRole, AriaTriState, Interaction};
#[cfg(feature = "button")]
use nativeview_view::{
    component, table_effect, table_value, AnyModifier, AnyView, AriaProps, ModifierList, Node,
    OptProp, OptTextProp, Prop, TypedEventModifier, View,
};

#[cfg(feature = "button")]
#[inline]
fn needs_web_key_handler(role: AriaRole, mode: PressActivationKeys) -> bool {
    match mode {
        PressActivationKeys::None => false,
        PressActivationKeys::SpaceOnly => true,
        PressActivationKeys::EnterAndSpace => {
            !matches!(role, AriaRole::Button | AriaRole::Switch)
        }
    }
}

#[cfg(all(feature = "button", feature = "haptics"))]
/// Press haptic prop type (`PressHaptic` when `haptics` is enabled, or [`DisabledPressHaptic`]).
pub type PressHapticProp = PressHaptic;

/// Uninhabited placeholder for a `haptic` prop built without the `haptics` feature ([`Pressable`]
/// here, and controls of crates that depend on this one without enabling `haptics` themselves).
#[cfg(feature = "button")]
#[doc(hidden)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DisabledPressHaptic {}

/// Press haptic prop type (`PressHaptic` when `haptics` is enabled, or [`DisabledPressHaptic`]).
#[cfg(all(feature = "button", not(feature = "haptics")))]
pub type PressHapticProp = DisabledPressHaptic;

/// Keyboard activation keys handled directly by `Pressable`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PressActivationKeys {
    /// Activate on `Enter` or `Space` (buttons, switches).
    #[default]
    EnterAndSpace,
    /// Activate on `Space` only (checkboxes, radios).
    SpaceOnly,
    /// Disable built-in `KeyDown` activation so a composite widget handles keys itself.
    None,
}

/// Returns `true` for a non-repeating unmodified `Enter` or `Space` key event.
#[inline]
pub fn is_activation_key(ev: &ValidatedEvent<'_>) -> bool {
    !ev.repeat()
        && !ev.is_composing()
        && !ev.meta()
        && !ev.ctrl()
        && !ev.alt()
        && (ev.key() == "Enter" || (!ev.shift() && matches!(ev.key(), " " | "Space")))
}

/// Returns `true` for a non-repeating unmodified `Space` key event.
#[inline]
pub fn is_space_key(ev: &ValidatedEvent<'_>) -> bool {
    !ev.repeat()
        && !ev.is_composing()
        && !ev.meta()
        && !ev.ctrl()
        && !ev.alt()
        && !ev.shift()
        && matches!(ev.key(), " " | "Space")
}

/// Returns `true` when `ev` matches `mode`.
#[inline]
pub fn matches_activation_keys(ev: &ValidatedEvent<'_>, mode: PressActivationKeys) -> bool {
    match mode {
        PressActivationKeys::EnterAndSpace => is_activation_key(ev),
        PressActivationKeys::SpaceOnly => is_space_key(ev),
        PressActivationKeys::None => false,
    }
}

/// Unstyled interactive pressable primitive (`nv.pressable`).
///
/// Renders its arbitrary `children` identically across every host while attaching native button
/// semantics (`<button data-nv-pressable="">` on Web; native button ARIA, focusability, keyboard
/// activation, and `InteractionEvent::Press` on Skia and native hosts).
#[cfg(feature = "button")]
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Pressable(
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default = false)] loading: Prop<bool>,
    #[prop(default = true)] focusable: Prop<bool>,
    #[prop(default = false)] keep_focus_on_press: Prop<bool>,
    #[prop(default)] tab_index: OptProp<i16>,
    #[prop(default)] role: OptProp<AriaRole>,
    #[prop(default)] button_role: OptProp<ButtonRole>,
    #[prop(default = PressActivationKeys::EnterAndSpace)] activation_keys: Prop<PressActivationKeys>,
    #[prop(optional, strip_option, into)] on_press: Option<Callback<()>>,
    #[prop(default)] haptic: OptProp<PressHapticProp>,
    #[prop(default)] id: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] data_slot: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] accessibility_hint: OptTextProp,
    #[prop(default)] aria_expanded: OptProp<AriaTriState>,
    #[prop(default)] aria_pressed: OptProp<AriaTriState>,
    #[prop(default)] aria_checked: OptProp<AriaTriState>,
    #[prop(default)] aria_selected: OptProp<AriaTriState>,
    #[prop(default)] aria_haspopup: OptProp<AriaHasPopup>,
    #[prop(default)] aria_controls: OptTextProp,
    #[prop(default)] aria_describedby: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(optional, strip_option)] node_ref: Option<nativeview_view::NodeRef>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let disabled = disabled.into_copy();
    let loading = loading.into_copy();
    let focusable = focusable.into_copy();
    let keep_focus_on_press = keep_focus_on_press.into_copy();
    let tab_index = tab_index.into_copy();
    let role = role.into_copy();
    let button_role = button_role.into_copy();
    let activation_keys = activation_keys.into_copy();
    #[cfg(feature = "haptics")]
    let haptic = haptic.into_copy();
    #[cfg(not(feature = "haptics"))]
    let _ = haptic;
    let nv_style = nv_style.into_copy();
    let blocked = CopyProp::from_derived(move || disabled.get() || loading.get());

    let mut mods = ModifierList::new();
    let pressable_row = Prop::Derived(Box::new(move || PressableValue {
        role: button_role.get().unwrap_or(ButtonRole::Button),
        disabled: disabled.get(),
        loading: loading.get(),
    }));
    mods.push(table_value::<PressableValue, _>(pressable_row));

    let inter_prop = Prop::Derived(Box::new(move || {
        (disabled.get(), focusable.get(), tab_index.get())
    }));
    mods.push(AnyModifier::new(table_effect(
        inter_prop,
        move |tx, node, (is_dis, is_foc, ti)| {
            tx.edit::<Interaction>(node)
                .focusable(*is_foc)
                .disabled(*is_dis)
                .tab_index(*ti);
        },
    )));

    if keep_focus_on_press.is_reactive() || untrack(|| keep_focus_on_press.get()) {
        mods.push(AnyModifier::new(table_effect(
            Prop::Derived(Box::new(move || keep_focus_on_press.get())),
            |tx, node, &keep| {
                tx.edit::<Interaction>(node).keep_focus_on_press(keep);
            },
        )));
    }

    // Built-in haptic before the caller's `with:` so a caller effect on `nv.haptic` overrides it.
    #[cfg(feature = "haptics")]
    if let Some(m) = nativeview_haptics::opt_press_haptic_modifier(haptic) {
        mods.push(m);
    }

    mods.extend_list(with);

    let aria = AriaProps::new()
        .role(move || Some(role.get().unwrap_or(AriaRole::Button)))
        .label(accessibility_label)
        .hint(accessibility_hint)
        .expanded(aria_expanded)
        .pressed(aria_pressed)
        .checked(aria_checked)
        .selected(aria_selected)
        .has_popup(aria_haspopup)
        .controls(aria_controls)
        .described_by(aria_describedby);

    let mut node = Node::new()
        .debug_id(id)
        .test_id(test_id)
        .data_slot(data_slot)
        .aria(aria)
        .class(class)
        .with(mods);
    if let Some(nr) = node_ref {
        node = node.node_ref(nr);
    }

    if nv_style.is_reactive() || untrack(|| nv_style.get().is_some()) {
        node = node.style(move || nv_style.get().unwrap_or_default());
    }

    if let Some(cb) = on_press {
        let press_active = Prop::Derived(Box::new(move || !blocked.get()));
        node = node.when(press_active, move || {
            let press_mod = TypedEventModifier::<Interaction> {
                event: InteractionEvent::Press,
                listener: Rc::new(move |_| {
                    if !untrack(|| blocked.get()) {
                        let _ = cb.try_call(());
                    }
                }),
            };
            let mut list = ModifierList::new();
            list.push(press_mod);
            if nativeview_style::PlatformKind::runtime().is_web() {
                let needs_key_fallback = role.is_reactive()
                    || activation_keys.is_reactive()
                    || needs_web_key_handler(
                        untrack(|| role.get().unwrap_or(AriaRole::Button)),
                        untrack(|| activation_keys.get()),
                    );
                if needs_key_fallback {
                    list.push(TypedEventModifier::<Interaction> {
                        event: InteractionEvent::KeyDown,
                        listener: Rc::new(move |cx| {
                            let cur_role = untrack(|| role.get().unwrap_or(AriaRole::Button));
                            let mode = untrack(|| activation_keys.get());
                            if !needs_web_key_handler(cur_role, mode) || untrack(|| blocked.get()) {
                                return;
                            }
                            let ev = cx.event();
                            if matches_activation_keys(ev, mode) {
                                cx.stop_propagation();
                                let _ = cb.try_call(());
                            } else if mode == PressActivationKeys::SpaceOnly
                                && matches!(cur_role, AriaRole::Button | AriaRole::Switch)
                                && !ev.is_composing()
                                && !ev.meta()
                                && !ev.ctrl()
                                && !ev.alt()
                                && ev.key() == "Enter"
                            {
                                cx.stop_propagation();
                            }
                        }),
                    });
                }
            } else {
                let needs_key = activation_keys.is_reactive()
                    || untrack(|| activation_keys.get()) != PressActivationKeys::None;
                if needs_key {
                    list.push(TypedEventModifier::<Interaction> {
                        event: InteractionEvent::KeyDown,
                        listener: Rc::new(move |cx| {
                            if !untrack(|| blocked.get())
                                && matches_activation_keys(
                                    cx.event(),
                                    untrack(|| activation_keys.get()),
                                )
                            {
                                cx.stop_propagation();
                                let _ = cb.try_call(());
                            }
                        }),
                    });
                }
            }
            list
        });
    }

    node.child(children)
}
