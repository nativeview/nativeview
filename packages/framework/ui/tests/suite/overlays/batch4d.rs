//! Comprehensive TDD coverage for Batch 4D — Wave 2 Root D:
//! 1. `OverlayLayer::Toast` hoisted above `OverlayLayer::Modal` + Sonner-grade `ToastController`
//!    (keyed in-place updates, `Loading`, dual `action`+`cancel`, corner swipe, reactive ARIA
//!    priority, `ToastAction` callback equality, `UndoToastBridge` surviving row unmount for BOTH
//!    Undo and deferred Commit without manual scoping).
//! 2. Non-modal `Sheet` beside live lists (background shortcut fires, reactive modality toggle
//!    blocks shortcuts & locks scroll), `Dialog` background `SheetPresenter` scale + compact
//!    bottom-sheet presentation, and modal scroll lock cancelling active latched scroll gestures.
//! 3. Custom triggers, `PopoverAnchor`, `PopoverArrow`/`TooltipArrow` (with RTL), rich unified
//!    reactive `MenuItem` model across `DropdownMenu` and `ContextMenu` (including trigger-focused
//!    keyboard submenu open), rich `Tooltip`, and end-to-end Escape focus-return suppression.
//! 4. Origin-aware, C0-continuous interruptible, frequency-gated `OverlayMotionState` + 0-alloc
//!    steady state (`step`, `frame`, `write_frame_tables`, and reactive `ToastController::tick`).

use std::cell::Cell;
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

use nativeview_abi::{
    EventBatchBuf, EventFlags, FrameId, InteractionEvent, KeyEventInput, PointerEventInput,
    SurfaceId, TimestampUs,
};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_engine::Viewport as EngineViewport;
use nativeview_interop::traits::{
    ContainerSize, Locale, ReactiveTraitStore, ReducedMotion, SizeClass, TraitStore,
};
use nativeview_layout::{
    close_request_owner, LaidOutScene, PressOutcome, ScrollBoundsLookup, ScrollContainerCtx,
    ScrollDeltaResult, ScrollGestureEnd, ScrollInputKind, ScrollOffsets, ScrollPhysicsEngine,
    ScrollTimestampMs, ScrollTouchPhase, TaffyStoreLayout, top_layer_press,
};
use nativeview_primitives::hover_intent::clear_focus_return_suppression;
use nativeview_reactive::{LocalSignal, Signal};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{
    Accessibility, AriaLive, AriaRole, AriaTriState, Layout, Overflow, Overlay, OverlayFlags,
    OverlayLayer, Position, ScrollAxes, Transform,
};
use nativeview_tables::TestIdExt;
use nativeview_test_support::measure_allocs;
use nativeview_ui::prelude::*;
use nativeview_view::{
    AnyView, ChildrenFn, LazyChildren, Node, ReactiveSurface, ScrollProps, Show, Text,
    TraitProvider, view,
};

use crate::common::UiHarness;

struct LatchingScrollSpy {
    latched: Option<NodeId>,
    cancel_count: Arc<AtomicU32>,
}

impl ScrollPhysicsEngine for LatchingScrollSpy {
    fn on_gesture_start(&mut self, _: &NodeStore, _: &dyn ScrollBoundsLookup, start: NodeId, _: ScrollTimestampMs) {
        self.latched = Some(start);
    }
    fn latched_target(&self) -> Option<NodeId> { self.latched }
    fn on_scroll_delta(&mut self, ctx: &ScrollContainerCtx<'_>, dx: f32, dy: f32, _: ScrollInputKind, out: &mut ScrollDeltaResult) {
        let ny = (ctx.offset.1 + dy).clamp(0.0, ctx.max_offset.1);
        let moved_y = (ny - ctx.offset.1).abs() > 1e-4;
        out.next_offset = (ctx.offset.0, ny);
        out.remaining = (dx, dy - (ny - ctx.offset.1));
        (out.consumed_y, out.clamped_changed, out.visual_changed) = (moved_y, moved_y, moved_y);
    }
    fn on_gesture_end(&mut self, _: &NodeStore, _: &dyn ScrollBoundsLookup, _: &mut ScrollOffsets, _: ScrollTimestampMs, end: ScrollGestureEnd, _: &mut Vec<NodeId>, _: &mut Vec<NodeId>) {
        self.latched = None;
        if end.cancelled { self.cancel_count.fetch_add(1, Ordering::Relaxed); }
    }
    fn step(&mut self, _: &NodeStore, _: &dyn ScrollBoundsLookup, _: &mut ScrollOffsets, _: f32, _: &mut Vec<NodeId>, _: &mut Vec<NodeId>) -> bool { false }
    fn has_active(&self) -> bool { self.latched.is_some() }
}

