//! Unstyled native `Pressable` primitive (`nv.pressable`) providing semantic `<button>`
//! behavior on Web and native button accessibility, focusability, `Enter`/`Space` activation,
//! drag-off cancellation, busy/in-flight activation locking, cursor policy, optional disabled-click
//! shake feedback (skipped under `prefers-reduced-motion`), and optional haptics across all hosts
//! — with zero visual opinions.

mod policy;

pub use policy::{
    ActivationLock, ActivationLockGuard, ControlCursorPolicy, ControlCursorPolicyProvider,
    DISABLED_SHAKE_DURATION_MS, IME_PROCESS_KEY_CODE, disabled_shake_offset_px,
    is_ime_composition_event, try_use_control_cursor_policy, use_activation_lock,
    use_control_cursor_policy,
};

#[cfg(feature = "button")]
use std::cell::Cell;
#[cfg(feature = "button")]
use std::rc::Rc;

#[cfg(feature = "button")]
use nativeview_abi::InteractionEvent;
#[cfg(feature = "button")]
use nativeview_button::{ButtonRole, PressableValue};
#[cfg(all(feature = "button", feature = "haptics"))]
use nativeview_haptics::PressHaptic;
#[cfg(feature = "button")]
use nativeview_interop::traits::{ReducedMotion, use_trait};
#[cfg(feature = "button")]
use nativeview_reactive::{Callback, CopyProp, LocalSignal, try_use_context, untrack};
use nativeview_store::ValidatedEvent;
#[cfg(feature = "button")]
use nativeview_style::{StyleSpec, TypedStyle};
#[cfg(feature = "button")]
use nativeview_tables::tables::{AriaCurrent, AriaHasPopup, AriaRole, AriaTriState, Interaction};
#[cfg(feature = "button")]
use nativeview_tables::transform::Transform2D;
#[cfg(feature = "button")]
use nativeview_view::{
    AnyModifier, AnyView, AriaProps, ModifierList, Node, OptProp, OptTextProp, Prop,
    TypedEventModifier, View, component, table_effect, table_value,
};

#[cfg(feature = "button")]
struct ReentrancyGuard<'a>(&'a Cell<bool>);

#[cfg(feature = "button")]
impl Drop for ReentrancyGuard<'_> {
    #[inline]
    fn drop(&mut self) {
        self.0.set(false);
    }
}

#[cfg(feature = "button")]
#[inline]
fn needs_web_key_handler(role: AriaRole, mode: PressActivationKeys) -> bool {
    match mode {
        PressActivationKeys::None => false,
        PressActivationKeys::SpaceOnly => true,
        PressActivationKeys::EnterAndSpace => !matches!(role, AriaRole::Button | AriaRole::Switch),
    }
}

#[cfg(all(feature = "button", feature = "haptics"))]
/// Press haptic prop type (`PressHaptic` when `haptics` is enabled, or [`DisabledPressHaptic`]).
pub type PressHapticProp = PressHaptic;

/// Uninhabited placeholder for a `haptic` prop built without the `haptics` feature.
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

/// Returns `true` for a non-repeating unmodified `Enter` or `Space` key event outside IME composition.
#[inline]
pub fn is_activation_key(ev: &ValidatedEvent<'_>) -> bool {
    !ev.repeat()
        && !is_ime_composition_event(ev)
        && !ev.meta()
        && !ev.ctrl()
        && !ev.alt()
        && (ev.key() == "Enter" || (!ev.shift() && matches!(ev.key(), " " | "Space")))
}

