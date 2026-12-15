//! Accessible `Tooltip` component with `accessibilityRole="tooltip"`, `aria-describedby`
//! delivered onto the real focusable control via [`TooltipTriggerContext`], live pointer hover
//! (350ms delay, 0ms warm-group skip, 100ms hover-grace bridge over tooltip content) timed by
//! `nativeview_timer` on every target, keyboard focus/blur, `Escape` dismissal without moving focus,
//! and top-layer `popover="hint"` + `OverlayLayer::Tooltip` anchoring.

#[cfg(feature = "overlays")]
use nativeview_abi::InteractionEvent;
#[cfg(feature = "overlays")]
use nativeview_primitives::hover_corridor::{layout_to_rect, PointerSample};
#[cfg(feature = "overlays")]
use nativeview_reactive::{create_effect, on_cleanup, provide_context, untrack, StoredValue, Task};
use nativeview_reactive::{try_use_context, Callback, LocalSignal, Signal};
#[cfg(feature = "overlays")]
use nativeview_style::{SlotRecipe, StyleSpec};
use nativeview_style::TypedStyle;
#[cfg(feature = "overlays")]
use nativeview_tables::tables::{AriaRole, OverlayLayer};
use nativeview_tables::tables::PointerEvents;
#[cfg(feature = "overlays")]
use nativeview_view::{
    component, use_node_rect, use_node_ref, AnyView, AriaProps, ModifierList, Node, OptProp,
    OptTextProp, Prop, Show, Text, TextProp, View,
};

#[cfg(feature = "overlays")]
use crate::components::html_tables::OverlaySpec;
#[cfg(feature = "overlays")]
use crate::components::interactive::{monotonic_now_ms, use_instance_id, InteractionProps};
#[cfg(feature = "overlays")]
use crate::components::overlays::resolve_anchored_position;
#[cfg(feature = "overlays")]
use crate::components::tooltip_state::{
    last_tooltip_close_ms, make_delay_action_callback, record_tooltip_close_ms, TooltipDelayState,
    DEFAULT_OPEN_DELAY_MS, HOVER_GRACE_MS,
};
#[cfg(feature = "overlays")]
use crate::positioning::{Placement, PositionOptions, Rect, Size, Viewport};
#[cfg(feature = "overlays")]
use crate::recipes::{
    merge_slot_and_class, try_use_recipe_theme, TooltipRecipe, TooltipRecipeProps, TooltipSlots,
};
#[cfg(feature = "overlays")]
use crate::theme::{use_theme, Layer};

/// Reactive context provided by `Tooltip` to its wrapped interactive trigger control.
///
/// Enabled controls (`Button`, `IconButton`, `Checkbox`, `Switch`, `Input`, `RadioGroup`,
/// `Slider`, `Select`) consume this context to attach `aria-describedby` directly onto the real
/// focusable element (merging with any existing error/helper IDs) and notify focus/blur without
/// creating nested double tab stops.
///
/// With [`TooltipTrigger::Wrapper`] the outer `Tooltip` wrapper is the focusable trigger
/// (`tab_index: 0`, `aria-describedby`) and wrapped disabled controls apply `PointerEvents::None`
/// so hover events reach the wrapper; standalone disabled controls preserve `PointerEvents::Auto`
/// and `CursorKind::NotAllowed`.
#[derive(Clone, Copy)]
pub struct TooltipTriggerContext {
    /// Reactive ID of the active tooltip bubble for `aria-describedby`.
    pub described_by: LocalSignal<Option<String>>,
    /// `true` when the outer wrapper acts as the focusable trigger instead of the child control.
    pub wrapper_trigger: Signal<bool>,
    /// Callback invoked by an enabled child control when it gains focus.
    pub on_focus: Callback<()>,
    /// Callback invoked by a child control when it loses focus.
    pub on_blur: Callback<()>,
}

impl TooltipTriggerContext {
    /// Notifies an enclosing `Tooltip` (if any) that its enabled trigger gained focus.
    #[inline]
    pub fn notify_focus(ctx: Option<Self>, disabled: bool) {
        if !disabled
            && let Some(tip) = ctx
        {
            let _ = tip.on_focus.try_call(());
        }
    }

    /// Notifies an enclosing `Tooltip` (if any) that its trigger lost focus.
    #[inline]
    pub fn notify_blur(ctx: Option<Self>) {
        if let Some(tip) = ctx {
            let _ = tip.on_blur.try_call(());
        }
    }
}

/// Reads an enclosing [`TooltipTriggerContext`] if rendered inside a `Tooltip`.
#[inline]
pub fn use_tooltip_trigger() -> Option<TooltipTriggerContext> {
    try_use_context::<TooltipTriggerContext>()
}

