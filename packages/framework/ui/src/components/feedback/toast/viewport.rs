//! Corner-stacked [`ToastViewport`] rendering over [`nativeview_primitives::toast::Viewport`]
//! (`OverlayLayer::Toast`, hoisted above modals) with reactive in-place updates, dual `action` +
//! `cancel` buttons, `ToastVariant::Loading` status indicator, and RTL-aware corner swipe-to-dismiss
//! with [`nativeview_physics::RubberBandSpec`] reverse-axis resistance and spring-back.

use std::rc::Rc;

use nativeview_abi::{Dimension, InteractionEvent};
use nativeview_interop::traits::{HostToolkit, ReducedMotion, SizeClass, use_trait};
use nativeview_primitives::toast::{self as prim_toast, CornerToastSwipePhysics};
use nativeview_reactive::{
    LocalSignal, ReadSignal, StoredValue, Task, create_effect, on_cleanup, untrack,
};
use nativeview_style::{SlotRecipe, StyleSpec, TypedStyle};
use nativeview_tables::media::MediaQuery;
use nativeview_tables::tables::{Interaction, UserSelect};
use nativeview_tables::{LayoutDirection, RowPatch, StylePatchExt, TouchAction};
use nativeview_view::{
    AnyView, AriaProps, For, ModifierList, Node, OptProp, OptTextProp, Prop, Show, Text,
    TypedEventModifier, View, component,
};

use nativeview_primitives::pan::{PanPhase, sideways_pan_modifier};
use crate::components::toast::{ToastItem, ToastVariant, use_toast};
use crate::parts::{now_ms, sleep_ms, use_is_rtl};
use crate::recipes::{
    ToastRecipe, ToastRecipeProps, ToastSlots, merge_slot_and_class, try_use_recipe_theme,
};
use crate::theme::{Layer, use_theme};

/// Snapshot of the toast revision, reading direction, and size class when a swipe began so any
/// mid-drag change cancels cleanly instead of teleporting or misinterpreting axes.
#[derive(Clone, Copy, PartialEq, Eq)]
struct SwipeSession {
    rev: u64,
    is_rtl: bool,
    is_compact: bool,
}

/// Keeps a press on a button inside the toast from starting a swipe.
fn stop_pointer_down_bubble() -> ModifierList {
    let mut mods = ModifierList::new();
    mods.push(TypedEventModifier::<Interaction> {
        event: InteractionEvent::PointerDown,
        listener: Rc::new(|cx| cx.stop_propagation()),
    });
    mods
}

