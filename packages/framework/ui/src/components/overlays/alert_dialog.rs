//! Accessible modal [`AlertDialog`] (`role="alertdialog"`) composed directly over
//! `nativeview_primitives::dialog::{Root, Backdrop, Content, Title, Description, use_dialog}`,
//! adding non-dismissible backdrop defaults, repeatable body children, engine-aligned live
//! tabbable discovery (`focus_query`), validated `NodeId` focus tracking/restoration, and
//! explicit cancel/confirm initial focus placement.

use std::borrow::Cow;
use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{ColorRgba, InteractionEvent, NodeId};
use nativeview_primitives::LiveFocusTrapSync;
use nativeview_primitives::dialog::{
    Backdrop as PrimitiveDialogBackdrop, Content as PrimitiveDialogContent,
    Description as PrimitiveDialogDescription, Root as PrimitiveDialogRoot,
    Title as PrimitiveDialogTitle, use_dialog,
};
use nativeview_reactive::{Callback, CopyProp, LocalSignal, untrack};
use nativeview_style::{SlotRecipe, StyleSpec, TypedStyle};
use nativeview_tables::tables::{AriaRole, Display, Interaction, PointerEvents};
use nativeview_view::{
    AnyView, ChildrenFn, ModifierList, Node, OptProp, OptTextProp, Prop, Show, Text, TextProp,
    TypedEventModifier, View, component, use_node_ref,
};

use crate::focus::{
    FocusTrap, FocusTrapAction, current_focused_id, notify_focus_scope,
    notify_focus_scope_restored, use_focus_scope,
};
use crate::parts::{
    AlertDialogInitialFocus, InteractionProps, OverlaySpec, SizeClass, TrapCleanupState,
    html_dialog_mod, register_trap_cleanup, use_focus_and_scroll_controller, use_instance_id,
    use_trait,
};
use crate::recipes::{
    AlertDialogRecipe, AlertDialogRecipeProps, AlertDialogSlots, merge_slot_and_class,
    try_use_recipe_theme,
};
use crate::theme::{Layer, use_theme};
use crate::{Button, ButtonVariant};

