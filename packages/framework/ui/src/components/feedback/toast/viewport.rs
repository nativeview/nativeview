//! Corner-stacked [`ToastViewport`] rendering over [`nativeview_primitives::toast::Viewport`]
//! (`OverlayLayer::Toast`, hoisted above modals) with reactive in-place updates, dual `action` +
//! `cancel` buttons, `ToastVariant::Loading` status indicator, and RTL-aware corner swipe-to-dismiss.

use nativeview_abi::Dimension;
use nativeview_interop::traits::{ReducedMotion, SizeClass, use_trait};
use nativeview_primitives::toast as prim_toast;
use nativeview_reactive::{LocalSignal, ReadSignal, StoredValue, on_cleanup, untrack};
use nativeview_style::{SlotRecipe, StyleSpec, TypedStyle};
use nativeview_tables::media::MediaQuery;
use nativeview_tables::{RowPatch, StylePatchExt};
use nativeview_view::{
    AnyView, AriaProps, For, ModifierList, Node, OptProp, OptTextProp, Prop, Show, Text, View,
    component,
};

use crate::components::pan::{PanPhase, pan_modifier};
use crate::components::toast::{ToastItem, ToastVariant, use_toast};
use crate::parts::use_is_rtl;
use crate::recipes::{
    ToastRecipe, ToastRecipeProps, ToastSlots, merge_slot_and_class, try_use_recipe_theme,
};
use crate::theme::{Layer, use_theme};

const CORNER_SWIPE_DISMISS_PX: f32 = 72.0;
const CORNER_SWIPE_VELOCITY_PX_S: f32 = 450.0;
const CORNER_SWIPE_REVERSAL_VELOCITY_PX_S: f32 = 180.0;

#[inline]
fn should_dismiss_corner_swipe(dx: f32, vx: f32, is_rtl: bool, is_compact: bool) -> bool {
    if is_compact {
        return (dx.abs() >= CORNER_SWIPE_DISMISS_PX
            && (dx.signum() * vx) > -CORNER_SWIPE_REVERSAL_VELOCITY_PX_S)
            || vx.abs() >= CORNER_SWIPE_VELOCITY_PX_S;
    }
    let dir = if is_rtl { -1.0 } else { 1.0 };
    ((dx * dir) >= CORNER_SWIPE_DISMISS_PX && (vx * dir) > -CORNER_SWIPE_REVERSAL_VELOCITY_PX_S)
        || (vx * dir) >= CORNER_SWIPE_VELOCITY_PX_S
}

/// Renders active toasts from the nearest [`super::ToastProvider`] over
/// [`nativeview_primitives::toast::Viewport`] with live-region semantics, reactive in-place keyed
/// updates, dual `action` + `cancel` buttons, corner swipe-to-dismiss, and pause-on-hover/focus.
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
            on_cleanup(move || ctrl.clear_drag_pauses());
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
                    let drag_x = LocalSignal::new(0.0f32);
                    let swipe_rev = StoredValue::new(Option::<u64>::None);
                    on_cleanup(move || {
                        if let Some(rev) = swipe_rev.try_write(Option::take).ok().flatten() {
                            ctrl.end_drag_pause(id, rev);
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
                                        item_sig.with(|it| {
                                            it.meta.action.clone().map(|a| (it.revision, a))
                                        })
                                    }) {
                                        let _ = act.on_action.try_call(());
                                        if act.dismiss_on_press {
                                            let _ = ctrl.dismiss_if_revision(id, rev);
                                        }
                                    }
                                })
                                .test_id(tid)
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
                                        item_sig.with(|it| {
                                            it.meta.cancel.clone().map(|a| (it.revision, a))
                                        })
                                    }) {
                                        let _ = can.on_action.try_call(());
                                        if can.dismiss_on_press {
                                            let _ = ctrl.dismiss_if_revision(id, rev);
                                        }
                                    }
                                })
                                .test_id(tid)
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
                            let rev = untrack(|| item_sig.with(|it| it.revision));
                            let _ = ctrl.dismiss_if_revision(tid, rev);
                        })
                        .test_id(dismiss_tid)
                        .accessibility_label("Dismiss notification")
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
                    swipe_mods.push(pan_modifier(move |pan| {
                        let is_rtl = untrack(|| use_is_rtl(None));
                        let is_compact =
                            untrack(|| matches!(use_trait::<SizeClass>(), SizeClass::Compact));
                        match pan.phase {
                            PanPhase::Start => {
                                let rev = untrack(|| item_sig.with(|it| it.revision));
                                if let Some(prev) = swipe_rev.try_write(Option::take).ok().flatten()
                                {
                                    ctrl.end_drag_pause(id, prev);
                                }
                                swipe_rev.set(Some(rev));
                                ctrl.begin_drag_pause(id, rev);
                                drag_x.set(0.0);
                            }
                            PanPhase::Move => {
                                let cur_rev = untrack(|| item_sig.with(|it| it.revision));
                                if swipe_rev.get() != Some(cur_rev) {
                                    if let Some(prev) =
                                        swipe_rev.try_write(Option::take).ok().flatten()
                                    {
                                        ctrl.end_drag_pause(id, prev);
                                    }
                                    drag_x.set(0.0);
                                    return;
                                }
                                let clamped = if is_compact {
                                    pan.total_dx
                                } else if is_rtl {
                                    pan.total_dx.min(18.0)
                                } else {
                                    pan.total_dx.max(-18.0)
                                };
                                drag_x.set(clamped);
                            }
                            PanPhase::End => {
                                let started_rev = swipe_rev.try_write(Option::take).ok().flatten();
                                if let Some(rev) = started_rev {
                                    ctrl.end_drag_pause(id, rev);
                                }
                                let cur_rev = untrack(|| item_sig.with(|it| it.revision));
                                if started_rev == Some(cur_rev)
                                    && should_dismiss_corner_swipe(
                                        pan.total_dx,
                                        pan.vx,
                                        is_rtl,
                                        is_compact,
                                    )
                                {
                                    let _ = ctrl.dismiss_if_revision(id, cur_rev);
                                } else {
                                    drag_x.set(0.0);
                                }
                            }
                            PanPhase::Cancel => {
                                if let Some(prev) = swipe_rev.try_write(Option::take).ok().flatten()
                                {
                                    ctrl.end_drag_pause(id, prev);
                                }
                                drag_x.set(0.0);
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
                            let dx = drag_x.get();
                            if dx.abs() <= 0.5 {
                                return None;
                            }
                            let reduced = use_trait::<ReducedMotion>();
                            let op = (1.0 - (dx.abs() / 160.0)).clamp(0.25, 1.0);
                            let s = TypedStyle::new().opacity(op);
                            Some(if reduced { s } else { s.translate_x(dx) })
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
                .on_pause_change(move |paused| ctrl.set_viewport_paused(paused))
                .class(Prop::Derived(Box::new(move || {
                    let props = ToastRecipeProps {
                        compact: matches!(use_trait::<SizeClass>(), SizeClass::Compact),
                        ..ToastRecipeProps::default()
                    };
                    merge_slot_and_class(
                        resolve_toast(&props).viewport,
                        sv.clone(),
                        class_copy.get(),
                    )
                })))
                .nv_style(OptProp::Derived(Box::new(move || {
                    let is_compact = matches!(use_trait::<SizeClass>(), SizeClass::Compact);
                    let base_stack = TypedStyle::new().z_index(Layer::Toast.z());
                    let positioned = if is_compact {
                        base_stack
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
