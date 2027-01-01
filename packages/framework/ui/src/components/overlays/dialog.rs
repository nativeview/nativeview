//! Accessible modal [`Dialog`] / [`Modal`] overlay emitting native HTML5 `<dialog closedby="...">`
//! and Invoker Commands on Web while preserving native Skia/Headless [`FocusTrap`]
//! (`Tab`/`Shift+Tab` wrap-around + focus restoration), [`SheetPresenter`] subtle background
//! scaling (honoring reduced motion), automatic bottom-sheet presentation below the compact
//! breakpoint (`responsive: true`), and backdrop scrim dismissal.

use std::borrow::Cow;
use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{EdgeInsets, InteractionEvent};
use nativeview_interop::traits::{ContainerSize, HostToolkit, PointerKind, ReducedMotion, SizeClass, use_trait};
use nativeview_primitives::sheet::{
    DragHandoff, PresenterEffectConfig, SheetDetent, SheetEdge, SheetSnapOutcome, SheetState,
    SheetToken, use_sheet_presenter,
};
use nativeview_reactive::{Callback, LocalSignal, StoredValue, create_effect, on_cleanup, untrack};
use nativeview_style::{SlotRecipe, StyleSpec, TypedStyle};
use nativeview_tables::shape::{CornerKind, CornerSpec};
use nativeview_tables::tables::{AriaRole, Display, Side};
use nativeview_tables::{LayoutDirection, PositionMode};
use nativeview_view::{
    AnyView, AriaProps, ChildrenFn, ModifierList, Node, OptProp, OptTextProp, Prop, Show, Text,
    View, component, use_node_rect_when, use_node_ref, use_safe_area_insets,
};

use crate::components::interactive::{InteractionProps, use_instance_id};
use nativeview_primitives::pan::{PanPhase, pan_modifier};
use crate::focus::{
    FocusTrap, FocusTrapAction, current_focused_id, notify_focus_scope, use_focus_scope,
};
use crate::parts::{
    OverlaySpec, TrapCleanupState, register_trap_cleanup, use_modal_close_latch_with,
};
use crate::recipes::{
    DialogRecipe, DialogRecipeProps, DialogSlots, merge_slot_and_class, try_use_recipe_theme,
};
use crate::theme::{Layer, use_theme};
use crate::parts::sheet::chrome::with_more_padding;
use nativeview_primitives::LiveFocusTrapSync;
use nativeview_primitives::focus::notify_focus_scope_restored;

/// Where people tap with a finger, a dialog keeps the focus itself: its first field would open the on-screen keyboard over what
/// the dialog says. A field that is the point of the dialog asks for the focus with `autofocus`.
pub fn focus_stays_on_dialog() -> bool {
    use_trait::<PointerKind>() == PointerKind::Coarse
}