/// Accessible alert confirmation dialog (`role="alertdialog"`, `aria-modal="true"`).
///
/// Composes `nativeview_primitives::dialog::{Root, Backdrop, Content, Title, Description}` as its
/// single source of truth for open state, close-latch deduplication, overlay lifecycle, and ARIA
/// wiring. Unlike [`crate::Dialog`], `AlertDialog` defaults `close_on_backdrop` to `false` so
/// accidental outside taps never dismiss critical confirmations (while `Escape` remains enabled
/// unless disabled via `close_on_escape: false`), and places initial focus explicitly on the safe
/// `Cancel` action by default (WAI-ARIA APG recommendation for destructive alerts).
#[component]
#[allow(clippy::too_many_arguments)]
pub fn AlertDialog(
    open: Prop<bool>,
    title: TextProp,
    #[prop(default)] description: OptTextProp,
    #[prop(default = "Cancel")] cancel_label: TextProp,
    #[prop(default = "Confirm")] confirm_label: TextProp,
    #[prop(default = false)] destructive: Prop<bool>,
    #[prop(default)] initial_focus: OptProp<AlertDialogInitialFocus>,
    #[prop(default = false)] close_on_backdrop: Prop<bool>,
    #[prop(default = true)] close_on_escape: Prop<bool>,
    #[prop(default)] previous_focus: OptTextProp,
    #[prop(optional, strip_option, into)] on_confirm: Option<Callback<()>>,
    #[prop(optional, strip_option, into)] on_cancel: Option<Callback<()>>,
    #[prop(optional, strip_option, into)] on_open_change: Option<Callback<bool>>,
    #[prop(optional, strip_option, into)] on_focus_change: Option<Callback<Option<String>>>,
    #[prop(default)] id: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] slots: AlertDialogSlots,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    #[prop(optional, strip_option)] children: Option<ChildrenFn>,
) -> impl View {
    let open_copy = open.into_copy();
    let desc_copy = description.into_copy();
    let close_bd_copy = close_on_backdrop.into_copy();
    let close_esc_copy = close_on_escape.into_copy();

    let id_init = untrack(|| id.get()).map(Cow::into_owned);
    let tid_init = untrack(|| test_id.get()).map(Cow::into_owned);
    let base_id = use_instance_id("nv-alert-dialog", tid_init.as_deref());
    let dialog_id = id_init
        .as_deref()
        .filter(|s| !s.is_empty())
        .unwrap_or(&base_id)
        .to_owned();

    // Keep the recipe inputs on the public component. Read traits when the shell resolves a slot.
    let recipe_props = move |destructive| AlertDialogRecipeProps {
        compact: matches!(use_trait::<SizeClass>(), SizeClass::Compact),
        destructive,
    };
    let mut shell = AlertDialogShell::builder()
        .recipe_props(recipe_props)
        .open(open_copy)
        .title(title.into_copy())
        .description(desc_copy)
        .cancel_label(cancel_label.into_copy())
        .confirm_label(confirm_label.into_copy())
        .destructive(destructive.into_copy())
        .initial_focus(initial_focus.into_copy())
        .close_on_backdrop(close_bd_copy)
        .close_on_escape(close_esc_copy)
        .previous_focus(previous_focus.into_copy())
        .accessibility_label(accessibility_label.into_copy())
        .class(class.into_copy())
        .slots(slots)
        .nv_style(nv_style.into_copy())
        .base_id(base_id.clone());
    if let Some(cb) = on_confirm {
        shell = shell.on_confirm(cb);
    }
    if let Some(cb) = on_focus_change {
        shell = shell.on_focus_change(cb);
    }
    if let Some(ch) = children {
        shell = shell.children(ch);
    }
    let body = AnyView::new(shell.build());
    let inner = if with.is_empty() {
        body
    } else {
        AnyView::new(
            Node::new()
                .style(TypedStyle::new().display(Display::Contents))
                .with(with)
                .child(body),
        )
    };

    let open_opt = OptProp::Derived(Box::new(move || Some(open_copy.get())));
    let has_desc = Prop::Derived(Box::new(move || {
        desc_copy.get().is_some_and(|s| !s.is_empty())
    }));
    let mut dialog_root = PrimitiveDialogRoot::builder()
        .open(open_opt)
        .role(AriaRole::AlertDialog)
        .has_description(has_desc)
        .close_on_escape(close_esc_copy)
        .close_on_backdrop(close_bd_copy)
        .id(base_id)
        .content_id(dialog_id)
        .children(inner);
    if let Some(cb) = on_open_change {
        dialog_root = dialog_root.on_open_change(cb);
    }
    if let Some(cb) = on_cancel {
        dialog_root = dialog_root.on_dismiss(cb);
    }
    AnyView::new(dialog_root.build())
}