/// Merges a control's own `aria-describedby` (e.g. `Input` error/helper IDs) with an enclosing
/// [`TooltipTriggerContext`]'s active bubble ID without dropping existing references.
pub fn merge_aria_describedby(
    existing: Option<String>,
    tip_ctx: Option<TooltipTriggerContext>,
) -> Option<String> {
    let tip_id = tip_ctx.and_then(|ctx| {
        if ctx.wrapper_trigger.get() {
            None
        } else {
            ctx.described_by.get()
        }
    });
    nativeview_view::merge_aria_ids(existing.as_deref(), tip_id.as_deref())
}

/// Applies `PointerEvents::None` ONLY when `disabled` is `true` inside a
/// `<Tooltip trigger: TooltipTrigger::Wrapper>`, preserving `PointerEvents::Auto` +
/// `CursorKind::NotAllowed` on standalone disabled controls.
#[inline]
pub fn apply_tooltip_disabled_pointer_events(
    style: TypedStyle,
    disabled: bool,
    tip_ctx: Option<TooltipTriggerContext>,
) -> TypedStyle {
    if disabled && tip_ctx.is_some_and(|ctx| ctx.wrapper_trigger.get()) {
        style.pointer_events(PointerEvents::None)
    } else {
        style
    }
}

/// Which element of a `Tooltip` is its keyboard-focusable trigger.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TooltipTrigger {
    /// The wrapped enabled control (`Button`, `Input`, `Slider`, …) is the trigger: it carries
    /// `aria-describedby` and reports focus through [`TooltipTriggerContext`], so the wrapper
    /// adds no second tab stop.
    #[default]
    Control,
    /// The wrapper is the trigger (`tab_index: 0`, `aria-describedby`): required for static,
    /// non-focusable content and for disabled controls, which cannot take focus themselves.
    Wrapper,
}

