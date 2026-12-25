//! Corner-stacked [`ToastViewport`] rendering over [`nativeview_primitives::toast::Viewport`].

use nativeview_abi::Dimension;
use nativeview_interop::traits::{use_trait, SizeClass};
use nativeview_primitives::toast as prim_toast;
use nativeview_reactive::{untrack, ReadSignal};
use nativeview_style::{SlotRecipe, StyleSpec, TypedStyle};
use nativeview_tables::media::MediaQuery;
use nativeview_tables::{RowPatch, StylePatchExt};
use nativeview_view::{component, AnyView, For, Node, OptProp, OptTextProp, Prop, Show, Text, View};

use crate::recipes::{
    merge_slot_and_class, try_use_recipe_theme, ToastRecipe, ToastRecipeProps, ToastSlots,
};
use crate::theme::{use_theme, Layer};

use crate::components::toast::{use_toast, ToastItem};

/// Renders active toasts from the nearest [`super::ToastProvider`] over
/// [`nativeview_primitives::toast::Viewport`] with live-region semantics and pause-on-hover.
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
                    let item = item_sig.peek();
                    let id = item.id;
                    let variant = item.meta.variant;
                    let action = item.meta.action.clone();
                    let priority = item.priority;
                    let toast_tid = format!("{base_id_items}-item-{id}");
                    let dismiss_tid = format!("{base_id_items}-dismiss-{id}");
                    let si_row = si.clone();
                    let sb_row = sb.clone();
                    let st_row = st.clone();
                    let sdesc_row = sdesc.clone();
                    let sdism_row = sdism.clone();
                    let sdism_lbl_row = sdism_lbl.clone();

                    let item_props = move || ToastRecipeProps {
                        variant,
                        stacked: use_theme().text_scale >= 1.5,
                        compact: matches!(use_trait::<SizeClass>(), SizeClass::Compact),
                    };

                    let body_col = Node::new()
                        .data_slot("toast-body")
                        .class(move || resolve_toast(&item_props()).body.merge(sb_row.clone()))
                        .child(
                            Text(item.title)
                                .data_slot("toast-title")
                                .class(move || {
                                    resolve_toast(&item_props()).title.merge(st_row.clone())
                                }),
                        )
                        .child(item.description.map(|d| {
                            let sdesc_d = sdesc_row.clone();
                            Text(d)
                                .data_slot("toast-description")
                                .class(move || {
                                    resolve_toast(&item_props())
                                        .description
                                        .merge(sdesc_d.clone())
                                })
                        }));

                    let sdism_act_base = sdism_row.clone();
                    let sdism_lbl_act_base = sdism_lbl_row.clone();

                    let dismiss_btn = prim_toast::Close::builder()
                        .toast_id(id)
                        .on_dismiss(move |tid| {
                            let _ = ctrl.dismiss(tid);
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

                    let action_btn = action.map(|act| {
                        let action_tid = format!("{base_id_items}-action-{id}");
                        let sdism_act = sdism_act_base.clone();
                        let sdism_lbl_act = sdism_lbl_act_base.clone();
                        prim_toast::Action::builder()
                            .toast_id(id)
                            .dismiss_on_press(act.dismiss_on_press)
                            .on_action(act.on_action)
                            .on_dismiss(move |tid| {
                                let _ = ctrl.dismiss(tid);
                            })
                            .test_id(action_tid)
                            .class(Prop::Derived(Box::new(move || {
                                resolve_toast(&item_props())
                                    .dismiss
                                    .merge(sdism_act.clone())
                            })))
                            .children(AnyView::new(
                                Text(act.label)
                                    .data_slot("toast-action-label")
                                    .class(move || {
                                        resolve_toast(&item_props())
                                            .dismiss_label
                                            .merge(sdism_lbl_act.clone())
                                    }),
                            ))
                            .build()
                    });

                    prim_toast::Root::builder()
                        .priority(priority)
                        .test_id(toast_tid)
                        .class(Prop::Derived(Box::new(move || {
                            resolve_toast(&item_props()).item.merge(si_row.clone())
                        })))
                        .children(AnyView::new((body_col, action_btn, dismiss_btn)))
                        .build()
                },
            );

            prim_toast::Viewport::builder()
                .open(true)
                .test_id(base_id_stack)
                .on_pause_change(move |paused| ctrl.set_paused(paused))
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
