//! Accessible [`Tooltip`] component with `accessibilityRole="tooltip"`, `aria-describedby`
//! delivered onto the real focusable control via [`TooltipTriggerContext`], live pointer hover
//! (350ms delay, 0ms warm-group skip, 100ms hover-grace bridge over tooltip content) timed by
//! [`nativeview_timer`] on every target, keyboard focus/blur, `Escape` dismissal without moving focus,
//! and top-layer `popover="hint"` + `OverlayLayer::Tooltip` anchoring.

#[cfg(feature = "overlays")]
use nativeview_abi::{ColorRgba, InteractionEvent};
#[cfg(feature = "overlays")]
use nativeview_reactive::{
    create_effect, on_cleanup, provide_context, spawn, untrack, StoredValue, Task,
};
use nativeview_reactive::{try_use_context, Callback, LocalSignal, Signal};
#[cfg(feature = "overlays")]
use nativeview_tables::StylePatchExt;
use nativeview_style::TypedStyle;
#[cfg(feature = "overlays")]
use nativeview_tables::tables::{AriaRole, OverflowWrap, OverlayLayer, TextAlign};
use nativeview_tables::tables::PointerEvents;
#[cfg(feature = "overlays")]
use nativeview_view::{
    component, AnyView, AriaProps, ModifierList, Node, OptProp, OptTextProp, Prop, Show, Text,
    TextProp, View,
};

#[cfg(feature = "overlays")]
use crate::components::html_tables::OverlaySpec;
#[cfg(feature = "overlays")]
use crate::components::interactive::{monotonic_now_ms, use_instance_id, InteractionProps};
#[cfg(feature = "overlays")]
use crate::components::overlays::resolve_anchored_position;
#[cfg(feature = "overlays")]
use crate::components::tooltip_state::{
    last_tooltip_close_ms, record_tooltip_close_ms, TooltipDelayAction, TooltipDelayState,
    DEFAULT_OPEN_DELAY_MS, HOVER_GRACE_MS,
};
#[cfg(feature = "overlays")]
use crate::positioning::{Placement, PositionOptions, Rect, Size, Viewport};
#[cfg(feature = "overlays")]
use crate::surface::{SurfaceStyleExt, TypedSurfaceStyle, TypedTextStyle};
#[cfg(feature = "overlays")]
use crate::theme::{use_theme, Layer};

/// Reactive context provided by [`Tooltip`] to its wrapped interactive trigger control.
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
    pub described_by: LocalSignal<Option<String>>,
    pub wrapper_trigger: Signal<bool>,
    pub on_focus: Callback<()>,
    pub on_blur: Callback<()>,
}

impl TooltipTriggerContext {
    /// Notifies an enclosing [`Tooltip`] (if any) that its enabled trigger gained focus.
    #[inline]
    pub fn notify_focus(ctx: Option<Self>, disabled: bool) {
        if !disabled
            && let Some(tip) = ctx
        {
            let _ = tip.on_focus.try_call(());
        }
    }

    /// Notifies an enclosing [`Tooltip`] (if any) that its trigger lost focus.
    #[inline]
    pub fn notify_blur(ctx: Option<Self>) {
        if let Some(tip) = ctx {
            let _ = tip.on_blur.try_call(());
        }
    }
}

/// Reads an enclosing [`TooltipTriggerContext`] if rendered inside a [`Tooltip`].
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
    match (existing.filter(|s| !s.trim().is_empty()), tip_id) {
        (Some(base), Some(tip)) => {
            if base.split_ascii_whitespace().any(|tok| tok == tip) {
                Some(base)
            } else {
                Some(format!("{base} {tip}"))
            }
        }
        (Some(base), None) => Some(base),
        (None, Some(tip)) => Some(tip),
        (None, None) => None,
    }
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

