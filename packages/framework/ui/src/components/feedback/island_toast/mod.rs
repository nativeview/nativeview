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

pub mod parts;

use std::borrow::Cow;

use nativeview_abi::FlexJustify;
use nativeview_interop::traits::{ContainerSize, HostToolkit, ReducedMotion, use_trait};
use nativeview_primitives::toast as prim_toast;
use nativeview_primitives::toast::island::{
    IslandToastAnchor, IslandToastGeometry, IslandToastPhase, IslandToastPhysics,
    resolve_island_geometry,
};
use nativeview_reactive::{LocalSignal, StoredValue, Task, batch, create_effect, on_cleanup, untrack};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::tables::{CursorKind, Overflow, Position, Visual};
use nativeview_view::{
    AnyView, ModifierList, Node, OptProp, OptTextProp, Prop, Show, View, component, table_effect,
};

use crate::components::layout::safe_area::{use_display_cutout, use_window_safe_area_insets};
use nativeview_primitives::pan::{PanEvent, PanNodeExt, PanPhase};
use crate::components::toast::{ToastItem, ToastSurface, use_toast};
use crate::theme::{Layer, Theme, use_theme};

use parts::{IslandRowIds, build_island_inner_row, is_obsidian_anchor, target_toast_size};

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
    let (surface_copy, tap_dismiss_copy, vp_override_copy, class_copy, nv_style_copy) = (
        surface.into_copy(),
        tap_to_dismiss.into_copy(),
        viewport_width.into_copy(),
        class.into_copy(),
        nv_style.into_copy(),
    );

    let base_id = untrack(|| test_id.get())
        .map(Cow::into_owned)
        .unwrap_or_else(|| "nv-island-toast-viewport".to_owned());

    let physics = LocalSignal::new(IslandToastPhysics::new());
    let display_item = LocalSignal::new(Option::<ToastItem>::None);
    let queue_extra = LocalSignal::new(0usize);
    let anim_task = StoredValue::new(Option::<Task>::None);

    let resolve_geom = move |item: Option<&ToastItem>| -> IslandToastGeometry {
        let (cutout, safe, container_w) = (
            use_display_cutout(),
            use_window_safe_area_insets(),
            use_trait::<ContainerSize>().width,
        );
        let vw = vp_override_copy
            .get()
            .filter(|v| v.is_finite() && *v > 0.0)
            .unwrap_or(if container_w > 0.0 { container_w } else { 393.0 });
        let (w, h) = item.map_or((336.0, 56.0), target_toast_size);
        resolve_island_geometry(cutout, safe, vw, w, h)
    };

    on_cleanup(move || {
        // `on_pause_change` belongs to this scope and is no longer called once the scope goes.
        ctrl.set_paused(false);
        if let Some(t) = anim_task.try_write(Option::take).ok().flatten() {
            t.cancel();
        }
    });

    let ensure_anim_loop = move || {
        if untrack(|| use_trait::<HostToolkit>() == HostToolkit::Headless)
            || !physics
                .try_with_untracked(IslandToastPhysics::is_animating)
                .unwrap_or(false)
            || anim_task.try_with(|t| t.is_some()).unwrap_or(false)
        {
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
                if id_changed
                    || matches!(
                        p.phase(),
                        IslandToastPhase::Hidden | IslandToastPhase::Collapsing
                    )
                {
                    p.present(item.id, geom, is_live);
                } else {
                    p.sync_geometry(geom);
                }
            } else if p.is_mounted() && (!is_live || p.phase() != IslandToastPhase::Collapsing) {
                p.dismiss(0.0, is_live);
            }
        });

        if active.is_some() {
            display_item.set(active);
        } else if !is_live || !physics.with_untracked(IslandToastPhysics::is_mounted) {
            display_item.set(None);
        }
        if is_live && physics.with_untracked(IslandToastPhysics::is_animating) {
            ensure_anim_loop();
        } else if let Some(t) = anim_task.try_write(Option::take).ok().flatten() {
            t.cancel();
        }
    });

    let is_mounted = Prop::Derived(Box::new(move || {
        physics.with(IslandToastPhysics::is_mounted) || !ctrl.is_empty()
    }));

    Show::new(is_mounted, move || {
        let (vp_id, shell_tid) = (base_id.clone(), format!("{base_id}-shell"));
        let row_ids = IslandRowIds {
            title: format!("{base_id}-title"),
            desc: format!("{base_id}-description"),
            action: format!("{base_id}-action"),
            cancel: format!("{base_id}-cancel"),
            dismiss: format!("{base_id}-dismiss"),
        };

        let effective_glass = move || {
            let item_surface = display_item
                .with(|d| d.as_ref().map(|it| it.meta.surface))
                .unwrap_or(ToastSurface::Auto);
            let chosen = match item_surface {
                ToastSurface::Auto => surface_copy.get(),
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

        let mut shell_mods = ModifierList::new();
        shell_mods.push(visual_mod);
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
            let is_obsidian = is_obsidian_anchor(frame.anchor, glass);
            let (bg, border) = if glass {
                (
                    theme.surface.overlay.with_alpha(222),
                    theme.border.strong.with_alpha(86),
                )
            } else if is_obsidian {
                (Theme::DARK.surface.canvas, Theme::DARK.border.subtle)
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
                .padding_bottom(if frame.content_top_inset > 0.0 {
                    10.0
                } else {
                    8.0
                })
                .cursor(CursorKind::Pointer)
                .z_index(Layer::Toast.z())
                .merge_opt(nv_style_copy.get().as_ref())
        };

        let drag_target = StoredValue::new(Option::<(u64, u64)>::None);
        let release_drag_pause = move || -> Option<(u64, u64)> {
            let started = drag_target.try_write(Option::take).ok().flatten();
            if let Some((id, rev)) = started {
                ctrl.end_drag_pause(id, rev);
            }
            started
        };
        on_cleanup(move || {
            let _ = release_drag_pause();
        });
        let on_pan = move |ev: PanEvent| {
            let now_ms = nativeview_timer::now_ms().max(0.0) as u64;
            let cur_target =
                display_item.with_untracked(|d| d.as_ref().map(|it| (it.id, it.revision)));
            let is_live = untrack(|| use_trait::<HostToolkit>() != HostToolkit::Headless);
            let abort_drag = || {
                let _ = release_drag_pause();
                physics.with_mut(|p| p.cancel_drag(is_live));
                ensure_anim_loop();
            };
            match ev.phase {
                PanPhase::Start => {
                    let _ = release_drag_pause();
                    drag_target.set(cur_target);
                    if let Some((id, rev)) = cur_target {
                        ctrl.begin_drag_pause(id, rev);
                    }
                    physics.with_mut(|p| p.begin_drag(ev.y, now_ms));
                }
                PanPhase::Move => {
                    if drag_target.get() != cur_target {
                        abort_drag();
                        return;
                    }
                    physics.with_mut(|p| p.update_drag(ev.total_dy, ev.y, now_ms));
                }
                PanPhase::End => {
                    let started = release_drag_pause();
                    let Some((id, rev)) = started.filter(|s| Some(*s) == cur_target) else {
                        physics.with_mut(|p| p.cancel_drag(is_live));
                        ensure_anim_loop();
                        return;
                    };
                    let wants_dismiss =
                        physics.with_untracked(|p| p.would_dismiss_drag(ev.total_dy, ev.vy));
                    batch(|| {
                        if wants_dismiss {
                            let _ = ctrl.dismiss_if_revision(id, rev);
                        }
                        let next_active = untrack(|| ctrl.items().last().cloned());
                        let should_collapse = wants_dismiss && next_active.is_none();
                        let dismissed = physics.with_mut(|p| {
                            p.finish_drag_with_velocity(
                                ev.total_dy,
                                ev.vy,
                                is_live,
                                should_collapse,
                            )
                        });
                        if wants_dismiss {
                            if let Some(active) = next_active {
                                let geom = untrack(|| resolve_geom(Some(&active)));
                                physics.with_mut(|p| {
                                    if p.active_id() == Some(active.id) {
                                        p.sync_geometry(geom);
                                    } else {
                                        p.present(active.id, geom, is_live);
                                    }
                                });
                                display_item.set(Some(active));
                            } else if dismissed
                                && (!is_live
                                    || !physics.with_untracked(IslandToastPhysics::is_mounted))
                            {
                                display_item.set(None);
                            }
                        }
                    });
                    ensure_anim_loop();
                }
                PanPhase::Cancel => abort_drag(),
            }
        };

        let content_opacity_mod = table_effect(
            Prop::Derived(Box::new(move || {
                physics.with(|p| p.frame().content_opacity)
            })),
            |tx, node, &op| {
                tx.set(node, Visual::OPACITY, op);
            },
        );

        let fg_color = move |muted: bool| {
            let anchor = physics.with(|p| p.frame().anchor);
            let theme = if is_obsidian_anchor(anchor, effective_glass()) {
                Theme::DARK
            } else {
                use_theme()
            };
            if muted { theme.text.secondary } else { theme.text.primary }
        };
        let inner_row = build_island_inner_row(
            display_item,
            queue_extra,
            ctrl,
            row_ids,
            content_opacity_mod,
            move || fg_color(false),
            move || fg_color(true),
        );

        let live_root = prim_toast::Root::builder()
            .priority(Prop::Derived(Box::new(move || {
                display_item
                    .with(|d| d.as_ref().map(|it| it.priority))
                    .unwrap_or(prim_toast::ToastPriority::Polite)
            })))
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
                            && let Some((id, rev)) = display_item
                                .with_untracked(|d| d.as_ref().map(|it| (it.id, it.revision)))
                        {
                            let _ = ctrl.dismiss_if_revision(id, rev);
                        }
                    })
                    .child(inner_row),
            ))
            .build();

        prim_toast::Viewport::builder()
            .open(true)
            .test_id(vp_id)
            .accessibility_label("Notifications")
            .on_pause_change(move |paused| ctrl.set_viewport_paused(paused))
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