#[test]
fn toast_viewport_hoists_above_modal_and_remains_interactive() {
    let ctrl_slot: Rc<Cell<Option<ToastController>>> = Rc::new(Cell::new(None));
    let ctrl_cap = Rc::clone(&ctrl_slot);
    let undo_hits = Rc::new(Cell::new(0u32));
    let undo_cb = Rc::clone(&undo_hits);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let cap = Rc::clone(&ctrl_cap);
        let hits = Rc::clone(&undo_cb);
        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                ToastProvider(test_id: "toasts") {
                    { Node::new().child(LazyChildren(move || {
                        let ctrl = use_toast();
                        cap.set(Some(ctrl));
                        let _ = UndoToastBridge::push(ctrl, "Item archived", move || {
                            hits.set(hits.get() + 1);
                        });
                    })) }
                    Button(test_id: "bg-btn", label: "Behind modal")
                    Dialog(open: true, test_id: "active-modal", title: "Confirm") {
                        Text("Modal body")
                    }
                }
            }
        }
    });

    let mut headless = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut headless).unwrap();

    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    scene.set_viewport(EngineViewport { width: 1024.0, height: 768.0, scale_factor: 1.0 });
    let _ = scene.commit_frame(surface.store(), surface.last_changes());

    let modal_id = surface.store().get_by_test_id("active-modal").unwrap();
    let toast_vp = surface.store().get_by_test_id("toasts").unwrap();
    let bg_btn = surface.store().get_by_test_id("bg-btn").unwrap();
    let toast_ov = surface.store().try_row::<Overlay>(toast_vp).unwrap();
    assert_eq!(toast_ov.layer(), OverlayLayer::Toast);
    assert!(toast_ov.options().contains(OverlayFlags::OPEN | OverlayFlags::MANUAL));

    let open_ovs = scene.open_overlays();
    let modal_pos = open_ovs.iter().position(|o| o.node == modal_id).expect("modal hoisted");
    let toast_pos = open_ovs.iter().position(|o| o.node == toast_vp).expect("toast hoisted");
    assert!(toast_pos > modal_pos);
    assert!(scene.is_inert_under_modal(surface.store(), bg_btn));
    let action_btn = surface.store().get_by_test_id("toasts-action-1").unwrap();
    assert!(!scene.is_inert_under_modal(surface.store(), action_btn));

    let press_toast = top_layer_press(
        open_ovs, scene.topmost_modal(), Some(action_btn),
        |n, a| {
            let mut cur = Some(n);
            while let Some(id) = cur {
                if id == a { return true; }
                cur = surface.store().parent(id).filter(|&p| p != id);
            }
            false
        },
        |_| false,
    );
    assert!(!press_toast.modal_barrier && press_toast.outcome != PressOutcome::BlockedByModal);

    let mut batch = EventBatchBuf::new();
    batch.push_press(SurfaceId::ROOT, action_btn, TimestampUs(10), 0.0, 0.0);
    surface.dispatch_events(batch.as_validated());
    surface.commit_to(FrameId(2), &mut headless).unwrap();
    assert_eq!(undo_hits.get(), 1);
    assert!(surface.run_in_runtime(|| ctrl_slot.get().unwrap().is_empty()));
}

