//! Pass 4 TDD regressions for `ContextMenu` same-batch un-flushed disable on `KeyDown` (P2-3)
//! and `open_key` root roving sync on explicit `SubTrigger` (P3-2).

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{
    EventBatchBuf, EventFlags, FrameId, InteractionEvent, KeyEventInput, KeyOutcome,
    PointerEventInput, SurfaceId, TimestampUs, NV_POINTER_TYPE_MOUSE,
};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_reactive::Signal;
use nativeview_tables::TestIdExt;
use nativeview_tables::tables::Interaction;
use nativeview_view::{AnyView, ChildrenFn, Prop, ReactiveSurface, Text};

use super::super::{Content, Item, Root, Sub, SubContent, SubTrigger, Trigger};
use super::MenuLevelContext;
use crate::presentation::PresentationPolicy;

fn key_ev(node: nativeview_abi::NodeId, key: &'static str, ts: u64) -> KeyEventInput<'static> {
    KeyEventInput {
        surface: SurfaceId::ROOT,
        node,
        timestamp: TimestampUs(ts),
        key,
        code: key,
        flags: EventFlags::EMPTY,
        key_code: 0,
    }
}

fn mouse_enter(node: nativeview_abi::NodeId, ts: u64) -> PointerEventInput {
    PointerEventInput {
        pointer_type: NV_POINTER_TYPE_MOUSE,
        ..PointerEventInput::at(SurfaceId::ROOT, node, TimestampUs(ts), InteractionEvent::PointerEnter, 10.0, 10.0)
    }
}

/// P2-3 + P3-2 regression:
/// 1. Same-batch un-flushed `share_dis.try_set(true)` before `KeyDown("ArrowRight" | "Enter" | " ", share)`
///    must NOT close an open sibling `export`, corrupt `open_sub`, move roving focus onto `share`,
///    or focus into `share` when `share` itself was already open.
/// 2. Opening a submenu via `open_key` on an explicit `SubTrigger` while roving is on another row
///    (`one`) must sync root roving onto that trigger so closing via `ArrowLeft` restores focus to
///    the opened trigger instead of stale `one`.
#[test]
fn context_menu_unflushed_disable_keydown_and_open_key_roving_sync() {
    let share_dis_slot: Rc<RefCell<Option<Signal<bool>>>> = Rc::default();
    let slot_view = Rc::clone(&share_dis_slot);
    let share_lvl_slot: Rc<RefCell<Option<MenuLevelContext>>> = Rc::default();
    let share_lvl_view = Rc::clone(&share_lvl_slot);
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let share_dis = Signal::new(false);
        *slot_view.borrow_mut() = Some(share_dis);
        let share_lvl_cap = Rc::clone(&share_lvl_view);
        Root::builder()
            .presentation(PresentationPolicy::custom())
            .children(AnyView::new((
                Trigger::builder()
                    .test_id("cm-trig")
                    .children(AnyView::new(Text("Target")))
                    .build(),
                Content::builder()
                    .test_id("cm-content")
                    .children(ChildrenFn::new(move || {
                        AnyView::new((
                            Item::builder()
                                .test_id("one")
                                .children(AnyView::new(Text("One")))
                                .build(),
                            Sub::builder()
                                .id("export")
                                .children(AnyView::new((
                                    SubTrigger::builder()
                                        .test_id("export")
                                        .children(AnyView::new(Text("Export")))
                                        .build(),
                                    SubContent::builder()
                                        .test_id("export-sub")
                                        .children(ChildrenFn::new(|| {
                                            AnyView::new(
                                                Item::builder()
                                                    .test_id("export-pdf")
                                                    .children(AnyView::new(Text("PDF")))
                                                    .build(),
                                            )
                                        }))
                                        .build(),
                                )))
                                .build(),
                            Sub::builder()
                                .id("share")
                                .children(AnyView::new((
                                    SubTrigger::builder()
                                        .test_id("share")
                                        .disabled(Prop::Derived(Box::new(move || share_dis.get())))
                                        .children(AnyView::new(Text("Share")))
                                        .build(),
                                    SubContent::builder()
                                        .test_id("share-sub")
                                        .children(ChildrenFn::new({
                                            let cap = Rc::clone(&share_lvl_cap);
                                            move || {
                                                *cap.borrow_mut() =
                                                    nativeview_reactive::try_use_context::<MenuLevelContext>();
                                                AnyView::new(
                                                    Item::builder()
                                                        .test_id("share-link")
                                                        .children(AnyView::new(Text("Link")))
                                                        .build(),
                                                )
                                            }
                                        }))
                                        .build(),
                                )))
                                .build(),
                        ))
                    }))
                    .build(),
            )))
            .build()
    });
    let mut headless = HeadlessBackend::new();
    let mut frame = 1u64;
    surface.commit_to(FrameId(frame), &mut headless).unwrap();

    // Open menu.
    let trig = surface.store().get_by_test_id("cm-trig").unwrap();
    let mut b = EventBatchBuf::new();
    b.push_context_menu(SurfaceId::ROOT, trig, TimestampUs(1), 10.0, 10.0);
    surface.dispatch_events(b.as_validated());
    frame += 1;
    surface.commit_to(FrameId(frame), &mut headless).unwrap();

    let share_dis = share_dis_slot.borrow().unwrap();
    let one = surface.store().get_by_test_id("one").unwrap();
    let export = surface.store().get_by_test_id("export").unwrap();
    let share = surface.store().get_by_test_id("share").unwrap();

    // P3-2: hover `one` (roving = `one`), then press ArrowRight on explicit `export` -> opens
    // `export-sub` AND syncs root roving to `export` so ArrowLeft restores focus to `export`!
    let mut b = EventBatchBuf::new();
    b.push_pointer(mouse_enter(one, 2));
    surface.dispatch_events(b.as_validated());
    frame += 1;
    surface.commit_to(FrameId(frame), &mut headless).unwrap();

    let mut b = EventBatchBuf::new();
    b.push_key(InteractionEvent::KeyDown, key_ev(export, "ArrowRight", 3));
    surface.dispatch_events(b.as_validated());
    assert_eq!(surface.take_key_outcome(), KeyOutcome::DefaultPrevented);
    frame += 1;
    surface.commit_to(FrameId(frame), &mut headless).unwrap();
    assert!(surface.store().find_by_test_id("export-sub").is_some());

    let export_pdf = surface.store().get_by_test_id("export-pdf").unwrap();
    let mut b = EventBatchBuf::new();
    b.push_key(InteractionEvent::KeyDown, key_ev(export_pdf, "ArrowLeft", 4));
    surface.dispatch_events(b.as_validated());
    frame += 1;
    surface.commit_to(FrameId(frame), &mut headless).unwrap();
    assert!(surface.store().find_by_test_id("export-sub").is_none());
    assert!(
        surface.store().try_row::<Interaction>(export).unwrap().autofocus(),
        "P3-2: closing submenu opened via open_key must restore focus to `export`, not stale `one`"
    );
    assert!(
        !surface.store().try_row::<Interaction>(one).unwrap().autofocus(),
        "P3-2: stale `one` must not regain focus"
    );

    // P2-3 (sibling-open): open `export`, disable `share` WITHOUT flushing, then dispatch
    // ArrowRight / Enter / " " on `share` -> `export-sub` stays open & `share-sub` never opens!
    for key in ["ArrowRight", "Enter", " "] {
        surface.run_in_runtime(|| { let _ = share_dis.try_set(false); });
        frame += 1;
        surface.commit_to(FrameId(frame), &mut headless).unwrap();

        let mut b = EventBatchBuf::new();
        b.push_pointer(mouse_enter(export, frame + 10));
        surface.dispatch_events(b.as_validated());
        frame += 1;
        surface.commit_to(FrameId(frame), &mut headless).unwrap();
        assert!(surface.store().find_by_test_id("export-sub").is_some());

        // Disable `share` WITHOUT flushing, then send key to `share`.
        surface.run_in_runtime(|| { let _ = share_dis.try_set(true); });
        let mut b = EventBatchBuf::new();
        b.push_key(InteractionEvent::KeyDown, key_ev(share, key, frame + 20));
        surface.dispatch_events(b.as_validated());
        assert_eq!(surface.take_key_outcome(), KeyOutcome::DefaultPrevented);
        frame += 1;
        surface.commit_to(FrameId(frame), &mut headless).unwrap();
        assert!(
            surface.store().find_by_test_id("export-sub").is_some(),
            "P2-3: un-flushed disabled `share` on {key:?} must NOT close open sibling `export`"
        );
        assert!(
            surface.store().find_by_test_id("share-sub").is_none(),
            "P2-3: un-flushed disabled `share` on {key:?} must NOT open `share-sub`"
        );
    }

    // P2-3 (self-open): hover-open `share` (focus stays on `share`), disable `share` WITHOUT
    // flushing, then send ArrowRight on `share` -> must NOT focus `share-link`!
    surface.run_in_runtime(|| { let _ = share_dis.try_set(false); });
    frame += 1;
    surface.commit_to(FrameId(frame), &mut headless).unwrap();
    let mut b = EventBatchBuf::new();
    b.push_pointer(mouse_enter(share, frame + 30));
    surface.dispatch_events(b.as_validated());
    frame += 1;
    surface.commit_to(FrameId(frame), &mut headless).unwrap();
    let share_lvl = share_lvl_slot.borrow().clone().unwrap();
    surface.run_in_runtime(|| assert!(!share_lvl.is_highlighted()));

    surface.run_in_runtime(|| { let _ = share_dis.try_set(true); });
    let mut b = EventBatchBuf::new();
    b.push_key(InteractionEvent::KeyDown, key_ev(share, "ArrowRight", frame + 31));
    surface.dispatch_events(b.as_validated());
    // Inspect synchronously BEFORE commit (same batch!): `share_lvl` must NOT have been focused!
    surface.run_in_runtime(|| {
        assert!(
            !share_lvl.is_highlighted(),
            "P2-3: un-flushed disabled self-open `share` must NOT focus `share-link`"
        );
    });
    frame += 1;
    surface.commit_to(FrameId(frame), &mut headless).unwrap();
    assert!(surface.store().find_by_test_id("share-sub").is_none());
}
