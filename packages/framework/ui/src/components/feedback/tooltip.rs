//! Accessible [`Tooltip`] component with `accessibilityRole="tooltip"`, `aria-describedby`
//! delivered onto the real focusable control via [`TooltipTriggerContext`], live pointer hover
//! (350ms delay, 0ms warm-group skip, 100ms hover-grace bridge over tooltip content) timed by
//! [`nativeview_timer`] on every target, keyboard focus/blur, `Escape` dismissal without moving focus,
//! and top-layer `popover="hint"` + `OverlayLayer::Tooltip` anchoring.

use dioxus_core::{try_consume_context, EventHandler};
#[cfg(feature = "overlays")]
use dioxus_core::{provide_context, spawn, use_drop, use_hook, Callback, Task};
#[cfg(feature = "overlays")]
use dioxus_core_macro::Props;
#[cfg(feature = "overlays")]
use dioxus_signals::CopyValue;
#[cfg(feature = "overlays")]
use nativeview_abi::ColorRgba;
use nativeview_dioxus::prelude::*;
use nativeview_tables::tables::PointerEvents;
#[cfg(feature = "overlays")]
use nativeview_tables::tables::OverlayLayer;

#[cfg(feature = "overlays")]
use crate::components::html_tables::OverlaySpec;
#[cfg(feature = "overlays")]
use crate::components::interactive::{monotonic_now_ms, use_instance_id};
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
    pub described_by: Signal<Option<String>>,
    pub wrapper_trigger: Signal<bool>,
    pub on_focus: EventHandler<()>,
    pub on_blur: EventHandler<()>,
}

impl TooltipTriggerContext {
    /// Notifies an enclosing [`Tooltip`] (if any) that its enabled trigger gained focus.
    #[inline]
    pub fn notify_focus(ctx: Option<Self>, disabled: bool) {
        if !disabled && let Some(tip) = ctx {
            tip.on_focus.call(());
        }
    }

    /// Notifies an enclosing [`Tooltip`] (if any) that its trigger lost focus.
    #[inline]
    pub fn notify_blur(ctx: Option<Self>) {
        if let Some(tip) = ctx {
            tip.on_blur.call(());
        }
    }
}

/// Reads an enclosing [`TooltipTriggerContext`] if rendered inside a [`Tooltip`].
#[inline]
pub fn use_tooltip_trigger() -> Option<TooltipTriggerContext> {
    try_consume_context::<TooltipTriggerContext>()
}