#[test]
fn toast_keyed_loading_in_place_update_dual_buttons_reactive_priority_and_row_unmount_undo() {
    let ctrl_slot: Rc<Cell<Option<ToastController>>> = Rc::new(Cell::new(None));
    let ctrl_cap = Rc::clone(&ctrl_slot);
    let primary_hits = Rc::new(Cell::new(0u32));
    let cancel_hits = Rc::new(Cell::new(0u32));
    let committed_after_unmount = Rc::new(Cell::new(0u32));
    let commit_cb = Rc::clone(&committed_after_unmount);

    let mut h = UiHarness::new(move || {
        let cap = Rc::clone(&ctrl_cap);
        let c_unmount = Rc::clone(&commit_cb);
        let show_row = Signal::new(true);
        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                ToastProvider(test_id: "sonner") {
                    { Node::new().child(LazyChildren(move || {
                        let ctrl = use_toast();
                        cap.set(Some(ctrl));
                        let _ = ctrl.loading_keyed("deploy", "Deploying release...");
                    })) }
                    { Show::new(show_row, move || {
                        let c_row = Rc::clone(&c_unmount);
                        view! {
                            Button(test_id: "delete-row", label: "Delete row", on_press: move |()| {
                                let ctrl = use_toast();
                                let c_inner = Rc::clone(&c_row);
                                let _ = UndoToastBridge::trigger_with_commit(
                                    ctrl,
                                    UndoToastConfig::new("Row deleted").with_duration_ms(400),
                                    move || show_row.set(true),
                                    move || c_inner.set(c_inner.get() + 1),
                                );
                                show_row.set(false);
                            })
                        }
                    }) }
                }
            }
        }
    });

    let ctrl = ctrl_slot.get().unwrap();
    let initial_id = h.surface.run_in_runtime(|| ctrl.find_id_by_key("deploy")).unwrap();
    let item_tid = format!("sonner-item-{initial_id}");
    assert!(h.text_of(&item_tid).contains("Deploying"));
    let aria_before = h.surface.store().try_row::<Accessibility>(h.find(&item_tid)).unwrap();
    assert_eq!((aria_before.role(), aria_before.live()), (Some(AriaRole::Status), Some(AriaLive::Polite)));

    // Keyed Loading -> Danger upgrades ARIA live-region priority reactively!
    let p_hits = Rc::clone(&primary_hits);
    let c_hits = Rc::clone(&cancel_hits);
    let updated_id = h.surface.run_in_runtime(move || {
        ctrl.push_keyed(
            "deploy",
            ToastOptions::new("Release failed")
                .with_description("Rollback required")
                .with_variant(ToastVariant::Danger)
                .with_action("Retry", move |()| p_hits.set(p_hits.get() + 1))
                .with_cancel("Dismiss", move |()| c_hits.set(c_hits.get() + 1)),
        )
    });
    h.render();
    assert_eq!(updated_id, initial_id);
    let aria_after = h.surface.store().try_row::<Accessibility>(h.find(&item_tid)).unwrap();
    assert_eq!((aria_after.role(), aria_after.live()), (Some(AriaRole::Alert), Some(AriaLive::Assertive)));
    assert!(!h.surface.run_in_runtime(|| ToastAction::new("Retry", |()| {}) == ToastAction::new("Retry", |()| {})));

    h.press(&format!("sonner-cancel-{initial_id}"));
    assert_eq!(cancel_hits.get(), 1);
    assert!(h.surface.run_in_runtime(|| ctrl.is_empty()));

    // 1. Delete row -> row unmounts immediately -> pressing Undo button STILL restores row!
    h.press("delete-row");
    assert!(h.maybe_find("delete-row").is_none(), "originating row unmounted");
    let undo_tid = format!("sonner-action-{}", h.surface.run_in_runtime(|| ctrl.items()[0].id));
    h.press(&undo_tid);
    assert!(h.maybe_find("delete-row").is_some(), "provider-scoped Undo restored unmounted row");
    assert_eq!(committed_after_unmount.get(), 0);

    // 2. Delete row again -> row unmounts -> toast expires -> deferred commit STILL runs once!
    h.press("delete-row");
    assert!(h.maybe_find("delete-row").is_none());
    let _ = h.surface.run_in_runtime(|| ctrl.tick(500));
    h.render();
    assert_eq!(committed_after_unmount.get(), 1);

    // Corner swipe-to-dismiss preserving hover pause on cancelled swipe.
    let swipe_id = h.surface.run_in_runtime(|| ctrl.info("Swipe me away"));
    h.render();
    let item_node = h.find(&format!("sonner-item-{swipe_id}"));
    let ptr = |ev: InteractionEvent, x: f32, ts: u64| PointerEventInput {
        surface: SurfaceId::ROOT, node: item_node, timestamp: TimestampUs(ts), event: ev,
        x, y: 12.0, pointer_id: 1, buttons: 1, pointer_type: 0, primary: true,
        flags: EventFlags::EMPTY, norm: None,
    };
    h.surface.run_in_runtime(|| ctrl.set_viewport_paused(true));
    let mut batch = EventBatchBuf::new();
    batch.push_pointer(ptr(InteractionEvent::PointerDown, 10.0, 1));
    batch.push_pointer(ptr(InteractionEvent::PointerMove, 25.0, 200_000));
    batch.push_pointer(ptr(InteractionEvent::PointerUp, 25.0, 600_000));
    h.surface.dispatch_events(batch.as_validated());
    h.render();
    assert!(!h.surface.run_in_runtime(|| ctrl.is_empty()), "a short slow swipe does not dismiss");
    assert!(h.surface.run_in_runtime(|| ctrl.is_paused()));
    batch.clear();
    batch.push_pointer(ptr(InteractionEvent::PointerDown, 10.0, 700_000));
    batch.push_pointer(ptr(InteractionEvent::PointerMove, 110.0, 800_000));
    batch.push_pointer(ptr(InteractionEvent::PointerUp, 110.0, 900_000));
    h.surface.dispatch_events(batch.as_validated());
    h.render();
    assert!(h.surface.run_in_runtime(|| ctrl.is_empty()));
}

