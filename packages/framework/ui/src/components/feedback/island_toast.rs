//! Cutout-anchored spring-morphing [`IslandToastViewport`] composed directly over
//! [`nativeview_primitives::toast`] and [`nativeview_primitives::toast::island`] (zero duplicate
//! toast silos).
//!
//! - **Dynamic Island**: anchors directly to the exact hardware pill rect, matches its bounds and corner radius,
//!   springs open into a compact pill or expanded toast card with content clear of the camera
//!   sensors, and springs back into the pill on dismiss or timeout.
//! - **Top Notch (iPhone / MacBook Pro)**: emerges from the notch and drops cleanly below the
//!   camera lip without colliding with hardware.
//! - **Android Punch-Hole / Waterfall / No Cutout**: floats cleanly at top-center while respecting
//!   safe-area insets and avoiding all hardware cutout bounding rects, with optional Liquid Glass
//!   (`ToastSurface::Glass` or `ChromeMaterial::Glass`).
//! - **Interactions & a11y**: swipe-up & tap-to-dismiss with spring velocity, hover/press/focus
//!   auto-dismiss pause, smooth mid-flight spring retargeting, `prefers-reduced-motion` in-place
//!   cross-fade, and WAI-ARIA `role="status"`/`aria-live="polite"` vs `role="alert"`/`"assertive"`.

use std::borrow::Cow;

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_interop::traits::{use_trait, ContainerSize, HostToolkit, ReducedMotion};
use nativeview_primitives::toast as prim_toast;
use nativeview_primitives::toast::island::{
    resolve_island_geometry, IslandToastAnchor, IslandToastGeometry, IslandToastPhase,
    IslandToastPhysics, SWIPE_DISMISS_DISTANCE_PT, SWIPE_DISMISS_VELOCITY_PT_S,
};
use nativeview_reactive::{
    create_effect, on_cleanup, untrack, LocalSignal, StoredValue, Task,
};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::tables::{Accessibility, AriaLive, AriaRole, CursorKind, Overflow, Position, Visual};
use nativeview_view::{
    component, table_effect, AnyView, ModifierList, Node, OptProp, OptTextProp, Prop, Show, Text,
    View,
};

use super::toast::{use_toast, ToastItem, ToastSurface, ToastVariant};
use crate::components::layout::safe_area::{use_display_cutout, use_window_safe_area_insets};
use crate::components::pan::{PanEvent, PanNodeExt, PanPhase};
use crate::theme::{use_theme, Layer};

/// Resolves target `(width, height)` for an Island Toast item before cutout anchoring.
#[inline]
fn target_toast_size(item: &ToastItem) -> (f32, f32) {
    let has_desc = item.description.as_ref().is_some_and(|d| !d.is_empty());
    let has_action = item.meta.action.is_some();
    let width = if has_desc && has_action {
        360.0
    } else if has_desc || has_action {
        344.0
    } else {
        let approx = 108.0 + (item.title.chars().count() as f32) * 7.2;
        approx.clamp(228.0, 340.0)
    };
    let height = if has_desc && has_action {
        82.0
    } else if has_desc {
        74.0
    } else {
        52.0
    };
    (width, height)
}

#[inline]
fn severity_dot_color(variant: ToastVariant, theme: crate::theme::Theme) -> ColorRgba {
    match variant {
        ToastVariant::Info => theme.status.info.solid,
        ToastVariant::Success => theme.status.success.solid,
        ToastVariant::Warning => theme.status.warning.solid,
        ToastVariant::Danger => theme.status.danger.solid,
    }
}