/// Renders active toasts from the nearest [`crate::ToastProvider`] over
/// [`nativeview_primitives::toast::Viewport`] with live-region semantics, reactive in-place keyed
/// updates, dual `action` + `cancel` buttons, corner swipe-to-dismiss with reverse-axis
/// rubber-band resistance + spring-back, and pause-on-hover/focus.
#[component]
pub fn ToastViewport(
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] slots: ToastSlots,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
) -> impl View {
    let ctrl = use_toast();
    let class_copy = class.into_copy();
    let nv_style_copy = nv_style.into_copy();
    let recipe_theme = try_use_recipe_theme();
    let ToastSlots {
        viewport: slot_viewport,
        item: slot_item,
        body: slot_body,
        title: slot_title,
        description: slot_description,
        dismiss: slot_dismiss,
        dismiss_label: slot_dismiss_label,
    } = slots;
    let resolve_toast = move |props: &ToastRecipeProps| match recipe_theme {
        Some(sig) => sig.with(|rt| rt.resolve_toast(props)),
        None => ToastRecipe.resolve_slots(props),
    };
    let base_id = untrack(|| test_id.get())
        .map(std::borrow::Cow::into_owned)
        .unwrap_or_else(|| "nv-toast-viewport".to_owned());

    Show::new(
        move || !ctrl.is_empty(),
        move || {
            // `on_pause_change` belongs to this scope and is no longer called once the scope goes.
            on_cleanup(move || ctrl.set_paused(false));
            let base_id_stack = base_id.clone();
            let base_id_items = base_id.clone();
            let sv = slot_viewport.clone();
            let si = slot_item.clone();
            let sb = slot_body.clone();
            let st = slot_title.clone();
            let sdesc = slot_description.clone();
            let sdism = slot_dismiss.clone();
            let sdism_lbl = slot_dismiss_label.clone();

            let toast_list = For::new(
                move || ctrl.items(),
                |item| item.id,
                move |item_sig: ReadSignal<ToastItem>| {
                    let id = item_sig.peek().id;
                    let toast_tid = format!("{base_id_items}-item-{id}");
                    let dismiss_tid = format!("{base_id_items}-dismiss-{id}");
                    let action_tid = format!("{base_id_items}-action-{id}");
                    let cancel_tid = format!("{base_id_items}-cancel-{id}");
                    let swipe = LocalSignal::new(CornerToastSwipePhysics::new());
                    let swipe_session = StoredValue::new(Option::<SwipeSession>::None);
                    let spring_task = StoredValue::new(Option::<Task>::None);
                    on_cleanup(move || {
                        if let Some(t) = spring_task.try_write(Option::take).ok().flatten() {
                            t.cancel();
                        }
                        if let Some(session) = swipe_session.try_write(Option::take).ok().flatten()
                        {
                            ctrl.end_drag_pause(id, session.rev);
                        }
                    });

                    let cancel_spring = move || {
                        if let Some(t) = spring_task.try_write(Option::take).ok().flatten() {
                            t.cancel();
                        }
                    };
                    let start_spring_loop = move || {
                        if untrack(|| use_trait::<HostToolkit>() == HostToolkit::Headless) {
                            let _ = swipe.try_write(CornerToastSwipePhysics::reset);
                            return;
                        }
                        if !swipe
                            .try_with_untracked(CornerToastSwipePhysics::is_animating)
                            .unwrap_or(false)
                        {
                            return;
                        }
                        cancel_spring();
                        let task = nativeview_reactive::spawn(async move {
                            let mut last_ms = now_ms();
                            loop {
                                sleep_ms(16).await;
                                if untrack(use_trait::<ReducedMotion>) {
                                    let _ = swipe.try_write(CornerToastSwipePhysics::reset);
                                    break;
                                }
                                let now = now_ms();
                                let dt_s = ((now - last_ms) / 1000.0).clamp(0.001, 0.1) as f32;
                                last_ms = now;
                                let mut more = false;
                                if swipe.try_write(|s| more = s.step(dt_s)).is_err() {
                                    break;
                                }
                                if !more {
                                    break;
                                }
                            }
                            let _ = spring_task.try_write(|slot| slot.take());
                        });
                        let _ = spring_task.try_write(|slot| *slot = task);
                    };

                    // Synchronously settle any in-flight return spring when `ReducedMotion` turns
                    // on, and reset any active drag or in-flight spring whenever `Locale` or
                    // `SizeClass` flips so axes and inverse rubber-band mapping never drift.
                    let last_layout_axes = StoredValue::new(untrack(|| {
                        (
                            use_is_rtl(None),
                            matches!(use_trait::<SizeClass>(), SizeClass::Compact),
                        )
                    }));
                    create_effect(move || {
                        let reduced = use_trait::<ReducedMotion>();
                        let is_rtl = use_is_rtl(None);
                        let is_compact = matches!(use_trait::<SizeClass>(), SizeClass::Compact);
                        let axes_changed = last_layout_axes
                            .try_write(|prev| {
                                let changed = *prev != (is_rtl, is_compact);
                                *prev = (is_rtl, is_compact);
                                changed
                            })
                            .unwrap_or(false);
                        if reduced {
                            let needs_reset = swipe
                                .try_with_untracked(|s| {
                                    !s.is_dragging() && (s.is_animating() || s.offset_x() != 0.0)
                                })
                                .unwrap_or(false);
                            if needs_reset {
                                cancel_spring();
                                let _ = swipe.try_write(CornerToastSwipePhysics::reset);
                            }
                        }
                        if axes_changed {
                            if let Some(taken) =
                                swipe_session.try_write(Option::take).ok().flatten()
                            {
                                ctrl.end_drag_pause(id, taken.rev);
                            }
                            let needs_reset = swipe
                                .try_with_untracked(|s| {
                                    s.is_dragging() || s.is_animating() || s.offset_x() != 0.0
                                })
                                .unwrap_or(false);
                            if needs_reset {
                                cancel_spring();
                                let _ = swipe.try_write(CornerToastSwipePhysics::reset);
                            }
                        }
                    });

                    let si_row = si.clone();
                    let sb_row = sb.clone();
                    let st_row = st.clone();
                    let sdesc_row = sdesc.clone();
                    let sdism_row = sdism.clone();
                    let sdism_lbl_row = sdism_lbl.clone();

                    let item_props = move || ToastRecipeProps {
                        variant: item_sig.with(|it| it.meta.variant),
                        stacked: use_theme().text_scale >= 1.5,
                        compact: matches!(use_trait::<SizeClass>(), SizeClass::Compact),
                        ..ToastRecipeProps::default()
                    };

                    let loading_badge = Show::new(
                        move || item_sig.with(|it| it.meta.variant == ToastVariant::Loading),
                        move || {
                            Text("\u{25CF}")
                                .data_slot("toast-loading-indicator")
                                .aria(AriaProps::new().hidden(true))
                                .class(move || resolve_toast(&item_props()).title)
                        },
                    );

                    let body_col = Node::new()
                        .data_slot("toast-body")
                        .class(move || resolve_toast(&item_props()).body.merge(sb_row.clone()))
                        .child(
                            Node::new()
                                .style(TypedStyle::new().flex_row().gap(6.0))
                                .child(loading_badge)
                                .child(
                                    Text(move || item_sig.with(|it| it.title.clone()))
                                        .data_slot("toast-title")
                                        .class(move || {
                                            resolve_toast(&item_props()).title.merge(st_row.clone())
                                        }),
                                ),
                        )
                        .child(Show::new(
                            move || item_sig.with(|it| it.description.is_some()),
                            move || {
                                let sdesc_d = sdesc_row.clone();
                                Text(move || {
                                    item_sig.with(|it| it.description.clone().unwrap_or_default())
                                })
                                .data_slot("toast-description")
                                .class(move || {
                                    resolve_toast(&item_props())
                                        .description
                                        .merge(sdesc_d.clone())
                                })
                            },
                        ));

                    let sdism_act_base = sdism_row.clone();
                    let sdism_lbl_act_base = sdism_lbl_row.clone();
                    let sdism_can_base = sdism_row.clone();
                    let sdism_lbl_can_base = sdism_lbl_row.clone();

                    let action_btn = Show::new(
                        move || item_sig.with(|it| it.meta.action.is_some()),
                        move || {
                            let sdism_act = sdism_act_base.clone();
                            let sdism_lbl_act = sdism_lbl_act_base.clone();
                            let tid = action_tid.clone();
                            prim_toast::Action::builder()
                                .toast_id(id)
                                .dismiss_on_press(false)
                                .on_action(move |()| {
                                    if let Some((rev, act)) = untrack(|| {
                                        item_sig.try_with(|it| {
                                            it.meta.action.clone().map(|a| (it.revision, a))
                                        })
                                    })
                                    .ok()
                                    .flatten()
                                    {
                                        let _ = act.on_action.try_call(());
                                        if act.dismiss_on_press {
                                            let _ = ctrl.dismiss_if_revision(id, rev);
                                        }
                                    }
                                })
                                .test_id(tid)
                                .with(stop_pointer_down_bubble())
                                .class(Prop::Derived(Box::new(move || {
                                    resolve_toast(&item_props())
                                        .dismiss
                                        .merge(sdism_act.clone())
                                })))
                                .children(AnyView::new(
                                    Text(move || {
                                        item_sig.with(|it| {
                                            it.meta
                                                .action
                                                .as_ref()
                                                .map_or_else(String::new, |a| a.label.clone())
                                        })
                                    })
                                    .data_slot("toast-action-label")
                                    .class(move || {
                                        resolve_toast(&item_props())
                                            .dismiss_label
                                            .merge(sdism_lbl_act.clone())
                                    }),
                                ))
                                .build()
                        },
                    );

                    let cancel_btn = Show::new(
                        move || item_sig.with(|it| it.meta.cancel.is_some()),
                        move || {
                            let sdism_can = sdism_can_base.clone();
                            let sdism_lbl_can = sdism_lbl_can_base.clone();
                            let tid = cancel_tid.clone();
                            prim_toast::Action::builder()
                                .toast_id(id)
                                .dismiss_on_press(false)
                                .on_action(move |()| {
                                    if let Some((rev, can)) = untrack(|| {
                                        item_sig.try_with(|it| {
                                            it.meta.cancel.clone().map(|a| (it.revision, a))
                                        })
                                    })
                                    .ok()
                                    .flatten()
                                    {
                                        let _ = can.on_action.try_call(());
                                        if can.dismiss_on_press {
                                            let _ = ctrl.dismiss_if_revision(id, rev);
                                        }
                                    }
                                })
                                .test_id(tid)
                                .with(stop_pointer_down_bubble())
                                .class(Prop::Derived(Box::new(move || {
                                    resolve_toast(&item_props())
                                        .dismiss
                                        .merge(sdism_can.clone())
                                })))
                                .children(AnyView::new(
                                    Text(move || {
                                        item_sig.with(|it| {
                                            it.meta
                                                .cancel
                                                .as_ref()
                                                .map_or_else(String::new, |a| a.label.clone())
                                        })
                                    })
                                    .data_slot("toast-cancel-label")
                                    .class(move || {
                                        resolve_toast(&item_props())
                                            .dismiss_label
                                            .merge(sdism_lbl_can.clone())
                                    }),
                                ))
                                .build()
                        },
                    );

                    let dismiss_btn = prim_toast::Close::builder()
                        .toast_id(id)
                        .on_dismiss(move |tid| {
                            if let Ok(rev) = untrack(|| item_sig.try_with(|it| it.revision)) {
                                let _ = ctrl.dismiss_if_revision(tid, rev);
                            }
                        })
                        .test_id(dismiss_tid)
                        .accessibility_label("Dismiss notification")
                        .with(stop_pointer_down_bubble())
                        .class(Prop::Derived(Box::new(move || {
                            resolve_toast(&item_props())
                                .dismiss
                                .merge(sdism_row.clone())
                        })))
                        .children(AnyView::new(
                            Text("Dismiss")
                                .data_slot("toast-dismiss-label")
                                .class(move || {
                                    resolve_toast(&item_props())
                                        .dismiss_label
                                        .merge(sdism_lbl_row.clone())
                                }),
                        ))
                        .build();

                    let mut swipe_mods = ModifierList::new();
                    swipe_mods.push(sideways_pan_modifier(move |pan| {
                        let Ok(rev) = untrack(|| item_sig.try_with(|it| it.revision)) else {
                            return;
                        };
                        let is_rtl = untrack(|| use_is_rtl(None));
                        let is_compact =
                            untrack(|| matches!(use_trait::<SizeClass>(), SizeClass::Compact));
                        let is_live =
                            untrack(|| use_trait::<HostToolkit>() != HostToolkit::Headless);
                        let reduced = untrack(use_trait::<ReducedMotion>);
                        let current = SwipeSession {
                            rev,
                            is_rtl,
                            is_compact,
                        };
                        // Lets the timer go on and returns the session the swipe began with, or
                        // `None` once the swipe is over.
                        let release = move || {
                            let started = swipe_session.try_write(Option::take).ok().flatten();
                            if let Some(started) = started {
                                ctrl.end_drag_pause(id, started.rev);
                            }
                            started
                        };
                        let spring_back = move || {
                            let _ = swipe.try_write(|s| s.cancel_drag(is_live, reduced));
                            start_spring_loop();
                        };
                        match pan.phase {
                            PanPhase::Start => {
                                cancel_spring();
                                let _ = release();
                                if reduced {
                                    let _ = swipe.try_write(CornerToastSwipePhysics::reset);
                                }
                                let _ = swipe_session.try_set(Some(current));
                                ctrl.begin_drag_pause(id, rev);
                                let _ = swipe.try_write(|s| s.begin_drag(is_rtl, is_compact));
                            }
                            PanPhase::Move => {
                                if swipe_session
                                    .try_with(|s| *s == Some(current))
                                    .unwrap_or(false)
                                {
                                    let _ = swipe.try_write(|s| {
                                        s.update_drag(pan.total_dx, is_rtl, is_compact)
                                    });
                                } else if release().is_some() {
                                    // The toast's content, direction, or size class changed under the finger.
                                    spring_back();
                                }
                            }
                            PanPhase::End => match release() {
                                Some(started) if started == current => {
                                    let is_dismissed = swipe
                                        .try_write(|s| {
                                            s.end_drag(
                                                pan.total_dx,
                                                pan.vx,
                                                is_rtl,
                                                is_compact,
                                                is_live,
                                                reduced,
                                            )
                                        })
                                        .unwrap_or(false);
                                    if is_dismissed {
                                        if ctrl.dismiss_if_revision(id, rev) {
                                            cancel_spring();
                                        } else {
                                            // Toast updated in `ctrl` before `For` flushed `item_sig`.
                                            spring_back();
                                        }
                                    } else {
                                        start_spring_loop();
                                    }
                                }
                                Some(_) => spring_back(),
                                None => {}
                            },
                            PanPhase::Cancel => {
                                if release().is_some() {
                                    spring_back();
                                }
                            }
                        }
                    }));

                    prim_toast::Root::builder()
                        .priority(Prop::Derived(Box::new(move || {
                            item_sig.with(|it| it.priority)
                        })))
                        .test_id(toast_tid)
                        .class(Prop::Derived(Box::new(move || {
                            resolve_toast(&item_props()).item.merge(si_row.clone())
                        })))
                        .nv_style(OptProp::Derived(Box::new(move || {
                            let at_rest = TypedStyle::new()
                                .touch_action(TouchAction::PAN_Y)
                                .user_select(UserSelect::None);
                            let s = swipe.try_with(Clone::clone).ok()?;
                            let dx = s.offset_x();
                            if dx.abs() <= 0.5 && !s.is_dragging() && !s.is_animating() {
                                return Some(at_rest);
                            }
                            let is_rtl = use_is_rtl(None);
                            let is_compact = matches!(use_trait::<SizeClass>(), SizeClass::Compact);
                            let reduced = use_trait::<ReducedMotion>();
                            if reduced && !s.is_dragging() {
                                return Some(at_rest);
                            }
                            let op = s.opacity(is_rtl, is_compact);
                            Some(at_rest.opacity(op).translate_x(dx))
                        })))
                        .with(swipe_mods)
                        .children(AnyView::new((
                            body_col,
                            action_btn,
                            cancel_btn,
                            dismiss_btn,
                        )))
                        .build()
                },
            );

            prim_toast::Viewport::builder()
                .open(true)
                .test_id(base_id_stack)
                .accessibility_label("Notifications")
                .on_pause_change(move |paused| ctrl.set_viewport_paused(paused))
                .class(Prop::Derived(Box::new(move || {
                    let is_compact = matches!(use_trait::<SizeClass>(), SizeClass::Compact);
                    let is_rtl = use_is_rtl(None);
                    let props = ToastRecipeProps {
                        compact: is_compact,
                        ..ToastRecipeProps::default()
                    };
                    let base_vp = resolve_toast(&props).viewport;
                    let base_vp = if !is_compact && is_rtl {
                        base_vp.merge(StyleSpec::Owned(Box::new(
                            TypedStyle::new()
                                .inset_left_px(16.0)
                                .inset_right(Dimension::Auto),
                        )))
                    } else {
                        base_vp
                    };
                    merge_slot_and_class(base_vp, sv.clone(), class_copy.get())
                })))
                .nv_style(OptProp::Derived(Box::new(move || {
                    let is_compact = matches!(use_trait::<SizeClass>(), SizeClass::Compact);
                    let is_rtl = use_is_rtl(None);
                    let base_stack = TypedStyle::new().z_index(Layer::Toast.z()).direction(
                        if is_rtl {
                            LayoutDirection::Rtl
                        } else {
                            LayoutDirection::Ltr
                        },
                    );
                    let positioned = if is_compact {
                        base_stack
                    } else if is_rtl {
                        base_stack.max_width_px(358.0).at(
                            MediaQuery::max_width(390),
                            RowPatch::new()
                                .inset_right(Dimension::Points(16.0))
                                .max_width(Dimension::Auto),
                        )
                    } else {
                        base_stack.max_width_px(358.0).at(
                            MediaQuery::max_width(390),
                            RowPatch::new()
                                .inset_left(Dimension::Points(16.0))
                                .max_width(Dimension::Auto),
                        )
                    };
                    Some(positioned.merge_opt(nv_style_copy.get().as_ref()))
                })))
                .children(AnyView::new(toast_list))
                .build()
        },
    )
}