#[test]
fn non_modal_sheet_allows_bg_shortcuts_and_modal_cancels_active_scroll_gesture() {
    let modal_slot: Rc<Cell<Option<Signal<bool>>>> = Rc::new(Cell::new(None));
    let modal_cap = Rc::clone(&modal_slot);
    let bg_shortcut_hits = Rc::new(Cell::new(0u32));
    let bg_sc_cb = Rc::clone(&bg_shortcut_hits);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let cap = Rc::clone(&modal_cap);
        let sc_hits = Rc::clone(&bg_sc_cb);
        let modal_sig = Signal::new(false);
        cap.set(Some(modal_sig));
        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                ShortcutProvider(platform: PlatformKeyStyle::Apple) {
                    { Node::new().child(LazyChildren(move || {
                        use_shortcut(
                            ShortcutSpec::logical_char(ModFlags::PRIMARY, 'k'),
                            move || sc_hits.set(sc_hits.get() + 1),
                        );
                    })) }
                    SheetPresenter(test_id: "pres") {
                        { Node::new()
                            .test_id("live-list")
                            .with(ScrollProps::new().axes(ScrollAxes::Vertical))
                            .style(TypedStyle::col().width_px(400.0).height_px(200.0).overflow(Overflow::Scroll))
                            .child(
                                Node::new()
                                    .test_id("live-item")
                                    .style(TypedStyle::new().width_px(400.0).min_height_px(900.0).height_px(900.0)),
                            ) }
                        Sheet(
                            open: true,
                            modal: modal_sig,
                            edge: SheetEdge::Trailing,
                            width_px: 300.0,
                            test_id: "inspector-sheet",
                            title: "Inspector",
                        ) {
                            Text("Live properties")
                        }
                    }
                }
            }
        }
    });

    let mut headless = HeadlessBackend::new();
    let cancel_count = Arc::new(AtomicU32::new(0));
    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    scene.set_scroll_physics(Box::new(LatchingScrollSpy { latched: None, cancel_count: Arc::clone(&cancel_count) }));
    scene.set_viewport(EngineViewport { width: 1000.0, height: 700.0, scale_factor: 1.0 });

    surface.commit_to(FrameId(1), &mut headless).unwrap();
    let _ = scene.commit_frame(surface.store(), surface.last_changes());
    let modal_sig = modal_slot.get().unwrap();

    let live_list = surface.store().get_by_test_id("live-list").unwrap();
    let mut kbatch = EventBatchBuf::new();
    let cmd_k = |ts: u64| KeyEventInput {
        surface: SurfaceId::ROOT, node: live_list, timestamp: TimestampUs(ts),
        key: "k", code: "KeyK", key_code: 75, flags: EventFlags::MOD_META,
    };
    kbatch.push_key_down(cmd_k(1));
    surface.dispatch_events(kbatch.as_validated());
    surface.commit_to(FrameId(2), &mut headless).unwrap();
    let _ = scene.commit_frame(surface.store(), surface.last_changes());
    assert_eq!(bg_shortcut_hits.get(), 1, "non-modal sheet must not block background shortcuts");

    let sheet_id = surface.store().get_by_test_id("inspector-sheet").unwrap();
    let sheet_ov = surface.store().try_row::<Overlay>(sheet_id).unwrap();
    assert_eq!(sheet_ov.layer(), OverlayLayer::Hint);
    assert!(sheet_ov.options().closes_on_escape() && !sheet_ov.options().light_dismiss_on(OverlayLayer::Hint));
    assert_eq!(close_request_owner(scene.open_overlays()), Some(sheet_id));
    assert!(!surface.store().try_row::<Accessibility>(sheet_id).unwrap().modal());

    let out = scene.apply_scroll_chain(
        surface.store(), live_list, 0.0, 60.0,
        ScrollInputKind::SmoothPixels { phase: ScrollTouchPhase::Started, timestamp_ms: 10 },
    );
    assert!(out.consumed_y && out.active_physics && (scene.scroll_offset(live_list).1 - 60.0).abs() < 1.0);

    surface.run_in_runtime(|| modal_sig.set(true));
    surface.commit_to(FrameId(3), &mut headless).unwrap();
    let _ = scene.commit_frame(surface.store(), surface.last_changes());
    kbatch.clear();
    kbatch.push_key_down(cmd_k(20));
    surface.dispatch_events(kbatch.as_validated());
    assert_eq!(bg_shortcut_hits.get(), 1, "modal sheet must block background shortcuts");
    let ended = scene.apply_scroll_chain(
        surface.store(), live_list, 0.0, 60.0,
        ScrollInputKind::SmoothPixels { phase: ScrollTouchPhase::Ended, timestamp_ms: 25 },
    );
    assert!(!ended.consumed_y && !ended.active_physics && cancel_count.load(Ordering::Relaxed) == 1);
}