/// Accessible tooltip (`accessibilityRole="tooltip"`, `aria-describedby` on the real focusable
/// control, hover open delay with warm-group skip & hover-grace bridge, keyboard focus + `Escape`
/// dismiss) anchored in the top layer (`popover="hint"` + `OverlayLayer::Tooltip`).
#[cfg(feature = "overlays")]
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Tooltip(
    content: TextProp,
    #[prop(default)] open: OptProp<bool>,
    #[prop(optional, strip_option, into)] on_open_change: Option<Callback<bool>>,
    /// The focusable trigger: [`TooltipTrigger::Control`] (default) for an enabled control,
    /// [`TooltipTrigger::Wrapper`] for static content or a disabled control.
    #[prop(default)]
    trigger: Prop<TooltipTrigger>,
    /// Hover open delay in ms (`350ms` default; `0ms` while the warm group is active).
    #[prop(default = DEFAULT_OPEN_DELAY_MS)]
    open_delay_ms: Prop<u32>,
    /// Hover-grace delay in ms (`100ms` default) for pointer travel onto the tooltip text.
    #[prop(default = HOVER_GRACE_MS)]
    hover_grace_ms: Prop<u32>,
    #[prop(default)] anchor_rect: OptProp<Rect>,
    #[prop(default)] overlay_size: OptProp<Size>,
    #[prop(default)] viewport: OptProp<Viewport>,
    #[prop(default)] position_options: OptProp<PositionOptions>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] slots: TooltipSlots,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let tid_str = untrack(|| test_id.get()).map(std::borrow::Cow::into_owned);
    let base_id = use_instance_id("nv-tooltip", tid_str.as_deref());
    let trigger_id = format!("{base_id}-trigger");
    let bubble_id = format!("{base_id}-bubble");

    let open_copy = open.into_copy();
    let trigger_copy = trigger.into_copy();
    let open_delay_copy = open_delay_ms.into_copy();
    let hover_grace_copy = hover_grace_ms.into_copy();
    let anchor_rect = anchor_rect.into_copy();
    let overlay_size = overlay_size.into_copy();
    let viewport = viewport.into_copy();
    let position_options = position_options.into_copy();
    let class_copy = class.into_copy();
    let nv_style = nv_style.into_copy();
    let content_copy = content.into_copy();
    let recipe_theme = try_use_recipe_theme();
    let TooltipSlots {
        root: slot_root,
        trigger: slot_trigger,
        bubble: slot_bubble,
        label: slot_label,
    } = slots;

    let delay_state = StoredValue::new(TooltipDelayState::new(
        untrack(|| open_delay_copy.get()),
        untrack(|| hover_grace_copy.get()),
    ));
    let pending = StoredValue::new(Option::<Task>::None);
    on_cleanup(move || {
        if let Some(task) = pending.with_mut(|slot| slot.take()) {
            task.cancel();
        }
    });

    let internal_open = Signal::new(false);
    let is_open = move || open_copy.get().unwrap_or_else(|| internal_open.get());

    let ctx_described_by: LocalSignal<Option<String>> = LocalSignal::new(
        untrack(is_open).then(|| bubble_id.clone()),
    );
    let ctx_wrapper_trigger =
        Signal::new(untrack(|| trigger_copy.get()) == TooltipTrigger::Wrapper);

    let bubble_id_eff = bubble_id.clone();
    create_effect(move || {
        let open_now = is_open();
        let wrap = trigger_copy.get() == TooltipTrigger::Wrapper;
        let od = open_delay_copy.get();
        let hg = hover_grace_copy.get();
        delay_state.with_mut(|st| {
            st.open_delay_ms = od;
            st.hover_grace_ms = hg;
            st.is_open = open_now;
        });
        let next_desc = open_now.then(|| bubble_id_eff.clone());
        ctx_described_by.set_if_changed(next_desc);
        let _ = ctx_wrapper_trigger.try_set(wrap);
    });

    let bubble_id_set = bubble_id.clone();
    let set_open = Callback::new(move |next: bool| {
        let controlled = untrack(|| open_copy.get());
        let cur = controlled.unwrap_or_else(|| internal_open.peek());
        if !next && cur {
            record_tooltip_close_ms(monotonic_now_ms());
        }
        if cur == next {
            return;
        }
        if controlled.is_none() {
            let _ = internal_open.try_set(next);
            ctx_described_by.set_if_changed(next.then(|| bubble_id_set.clone()));
        }
        if let Some(handler) = on_open_change {
            let _ = handler.try_call(next);
        }
    });

    let apply_action = make_delay_action_callback(pending, delay_state, set_open);

    let on_child_focus = Callback::new(move |()| {
        let act = delay_state.with_mut(|st| st.on_focus());
        let _ = apply_action.try_call(act);
    });
    let on_child_blur = Callback::new(move |()| {
        let act = delay_state.with_mut(|st| st.on_blur());
        let _ = apply_action.try_call(act);
    });
    provide_context(TooltipTriggerContext {
        described_by: ctx_described_by,
        wrapper_trigger: ctx_wrapper_trigger,
        on_focus: on_child_focus,
        on_blur: on_child_blur,
    });

    let resolve_tip = move || {
        let props = TooltipRecipeProps {
            wrapper_trigger: ctx_wrapper_trigger.get(),
        };
        match recipe_theme {
            Some(sig) => sig.with(|rt| rt.resolve_tooltip(&props)),
            None => TooltipRecipe.resolve_slots(&props),
        }
    };

    let bubble_id_show = bubble_id.clone();
    let trigger_id_show = trigger_id.clone();
    let trigger_ref = use_node_ref();
    let trigger_rect_sig = use_node_rect(trigger_ref);
    let bubble_ref = use_node_ref();
    let bubble_rect_sig = use_node_rect(bubble_ref);

    let bubble_view = Show::new(is_open, move || {
        let bubble_id_inner = bubble_id_show.clone();
        let trigger_id_inner = trigger_id_show.clone();
        let sb = slot_bubble.clone();
        let sl = slot_label.clone();

        let compute_pos = move || {
            let theme = use_theme();
            let opts = position_options
                .get()
                .unwrap_or_else(|| PositionOptions::new(Placement::Top).with_offset(6.0));
            let est_scale = theme.text_scale.clamp(1.0, 3.0);
            let computed = resolve_anchored_position(
                anchor_rect.get(),
                overlay_size.get(),
                viewport.get(),
                Some(opts.clone()),
                Size::new(160.0 * est_scale, 32.0 * est_scale),
            );
            (opts, computed)
        };

        let tip_mod = crate::components::html_tables::html_popover_mod(move || {
            let (default_tip_opts, computed) = compute_pos();
            let pos_placement = computed
                .map(|p| p.placement.to_string())
                .unwrap_or_else(|| default_tip_opts.placement.to_string());
            let mut tip_data = vec![("placement".to_owned(), pos_placement)];
            if let Some(pos) = computed {
                tip_data.push(("x".to_owned(), format!("{:.2}", pos.x)));
                tip_data.push(("y".to_owned(), format!("{:.2}", pos.y)));
                tip_data.push((
                    "flipped".to_owned(),
                    if pos.flipped { "true" } else { "false" }.to_owned(),
                ));
                tip_data.push((
                    "shifted".to_owned(),
                    if pos.shifted { "true" } else { "false" }.to_owned(),
                ));
                if let Some(ax) = pos.arrow_x {
                    tip_data.push(("arrow-x".to_owned(), format!("{ax:.2}")));
                }
                if let Some(ay) = pos.arrow_y {
                    tip_data.push(("arrow-y".to_owned(), format!("{ay:.2}")));
                }
            }
            (
                true,
                OverlaySpec::anchored(
                    OverlayLayer::Tooltip,
                    trigger_id_inner.clone(),
                    true,
                    default_tip_opts,
                ),
                tip_data,
            )
        });

        Node::new()
            .node_ref(bubble_ref)
            .debug_id(bubble_id_inner.clone())
            .test_id(bubble_id_inner)
            .data_slot("tooltip-bubble")
            .aria(AriaProps::new().role(AriaRole::Tooltip))
            .with(tip_mod)
            .class(move || resolve_tip().bubble.merge(sb.clone()))
            .style(move || {
                let (_, computed) = compute_pos();
                crate::components::overlays::apply_anchored_viewport_bounds(
                    TypedStyle::new().z_index(Layer::Tooltip.z()),
                    computed,
                )
            })
            .on_pointer(InteractionEvent::PointerEnter, move |_| {
                let act = delay_state.with_mut(|st| st.on_bubble_enter());
                let _ = apply_action.try_call(act);
            })
            .on_pointer(InteractionEvent::PointerLeave, move |_| {
                let act = delay_state.with_mut(|st| st.on_bubble_leave());
                let _ = apply_action.try_call(act);
            })
            .on_custom("close", move |_| {
                let act = delay_state.with_mut(|st| st.on_escape());
                let _ = apply_action.try_call(act);
            })
            .child(
                Text(move || content_copy.get())
                    .data_slot("tooltip-label")
                    .class(move || resolve_tip().label.merge(sl.clone())),
            )
    });

    let wrapper_desc = OptTextProp::Derived(Box::new(move || {
        if ctx_wrapper_trigger.get() {
            ctx_described_by.get().map(std::borrow::Cow::Owned)
        } else {
            None
        }
    }));

    Node::new()
        .test_id(base_id)
        .data_slot("tooltip")
        .with(with)
        .on_pointer(InteractionEvent::PointerMove, move |cx| {
            let trig_r = untrack(|| trigger_rect_sig.get()).map(layout_to_rect);
            let bub_r = untrack(|| bubble_rect_sig.get()).map(layout_to_rect);
            let sample = PointerSample::from_event(cx.event());
            if let Some(act) =
                delay_state.with_mut(|st| st.on_pointer_move(sample, trig_r, bub_r))
            {
                let _ = apply_action.try_call(act);
            }
        })
        .class(move || {
            merge_slot_and_class(resolve_tip().root, slot_root.clone(), class_copy.get())
        })
        .style(move || TypedStyle::new().merge_opt(nv_style.get().as_ref()))
        .child(
            Node::new()
                .node_ref(trigger_ref)
                .debug_id(trigger_id.clone())
                .test_id(trigger_id)
                .data_slot("tooltip-trigger")
                .aria(AriaProps::new().described_by(wrapper_desc))
                .with(InteractionProps::new().tab_index(move || {
                    ctx_wrapper_trigger.get().then_some(0i16)
                }))
                .class(move || resolve_tip().trigger.merge(slot_trigger.clone()))
                .on_pointer(InteractionEvent::PointerEnter, move |_| {
                    let act = delay_state.with_mut(|st| {
                        st.on_trigger_enter(monotonic_now_ms(), last_tooltip_close_ms())
                    });
                    let _ = apply_action.try_call(act);
                })
                .on_pointer(InteractionEvent::PointerLeave, move |cx| {
                    let trig_r = untrack(|| trigger_rect_sig.get()).map(layout_to_rect);
                    let bub_r = untrack(|| bubble_rect_sig.get()).map(layout_to_rect);
                    let sample = PointerSample::from_event(cx.event());
                    let act = delay_state
                        .with_mut(|st| st.on_trigger_leave_at(sample, trig_r, bub_r));
                    let _ = apply_action.try_call(act);
                })
                .on_focus(move |_| {
                    let act = delay_state.with_mut(|st| st.on_focus());
                    let _ = apply_action.try_call(act);
                })
                .on_blur(move |_| {
                    let act = delay_state.with_mut(|st| st.on_blur());
                    let _ = apply_action.try_call(act);
                })
                .on_key(InteractionEvent::KeyDown, move |cx| {
                    let ev = cx.event();
                    if ev.is_composing()
                        || ev.meta()
                        || ev.ctrl()
                        || ev.alt()
                        || !matches!(ev.key(), "Escape" | "Esc")
                    {
                        return;
                    }
                    if untrack(is_open) {
                        cx.stop_propagation();
                    }
                    let act = delay_state.with_mut(|st| st.on_escape());
                    let _ = apply_action.try_call(act);
                })
                .child(children),
        )
        .child(bubble_view)
}