/// Which element of a [`Tooltip`] is its keyboard-focusable trigger.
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
    let nv_style = nv_style.into_copy();
    let content_copy = content.into_copy();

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

    let apply_action = Callback::new(move |action: TooltipDelayAction| {
        if let Some(task) = pending.with_mut(|slot| slot.take()) {
            task.cancel();
        }
        let (delay_ms, opening) = match action {
            TooltipDelayAction::OpenNow => {
                let _ = set_open.try_call(true);
                return;
            }
            TooltipDelayAction::CloseNow => {
                let _ = set_open.try_call(false);
                return;
            }
            TooltipDelayAction::CancelTimers => return,
            TooltipDelayAction::ScheduleOpen(ms) => (ms, true),
            TooltipDelayAction::ScheduleClose(ms) => (ms, false),
        };
        let task = spawn(async move {
            nativeview_timer::sleep_ms(delay_ms).await;
            let _ = pending.try_write(|slot| {
                slot.take();
            });
            let fired = delay_state.try_write(|st| {
                if opening {
                    st.on_open_timer()
                } else {
                    st.on_close_timer()
                }
            });
            match fired {
                Ok(TooltipDelayAction::OpenNow) => {
                    let _ = set_open.try_call(true);
                }
                Ok(TooltipDelayAction::CloseNow) => {
                    let _ = set_open.try_call(false);
                }
                _ => {}
            }
        });
        pending.with_mut(|slot| *slot = task);
    });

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

    let bubble_id_show = bubble_id.clone();
    let trigger_id_show = trigger_id.clone();

    let bubble_view = Show::new(is_open, move || {
        let bubble_id_inner = bubble_id_show.clone();
        let trigger_id_inner = trigger_id_show.clone();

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
            .debug_id(bubble_id_inner.clone())
            .test_id(bubble_id_inner)
            .aria(AriaProps::new().role(AriaRole::Tooltip))
            .with(tip_mod)
            .style(move || {
                let theme = use_theme();
                let (_, computed) = compute_pos();
                let mut tip_style = TypedStyle::new()
                    .max_width_px(320.0)
                    .overflow_wrap(OverflowWrap::BreakWord)
                    .padding_xy(theme.spacing.sm, theme.spacing.xs)
                    .z_index(Layer::Tooltip.z())
                    .surface(TypedSurfaceStyle {
                        background: theme.text.primary,
                        border_width: 1.0,
                        border_color: if theme.is_high_contrast() {
                            theme.border.default
                        } else {
                            ColorRgba::TRANSPARENT
                        },
                        border_radius: theme.radius.sm,
                        opacity: 1.0,
                        box_shadow: theme.elevation.overlay,
                    });
                if let Some(pos) = computed {
                    if let Some(mw) = pos.max_width {
                        tip_style = tip_style.max_width_px(mw);
                    }
                    if let Some(mh) = pos.max_height {
                        tip_style = tip_style.max_height_px(mh);
                    }
                }
                tip_style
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
            .child(Text(move || content_copy.get()).style(move || {
                let theme = use_theme();
                TypedStyle::new()
                    .min_width_px(0.0)
                    .overflow_wrap(OverflowWrap::BreakWord)
                    .line_height_ratio(theme.typography.caption.line_height)
                    .text_style(TypedTextStyle {
                        color: theme.surface.base,
                        font_size: theme.typography.caption.size,
                        font_weight: 500,
                        text_align: TextAlign::Left,
                        opacity: 1.0,
                    })
            }))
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
        .with(with)
        .style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .flex_col()
                .gap(theme.spacing.xs)
                .merge_opt(nv_style.get().as_ref())
        })
        .child(
            Node::new()
                .debug_id(trigger_id.clone())
                .test_id(trigger_id)
                .aria(AriaProps::new().described_by(wrapper_desc))
                .with(InteractionProps::new().tab_index(move || {
                    ctx_wrapper_trigger.get().then_some(0i16)
                }))
                .style(move || {
                    let theme = use_theme();
                    let focus_border = theme.border.focus;
                    if ctx_wrapper_trigger.get() {
                        TypedStyle::new()
                            .radius(theme.radius.md)
                            .on_focus_visible_with(|p| p.border(2.0, focus_border))
                    } else {
                        TypedStyle::new().radius(theme.radius.md)
                    }
                })
                .on_pointer(InteractionEvent::PointerEnter, move |_| {
                    let act = delay_state.with_mut(|st| {
                        st.on_trigger_enter(monotonic_now_ms(), last_tooltip_close_ms())
                    });
                    let _ = apply_action.try_call(act);
                })
                .on_pointer(InteractionEvent::PointerLeave, move |_| {
                    let act = delay_state.with_mut(|st| st.on_trigger_leave());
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
                    if !matches!(cx.event().key(), "Escape" | "Esc") {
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