/// Merges a control's own `aria-describedby` (e.g. `Input` error/helper IDs) with an enclosing
/// [`TooltipTriggerContext`]'s active bubble ID without dropping existing references.
pub fn merge_aria_describedby(
    existing: Option<String>,
    tip_ctx: Option<TooltipTriggerContext>,
) -> Option<String> {
    let tip_id = tip_ctx.and_then(|ctx| {
        if (ctx.wrapper_trigger)() {
            None
        } else {
            (ctx.described_by)()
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
    if disabled && tip_ctx.is_some_and(|ctx| (ctx.wrapper_trigger)()) {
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
pub fn Tooltip(
    content: String,
    #[props(default)] open: Option<bool>,
    #[props(default)] on_open_change: Option<EventHandler<bool>>,
    /// The focusable trigger: [`TooltipTrigger::Control`] (default) for an enabled control,
    /// [`TooltipTrigger::Wrapper`] for static content or a disabled control.
    #[props(default)]
    trigger: TooltipTrigger,
    /// Hover open delay in ms (`350ms` default; `0ms` while the warm group is active).
    #[props(default = DEFAULT_OPEN_DELAY_MS)]
    open_delay_ms: u32,
    /// Hover-grace delay in ms (`100ms` default) for pointer travel onto the tooltip text.
    #[props(default = HOVER_GRACE_MS)]
    hover_grace_ms: u32,
    #[props(default)] anchor_rect: Option<Rect>,
    #[props(default)] overlay_size: Option<Size>,
    #[props(default)] viewport: Option<Viewport>,
    #[props(default)] position_options: Option<PositionOptions>,
    #[props(default)] test_id: Option<String>,
    #[props(default)] nv_style: Option<TypedStyle>,
    children: Element,
) -> Element {
    let theme = use_theme();
    let base_id = use_instance_id("nv-tooltip", test_id.as_deref());
    let trigger_id = format!("{base_id}-trigger");
    let bubble_id = format!("{base_id}-bubble");

    let delay_state =
        use_hook(|| CopyValue::new(TooltipDelayState::new(open_delay_ms, hover_grace_ms)));
    let mut open_prop = use_hook(|| CopyValue::new(open));
    let mut on_open_change_prop = use_hook(|| CopyValue::new(on_open_change));
    let mut bubble_id_val = use_hook(|| CopyValue::new(bubble_id.clone()));
    open_prop.set(open);
    on_open_change_prop.set(on_open_change);
    if *bubble_id_val.peek() != bubble_id {
        bubble_id_val.set(bubble_id.clone());
    }
    {
        let mut st = delay_state.write_unchecked();
        st.open_delay_ms = open_delay_ms;
        st.hover_grace_ms = hover_grace_ms;
    }

    // At most one pending delay task (open delay or hover-grace close); replaced or cancelled by
    // every state-machine action and on unmount.
    let pending = use_hook(|| CopyValue::new(Option::<Task>::None));
    use_drop(move || {
        if let Some(task) = pending.write_unchecked().take() {
            task.cancel();
        }
    });

    let internal_open = use_signal(|| false);
    let mut ctx_described_by = use_signal(|| Option::<String>::None);
    let wrapper_trigger = trigger == TooltipTrigger::Wrapper;
    let mut ctx_wrapper_trigger = use_signal(|| wrapper_trigger);
    let is_open = match open {
        Some(v) => v,
        None => internal_open(),
    };
    {
        let mut st = delay_state.write_unchecked();
        st.is_open = is_open;
    }

    let next_desc = is_open.then(|| bubble_id.clone());
    if *ctx_described_by.peek() != next_desc {
        ctx_described_by.set(next_desc.clone());
    }
    if *ctx_wrapper_trigger.peek() != wrapper_trigger {
        ctx_wrapper_trigger.set(wrapper_trigger);
    }

    let set_open = move |next: bool| {
        let controlled = *open_prop.peek();
        let cur = controlled.unwrap_or_else(|| *internal_open.peek());
        if !next && cur {
            record_tooltip_close_ms(monotonic_now_ms());
        }
        if cur == next {
            return;
        }
        if controlled.is_none() {
            let mut sig = internal_open;
            sig.set(next);
            let mut desc_sig = ctx_described_by;
            desc_sig.set(next.then(|| bubble_id_val.peek().clone()));
        }
        if let Some(handler) = *on_open_change_prop.peek() {
            handler.call(next);
        }
    };

    let apply_action = move |action: TooltipDelayAction| {
        if let Some(task) = pending.write_unchecked().take() {
            task.cancel();
        }
        let (delay_ms, opening) = match action {
            TooltipDelayAction::OpenNow => return set_open(true),
            TooltipDelayAction::CloseNow => return set_open(false),
            TooltipDelayAction::CancelTimers => return,
            TooltipDelayAction::ScheduleOpen(ms) => (ms, true),
            TooltipDelayAction::ScheduleClose(ms) => (ms, false),
        };
        let task = spawn(async move {
            nativeview_timer::sleep_ms(delay_ms).await;
            pending.write_unchecked().take();
            let mut st = delay_state.write_unchecked();
            let fired = if opening { st.on_open_timer() } else { st.on_close_timer() };
            drop(st);
            match fired {
                TooltipDelayAction::OpenNow => set_open(true),
                TooltipDelayAction::CloseNow => set_open(false),
                _ => {}
            }
        });
        *pending.write_unchecked() = Some(task);
    };

    let _ = use_hook(|| {
        let on_child_focus = Callback::new(move |()| {
            let act = delay_state.write_unchecked().on_focus();
            apply_action(act);
        });
        let on_child_blur = Callback::new(move |()| {
            let act = delay_state.write_unchecked().on_blur();
            apply_action(act);
        });
        provide_context(TooltipTriggerContext {
            described_by: ctx_described_by,
            wrapper_trigger: ctx_wrapper_trigger,
            on_focus: on_child_focus,
            on_blur: on_child_blur,
        })
    });

    let default_tip_opts = position_options
        .unwrap_or_else(|| PositionOptions::new(Placement::Top).with_offset(6.0));
    let est_scale = theme.text_scale.clamp(1.0, 3.0);
    let computed = resolve_anchored_position(
        anchor_rect,
        overlay_size,
        viewport,
        Some(default_tip_opts.clone()),
        Size::new(160.0 * est_scale, 32.0 * est_scale),
    );

    let wrap_style = TypedStyle::new()
        .flex_col()
        .gap(theme.spacing.xs)
        .merge_opt(nv_style.as_ref());

    let focus_border = theme.border.focus;
    let trigger_style = if wrapper_trigger {
        TypedStyle::new()
            .radius(theme.radius.md)
            .on_focus_visible_with(|p| p.border(2.0, focus_border))
    } else {
        TypedStyle::new().radius(theme.radius.md)
    };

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

    let pos_placement = computed
        .map(|p| p.placement.to_string())
        .unwrap_or_else(|| default_tip_opts.placement.to_string());
    let pos_x = computed.map(|p| format!("{:.2}", p.x));
    let pos_y = computed.map(|p| format!("{:.2}", p.y));
    let pos_flipped = computed.map(|p| if p.flipped { "true" } else { "false" }.to_owned());
    let pos_shifted = computed.map(|p| if p.shifted { "true" } else { "false" }.to_owned());
    let pos_arrow_x = computed.and_then(|p| p.arrow_x).map(|v| format!("{v:.2}"));
    let pos_arrow_y = computed.and_then(|p| p.arrow_y).map(|v| format!("{v:.2}"));

    let tip_text_style = TypedStyle::new()
        .min_width_px(0.0)
        .overflow_wrap(OverflowWrap::BreakWord)
        .line_height_ratio(theme.typography.caption.line_height)
        .text_style(TypedTextStyle {
            color: theme.surface.base,
            font_size: theme.typography.caption.size,
            font_weight: 500,
            text_align: TextAlign::Left,
            opacity: 1.0,
        });

    let wrapper_tab_index = if wrapper_trigger { Some(0) } else { None };
    let wrapper_described_by = if wrapper_trigger { next_desc } else { None };

    rsx! {
        view {
            test_id: "{base_id}",
            nv_style: wrap_style,
            view {
                id: "{trigger_id}",
                test_id: "{trigger_id}",
                tab_index: wrapper_tab_index,
                aria_describedby: wrapper_described_by,
                nv_style: trigger_style,
                onpointerenter: move |_| {
                    let act = delay_state
                        .write_unchecked()
                        .on_trigger_enter(monotonic_now_ms(), last_tooltip_close_ms());
                    apply_action(act);
                },
                onpointerleave: move |_| {
                    let act = delay_state.write_unchecked().on_trigger_leave();
                    apply_action(act);
                },
                onfocus: move |_| {
                    let act = delay_state.write_unchecked().on_focus();
                    apply_action(act);
                },
                onblur: move |_| {
                    let act = delay_state.write_unchecked().on_blur();
                    apply_action(act);
                },
                // Widget-internal key policy (WAI-ARIA tooltip pattern): focus stays on the
                // trigger, so `Escape` there dismisses the tooltip and is consumed — including a
                // tooltip opened earlier in the same host batch, which the laid-out scene the
                // runtime close request resolves against does not show yet. An `Escape` anywhere
                // else reaches the bubble's `onclose` through the runtime close request.
                onkeydown: move |ev: KeyEvent| {
                    let data = ev.data();
                    if !matches!(data.key.as_str(), "Escape" | "Esc") {
                        return;
                    }
                    // A visible tooltip consumes Escape; a pending (not yet shown) one is only
                    // cancelled so the key still reaches an enclosing dialog.
                    if open.unwrap_or_else(|| *internal_open.peek()) {
                        ev.stop_propagation();
                    }
                    let act = delay_state.write_unchecked().on_escape();
                    apply_action(act);
                },
                {children}
            }
            if is_open {
                {
                    let mut tip_data = vec![("placement".to_owned(), pos_placement)];
                    if let Some(ref x) = pos_x { tip_data.push(("x".to_owned(), x.clone())); }
                    if let Some(ref y) = pos_y { tip_data.push(("y".to_owned(), y.clone())); }
                    if let Some(ref f) = pos_flipped { tip_data.push(("flipped".to_owned(), f.clone())); }
                    if let Some(ref s) = pos_shifted { tip_data.push(("shifted".to_owned(), s.clone())); }
                    if let Some(ref ax) = pos_arrow_x { tip_data.push(("arrow-x".to_owned(), ax.clone())); }
                    if let Some(ref ay) = pos_arrow_y { tip_data.push(("arrow-y".to_owned(), ay.clone())); }
                    let tip_table = crate::components::html_tables::html_popover_table(
                        true,
                        OverlaySpec::anchored(
                            OverlayLayer::Tooltip,
                            trigger_id.clone(),
                            true,
                            default_tip_opts,
                        ),
                        tip_data,
                    );
                    rsx! {
                        view {
                            id: "{bubble_id}",
                            test_id: "{bubble_id}",
                            accessibility_role: "tooltip",
                            nv_table: tip_table,
                            nv_style: tip_style,
                            onpointerenter: move |_| {
                                let act = delay_state.write_unchecked().on_bubble_enter();
                                apply_action(act);
                            },
                            onpointerleave: move |_| {
                                let act = delay_state.write_unchecked().on_bubble_leave();
                                apply_action(act);
                            },
                            onclose: move |_: CustomEvent| {
                                let act = delay_state.write_unchecked().on_escape();
                                apply_action(act);
                            },
                            text {
                                nv_style: tip_text_style,
                                "{content}"
                            }
                        }
                    }
                }
            }
        }
    }
}