#[component]
#[allow(clippy::too_many_arguments)]
fn AlertDialogShell<F: Fn(bool) -> AlertDialogRecipeProps + Copy + 'static>(
    recipe_props: F,
    open: CopyProp<bool>,
    title: CopyProp<Cow<'static, str>>,
    description: CopyProp<Option<Cow<'static, str>>>,
    cancel_label: CopyProp<Cow<'static, str>>,
    confirm_label: CopyProp<Cow<'static, str>>,
    destructive: CopyProp<bool>,
    initial_focus: CopyProp<Option<AlertDialogInitialFocus>>,
    close_on_backdrop: CopyProp<bool>,
    close_on_escape: CopyProp<bool>,
    previous_focus: CopyProp<Option<Cow<'static, str>>>,
    accessibility_label: CopyProp<Option<Cow<'static, str>>>,
    class: CopyProp<StyleSpec>,
    slots: AlertDialogSlots,
    nv_style: CopyProp<Option<TypedStyle>>,
    base_id: String,
    #[prop(optional, strip_option)] on_confirm: Option<Callback<()>>,
    #[prop(optional, strip_option)] on_focus_change: Option<Callback<Option<String>>>,
    #[prop(optional, strip_option)] children: Option<ChildrenFn>,
) -> impl View {
    let dialog_ctx = use_dialog();
    let recipe_theme = try_use_recipe_theme();
    let AlertDialogSlots {
        root: slot_root,
        header: slot_header,
        title: slot_title,
        description: slot_description,
        content: slot_content,
        footer: slot_footer,
    } = slots;

    let resolve_slots = move || {
        let props = recipe_props(destructive.get());
        match recipe_theme {
            Some(sig) => sig.with(|rt| rt.resolve_alert_dialog(&props)),
            None => AlertDialogRecipe.resolve_slots(&props),
        }
    };

    let title_tid = format!("{base_id}-title");
    let desc_tid = format!("{base_id}-description");
    let cancel_id = format!("{base_id}-cancel");
    let confirm_id = format!("{base_id}-confirm");
    let backdrop_tid = format!("{base_id}-backdrop");
    let root_node = use_node_ref();
    let focused_node: LocalSignal<Option<NodeId>> = LocalSignal::new(None);
    let focus_ctrl = use_focus_and_scroll_controller();

    let resolved_initial = move || {
        initial_focus
            .get()
            .unwrap_or(AlertDialogInitialFocus::Cancel)
    };
    let focus_scope = use_focus_scope();
    let cleanup_on_focus_change = Callback::new(move |restored: Option<String>| {
        let _ = focused_node.try_set(None);
        if let Some(ref fid) = restored {
            focus_ctrl.restore_focus_id(fid);
        }
        if let Some(handler) = on_focus_change {
            let _ = handler.try_call(restored);
        }
    });
    let cleanup = Rc::new(RefCell::new(TrapCleanupState {
        on_focus_change: Some(cleanup_on_focus_change),
        ..TrapCleanupState::default()
    }));
    let trap = LocalSignal::new(FocusTrap::default());

    let handle_cancel = Callback::new({
        let ctx = dialog_ctx.clone();
        move |()| {
            if let Some(c) = ctx.as_ref() {
                let _ = c.dismiss();
            }
        }
    });

    let handle_confirm = Callback::new({
        let ctx = dialog_ctx.clone();
        move |()| {
            let closed = ctx
                .as_ref()
                .is_some_and(nativeview_primitives::dialog::DialogContext::close);
            if closed && let Some(cb) = on_confirm {
                let _ = cb.try_call(());
            }
        }
    });

    let backdrop = PrimitiveDialogBackdrop::builder()
        .test_id(backdrop_tid)
        .data_slot("alert-dialog-backdrop")
        .nv_style(OptProp::Derived(Box::new(move || {
            let mut s = TypedStyle::new()
                .position_fixed()
                .inset_top_px(0.0)
                .inset_right_px(0.0)
                .inset_bottom_px(0.0)
                .inset_left_px(0.0)
                .bg(ColorRgba::TRANSPARENT)
                .z_index(Layer::Modal.z());
            if !close_on_backdrop.get() {
                s = s.pointer_events(PointerEvents::None);
            }
            Some(s)
        })))
        .build();

    let content_mods = {
        let cleanup_key = Rc::clone(&cleanup);
        let ctx_key = dialog_ctx.clone();
        move || {
            let mut mods = html_dialog_mod(move || {
                let theme = use_theme();
                let is_open = open.get();
                let return_focus = previous_focus
                    .get()
                    .filter(|pf| !pf.is_empty())
                    .map(Cow::into_owned);
                (
                    is_open,
                    OverlaySpec::modal(
                        is_open,
                        close_on_backdrop.get(),
                        close_on_escape.get(),
                        theme.scrim,
                    )
                    .with_return_focus_id(return_focus),
                    Vec::new(),
                )
            });
            mods.push(InteractionProps::new().focusable(true).tab_index(-1i16));
            let cleanup_k = Rc::clone(&cleanup_key);
            let ctx_k = ctx_key.clone();
            mods.push(TypedEventModifier::<Interaction> {
                event: InteractionEvent::KeyDown,
                listener: Rc::new(move |cx| {
                    if !ctx_k.as_ref().is_some_and(|c| c.is_latch_open()) {
                        return;
                    }
                    let ev = cx.event();
                    if ev.key() == "Tab" {
                        let Some(root_id) = root_node.get() else {
                            return;
                        };
                        let target_node = cx.target();
                        let current_node = (target_node != root_id)
                            .then_some(target_node)
                            .or_else(|| untrack(|| focused_node.get()));
                        let outcome = trap.with_mut(|t| {
                            t.handle_key_in_store(
                                cx.store(),
                                root_id,
                                current_node,
                                "Tab",
                                ev.shift(),
                            )
                        });
                        if let FocusTrapAction::FocusChanged(next_id) = outcome {
                            let next_node = trap.with_untracked(|t| t.active_node());
                            cx.prevent_default();
                            cx.stop_propagation();
                            let _ = focused_node.try_set(next_node);
                            cleanup_k.borrow_mut().active_focus = Some(next_id.clone());
                            notify_focus_scope(&next_id);
                            if let Some(nn) = next_node {
                                focus_ctrl.focus_node(nn, Some(&next_id));
                            }
                            if let Some(handler) = on_focus_change {
                                let _ = handler.try_call(Some(next_id));
                            }
                        }
                    }
                }),
            });
            mods
        }
    };

    let content = PrimitiveDialogContent::builder()
        .node_ref(root_node)
        .test_id(base_id)
        .data_slot("alert-dialog-root")
        .accessibility_label(OptTextProp::Derived(Box::new(move || {
            accessibility_label.get()
        })))
        .aria_controls(OptTextProp::Derived(Box::new(move || {
            trap.with(|t| t.active_dom_id().map(|s| Cow::Owned(s.to_owned())))
        })))
        .class(Prop::Derived(Box::new(move || {
            merge_slot_and_class(resolve_slots().root, slot_root.clone(), class.get())
        })))
        .nv_style(OptProp::Derived(Box::new(move || {
            Some(
                TypedStyle::new()
                    .z_index(Layer::Modal.z() + 1)
                    .focus_mark_none()
                    .merge_opt(nv_style.get().as_ref()),
            )
        })))
        .with(content_mods)
        .children(ChildrenFn::new(move || {
            let tid_str = title_tid.clone();
            let did_str = desc_tid.clone();
            let cid_str = cancel_id.clone();
            let ok_id_str = confirm_id.clone();
            let cleanup_focus = Rc::clone(&cleanup);
            let children_fn = children.clone();
            let sh = slot_header.clone();
            let st = slot_title.clone();
            let sd = slot_description.clone();
            let sc = slot_content.clone();
            let sf = slot_footer.clone();

            let header = Node::new()
                .data_slot("alert-dialog-header")
                .class(move || resolve_slots().header.merge(sh.clone()))
                .child(
                    PrimitiveDialogTitle::builder()
                        .test_id(tid_str)
                        .data_slot("alert-dialog-title")
                        .class(Prop::Derived(Box::new(move || {
                            resolve_slots().title.merge(st.clone())
                        })))
                        .children(AnyView::new(Text(move || title.get())))
                        .build(),
                )
                .child(Show::new(
                    move || description.get().is_some_and(|s| !s.is_empty()),
                    move || {
                        let did = did_str.clone();
                        let sd = sd.clone();
                        PrimitiveDialogDescription::builder()
                            .test_id(did)
                            .data_slot("alert-dialog-description")
                            .class(Prop::Derived(Box::new(move || {
                                resolve_slots().description.merge(sd.clone())
                            })))
                            .children(AnyView::new(Text(move || {
                                description.get().unwrap_or(Cow::Borrowed(""))
                            })))
                            .build()
                    },
                ));

            let body_slot = children_fn.map(|render_body| {
                Node::new()
                    .data_slot("alert-dialog-content")
                    .class(move || resolve_slots().content.merge(sc.clone()))
                    .child(render_body.call())
            });

            let cancel_btn = Button::builder()
                .id(cid_str.clone())
                .test_id(cid_str.clone())
                .variant(ButtonVariant::Outline)
                .label(TextProp::Derived(Box::new(move || cancel_label.get())))
                .on_press(handle_cancel)
                .with({
                    let cid_focus = cid_str;
                    let cleanup_c = Rc::clone(&cleanup_focus);
                    move || {
                        let mut list = ModifierList::new();
                        list.push(InteractionProps::new().autofocus(move || {
                            resolved_initial() == AlertDialogInitialFocus::Cancel
                        }));
                        let cid_f = cid_focus.clone();
                        let cl = Rc::clone(&cleanup_c);
                        list.push(TypedEventModifier::<Interaction> {
                            event: InteractionEvent::Focus,
                            listener: Rc::new(move |cx| {
                                let _ = focused_node.try_set(Some(cx.current_target()));
                                cl.borrow_mut().active_focus = Some(cid_f.clone());
                            }),
                        });
                        list
                    }
                })
                .build();

            let confirm_btn = Button::builder()
                .id(ok_id_str.clone())
                .test_id(ok_id_str.clone())
                .variant(Prop::Derived(Box::new(move || {
                    if destructive.get() {
                        ButtonVariant::Destructive
                    } else {
                        ButtonVariant::Primary
                    }
                })))
                .label(TextProp::Derived(Box::new(move || confirm_label.get())))
                .on_press(handle_confirm)
                .with({
                    let ok_focus = ok_id_str;
                    let cleanup_ok = Rc::clone(&cleanup_focus);
                    move || {
                        let mut list = ModifierList::new();
                        list.push(InteractionProps::new().autofocus(move || {
                            resolved_initial() == AlertDialogInitialFocus::Confirm
                        }));
                        let ok_f = ok_focus.clone();
                        let cl = Rc::clone(&cleanup_ok);
                        list.push(TypedEventModifier::<Interaction> {
                            event: InteractionEvent::Focus,
                            listener: Rc::new(move |cx| {
                                let _ = focused_node.try_set(Some(cx.current_target()));
                                cl.borrow_mut().active_focus = Some(ok_f.clone());
                            }),
                        });
                        list
                    }
                })
                .build();

            let footer = Node::new()
                .data_slot("alert-dialog-footer")
                .class(move || resolve_slots().footer.merge(sf.clone()))
                .child(cancel_btn)
                .child(confirm_btn);

            let cleanup_sync = Rc::clone(&cleanup);
            register_trap_cleanup(trap, Rc::clone(&cleanup), focus_scope);
            let focus_sync =
                LiveFocusTrapSync::new(open, root_node, move |store, root, is_open| {
                    if is_open && !trap.with_untracked(|t| t.is_open()) {
                        let prev = untrack(|| previous_focus.get())
                            .filter(|pf| !pf.is_empty())
                            .map(Cow::into_owned)
                            .or_else(current_focused_id);
                        let initial =
                            trap.with_mut(|t| t.activate_in_store(store, root, prev.clone()));
                        let init_node = trap.with_untracked(|t| t.active_node());
                        let prev_node = trap.with_untracked(|t| t.previous_focus_node());
                        let _ = focused_node.try_set(init_node);
                        {
                            let mut c = cleanup_sync.borrow_mut();
                            c.active = true;
                            c.trap_root = Some(root);
                            c.previous_focus = prev;
                            c.previous_focus_node = prev_node;
                            c.active_focus = initial.clone();
                        }
                        if let Some(ref fid) = initial {
                            notify_focus_scope(fid);
                            focus_ctrl.focus_and_scroll_id(fid, false);
                        }
                        if let Some(handler) = on_focus_change {
                            let _ = handler.try_call(initial);
                        }
                    } else if !is_open && trap.with_untracked(|t| t.is_open()) {
                        let _ = focused_node.try_set(None);
                        let restored = trap.with_mut(|t| t.deactivate_in_store(store));
                        {
                            let mut c = cleanup_sync.borrow_mut();
                            c.active = false;
                            c.trap_root = None;
                            c.previous_focus = None;
                            c.previous_focus_node = None;
                            c.active_focus = None;
                        }
                        if let Some(ref fid) = restored {
                            notify_focus_scope_restored(fid);
                            focus_ctrl.restore_focus_id(fid);
                        }
                        if let Some(handler) = on_focus_change {
                            let _ = handler.try_call(restored);
                        }
                    }
                });

            AnyView::new((header, body_slot, footer, focus_sync))
        }))
        .build();

    AnyView::new((backdrop, content))
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    use nativeview_abi::{FrameId, SurfaceId};
    use nativeview_reactive::Signal;
    use nativeview_view::{ReactiveSurface, view};

    use crate::focus::FocusScopeProvider;
    use crate::theme::{Theme, ThemeProvider};
    use crate::{AlertDialog, Button, Dialog};

    #[test]
    fn alert_dialog_close_validates_return_focus_under_outer_modal_and_restores_when_unblocked() {
        nativeview_tables::tables::register_core_tables();
        let outer_sig: Rc<Cell<Option<Signal<bool>>>> = Rc::new(Cell::new(None));
        let alert_sig: Rc<Cell<Option<Signal<bool>>>> = Rc::new(Cell::new(None));
        let focus_log: Rc<RefCell<Vec<Option<String>>>> = Rc::new(RefCell::new(Vec::new()));
        let (outer_cap, alert_cap, log_cap) = (
            Rc::clone(&outer_sig),
            Rc::clone(&alert_sig),
            Rc::clone(&focus_log),
        );

        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            let outer_open = Signal::new(true);
            let alert_open = Signal::new(true);
            outer_cap.set(Some(outer_open));
            alert_cap.set(Some(alert_open));
            let log_cb = Rc::clone(&log_cap);
            view! {
                ThemeProvider(theme: Theme::default()) {
                    FocusScopeProvider {
                        Button(id: "bg-trigger", test_id: "bg-trigger", label: "Background")
                        Dialog(open: outer_open, test_id: "outer-dlg", title: "Outer") {
                            Button(id: "outer-btn", test_id: "outer-btn", label: "Outer action")
                        }
                        AlertDialog(
                            open: alert_open,
                            title: "Confirm delete",
                            previous_focus: "bg-trigger",
                            test_id: "nested-alert",
                            on_open_change: move |v| alert_open.set(v),
                            on_focus_change: move |f| log_cb.borrow_mut().push(f),
                        )
                    }
                }
            }
        });

        let _ = surface.reconcile(FrameId(1));
        assert_eq!(
            focus_log.borrow().last().and_then(|s| s.as_deref()),
            Some("nested-alert-cancel")
        );

        // Closing nested AlertDialog while outer modal is open must NOT restore focus to inert bg-trigger.
        surface.run_in_runtime(|| alert_sig.get().expect("alert").set(false));
        let _ = surface.reconcile(FrameId(2));
        assert_eq!(
            focus_log.borrow().last(),
            Some(&None),
            "closing nested AlertDialog under an active outer modal must not hijack focus to inert background trigger"
        );

        // Close outer modal, reopen and close AlertDialog: bg-trigger is now live and non-inert, so focus restores.
        surface.run_in_runtime(|| {
            outer_sig.get().expect("outer").set(false);
            alert_sig.get().expect("alert").set(true);
        });
        let _ = surface.reconcile(FrameId(3));
        surface.run_in_runtime(|| alert_sig.get().expect("alert").set(false));
        let _ = surface.reconcile(FrameId(4));
        assert_eq!(
            focus_log.borrow().last().and_then(|s| s.as_deref()),
            Some("bg-trigger"),
            "closing AlertDialog with no remaining modal must restore validated previous_focus"
        );
    }
}
