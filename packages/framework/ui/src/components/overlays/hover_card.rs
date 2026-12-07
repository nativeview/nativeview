//! Accessible anchored [`HoverCard`] overlay wrapping an arbitrary trigger view and presenting a
//! rich interactive card on pointer hover (with open delay + hover-grace bridge over card content),
//! optional click toggle, keyboard focus, and `Escape` dismissal.

use nativeview_abi::InteractionEvent;
use nativeview_reactive::{
    create_effect, on_cleanup, spawn, untrack, Callback, Signal, StoredValue, Task,
};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, AriaTriState, Overflow, OverflowWrap, OverlayLayer};
use nativeview_view::{
    component, AnyView, AriaProps, ChildrenFn, ModifierList, Node, OptProp, OptTextProp, Prop,
    Show, View,
};

use crate::components::actions::is_activation_key;
use crate::components::html_tables::OverlaySpec;
use crate::components::interactive::{monotonic_now_ms, use_instance_id, InteractionProps};
use crate::components::overlays::{
    anchored_position_data, apply_anchored_viewport_bounds, resolve_anchored_position,
};
use crate::components::tooltip_state::{
    last_tooltip_close_ms, record_tooltip_close_ms, TooltipDelayAction, TooltipDelayState,
};
use crate::positioning::{Placement, PositionOptions, Rect, Size, Viewport};
use crate::surface::{SurfaceStyleExt, TypedSurfaceStyle};
use crate::theme::{use_theme, Layer};

/// Default hover open delay for [`HoverCard`] in milliseconds.
pub const HOVER_CARD_OPEN_DELAY_MS: u32 = 220;
/// Default hover-grace close delay for [`HoverCard`] in milliseconds so the pointer can travel
/// from the trigger onto interactive controls inside the card.
pub const HOVER_CARD_CLOSE_DELAY_MS: u32 = 160;