/// Cutout-anchored spring-morphing toast viewport sharing [`crate::ToastProvider`]'s queue.
#[component]
pub fn IslandToastViewport(
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] surface: Prop<ToastSurface>,
    #[prop(default = true)] tap_to_dismiss: Prop<bool>,
    #[prop(default)] viewport_width: OptProp<f32>,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
) -> impl View {
    let ctrl = use_toast();
    let surface_copy = surface.into_copy();
    let tap_dismiss_copy = tap_to_dismiss.into_copy();
    let vp_override_copy = viewport_width.into_copy();
    let class_copy = class.into_copy();
    let nv_style_copy = nv_style.into_copy();

    let base_id = untrack(|| test_id.get())
        .map(Cow::into_owned)
        .unwrap_or_else(|| "nv-island-toast-viewport".to_owned());

    let physics = LocalSignal::new(IslandToastPhysics::new());
    let display_item = LocalSignal::new(Option::<ToastItem>::None);
    let queue_extra = LocalSignal::new(0usize);
    let anim_task = StoredValue::new(Option::<Task>::None);

    let resolve_geom = move |item: Option<&ToastItem>| -> IslandToastGeometry {
        let cutout = use_display_cutout();
        let safe = use_window_safe_area_insets();
        let container_w = use_trait::<ContainerSize>().width;
        let vw = vp_override_copy
            .get()
            .filter(|v| v.is_finite() && *v > 0.0)
            .unwrap_or(if container_w > 0.0 { container_w } else { 393.0 });
        let (w, h) = item.map_or((336.0, 56.0), target_toast_size);
        resolve_island_geometry(cutout, safe, vw, w, h)
    };

    on_cleanup(move || {
        if let Some(t) = anim_task.try_write(Option::take).ok().flatten() {
            t.cancel();
        }
    });

    let ensure_anim_loop = move || {
        if untrack(|| use_trait::<HostToolkit>() == HostToolkit::Headless) {
            return;
        }
        if anim_task.try_with(|t| t.is_some()).unwrap_or(false) {
            return;
        }
        let task = nativeview_reactive::spawn(async move {
            let mut last_ms = nativeview_timer::now_ms();
            loop {
                nativeview_timer::sleep_ms(16).await;
                let now = nativeview_timer::now_ms();
                let dt_s = ((now - last_ms) / 1000.0).clamp(0.001, 0.1) as f32;
                last_ms = now;
                let mut more = false;
                if physics.try_write(|p| more = p.step(dt_s)).is_err() {
                    break;
                }
                if !more {
                    if physics.try_with(|p| !p.is_mounted()).unwrap_or(false) {
                        let _ = display_item.try_write(|slot| *slot = None);
                    }
                    break;
                }
            }
            let _ = anim_task.try_write(|slot| slot.take());
        });
        let _ = anim_task.try_write(|slot| *slot = task);
    };

    // Synchronize active toast + cutout + reduced motion into the spring physics state machine.
    create_effect(move || {
        let items = ctrl.items();
        let reduced = use_trait::<ReducedMotion>();
        let is_live = use_trait::<HostToolkit>() != HostToolkit::Headless;
        let active = items.last().cloned();
        let geom = resolve_geom(active.as_ref());
        queue_extra.set(items.len().saturating_sub(1));

        physics.with_mut(|p| {
            p.set_reduced_motion(reduced);
            if let Some(ref item) = active {
                let id_changed = p.active_id() != Some(item.id);
                if id_changed || matches!(p.phase(), IslandToastPhase::Hidden | IslandToastPhase::Collapsing) {
                    p.present(item.id, geom, is_live);
                } else {
                    p.sync_geometry(geom);
                }
            } else if p.is_mounted() && p.phase() != IslandToastPhase::Collapsing {
                p.dismiss(0.0, is_live);
            }
        });

        if active.is_some() {
            display_item.set(active);
        } else if !is_live {
            display_item.set(None);
        }
        if is_live && physics.with_untracked(IslandToastPhysics::is_animating) {
            ensure_anim_loop();
        }
    });

    let is_mounted = Prop::Derived(Box::new(move || {
        physics.with(IslandToastPhysics::is_mounted) || !ctrl.is_empty()
    }));

    Show::new(is_mounted, move || {
        let vp_id = base_id.clone();
        let shell_tid = format!("{base_id}-shell");
        let title_tid = format!("{base_id}-title");
        let desc_tid = format!("{base_id}-description");
        let action_tid = format!("{base_id}-action");
        let dismiss_tid = format!("{base_id}-dismiss");

        let effective_glass = move || {
            let item_surface = display_item
                .with(|d| d.as_ref().map(|it| it.meta.surface))
                .unwrap_or(ToastSurface::Auto);
            let override_surface = surface_copy.get();
            let chosen = match item_surface {
                ToastSurface::Auto => override_surface,
                explicit => explicit,
            };
            let anchor = physics.with(|p| p.frame().anchor);
            match chosen {
                ToastSurface::Glass => true,
                ToastSurface::Opaque => false,
                ToastSurface::Auto => {
                    // Engulfing a physical black Dynamic Island pill defaults to obsidian opaque
                    // unless the app explicitly asks for Glass; floating capsules honor ChromeMaterial.
                    anchor != IslandToastAnchor::DynamicIsland && use_theme().prefers_glass_chrome()
                }
            }
        };

        let visual_mod = table_effect(
            Prop::Derived(Box::new(move || physics.with(IslandToastPhysics::frame))),
            |tx, node, frame: &nativeview_primitives::toast::IslandToastFrame| {
                tx.set(node, Visual::OPACITY, frame.opacity);
                tx.edit::<Visual>(node).border_radius(frame.corner_radius);
            },
        );

        let aria_live_mod = table_effect(
            Prop::Derived(Box::new(move || {
                display_item
                    .with(|d| d.as_ref().map(|it| it.priority))
                    .unwrap_or(prim_toast::ToastPriority::Polite)
            })),
            |tx, node, &prio: &prim_toast::ToastPriority| {
                let (role, live) = match prio {
                    prim_toast::ToastPriority::Polite => (AriaRole::Status, AriaLive::Polite),
                    prim_toast::ToastPriority::Assertive => (AriaRole::Alert, AriaLive::Assertive),
                };
                tx.edit::<Accessibility>(node).role(Some(role)).live(Some(live));
            },
        );

        let mut shell_mods = ModifierList::new();
        shell_mods.push(visual_mod);
        shell_mods.push(aria_live_mod);
        #[cfg(feature = "glass")]
        shell_mods.push(nativeview_glass::glass_modifier(move || {
            effective_glass().then(|| {
                let r = physics.with(|p| p.frame().corner_radius);
                nativeview_glass::GlassSpec::regular()
                    .continuous_corners(true)
                    .corner_radius(r)
            })
        }));

        let shell_style = move || {
            let frame = physics.with(IslandToastPhysics::frame);
            let theme = use_theme();
            let glass = effective_glass();
            let is_obsidian =
                !glass && matches!(frame.anchor, IslandToastAnchor::DynamicIsland | IslandToastAnchor::TopNotch);
            let (bg, border) = if glass {
                let ov = theme.surface.overlay;
                (
                    ColorRgba::rgba(ov.r, ov.g, ov.b, 222),
                    ColorRgba::rgba(255, 255, 255, 86),
                )
            } else if is_obsidian {
                (ColorRgba::rgba(8, 8, 12, 255), ColorRgba::rgba(255, 255, 255, 34))
            } else {
                (theme.surface.overlay, theme.border.default)
            };

            TypedStyle::new()
                .position(Position::Fixed)
                .inset_left_px(frame.x)
                .inset_top_px(frame.y)
                .width_px(frame.width)
                .min_height_px(frame.height)
                .border_radius(frame.corner_radius)
                .bg(bg)
                .border(1.0, border)
                .overflow(Overflow::Hidden)
                .flex_col()
                .justify_content(FlexJustify::Center)
                .padding_top(if frame.content_top_inset > 0.0 {
                    frame.content_top_inset
                } else {
                    8.0
                })
                .padding_left(14.0)
                .padding_right(12.0)
                .padding_bottom(if frame.content_top_inset > 0.0 { 10.0 } else { 8.0 })
                .cursor(CursorKind::Pointer)
                .z_index(Layer::Toast.z())
                .merge_opt(nv_style_copy.get().as_ref())
        };

        let on_pan = move |ev: PanEvent| {
            let now_ms = nativeview_timer::now_ms().max(0.0) as u64;
            match ev.phase {
                PanPhase::Start => {
                    ctrl.set_paused(true);
                    physics.with_mut(|p| p.begin_drag(ev.y, now_ms));
                }
                PanPhase::Move => {
                    physics.with_mut(|p| p.update_drag(ev.total_dy, ev.y, now_ms));
                }
                PanPhase::End => {
                    ctrl.set_paused(false);
                    let dismissed = physics.with_mut(|p| {
                        let by_pan = ev.total_dy <= -SWIPE_DISMISS_DISTANCE_PT
                            || ev.vy <= -SWIPE_DISMISS_VELOCITY_PT_S;
                        if by_pan {
                            p.dismiss(ev.vy, true);
                            true
                        } else {
                            p.end_drag()
                        }
                    });
                    if dismissed {
                        if let Some(id) = display_item.with_untracked(|d| d.as_ref().map(|it| it.id)) {
                            let _ = ctrl.dismiss(id);
                        }
                    }
                    ensure_anim_loop();
                }
                PanPhase::Cancel => {
                    ctrl.set_paused(false);
                    physics.with_mut(|p| {
                        let _ = p.end_drag();
                    });
                    ensure_anim_loop();
                }
            }
        };

        let content_opacity_mod = table_effect(
            Prop::Derived(Box::new(move || physics.with(|p| p.frame().content_opacity))),
            |tx, node, &op| {
                tx.set(node, Visual::OPACITY, op);
            },
        );

        let text_fg = move || {
            let frame = physics.with(IslandToastPhysics::frame);
            let is_obsidian = !effective_glass()
                && matches!(frame.anchor, IslandToastAnchor::DynamicIsland | IslandToastAnchor::TopNotch);
            if is_obsidian {
                ColorRgba::rgba(250, 250, 252, 255)
            } else {
                use_theme().text.primary
            }
        };
        let muted_fg = move || {
            let frame = physics.with(IslandToastPhysics::frame);
            let is_obsidian = !effective_glass()
                && matches!(frame.anchor, IslandToastAnchor::DynamicIsland | IslandToastAnchor::TopNotch);
            if is_obsidian {
                ColorRgba::rgba(196, 198, 210, 235)
            } else {
                use_theme().text.secondary
            }
        };

        let dot = Node::new()
            .data_slot("island-toast-dot")
            .style(move || {
                let variant = display_item
                    .with(|d| d.as_ref().map(|it| it.meta.variant))
                    .unwrap_or(ToastVariant::Info);
                TypedStyle::new()
                    .width_px(9.0)
                    .min_height_px(9.0)
                    .border_radius(4.5)
                    .flex_shrink(0.0)
                    .bg(severity_dot_color(variant, use_theme()))
            });

        let text_col = Node::new()
            .data_slot("island-toast-body")
            .style(TypedStyle::new().flex_col().flex_grow(1.0).flex_shrink(1.0).min_width_px(0.0).gap(2.0))
            .child(
                Text(move || {
                    display_item
                        .with(|d| d.as_ref().map(|it| it.title.clone()))
                        .unwrap_or_default()
                })
                .test_id(title_tid)
                .data_slot("island-toast-title")
                .style(move || {
                    TypedStyle::new()
                        .font_size(13.0)
                        .font_weight(600)
                        .text_color(text_fg())
                }),
            )
            .child(Show::new(
                move || display_item.with(|d| d.as_ref().and_then(|it| it.description.as_ref()).is_some_and(|s| !s.is_empty())),
                move || {
                    Text(move || {
                        display_item
                            .with(|d| d.as_ref().and_then(|it| it.description.clone()))
                            .unwrap_or_default()
                    })
                    .test_id(desc_tid.clone())
                    .data_slot("island-toast-description")
                    .style(move || {
                        TypedStyle::new()
                            .font_size(11.5)
                            .text_color(muted_fg())
                    })
                },
            ));

        let queue_badge = Show::new(
            move || queue_extra.get() > 0,
            move || {
                Node::new()
                    .data_slot("island-toast-queue-badge")
                    .style(TypedStyle::new()
                        .padding_left(6.0)
                        .padding_right(6.0)
                        .padding_top(2.0)
                        .padding_bottom(2.0)
                        .border_radius(999.0)
                        .flex_shrink(0.0)
                        .bg(ColorRgba::rgba(255, 255, 255, 28)))
                    .child(
                        Text(move || format!("+{}", queue_extra.get()))
                            .style(move || TypedStyle::new().font_size(10.5).font_weight(600).text_color(text_fg())),
                    )
            },
        );

        let action_btn = Show::new(
            move || display_item.with(|d| d.as_ref().is_some_and(|it| it.meta.action.is_some())),
            move || {
                let tid = action_tid.clone();
                Node::new()
                    .test_id(tid)
                    .data_slot("island-toast-action")
                    .style(move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .padding_left(10.0)
                            .padding_right(10.0)
                            .padding_top(5.0)
                            .padding_bottom(5.0)
                            .border_radius(999.0)
                            .flex_shrink(0.0)
                            .cursor(CursorKind::Pointer)
                            .bg(theme.status.accent.solid)
                    })
                    .on_press(move |cx| {
                        cx.stop_propagation();
                        let act = display_item.with_untracked(|d| {
                            d.as_ref().and_then(|it| {
                                it.meta.action.as_ref().map(|a| (it.id, a.on_action, a.dismiss_on_press))
                            })
                        });
                        if let Some((id, cb, dismiss_on_press)) = act {
                            let _ = cb.try_call(());
                            if dismiss_on_press {
                                let _ = ctrl.dismiss(id);
                            }
                        }
                    })
                    .child(
                        Text(move || {
                            display_item
                                .with(|d| {
                                    d.as_ref()
                                        .and_then(|it| it.meta.action.as_ref().map(|a| a.label.clone()))
                                })
                                .unwrap_or_default()
                        })
                        .style(move || {
                            TypedStyle::new()
                                .font_size(11.5)
                                .font_weight(600)
                                .text_color(use_theme().status.accent.on_solid)
                        }),
                    )
            },
        );

        let dismiss_btn = Node::new()
            .test_id(dismiss_tid)
            .data_slot("island-toast-dismiss")
            .style(move || {
                let theme = use_theme();
                let dim = theme.scaled_control_px(22.0);
                TypedStyle::new()
                    .min_width_px(dim)
                    .min_height_px(dim)
                    .border_radius(theme.radius.full)
                    .flex_shrink(0.0)
                    .align_items(FlexAlign::Center)
                    .justify_content(FlexJustify::Center)
                    .cursor(CursorKind::Pointer)
                    .bg(ColorRgba::rgba(140, 144, 160, 42))
            })
            .on_press(move |cx| {
                cx.stop_propagation();
                if let Some(id) = display_item.with_untracked(|d| d.as_ref().map(|it| it.id)) {
                    let _ = ctrl.dismiss(id);
                }
            })
            .child(Text("×").style(move || TypedStyle::new().font_size(13.0).font_weight(700).text_color(text_fg())));

        let inner_row = Node::new()
            .data_slot("island-toast-row")
            .with(content_opacity_mod)
            .style(
                TypedStyle::new()
                    .flex_row()
                    .align_items(FlexAlign::Center)
                    .gap(10.0)
                    .width_pct(100.0)
                    .min_width_px(0.0),
            )
            .child(dot)
            .child(text_col)
            .child(queue_badge)
            .child(action_btn)
            .child(dismiss_btn);

        let active_priority = untrack(|| {
            display_item
                .with(|d| d.as_ref().map(|it| it.priority))
                .unwrap_or(prim_toast::ToastPriority::Polite)
        });

        let live_root = prim_toast::Root::builder()
            .priority(active_priority)
            .test_id(shell_tid)
            .class(Prop::Derived(Box::new(move || class_copy.get())))
            .nv_style(OptProp::Derived(Box::new(move || Some(shell_style()))))
            .with(shell_mods)
            .children(AnyView::new(
                Node::new()
                    .style(TypedStyle::new().width_pct(100.0).flex_col())
                    .on_pan(on_pan)
                    .on_press(move |_| {
                        if untrack(|| tap_dismiss_copy.get())
                            && let Some(id) = display_item.with_untracked(|d| d.as_ref().map(|it| it.id))
                        {
                            let _ = ctrl.dismiss(id);
                        }
                    })
                    .child(inner_row),
            ))
            .build();

        prim_toast::Viewport::builder()
            .open(true)
            .test_id(vp_id)
            .accessibility_label("Notifications")
            .on_pause_change(move |paused| ctrl.set_paused(paused))
            .nv_style(OptProp::Static(Some(
                TypedStyle::new()
                    .position(Position::Fixed)
                    .inset_top_px(0.0)
                    .inset_left_px(0.0)
                    .z_index(Layer::Toast.z()),
            )))
            .children(AnyView::new(live_root))
            .build()
    })
}