/// Accessible modal dialog emitting native HTML5 `<dialog closedby="...">` + Invoker Commands
/// on Web while preserving native Skia/Headless [`FocusTrap`] (`Tab`/`Shift+Tab` wrap-around +
/// focus restoration), subtle [`SheetPresenter`] background scale (honoring reduced motion),
/// responsive bottom-sheet presentation below the compact breakpoint, and backdrop scrim dismissal.
///
/// As a bottom sheet the dialog adds the safe area to the padding of its recipe, so that its content keeps its distance to the
/// edges of the screen on every device.
///
/// With a mouse or a keyboard the first element of the dialog that takes the focus gets it. On a touch screen the dialog keeps
/// the focus itself, because a focused field opens the on-screen keyboard. If writing is the point of the dialog, set
/// `autofocus` on the field: it then gets the focus on every device.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Dialog(
    open: Prop<bool>,
    #[prop(default)] id: OptTextProp,
    #[prop(default)] title: OptTextProp,
    #[prop(default)] description: OptTextProp,
    #[prop(default)] trigger_label: OptTextProp,
    #[prop(default)] close_label: OptTextProp,
    #[prop(default = false)] keep_mounted: bool,
    #[prop(default = true)] responsive: Prop<bool>,
    #[prop(default)] presenter_effect: OptProp<PresenterEffectConfig>,
    #[prop(default)] previous_focus: OptTextProp,
    #[prop(default = true)] close_on_escape: Prop<bool>,
    #[prop(default = true)] close_on_backdrop: Prop<bool>,
    #[prop(optional, strip_option, into)] on_open_change: Option<Callback<bool>>,
    #[prop(optional, strip_option, into)] on_close: Option<Callback<()>>,
    #[prop(optional, strip_option, into)] on_focus_change: Option<Callback<Option<String>>>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] slots: DialogSlots,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: ChildrenFn,
) -> impl View {
    let open_copy = open.into_copy();
    let responsive_copy = responsive.into_copy();
    let presenter_eff_copy = presenter_effect.into_copy();
    let title_copy = title.into_copy();
    let desc_copy = description.into_copy();
    let trigger_copy = trigger_label.into_copy();
    let close_copy = close_label.into_copy();
    let prev_focus_copy = previous_focus.into_copy();
    let close_esc_copy = close_on_escape.into_copy();
    let close_bd_copy = close_on_backdrop.into_copy();
    let a11y_copy = accessibility_label.into_copy();
    let class_copy = class.into_copy();
    let nv_style_copy = nv_style.into_copy();
    let recipe_theme = try_use_recipe_theme();
    let DialogSlots {
        root: slot_root,
        trigger: slot_trigger,
        title: slot_title,
        description: slot_description,
        close: slot_close,
        ..
    } = slots;

    let is_bottom_sheet =
        move || responsive_copy.get() && matches!(use_trait::<SizeClass>(), SizeClass::Compact);

    let resolve_dialog_slots = move || {
        let props = DialogRecipeProps {
            compact: matches!(use_trait::<SizeClass>(), SizeClass::Compact),
        };
        match recipe_theme {
            Some(sig) => sig.with(|rt| rt.resolve_dialog(&props)),
            None => DialogRecipe.resolve_slots(&props),
        }
    };

    let id_init = untrack(|| id.get()).map(Cow::into_owned);
    let tid_init = untrack(|| test_id.get()).map(Cow::into_owned);
    let base_id = use_instance_id("nv-dialog", tid_init.as_deref());
    let dialog_id = id_init
        .as_deref()
        .filter(|s| !s.is_empty())
        .unwrap_or(&base_id)
        .to_owned();
    let trigger_id = format!("{base_id}-trigger");
    let close_btn_id = format!("{base_id}-close");
    let title_id_str = format!("{base_id}-title");
    let desc_id_str = format!("{base_id}-description");

    // Register with enclosing `SheetPresenter` so opening a Dialog subtly scales the background
    // workspace (matching `Sheet`, honoring `ReducedMotion`).
    let presenter = use_sheet_presenter();
    let presenter_token = StoredValue::new(Option::<SheetToken>::None);
    let sync_presenter = move |is_open: bool, drag_progress: Option<f32>| {
        let Some(p) = presenter else { return };
        let compact_sheet = untrack(is_bottom_sheet);
        let eff = untrack(|| presenter_eff_copy.get()).or(Some(if compact_sheet {
            PresenterEffectConfig::CARD
        } else {
            PresenterEffectConfig::DIALOG
        }));
        if is_open {
            let prog = drag_progress.unwrap_or(1.0).clamp(0.0, 1.0);
            if let Some(tok) = presenter_token.get() {
                p.update(tok, Side::Bottom, prog, eff);
            } else {
                let tok = p.register(Side::Bottom, prog, eff);
                presenter_token.set(Some(tok));
            }
        } else if let Some(tok) = presenter_token.try_write(Option::take).ok().flatten() {
            let is_live = untrack(|| use_trait::<HostToolkit>() != HostToolkit::Headless);
            p.unregister(tok, is_live);
        }
    };
    if untrack(|| open_copy.get()) {
        sync_presenter(true, None);
    }
    on_cleanup(move || {
        if let Some(p) = presenter
            && let Some(tok) = presenter_token.try_write(Option::take).ok().flatten()
        {
            p.unregister(tok, true);
        }
    });

    let focus_scope = use_focus_scope();
    let cleanup = Rc::new(RefCell::new(TrapCleanupState {
        on_focus_change,
        ..TrapCleanupState::default()
    }));
    let trap = LocalSignal::new(FocusTrap::default());

    // `LiveFocusTrapSync` handles live `NodeStore` activation & `keep_mounted` close validation;
    // `register_trap_cleanup` validates return focus against `cx.tx.store()` on unmount.
    let latch = use_modal_close_latch_with(open_copy, move |is_open| {
        sync_presenter(is_open, None);
    });

    let dismiss = Callback::new(move |()| {
        if !latch.is_open() {
            return;
        }
        let _ = latch.close(on_open_change);
        if let Some(handler) = on_close {
            let _ = handler.try_call(());
        }
    });

    let controlled = on_open_change.is_some();
    let has_invoker = untrack(|| trigger_copy.get()).is_some() || trigger_copy.is_reactive();

    let dialog_id_for_node = dialog_id.clone();
    let build_dialog_node = move |extra_with: Option<ModifierList>| {
        let dlg_id = dialog_id_for_node.clone();
        let b_id = base_id.clone();
        let tid_str = title_id_str.clone();
        let did_str = desc_id_str.clone();
        let cbtn_id = close_btn_id.clone();
        let cleanup_key = Rc::clone(&cleanup);
        let children = children.clone();
        let sr = slot_root.clone();
        let st = slot_title.clone();
        let sd = slot_description.clone();
        let sc = slot_close.clone();
        let panel_ref = use_node_ref();
        let panel_rect = use_node_rect_when(panel_ref, move || open_copy.get());
        let inner_scroll = StoredValue::new(0.0f32);
        let compact_sheet = LocalSignal::new(untrack(|| {
            let cs = use_trait::<ContainerSize>();
            let vp_h = if cs.height.is_finite() && cs.height > 100.0 {
                cs.height
            } else {
                800.0
            };
            SheetState::new(SheetEdge::Bottom, &[SheetDetent::FitContent], 0, vp_h)
                .with_dismissible(close_bd_copy.get())
                .with_reduced_motion(use_trait::<ReducedMotion>())
                .with_open_immediate(true)
        }));
        // Sync live viewport height, measured height, dismissibility, reduced motion, reset
        // `compact_sheet` on every logical reopen (so keep_mounted / built-in trigger never
        // reopens translated offscreen after an accepted swipe dismiss), and cancel active drags
        // when leaving the compact breakpoint.
        create_effect(move || {
            let is_open = open_copy.get();
            let cs = use_trait::<ContainerSize>();
            let vp_h = if cs.height.is_finite() && cs.height > 100.0 {
                cs.height
            } else {
                800.0
            };
            let measured = panel_rect.get().map(|r| r.height);
            let dis = close_bd_copy.get();
            let rm = use_trait::<ReducedMotion>();
            let in_sheet = is_bottom_sheet();
            compact_sheet.with_mut(|s| {
                s.set_reduced_motion(rm);
                s.set_content_extent(measured);
                s.sync_config(
                    SheetEdge::Bottom,
                    &[SheetDetent::FitContent],
                    vp_h,
                    dis,
                    None,
                );
                if is_open && (!s.is_open() || (!in_sheet && s.is_dragging())) {
                    let _ = s.cancel_pending_drag();
                    s.open_at(0, false);
                }
            });
            if is_open {
                sync_presenter(true, None);
            }
        });

        let dialog_mod = crate::parts::html_dialog_mod(move || {
            let theme = use_theme();
            let is_open = open_copy.get();
            let return_focus = prev_focus_copy
                .get()
                .filter(|pf| !pf.is_empty())
                .map(Cow::into_owned);
            (
                is_open,
                OverlaySpec::modal(
                    is_open,
                    close_bd_copy.get(),
                    close_esc_copy.get(),
                    theme.scrim,
                )
                .with_return_focus_id(return_focus),
                Vec::new(),
            )
        });

        let sheet_grabber = Show::new(is_bottom_sheet, move || {
            Node::new()
                .data_slot("dialog-handle")
                .aria(AriaProps::new().hidden(true))
                .style(move || {
                    TypedStyle::new()
                        .width_pct(100.0)
                        .flex_row()
                        .justify_content(nativeview_abi::FlexJustify::Center)
                        .padding_y(4.0)
                })
                .child(Node::new().style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .min_width_px(36.0)
                        .min_height_px(4.0)
                        .border_radius(999.0)
                        .bg(theme.border.strong)
                }))
        });

        let compact_pan = pan_modifier(move |pan| {
            if !untrack(is_bottom_sheet) || !untrack(|| close_bd_copy.get()) {
                return;
            }
            match pan.phase {
                PanPhase::Start => {
                    compact_sheet.with_mut(|s| s.begin_drag(false));
                }
                PanPhase::Move => {
                    let moved = compact_sheet.with_mut(|s| {
                        matches!(
                            s.update_drag_2d(
                                LayoutDirection::Ltr,
                                pan.total_dx,
                                pan.total_dy,
                                inner_scroll.get(),
                            ),
                            DragHandoff::SheetMoved { .. }
                        )
                    });
                    if moved {
                        let prog = compact_sheet.with_untracked(|s| s.progress());
                        sync_presenter(true, Some(prog));
                    }
                }
                PanPhase::Cancel => {
                    compact_sheet.with_mut(|s| {
                        let _ = s.cancel_pending_drag();
                        s.open_at(0, false);
                    });
                    sync_presenter(true, Some(1.0));
                }
                PanPhase::End => {
                    if !compact_sheet.with_untracked(|s| s.is_dragging()) {
                        let _ = compact_sheet.with_mut(|s| s.cancel_pending_drag());
                        return;
                    }
                    let outcome = compact_sheet
                        .with_mut(|s| s.end_drag_2d(LayoutDirection::Ltr, pan.vx, pan.vy, false));
                    if matches!(outcome, SheetSnapOutcome::Dismissed) {
                        let _ = dismiss.try_call(());
                        // If parent vetoed dismiss (`open` stays true), restore sheet cleanly.
                        if untrack(|| open_copy.get()) {
                            compact_sheet.with_mut(|s| s.open_at(0, false));
                            sync_presenter(true, Some(1.0));
                        }
                    } else {
                        compact_sheet.with_mut(|s| s.open_at(0, false));
                        sync_presenter(true, Some(1.0));
                    }
                }
            }
        });

        let tid_for_aria = tid_str.clone();
        let did_for_aria = did_str.clone();

        let title_view = Show::new(
            move || title_copy.get().is_some(),
            move || {
                let tid = tid_str.clone();
                let st = st.clone();
                Text(move || title_copy.get().unwrap_or(Cow::Borrowed("")))
                    .debug_id(tid.clone())
                    .test_id(tid)
                    .data_slot("dialog-title")
                    .class(move || resolve_dialog_slots().title.merge(st.clone()))
            },
        );

        let desc_view = Show::new(
            move || desc_copy.get().is_some(),
            move || {
                let did = did_str.clone();
                let sd = sd.clone();
                Text(move || desc_copy.get().unwrap_or(Cow::Borrowed("")))
                    .debug_id(did.clone())
                    .test_id(did)
                    .data_slot("dialog-description")
                    .class(move || resolve_dialog_slots().description.merge(sd.clone()))
            },
        );

        let close_btn_view = Show::new(
            move || close_copy.get().is_some(),
            move || {
                let cbtn = cbtn_id.clone();
                let sc = sc.clone();
                let cinv = crate::parts::html_invoker_mod(
                    OptTextProp::Static(Some(Cow::Borrowed("button"))),
                    OptTextProp::default(),
                    OptTextProp::default(),
                    OptTextProp::Static((!controlled).then_some(Cow::Borrowed("close"))),
                    OptTextProp::Static((!controlled).then(|| Cow::Owned(dlg_id.clone()))),
                    OptTextProp::default(),
                    OptTextProp::default(),
                );
                crate::components::actions::Pressable::builder()
                    .test_id(cbtn)
                    .data_slot("dialog-close")
                    .class(Prop::Derived(Box::new(move || {
                        resolve_dialog_slots().close.merge(sc.clone())
                    })))
                    .with(cinv)
                    .on_press(dismiss)
                    .children(Text(move || close_copy.get().unwrap_or(Cow::Borrowed(""))))
                    .build()
            },
        );

        let cleanup_sync = Rc::clone(&cleanup);
        // Register inside the panel scope so both `Show` unmount (`keep_mounted: false`) and
        // full component unmount run store-validated return-focus cleanup cleanly.
        register_trap_cleanup(trap, Rc::clone(&cleanup), focus_scope);
        let focus_sync =
            LiveFocusTrapSync::new(open_copy, panel_ref, move |store, root, is_open| {
                if is_open && !trap.with_untracked(|t| t.is_open()) {
                    let prev = untrack(|| prev_focus_copy.get())
                        .filter(|pf| !pf.is_empty())
                        .map(Cow::into_owned)
                        .or_else(current_focused_id);
                    let initial_focus =
                        trap.with_mut(|t| t.activate_in_store(store, root, prev.clone()));
                    let prev_node = trap.with_untracked(|t| t.previous_focus_node());
                    {
                        let mut c = cleanup_sync.borrow_mut();
                        c.active = true;
                        c.trap_root = Some(root);
                        c.previous_focus = prev;
                        c.previous_focus_node = prev_node;
                        c.active_focus = initial_focus.clone();
                    }
                    if let Some(ref fid) = initial_focus {
                        notify_focus_scope(fid);
                    }
                    if let Some(handler) = on_focus_change {
                        let _ = handler.try_call(initial_focus);
                    }
                } else if !is_open && trap.with_untracked(|t| t.is_open()) {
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
                    }
                    if let Some(handler) = on_focus_change {
                        let _ = handler.try_call(restored);
                    }
                }
            });

        let mut node = Node::new()
            .node_ref(panel_ref)
            .debug_id(dialog_id_for_node.clone())
            .test_id(b_id)
            .data_slot("dialog-root")
            .with(dialog_mod)
            .with(compact_pan)
            .on_scroll(move |cx| inner_scroll.set(cx.event().y().max(0.0)))
            .aria(
                AriaProps::new()
                    .role(AriaRole::Dialog)
                    .label(OptTextProp::Derived(Box::new(move || a11y_copy.get())))
                    .modal(true)
                    .labelled_by(OptTextProp::Derived(Box::new(move || {
                        title_copy.get().map(|_| Cow::Owned(tid_for_aria.clone()))
                    })))
                    .described_by(OptTextProp::Derived(Box::new(move || {
                        desc_copy.get().map(|_| Cow::Owned(did_for_aria.clone()))
                    })))
                    .controls(OptTextProp::Derived(Box::new(move || {
                        trap.with(|t| t.active_dom_id().map(|s| Cow::Owned(s.to_owned())))
                    }))),
            )
            .with(InteractionProps::new().focusable(true).tab_index(-1i16).autofocus(focus_stays_on_dialog))
            .class(move || {
                let root = merge_slot_and_class(resolve_dialog_slots().root, sr.clone(), class_copy.get());
                if !is_bottom_sheet() {
                    return root;
                }
                let safe = use_safe_area_insets();
                with_more_padding(&root, EdgeInsets { top: 0.0, right: safe.right, bottom: safe.bottom, left: safe.left })
            })
            .style(move || {
                let mut s = TypedStyle::new().z_index(Layer::Modal.z() + 1).focus_mark_none();
                if is_bottom_sheet() {
                    let theme = use_theme();
                    let r = CornerSpec::new(theme.radius.lg.max(16.0), CornerKind::Squircle);
                    let sq = CornerSpec::new(0.0, CornerKind::Round);
                    s = s
                        .position(PositionMode::Fixed)
                        .inset_left_px(0.0)
                        .inset_right_px(0.0)
                        .inset_bottom_px(0.0)
                        .width_pct(100.0)
                        .max_width_pct(100.0)
                        .max_height_pct(90.0)
                        .corners(r, r, sq, sq);
                    let dy = compact_sheet.with(|sh| sh.translate_xy(LayoutDirection::Ltr).1);
                    if dy > 0.5 && !use_trait::<ReducedMotion>() {
                        s = s.translate_y(dy);
                    }
                }
                s.merge_opt(nv_style_copy.get().as_ref())
            })
            .on_press(move |cx| cx.stop_propagation())
            .on_custom("close", move |_| {
                let _ = dismiss.try_call(());
            })
            .on_key(InteractionEvent::KeyDown, move |cx| {
                if !latch.is_open() {
                    return;
                }
                let ev = cx.event();
                if ev.key() == "Tab" {
                    let shift = ev.shift();
                    let root = cx.current_target();
                    let focused = Some(cx.target());
                    let outcome = trap.with_mut(|t| {
                        t.handle_key_in_store(cx.store(), root, focused, "Tab", shift)
                    });
                    if let FocusTrapAction::FocusChanged(next_id) = outcome {
                        cx.stop_propagation();
                        cleanup_key.borrow_mut().active_focus = Some(next_id.clone());
                        notify_focus_scope(&next_id);
                        if let Some(handler) = on_focus_change {
                            let _ = handler.try_call(Some(next_id));
                        }
                    }
                }
            })
            .child(sheet_grabber)
            .child(title_view)
            .child(desc_view)
            .child(children.call())
            .child(close_btn_view)
            .child(focus_sync);
        if let Some(m) = extra_with {
            node = node.with(m);
        }
        node
    };

    if has_invoker || keep_mounted {
        let trig_view = Show::new(
            move || trigger_copy.get().is_some(),
            move || {
                let tid = trigger_id.clone();
                let tinv = crate::parts::html_invoker_mod(
                    OptTextProp::Static(Some(Cow::Borrowed("button"))),
                    OptTextProp::default(),
                    OptTextProp::default(),
                    OptTextProp::Static((!controlled).then_some(Cow::Borrowed("show-modal"))),
                    OptTextProp::Static((!controlled).then(|| Cow::Owned(dialog_id.clone()))),
                    OptTextProp::default(),
                    OptTextProp::default(),
                );
                let strig = slot_trigger.clone();
                let mut pb = crate::components::actions::Pressable::builder()
                    .id(tid.clone())
                    .test_id(tid)
                    .data_slot("dialog-trigger")
                    .class(Prop::Derived(Box::new(move || {
                        resolve_dialog_slots().trigger.merge(strig.clone())
                    })))
                    .with(tinv)
                    .children(Text(move || {
                        trigger_copy.get().unwrap_or(Cow::Borrowed(""))
                    }));
                if let Some(handler) = on_open_change {
                    pb = pb.on_press(move |()| {
                        let _ = handler.try_call(true);
                    });
                }
                pb.build()
            },
        );
        let dlg = build_dialog_node(Some(with));
        AnyView::new(Node::new().child(trig_view).child(dlg))
    } else if with.is_empty() {
        AnyView::new(Show::new(open_copy, move || build_dialog_node(None)))
    } else {
        AnyView::new(
            Node::new()
                .style(TypedStyle::new().display(Display::Contents))
                .with(with)
                .child(Show::new(open_copy, move || build_dialog_node(None))),
        )
    }
}

/// Alias for [`Dialog`] supporting modal dialog ergonomics (`Modal(open: ...)`).
pub use Dialog as Modal;