/// Anchored rich hover/click card (`OverlayLayer::Popover`) wrapping an arbitrary `trigger` view.
///
/// Unlike [`crate::Tooltip`] (plain text only, `role="tooltip"`), `HoverCard` hosts arbitrary
/// interactive `children` (links, actions, metadata previews) with hover-grace bridging and optional
/// click toggle (`open_on_click`).
///
/// Positioning is resolved automatically at runtime via `Overlay::anchor_id` (CSS Anchor
/// Positioning / JS fallback on Web; `LaidOutScene::compute_resolved_overlay` across Skia and all
/// native hosts, including inline [`crate::TextSpan`] anchors). Pass `anchor_id` to anchor to an
/// external node instead of the wrapped trigger; `anchor_rect` and `viewport` are purely optional
/// overrides for deterministic SSR/headless clamping.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn HoverCard(
    trigger: AnyView,
    #[prop(default)] open: OptProp<bool>,
    #[prop(optional, strip_option, into)] on_open_change: Option<Callback<bool>>,
    #[prop(default = HOVER_CARD_OPEN_DELAY_MS)] open_delay_ms: Prop<u32>,
    #[prop(default = HOVER_CARD_CLOSE_DELAY_MS)] close_delay_ms: Prop<u32>,
    #[prop(default = false)] open_on_click: Prop<bool>,
    #[prop(default = true)] close_on_escape: Prop<bool>,
    #[prop(default = false)] keep_mounted: bool,
    #[prop(default)] anchor_id: OptTextProp,
    #[prop(default)] placement: OptProp<Placement>,
    #[prop(default)] anchor_rect: OptProp<Rect>,
    #[prop(default)] overlay_size: OptProp<Size>,
    #[prop(default)] viewport: OptProp<Viewport>,
    #[prop(default)] position_options: OptProp<PositionOptions>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: ChildrenFn,
) -> impl View {
    let tid_str = untrack(|| test_id.get()).map(std::borrow::Cow::into_owned);
    let base_id = use_instance_id("nv-hover-card", tid_str.as_deref());
    let trigger_id = format!("{base_id}-trigger");
    let content_id = format!("{base_id}-content");

    let open_copy = open.into_copy();
    let open_delay_copy = open_delay_ms.into_copy();
    let close_delay_copy = close_delay_ms.into_copy();
    let open_on_click_copy = open_on_click.into_copy();
    let close_esc_copy = close_on_escape.into_copy();
    let anchor_id_copy = anchor_id.into_copy();
    let placement_copy = placement.into_copy();
    let anchor_rect = anchor_rect.into_copy();
    let overlay_size = overlay_size.into_copy();
    let viewport = viewport.into_copy();
    let position_options = position_options.into_copy();
    let nv_style = nv_style.into_copy();

    let delay_state = StoredValue::new(TooltipDelayState::new(
        untrack(|| open_delay_copy.get()),
        untrack(|| close_delay_copy.get()),
    ));
    let pending = StoredValue::new(Option::<Task>::None);
    on_cleanup(move || {
        if let Some(task) = pending.with_mut(|slot| slot.take()) {
            task.cancel();
        }
    });

    let internal_open = Signal::new(false);
    let is_open = move || open_copy.get().unwrap_or_else(|| internal_open.get());

    create_effect(move || {
        let open_now = is_open();
        let od = open_delay_copy.get();
        let cd = close_delay_copy.get();
        delay_state.with_mut(|st| {
            st.open_delay_ms = od;
            st.hover_grace_ms = cd;
            st.is_open = open_now;
        });
    });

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

    let trigger_id_panel = trigger_id.clone();
    let content_id_panel = content_id.clone();
    let card_view = Show::new(
        Prop::Derived(Box::new(move || keep_mounted || is_open())),
        move || {
            let tid_inner = trigger_id_panel.clone();
            let cid_inner = content_id_panel.clone();
            let children = children.clone();

            let compute_pos = move || {
                let theme = use_theme();
                let opts = position_options.get().unwrap_or_else(|| {
                    PositionOptions::new(placement_copy.get().unwrap_or(Placement::BottomStart))
                        .with_offset(8.0)
                });
                let est_scale = theme.text_scale.clamp(1.0, 2.5);
                let computed = resolve_anchored_position(
                    anchor_rect.get(),
                    overlay_size.get(),
                    viewport.get(),
                    Some(opts.clone()),
                    Size::new(280.0 * est_scale, 160.0 * est_scale),
                );
                (opts, computed)
            };

            let card_mod = crate::components::html_tables::html_popover_mod(move || {
                let open_now = is_open();
                let (opts, computed) = compute_pos();
                let data = anchored_position_data(opts.placement, computed);
                let effective_anchor = anchor_id_copy
                    .get()
                    .filter(|s| !s.is_empty())
                    .map(std::borrow::Cow::into_owned)
                    .unwrap_or_else(|| tid_inner.clone());
                (
                    open_now,
                    OverlaySpec::anchored(
                        OverlayLayer::Popover,
                        effective_anchor,
                        open_now,
                        opts,
                    )
                    .with_close_on_escape(close_esc_copy.get()),
                    data,
                )
            });

            Node::new()
                .debug_id(cid_inner.clone())
                .test_id(cid_inner)
                .with(card_mod)
                .aria(AriaProps::new().role(AriaRole::Dialog))
                .with(InteractionProps::new().focusable(true).tab_index(-1i16))
                .style(move || {
                    let theme = use_theme();
                    let (_, computed) = compute_pos();
                    let card_style = TypedStyle::new()
                        .flex_col()
                        .min_width_px(200.0)
                        .max_width_px(360.0)
                        .max_height_pct(85.0)
                        .overflow_y(Overflow::Auto)
                        .overflow_wrap(OverflowWrap::BreakWord)
                        .padding(theme.spacing.md)
                        .gap(theme.spacing.sm)
                        .z_index(Layer::Popover.z())
                        .surface(TypedSurfaceStyle {
                            background: theme.surface.overlay,
                            border_width: if theme.is_high_contrast() { 2.0 } else { 1.0 },
                            border_color: theme.border.default,
                            border_radius: theme.radius.md,
                            opacity: 1.0,
                            box_shadow: theme.elevation.overlay,
                        });
                    apply_anchored_viewport_bounds(card_style, computed)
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
                .child(children.call())
        },
    );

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
                .aria(
                    AriaProps::new()
                        .expanded(move || {
                            Some(if is_open() {
                                AriaTriState::True
                            } else {
                                AriaTriState::False
                            })
                        })
                        .controls(content_id),
                )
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
                .on_press(move |_| {
                    if untrack(|| open_on_click_copy.get()) {
                        let next = !untrack(is_open);
                        let act = if next {
                            delay_state.with_mut(|st| {
                                st.is_open = true;
                                TooltipDelayAction::OpenNow
                            })
                        } else {
                            delay_state.with_mut(|st| st.on_escape())
                        };
                        let _ = apply_action.try_call(act);
                    }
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
                    if matches!(cx.event().key(), "Escape" | "Esc") && untrack(|| close_esc_copy.get())
                    {
                        if untrack(is_open) {
                            cx.stop_propagation();
                        }
                        let act = delay_state.with_mut(|st| st.on_escape());
                        let _ = apply_action.try_call(act);
                    } else if untrack(|| open_on_click_copy.get()) && is_activation_key(cx.event())
                    {
                        cx.stop_propagation();
                        let next = !untrack(is_open);
                        let _ = set_open.try_call(next);
                    }
                })
                .child(trigger),
        )
        .child(card_view)
}