#[test]
fn dialog_scales_presenter_honors_reduced_motion_and_adapts_to_compact_bottom_sheet() {
    let mut raw = TraitStore::new();
    raw.set::<SizeClass>(SizeClass::Expanded);
    raw.set::<ReducedMotion>(false);
    raw.set::<ContainerSize>(ContainerSize::new(1024.0, 768.0));
    let traits = ReactiveTraitStore::new_root(raw);
    let traits_mount = traits.clone();

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        TraitProvider::new(
            traits_mount,
            view! {
                ThemeProvider(theme: Theme::LIGHT) {
                    SheetPresenter(test_id: "dlg-pres") {
                        Dialog(open: true, test_id: "resp-dlg", title: "Settings") {
                            Text("Body")
                        }
                    }
                }
            },
        )
    });

    let mut headless = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut headless).unwrap();

    // Verify realized Transform row directly on the SheetPresenter node inside the store!
    let pres_node = surface.store().get_by_test_id("dlg-pres").unwrap();
    let tf = surface.store().try_row::<Transform>(pres_node).expect("presenter transform row");
    assert!(tf.scale_x() < 1.0 && tf.translate_y().abs() < 1e-4);

    surface.run_in_runtime(|| traits.set::<ReducedMotion>(true));
    surface.commit_to(FrameId(2), &mut headless).unwrap();
    if let Some(tf_rm) = surface.store().try_row::<Transform>(pres_node) {
        assert!((tf_rm.scale_x() - 1.0).abs() < 1e-4 && tf_rm.translate_y().abs() < 1e-4);
    }

    surface.run_in_runtime(|| {
        traits.set::<ReducedMotion>(false);
        traits.set::<SizeClass>(SizeClass::Compact);
        traits.set::<ContainerSize>(ContainerSize::new(390.0, 844.0));
    });
    surface.commit_to(FrameId(3), &mut headless).unwrap();
    let dlg_node = surface.store().get_by_test_id("resp-dlg").unwrap();
    let lay = surface.store().try_row::<Layout>(dlg_node).unwrap();
    assert_eq!((lay.position(), lay.inset_bottom(), lay.width()), (Position::Fixed, Length::points(0.0), Length::percent(100.0)));
}