/// Returns `true` for a non-repeating unmodified `Space` key event outside IME composition.
#[inline]
pub fn is_space_key(ev: &ValidatedEvent<'_>) -> bool {
    !ev.repeat()
        && !is_ime_composition_event(ev)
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
/// activation, drag-off cancellation, in-flight busy locking, optional pointer-down intent and
/// disabled-click shake feedback, and `InteractionEvent::Press` on Skia and native hosts).
#[cfg(feature = "button")]
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Pressable(
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default = false)] loading: Prop<bool>,
    #[prop(default = false)] busy: Prop<bool>,
    #[prop(optional, strip_option)] activation_lock: Option<ActivationLock>,
    #[prop(default)] cursor_policy: OptProp<ControlCursorPolicy>,
    #[prop(default = false)] disabled_shake: Prop<bool>,
    #[prop(default = true)] focusable: Prop<bool>,
    #[prop(default = false)] keep_focus_on_press: Prop<bool>,
    #[prop(default)] tab_index: OptProp<i16>,
    #[prop(default)] role: OptProp<AriaRole>,
    #[prop(default)] button_role: OptProp<ButtonRole>,
    #[prop(default = PressActivationKeys::EnterAndSpace)] activation_keys: Prop<
        PressActivationKeys,
    >,
    #[prop(optional, strip_option, into)] on_press: Option<Callback<()>>,
    #[prop(optional, strip_option, into)] on_press_start: Option<Callback<()>>,
    #[prop(optional, strip_option, into)] on_disabled_press: Option<Callback<()>>,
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
    #[prop(default)] aria_current: OptProp<AriaCurrent>,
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
    let busy = busy.into_copy();
    let cursor_policy = cursor_policy.into_copy();
    let disabled_shake = disabled_shake.into_copy();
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
    let ambient_cursor = try_use_context::<CopyProp<ControlCursorPolicy>>();

    let is_busy = CopyProp::from_derived(move || {
        loading.get() || busy.get() || activation_lock.is_some_and(|l| l.is_busy())
    });
    let blocked = CopyProp::from_derived(move || disabled.get() || is_busy.get());

    // Optional horizontal shake offset for disabled-click feedback (0 under reduced motion).
    let shake_offset_px = LocalSignal::new(0.0f32);
    let shake_gen = Rc::new(Cell::new(0u32));
    let trigger_disabled_feedback = {
        let shake_gen = Rc::clone(&shake_gen);
        Rc::new(move || {
            if let Some(cb) = on_disabled_press {
                let _ = cb.try_call(());
            }
            if !untrack(|| disabled_shake.get()) || untrack(|| use_trait::<ReducedMotion>()) {
                return;
            }
            let next_gen = shake_gen.get().wrapping_add(1);
            shake_gen.set(next_gen);
            let gen_ref = Rc::clone(&shake_gen);
            let _ = shake_offset_px.try_set(disabled_shake_offset_px(20.0, false));
            let _ = nativeview_reactive::spawn(async move {
                const STEPS_MS: [f32; 6] =
                    [20.0, 55.0, 95.0, 135.0, 175.0, DISABLED_SHAKE_DURATION_MS];
                for &ms in &STEPS_MS[1..] {
                    nativeview_timer::sleep_ms(36).await;
                    if gen_ref.get() != next_gen || !shake_offset_px.is_alive() {
                        return;
                    }
                    let _ = shake_offset_px.try_set(disabled_shake_offset_px(ms, false));
                }
            });
        })
    };

    let mut mods = ModifierList::new();
    let pressable_row = Prop::Derived(Box::new(move || PressableValue {
        role: button_role.get().unwrap_or(ButtonRole::Button),
        disabled: disabled.get(),
        loading: is_busy.get(),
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

    // Apply cursor policy when explicit prop or ambient `ControlCursorPolicyProvider` overrides cursor.
    let has_policy_cursor = cursor_policy.is_reactive()
        || untrack(|| cursor_policy.get().is_some())
        || ambient_cursor.is_some();
    if has_policy_cursor {
        let cursor_prop = Prop::Derived(Box::new(move || {
            let pol = cursor_policy
                .get()
                .or_else(|| ambient_cursor.map(|p| p.get()))
                .unwrap_or_default();
            pol.resolve(
                role.get().unwrap_or(AriaRole::Button),
                disabled.get(),
                is_busy.get(),
            )
        }));
        mods.push(AnyModifier::new(table_effect(
            cursor_prop,
            move |tx, node, &cur| {
                tx.edit::<Interaction>(node).cursor(cur);
            },
        )));
    }

    if keep_focus_on_press.is_reactive() || untrack(|| keep_focus_on_press.get()) {
        mods.push(AnyModifier::new(table_effect(
            Prop::Derived(Box::new(move || keep_focus_on_press.get())),
            |tx, node, &keep| {
                tx.edit::<Interaction>(node).keep_focus_on_press(keep);
            },
        )));
    }

    #[cfg(feature = "haptics")]
    if let Some(m) = nativeview_haptics::opt_press_haptic_modifier(haptic) {
        mods.push(m);
    }

    mods.extend_list(with);

    let aria = AriaProps::new()
        .role(move || Some(role.get().unwrap_or(AriaRole::Button)))
        .label(accessibility_label)
        .hint(accessibility_hint)
        .busy(Prop::Derived(Box::new(move || is_busy.get())))
        .expanded(aria_expanded)
        .pressed(aria_pressed)
        .checked(aria_checked)
        .selected(aria_selected)
        .current(aria_current)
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

    let needs_shake_style = disabled_shake.is_reactive() || untrack(|| disabled_shake.get());
    if nv_style.is_reactive() || untrack(|| nv_style.get().is_some()) || needs_shake_style {
        node = node.style(move || {
            let mut s = nv_style.get().unwrap_or_default();
            if needs_shake_style {
                let dx = shake_offset_px.get();
                if dx != 0.0 {
                    s = s.transform(Transform2D::translate(dx, 0.0));
                }
            }
            s
        });
    }

    // Optional pointer-down intent callback + pointer-ID drag-off tracking + disabled-click feedback.
    #[derive(Clone, Copy, Default)]
    struct PointerDragState {
        active_pointer_id: Option<u32>,
        dragged_off: bool,
        cancelled_up_ts: Option<nativeview_abi::TimestampUs>,
    }
    let drag_state = Rc::new(Cell::new(PointerDragState::default()));
    let has_disabled_hook = on_disabled_press.is_some()
        || disabled_shake.is_reactive()
        || untrack(|| disabled_shake.get());

    if on_press.is_some() || on_press_start.is_some() || has_disabled_hook {
        let ds_down = Rc::clone(&drag_state);
        let fb_down = Rc::clone(&trigger_disabled_feedback);
        let ds_leave = Rc::clone(&drag_state);
        let ds_enter = Rc::clone(&drag_state);
        let ds_up = Rc::clone(&drag_state);
        let ds_cancel = Rc::clone(&drag_state);
        let ds_blur = Rc::clone(&drag_state);

        let mut ptr_mods = ModifierList::new();
        ptr_mods.push(TypedEventModifier::<Interaction> {
            event: InteractionEvent::PointerDown,
            listener: Rc::new(move |cx| {
                if cx.event().pointer_button() != 0 {
                    return;
                }
                if untrack(|| disabled.get()) {
                    if has_disabled_hook {
                        (fb_down)();
                    }
                    return;
                }
                if untrack(|| is_busy.get()) {
                    return;
                }
                ds_down.set(PointerDragState {
                    active_pointer_id: Some(cx.event().pointer_id()),
                    dragged_off: false,
                    cancelled_up_ts: None,
                });
                if let Some(start_cb) = on_press_start {
                    let _ = start_cb.try_call(());
                }
            }),
        });
        if on_press.is_some() {
            ptr_mods.push(TypedEventModifier::<Interaction> {
                event: InteractionEvent::PointerLeave,
                listener: Rc::new(move |cx| {
                    let mut st = ds_leave.get();
                    if st.active_pointer_id == Some(cx.event().pointer_id()) {
                        st.dragged_off = true;
                        ds_leave.set(st);
                    }
                }),
            });
            ptr_mods.push(TypedEventModifier::<Interaction> {
                event: InteractionEvent::PointerEnter,
                listener: Rc::new(move |cx| {
                    let mut st = ds_enter.get();
                    if st.active_pointer_id == Some(cx.event().pointer_id()) {
                        st.dragged_off = false;
                        ds_enter.set(st);
                    }
                }),
            });
            ptr_mods.push(TypedEventModifier::<Interaction> {
                event: InteractionEvent::PointerUp,
                listener: Rc::new(move |cx| {
                    let st = ds_up.get();
                    if st.active_pointer_id == Some(cx.event().pointer_id()) {
                        ds_up.set(PointerDragState {
                            active_pointer_id: None,
                            dragged_off: false,
                            cancelled_up_ts: st.dragged_off.then(|| cx.event().timestamp()),
                        });
                    }
                }),
            });
            ptr_mods.push(TypedEventModifier::<Interaction> {
                event: InteractionEvent::PointerCancel,
                listener: Rc::new(move |cx| {
                    if ds_cancel.get().active_pointer_id == Some(cx.event().pointer_id()) {
                        ds_cancel.set(PointerDragState::default());
                    }
                }),
            });
            ptr_mods.push(TypedEventModifier::<Interaction> {
                event: InteractionEvent::Blur,
                listener: Rc::new(move |_| {
                    ds_blur.set(PointerDragState::default());
                }),
            });
        }
        node = node.with(ptr_mods);
    }

    if let Some(cb) = on_press {
        let in_flight = Rc::new(Cell::new(false));
        let fire_guarded = Rc::new(move || {
            if untrack(|| blocked.get()) || in_flight.get() {
                return;
            }
            in_flight.set(true);
            let _guard = ReentrancyGuard(&in_flight);
            let _ = cb.try_call(());
        });

        let press_active = Prop::Derived(Box::new(move || !blocked.get()));
        let ds_press = Rc::clone(&drag_state);
        node = node.when(press_active, move || {
            let fire_click = Rc::clone(&fire_guarded);
            let ds_click = Rc::clone(&ds_press);
            let press_mod = TypedEventModifier::<Interaction> {
                event: InteractionEvent::Press,
                listener: Rc::new(move |cx| {
                    let ev = cx.event();
                    // W3C `UIEvent.detail` (`payload[2]`): pointer clicks carry `detail >= 1`,
                    // whereas keyboard & assistive-tech activations (Web keyboard click, Android
                    // TalkBack `NvViewA11y` at center, Flutter Semantics `onTap` at center) carry
                    // `detail == 0` and must NEVER be swallowed by a stale pointer drag-off.
                    let is_pointer_click = ev.payload_u32(2) > 0;
                    let st = ds_click.replace(PointerDragState::default());
                    let active_drag_off = st.dragged_off && st.active_pointer_id.is_some();
                    let same_up_drag_off = st.cancelled_up_ts == Some(ev.timestamp());
                    if !(is_pointer_click && (active_drag_off || same_up_drag_off)) {
                        (fire_click)();
                    }
                }),
            };
            let mut list = ModifierList::new();
            list.push(press_mod);
            let ds_key = Rc::clone(&ds_press);
            if nativeview_style::PlatformKind::runtime().is_web() {
                let needs_key_fallback = role.is_reactive()
                    || activation_keys.is_reactive()
                    || needs_web_key_handler(
                        untrack(|| role.get().unwrap_or(AriaRole::Button)),
                        untrack(|| activation_keys.get()),
                    );
                if needs_key_fallback {
                    let fire_key = Rc::clone(&fire_guarded);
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
                                ds_key.set(PointerDragState::default());
                                cx.stop_propagation();
                                (fire_key)();
                            } else if mode == PressActivationKeys::SpaceOnly
                                && matches!(cur_role, AriaRole::Button | AriaRole::Switch)
                                && !is_ime_composition_event(ev)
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
                    let fire_key = Rc::clone(&fire_guarded);
                    list.push(TypedEventModifier::<Interaction> {
                        event: InteractionEvent::KeyDown,
                        listener: Rc::new(move |cx| {
                            if !untrack(|| blocked.get())
                                && matches_activation_keys(
                                    cx.event(),
                                    untrack(|| activation_keys.get()),
                                )
                            {
                                ds_key.set(PointerDragState::default());
                                cx.stop_propagation();
                                (fire_key)();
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