#[test]
fn custom_triggers_anchor_arrows_rich_tooltip_and_end_to_end_escape_focus_return() {
    clear_focus_return_suppression();
    let mut raw = TraitStore::new();
    raw.set::<Locale>(Locale::new("ar"));
    raw.set::<ContainerSize>(ContainerSize::new(1024.0, 768.0));
    let traits = ReactiveTraitStore::new_root(raw);
    let traits_mount = traits.clone();

    let last_focus: Rc<Cell<Option<LocalSignal<Option<String>>>>> = Rc::new(Cell::new(None));
    let last_focus_cap = Rc::clone(&last_focus);
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let dlg_open = Signal::new(true);
        let restored = LocalSignal::new(Option::<String>::None);
        last_focus_cap.set(Some(restored));
        TraitProvider::new(
            traits_mount,
            view! {
                ThemeProvider(theme: Theme::LIGHT) {
                    FocusScopeProvider {
                        PopoverAnchor(id: "split-anchor", test_id: "split-anchor") {
                            Text("Anchored group")
                        }
                        Popover(
                            open: true,
                            trigger_label: "Account options",
                            trigger: AnyView::new(Text("AL")),
                            anchor_id: "split-anchor",
                            placement: Placement::Right,
                            test_id: "custom-pop",
                        ) {
                            { Node::new()
                                .child(PopoverArrow::builder().test_id("pop-arrow").build())
                                .child(Text("Profile")) }
                        }
                        Tooltip(
                            test_id: "rich-tip",
                            content_view: ChildrenFn::new(|| {
                                AnyView::new(
                                    Node::new()
                                        .test_id("rich-tip-inner")
                                        .child(TooltipArrow::builder().test_id("tip-arrow").build())
                                        .child(Text("Command Palette"))
                                        .child(Badge::builder().label("⌘K").build()),
                                )
                            }),
                        ) {
                            Button(test_id: "tip-btn", label: "Search")
                        }
                        Tooltip(test_id: "other-tip", content: "Other action") {
                            Button(test_id: "other-tip-btn", label: "Other")
                        }
                        Dialog(
                            open: dlg_open,
                            previous_focus: "tip-btn",
                            on_open_change: move |v| dlg_open.set(v),
                            on_focus_change: move |f| restored.set(f),
                            test_id: "esc-dlg",
                            title: "Quick dialog",
                        ) {
                            Text("Press Escape")
                        }
                    }
                }
            },
        )
    });

    let mut headless = HeadlessBackend::new();
    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    scene.set_viewport(EngineViewport { width: 1024.0, height: 768.0, scale_factor: 1.0 });
    surface.commit_to(FrameId(1), &mut headless).unwrap();
    let _ = scene.commit_frame(surface.store(), surface.last_changes());

    let trig = surface.store().get_by_test_id("custom-pop-trigger").unwrap();
    assert_eq!(surface.store().try_row::<Accessibility>(trig).unwrap().label(), "Account options");
    let pop_content = surface.store().get_by_test_id("custom-pop-content").unwrap();
    assert_eq!(surface.store().try_row::<Overlay>(pop_content).unwrap().anchor_id(), "split-anchor");
    assert!(surface.store().find_by_test_id("pop-arrow").is_some());

    // Real Escape routing: KeyDown("Escape") -> take_close_request() -> close_request_owner
    // -> target-only "close" -> Dialog closes and FocusTrap restores previous_focus ("tip-btn", the
    // real Button inside Tooltip!), arming surface+target-bound suppression for "tip-btn".
    let esc_dlg = surface.store().get_by_test_id("esc-dlg").unwrap();
    let tip_btn = surface.store().get_by_test_id("tip-btn").unwrap();
    let other_btn = surface.store().get_by_test_id("other-tip-btn").unwrap();
    let mut batch = EventBatchBuf::new();
    batch.push_key_down(KeyEventInput { surface: SurfaceId::ROOT, node: NodeId::ROOT, timestamp: TimestampUs(1), key: "Escape", code: "Escape", flags: EventFlags::EMPTY, key_code: 27 });
    surface.dispatch_events(batch.as_validated());
    assert!(surface.take_close_request(), "unbound Escape produces a runtime close request");
    let owner = close_request_owner(scene.open_overlays());
    assert_eq!(owner, Some(esc_dlg));
    batch.clear();
    batch.push_custom_with_flags(SurfaceId::ROOT, esc_dlg, TimestampUs(2), "close", &[], EventFlags::NO_BUBBLE);
    surface.dispatch_events(batch.as_validated());
    surface.commit_to(FrameId(2), &mut headless).unwrap();
    assert!(surface.store().find_by_test_id("esc-dlg").is_none());
    let restored_sig = last_focus.get().unwrap();
    assert_eq!(surface.run_in_runtime(|| restored_sig.get()).as_deref(), Some("tip-btn"));

    // Unrelated Tooltip button is NOT suppressed and does NOT consume "tip-btn"'s suppression!
    batch.clear(); batch.push_focus(SurfaceId::ROOT, other_btn, TimestampUs(3));
    surface.dispatch_events(batch.as_validated());
    surface.commit_to(FrameId(3), &mut headless).unwrap();
    assert!(surface.store().find_by_test_id("other-tip-bubble").is_some(), "unrelated tooltip opens");

    // Restored Focus on "tip-btn" (the real Button!) IS suppressed once without falsely opening!
    batch.clear(); batch.push_focus(SurfaceId::ROOT, tip_btn, TimestampUs(4));
    surface.dispatch_events(batch.as_validated());
    surface.commit_to(FrameId(4), &mut headless).unwrap();
    assert!(surface.store().find_by_test_id("rich-tip-bubble").is_none());

    // Subsequent deliberate Blur + Focus on "tip-btn" DOES open the rich Tooltip + arrow.
    batch.clear(); batch.push_blur(SurfaceId::ROOT, tip_btn, TimestampUs(5)); batch.push_focus(SurfaceId::ROOT, tip_btn, TimestampUs(6));
    surface.dispatch_events(batch.as_validated());
    surface.commit_to(FrameId(5), &mut headless).unwrap();
    assert!(surface.store().find_by_test_id("rich-tip-bubble").is_some() && surface.store().find_by_test_id("rich-tip-inner").is_some() && surface.store().find_by_test_id("tip-arrow").is_some());
}

#[test]
fn rich_menu_items_are_reactive_and_submenu_opens_from_trigger_without_selecting_parent() {
    let open_slot: Rc<Cell<Option<Signal<bool>>>> = Rc::new(Cell::new(None));
    let sel_slot: Rc<Cell<Option<LocalSignal<Vec<String>>>>> = Rc::new(Cell::new(None));
    let sub_items_slot: Rc<Cell<Option<LocalSignal<Vec<MenuItem>>>>> = Rc::new(Cell::new(None));
    let focus_slot: Rc<Cell<Option<LocalSignal<nativeview_primitives::focus::FocusScope>>>> = Rc::new(Cell::new(None));
    let (open_cap, sel_cap, sub_cap, foc_cap) = (Rc::clone(&open_slot), Rc::clone(&sel_slot), Rc::clone(&sub_items_slot), Rc::clone(&focus_slot));
    let mut h = UiHarness::new(move || {
        let (open, wrap_checked) = (Signal::new(true), Signal::new(true));
        let selected = LocalSignal::new(Vec::<String>::new());
        let sub_children = LocalSignal::new(vec![MenuItem::new("csv", "CSV"), MenuItem::new("pdf", "PDF")]);
        open_cap.set(Some(open)); sel_cap.set(Some(selected)); sub_cap.set(Some(sub_children));
        let build_items = move || vec![
            MenuItem::heading("View"),
            MenuItem::checkbox("wrap", "Word Wrap", wrap_checked.get()).shortcut("⌥Z"),
            MenuItem::separator(),
            MenuItem::radio("sort_name", "Sort by Name", "sort", true).icon("textformat"),
            MenuItem::radio("sort_date", "Sort by Date", "sort", false),
            MenuItem::new("export", "Export").children(sub_children.get()),
        ];
        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                FocusScopeProvider {
                    { Node::new().child(LazyChildren(move || { foc_cap.set(nativeview_primitives::focus::use_focus_scope()); })) }
                    DropdownMenu(
                        open: open, trigger_label: "More actions", trigger: AnyView::new(Text("⋯")),
                        items: build_items, on_open_change: move |v| open.set(v),
                        on_select: move |id: String| {
                            if id == "wrap" { wrap_checked.set(!wrap_checked.get()); }
                            selected.with_mut(|v| v.push(id));
                        },
                        test_id: "rich-dd",
                    )
                    ContextMenu(items: build_items, test_id: "rich-cm") { Text("Right-click target") }
                }
            }
        }
    });
    let (open, selected, sub_children, focus_scope) = (
        open_slot.get().unwrap(), sel_slot.get().unwrap(), sub_items_slot.get().unwrap(), focus_slot.get().unwrap(),
    );
    assert_eq!(h.raw_str(h.find("rich-dd-trigger"), "accessibilityLabel"), Some("More actions"));
    let wrap_aria = h.surface.store().try_row::<Accessibility>(h.find("rich-dd-item-wrap")).unwrap();
    assert_eq!((wrap_aria.role(), wrap_aria.checked()), (Some(AriaRole::MenuItem), Some(AriaTriState::True)));
    h.press("rich-dd-item-wrap");
    assert_eq!(h.surface.run_in_runtime(|| selected.get()), vec!["wrap".to_owned()]);
    assert!(h.surface.run_in_runtime(|| open.get()));
    assert_eq!(h.surface.store().try_row::<Accessibility>(h.find("rich-dd-item-wrap")).unwrap().checked(), Some(AriaTriState::False));
    // Direct Focus on root SubTrigger ("rich-dd-item-export") while "wrap" was active updates the
    // single MenuLevel roving state so Enter opens SubContent without re-selecting "wrap"!
    let export_node = h.find("rich-dd-item-export");
    let mut foc_batch = EventBatchBuf::new();
    foc_batch.push_focus(SurfaceId::ROOT, export_node, TimestampUs(10));
    h.surface.dispatch_events(foc_batch.as_validated());
    h.keydown("rich-dd-item-export", "Enter", false);
    assert!(h.surface.run_in_runtime(|| open.get()) && h.surface.run_in_runtime(|| selected.get()) == vec!["wrap".to_owned()]);
    assert!(h.maybe_find("rich-dd-sub-content-export").is_some());
    assert_eq!(h.surface.run_in_runtime(|| focus_scope.with(|f| f.active().map(str::to_owned))).as_deref(), Some("rich-dd-item-csv"));
    h.keydown("rich-dd-item-csv", "ArrowLeft", false);
    assert!(h.maybe_find("rich-dd-sub-content-export").is_none() && h.surface.run_in_runtime(|| open.get()));
    assert_eq!(h.surface.run_in_runtime(|| focus_scope.with(|f| f.active().map(str::to_owned))).as_deref(), Some("rich-dd-item-export"));
    // Reopen, middle-insert "json" between "csv" and "pdf" (reordering keyed `For`), then
    // ArrowDown from focused leaf "csv" -> "json" -> "pdf", Enter selects "pdf" ONCE.
    h.keydown("rich-dd-trigger", "ArrowRight", false);
    h.surface.run_in_runtime(|| sub_children.set(vec![MenuItem::new("csv", "CSV"), MenuItem::new("json", "JSON"), MenuItem::new("pdf", "PDF")]));
    h.render();
    h.keydown("rich-dd-item-csv", "ArrowDown", false);
    assert_eq!(h.surface.run_in_runtime(|| focus_scope.with(|f| f.active().map(str::to_owned))).as_deref(), Some("rich-dd-item-json"));
    h.keydown("rich-dd-item-json", "ArrowDown", false);
    assert_eq!(h.surface.run_in_runtime(|| focus_scope.with(|f| f.active().map(str::to_owned))).as_deref(), Some("rich-dd-item-pdf"));
    h.keydown("rich-dd-item-pdf", "Enter", false);
    assert_eq!(h.surface.run_in_runtime(|| selected.get()), vec!["wrap".to_owned(), "pdf".to_owned()]);
    assert!(!h.surface.run_in_runtime(|| open.get()), "selecting submenu leaf closes root menu");
}

#[test]
fn overlay_motion_and_reactive_toast_tick_steady_state_are_zero_alloc() {
    assert_eq!(overlay_transform_origin(Placement::BottomStart, false), (0.0, 0.0));
    assert_eq!(overlay_transform_origin(Placement::BottomStart, true), (1.0, 0.0));

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let node = {
        let mut tx = store.tx();
        let n = tx.create();
        let init_frame = OverlayMotionState::new(true, OverlayMotionConfig::STANDARD)
            .frame(Placement::BottomStart, false);
        OverlayMotionState::write_frame_tables(&mut tx, n, &init_frame);
        tx.commit_into(&mut changes);
        n
    };

    let mut st = OverlayMotionState::new(false, OverlayMotionConfig::STANDARD);
    let _ = st.set_open(true, false, true, 100.0);

    // Also verify reactive ToastController::tick(100) with Auto-flushing effects notifies 0
    // subscribers & allocates 0 bytes when no toast expires, and increments when one expires!
    let rt = nativeview_reactive::ReactiveRuntime::with_flush_mode(nativeview_reactive::FlushMode::Auto);
    rt.run(|| {
        let ctrl = use_toast();
        let _ = ctrl.push(ToastOptions::new("Active").with_duration_ms(Some(5_000)));
        let effect_runs = Rc::new(Cell::new(0u32));
        let er = Rc::clone(&effect_runs);
        nativeview_reactive::create_effect(move || { let _ = ctrl.len(); er.set(er.get() + 1); });
        assert_eq!(effect_runs.get(), 1, "initial reactive effect must have flushed");
        let (_, stats) = measure_allocs(|| {
            for i in 0..25 {
                let mut tx = store.tx();
                let _ = st.step(8.0);
                let frame = st.frame(Placement::BottomStart, i % 2 == 1);
                OverlayMotionState::write_frame_tables(&mut tx, node, &frame);
                tx.commit_into(&mut changes);
                assert!(ctrl.tick(100).is_empty());
            }
        });
        assert_eq!((effect_runs.get(), stats.allocs), (1, 0), "0 notifications and 0 allocs on non-expiring ticks");
        assert_eq!(ctrl.tick(5_000).len(), 1);
        assert_eq!(effect_runs.get(), 2, "expiring tick must notify reactive subscribers");
    });
}
