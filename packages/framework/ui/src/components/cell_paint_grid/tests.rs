use nativeview_abi::{FrameId, SurfaceId};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_tables::TestIdExt;
use nativeview_tables::tables::{Accessibility, AriaRole};
use nativeview_view::{ReactiveSurface, view};

use super::state::{
    CellBrush, CellPaintAction, CellPaintCoord, CellPaintGridState, CellPaintMode, CellPaintRange,
    CellPaintTone,
};
use super::view::CellPaintGrid;

#[test]
fn pointer_drag_paint_bresenham_toggle_and_undo_redo() {
    let mut g = CellPaintGridState::new(4, 5, Vec::new());
    assert_eq!(g.active_brush, 1);

    // Click and drag diagonally from (0, 0) to (3, 3) -> Bresenham paints every cell on diagonal.
    let act = g.begin_paint(0, 0);
    assert!(matches!(
        act,
        CellPaintAction::Painted {
            brush: 1,
            changed: 1,
            ..
        }
    ));
    let _ = g.drag_paint_to(3, 3);
    g.end_paint();
    for k in 0..4 {
        assert_eq!(
            g.get(k, k),
            Some(1),
            "diagonal cell ({k},{k}) must be painted"
        );
    }

    // Undo reverts entire stroke atomically; redo restores it.
    assert_eq!(g.undo(), CellPaintAction::HistoryRestored);
    assert_eq!(g.get(0, 0), Some(0));
    assert_eq!(g.get(3, 3), Some(0));
    assert_eq!(g.redo(), CellPaintAction::HistoryRestored);
    assert_eq!(g.get(3, 3), Some(1));

    // Toggle mode clears cell when clicking with the same active brush.
    g.paint_mode = CellPaintMode::Toggle;
    let _ = g.begin_paint(0, 0);
    g.end_paint();
    assert_eq!(g.get(0, 0), Some(0));
}

#[test]
fn shift_arrow_rectangular_selection_numeric_shortcuts_and_rtl_navigation() {
    let brushes = vec![
        CellBrush::new(0, "Clear", Some('0'), CellPaintTone::Empty),
        CellBrush::new(1, "Morning", Some('1'), CellPaintTone::Success),
        CellBrush::new(2, "Evening", Some('2'), CellPaintTone::Accent),
        CellBrush::new(3, "Off", Some('3'), CellPaintTone::Danger),
    ];
    let mut g = CellPaintGridState::new(4, 4, brushes);

    // Move to (1, 1), then Shift+ArrowDown + Shift+ArrowRight -> 2x2 rect [(1,1)..(2,2)].
    g.handle_key("ArrowDown", false, false, false);
    g.handle_key("ArrowRight", false, false, false);
    assert_eq!(
        g.selection,
        Some(CellPaintRange::single(CellPaintCoord::new(1, 1)))
    );
    g.handle_key("ArrowDown", true, false, false);
    g.handle_key("ArrowRight", true, false, false);
    assert_eq!(
        g.selection,
        Some(CellPaintRange {
            anchor: CellPaintCoord::new(1, 1),
            focus: CellPaintCoord::new(2, 2),
        })
    );

    // Press numeric brush shortcut '2' -> switches to brush 2 and paints all 4 cells in rectangle!
    let painted = g.handle_key("2", false, false, false);
    assert!(matches!(
        painted,
        CellPaintAction::Painted {
            brush: 2,
            changed: 4,
            ..
        }
    ));
    for r in 1..=2 {
        for c in 1..=2 {
            assert_eq!(g.get(r, c), Some(2));
        }
    }
    assert_eq!(g.get(0, 0), Some(0));
    assert!(g.last_announcement.contains("4 cells"));

    // Press '0' to erase rectangle.
    let cleared = g.handle_key("0", false, false, false);
    assert!(matches!(
        cleared,
        CellPaintAction::Painted {
            brush: 0,
            changed: 4,
            ..
        }
    ));
    assert_eq!(g.get(1, 1), Some(0));

    // RTL navigation: ArrowLeft increments col, ArrowRight decrements col.
    g.selection = Some(CellPaintRange::single(CellPaintCoord::new(0, 1)));
    g.handle_key("ArrowLeft", false, false, true);
    assert_eq!(
        g.selection,
        Some(CellPaintRange::single(CellPaintCoord::new(0, 2)))
    );
    g.handle_key("ArrowRight", false, false, true);
    assert_eq!(
        g.selection,
        Some(CellPaintRange::single(CellPaintCoord::new(0, 1)))
    );

    // Ctrl+A selects entire grid.
    g.handle_key("a", false, true, false);
    assert_eq!(g.selection.unwrap().cell_count(), 16);
}

#[test]
fn cell_paint_grid_mounts_aria_grid_and_cells_in_headless_surface() {
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
        view! {
            CellPaintGrid(
                test_id: "avail-grid",
                rows: 3usize,
                cols: 4usize,
                row_labels: vec!["Mon".into(), "Tue".into(), "Wed".into()],
                col_labels: vec!["9am".into(), "10am".into(), "11am".into(), "12pm".into()],
            )
        }
    });
    let mut backend = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut backend).expect("commit");
    let store = surface.store();

    assert!(store.find_by_test_id("avail-grid").is_some());
    let cell = store.find_by_test_id("cell-paint-1-2").expect("cell (1,2)");
    let a11y = store.try_row::<Accessibility>(cell).expect("a11y");
    assert_eq!(a11y.role(), Some(AriaRole::GridCell));
    assert!(a11y.label().contains("Row 2 Column 3"));
}

#[test]
fn cell_paint_grid_dispatched_pointer_click_paints_and_invokes_on_change() {
    use nativeview_abi::{
        EventBatchBuf, EventFlags, InteractionEvent, NV_POINTER_TYPE_MOUSE, PointerEventInput,
        TimestampUs,
    };
    use std::sync::{Arc, Mutex};

    let latest: Arc<Mutex<Option<Vec<u8>>>> = Arc::new(Mutex::new(None));
    let sink = Arc::clone(&latest);
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let sink = Arc::clone(&sink);
        view! {
            CellPaintGrid(
                test_id: "paint-dispatched",
                rows: 2usize,
                cols: 3usize,
                on_change: move |cells: Vec<u8>| {
                    *sink.lock().expect("lock") = Some(cells);
                },
            )
        }
    });
    let mut backend = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut backend).expect("commit");
    let body = surface
        .store()
        .find_by_test_id("cell-paint-body")
        .expect("cell body");
    let cell = surface
        .store()
        .find_by_test_id("cell-paint-0-0")
        .expect("cell (0,0)");

    let mut down = EventBatchBuf::new();
    down.push_pointer(PointerEventInput {
        surface: SurfaceId::ROOT,
        node: cell,
        timestamp: TimestampUs(10),
        event: InteractionEvent::PointerDown,
        x: 10.0,
        y: 10.0,
        pointer_id: 1,
        buttons: 1,
        pointer_type: NV_POINTER_TYPE_MOUSE,
        primary: true,
        flags: EventFlags::EMPTY,
        norm: Some((0.1, 0.2)),
    });
    assert!(surface.dispatch_events(down.as_validated()));
    surface
        .commit_to(FrameId(2), &mut backend)
        .expect("commit after down");

    // Multi-cell drag stroke across body to (1,2) with reconcile in between.
    let mut mv = EventBatchBuf::new();
    mv.push_pointer(PointerEventInput {
        surface: SurfaceId::ROOT,
        node: body,
        timestamp: TimestampUs(20),
        event: InteractionEvent::PointerMove,
        x: 90.0,
        y: 60.0,
        pointer_id: 1,
        buttons: 1,
        pointer_type: NV_POINTER_TYPE_MOUSE,
        primary: true,
        flags: EventFlags::EMPTY,
        norm: Some((0.9, 0.8)),
    });
    assert!(surface.dispatch_events(mv.as_validated()));
    surface
        .commit_to(FrameId(3), &mut backend)
        .expect("commit after move");

    let mut up = EventBatchBuf::new();
    up.push_pointer(PointerEventInput {
        surface: SurfaceId::ROOT,
        node: body,
        timestamp: TimestampUs(30),
        event: InteractionEvent::PointerUp,
        x: 90.0,
        y: 60.0,
        pointer_id: 1,
        buttons: 0,
        pointer_type: NV_POINTER_TYPE_MOUSE,
        primary: true,
        flags: EventFlags::EMPTY,
        norm: Some((0.9, 0.8)),
    });
    assert!(surface.dispatch_events(up.as_validated()));
    surface
        .commit_to(FrameId(4), &mut backend)
        .expect("commit after up");
    let painted = latest
        .lock()
        .expect("lock")
        .clone()
        .expect("on_change fired");
    assert_eq!(painted[0], 1, "start cell (0,0) must be painted");
    assert_eq!(painted[5], 1, "drag-end cell (1,2) must be painted");
}

#[test]
fn cell_paint_grid_multiple_instances_unique_active_descendant_and_rtl_headers() {
    use nativeview_abi::{
        EventBatchBuf, EventFlags, InteractionEvent, LayoutEventInput, NV_POINTER_TYPE_MOUSE,
        PointerEventInput, TimestampUs,
    };
    use nativeview_tables::LayoutDirection;
    use nativeview_tables::tables::DebugId;
    use nativeview_tables::test_id::visit_by_test_id;
    use std::ops::ControlFlow;
    use std::sync::{Arc, Mutex};

    // Two mounted grids must not collide on aria-activedescendant / debug_id.
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
        view! {
            CellPaintGrid(test_id: "g-a", rows: 2usize, cols: 2usize)
            CellPaintGrid(test_id: "g-b", rows: 2usize, cols: 2usize)
        }
    });
    let mut backend = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut backend).expect("commit");
    let mut debug_ids = std::collections::HashSet::new();
    let mut stack = Vec::new();
    visit_by_test_id(surface.store(), "cell-paint-0-0", &mut stack, |id| {
        if let Some(dbg) = surface.store().try_row::<DebugId>(id) {
            let dom_id = dbg.id().to_owned();
            assert!(
                dom_id.contains("-cell-0-0"),
                "unexpected cell debug_id: {dom_id}"
            );
            assert!(
                debug_ids.insert(dom_id.clone()),
                "duplicate cell debug_id: {dom_id}"
            );
        }
        ControlFlow::Continue(())
    });
    assert_eq!(
        debug_ids.len(),
        2,
        "two CellPaintGrid instances must emit distinct cell IDs"
    );

    // Measured unequal-width row headers in RTL + ignored second pointer + header shrink.
    let latest: Arc<Mutex<Option<Vec<u8>>>> = Arc::new(Mutex::new(None));
    let sink = Arc::clone(&latest);
    let mut rtl = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let sink = Arc::clone(&sink);
        view! {
            CellPaintGrid(
                test_id: "paint-rtl",
                rows: 2usize,
                cols: 3usize,
                row_labels: vec!["A".to_owned(), "Long Row Label".to_owned()],
                direction: LayoutDirection::Rtl,
                on_change: move |cells: Vec<u8>| { *sink.lock().expect("lock") = Some(cells); },
            )
        }
    });
    rtl.commit_to(FrameId(1), &mut backend).expect("commit rtl");
    let body = rtl
        .store()
        .find_by_test_id("cell-paint-body")
        .expect("body");
    let hdr0 = rtl
        .store()
        .find_by_test_id("cell-paint-row-hdr-0")
        .expect("row hdr 0");
    let hdr1 = rtl
        .store()
        .find_by_test_id("cell-paint-row-hdr-1")
        .expect("row hdr 1");
    let c10 = rtl
        .store()
        .find_by_test_id("cell-paint-1-0")
        .expect("rtl row 1 col 0 cell");

    // Dispatch unequal header widths (40px and 98px -> unified max 98px + 2px gap = 100px offset,
    // leaving 200px for 3 cells on the left in RTL; col 1/col 0 boundary at 133.3px).
    let mut lay = EventBatchBuf::new();
    lay.push_layout(LayoutEventInput {
        surface: SurfaceId::ROOT,
        node: body,
        timestamp: TimestampUs(1),
        x: 0.0,
        y: 0.0,
        width: 300.0,
        height: 100.0,
    });
    lay.push_layout(LayoutEventInput {
        surface: SurfaceId::ROOT,
        node: hdr0,
        timestamp: TimestampUs(2),
        x: 202.0,
        y: 0.0,
        width: 40.0,
        height: 48.0,
    });
    lay.push_layout(LayoutEventInput {
        surface: SurfaceId::ROOT,
        node: hdr1,
        timestamp: TimestampUs(3),
        x: 202.0,
        y: 50.0,
        width: 98.0,
        height: 48.0,
    });
    assert!(rtl.dispatch_events(lay.as_validated()));
    rtl.commit_to(FrameId(2), &mut backend)
        .expect("commit rtl layouts");

    // Start on row 1 col 0 (`index 3`) and move to `x = 145px` (`norm_x = 145/300`):
    // With 100px offset: `145 / 200 = 0.725` -> still RTL col 0 (`index 3`), leaving col 1 (`index 4`) unpainted.
    // Without header offset: `145 / 300 = 0.483` would wrongly cross into col 1 (`index 4`).
    let mut evs = EventBatchBuf::new();
    evs.push_pointer(PointerEventInput {
        surface: SurfaceId::ROOT,
        node: c10,
        timestamp: TimestampUs(10),
        event: InteractionEvent::PointerDown,
        x: 180.0,
        y: 80.0,
        pointer_id: 1,
        buttons: 1,
        pointer_type: NV_POINTER_TYPE_MOUSE,
        primary: true,
        flags: EventFlags::EMPTY,
        norm: Some((0.60, 0.8)),
    });
    evs.push_pointer(PointerEventInput {
        surface: SurfaceId::ROOT,
        node: body,
        timestamp: TimestampUs(11),
        event: InteractionEvent::PointerDown,
        x: 10.0,
        y: 10.0,
        pointer_id: 2,
        buttons: 1,
        pointer_type: NV_POINTER_TYPE_MOUSE,
        primary: false,
        flags: EventFlags::EMPTY,
        norm: Some((0.03, 0.1)),
    });
    evs.push_pointer(PointerEventInput {
        surface: SurfaceId::ROOT,
        node: body,
        timestamp: TimestampUs(12),
        event: InteractionEvent::PointerMove,
        x: 145.0,
        y: 80.0,
        pointer_id: 1,
        buttons: 1,
        pointer_type: NV_POINTER_TYPE_MOUSE,
        primary: true,
        flags: EventFlags::EMPTY,
        norm: Some((145.0 / 300.0, 0.8)),
    });
    evs.push_pointer(PointerEventInput {
        surface: SurfaceId::ROOT,
        node: body,
        timestamp: TimestampUs(13),
        event: InteractionEvent::PointerUp,
        x: 145.0,
        y: 80.0,
        pointer_id: 1,
        buttons: 0,
        pointer_type: NV_POINTER_TYPE_MOUSE,
        primary: true,
        flags: EventFlags::EMPTY,
        norm: Some((145.0 / 300.0, 0.8)),
    });
    assert!(rtl.dispatch_events(evs.as_validated()));
    rtl.commit_to(FrameId(3), &mut backend)
        .expect("commit rtl after stroke");
    let painted = latest
        .lock()
        .expect("lock")
        .clone()
        .expect("rtl on_change fired");
    assert_eq!(painted[3], 1, "RTL offset-adjusted cell (1,0) painted");
    assert_eq!(
        painted[4], 0,
        "center cell (1,1) must remain unpainted at 145px when header is 98px"
    );

    // Shrink hdr1 to 40px (falls back to min 64px + 2px gap = 66px offset -> 234px cells_w;
    // col 1/col 0 boundary shifts to 156px). The EXACT SAME `x = 145px` now maps to
    // `145 / 234 = 0.6197` -> crosses into RTL col 1 (row 1 = index 4)!
    let mut shrink = EventBatchBuf::new();
    shrink.push_layout(LayoutEventInput {
        surface: SurfaceId::ROOT,
        node: hdr1,
        timestamp: TimestampUs(20),
        x: 236.0,
        y: 50.0,
        width: 40.0,
        height: 48.0,
    });
    assert!(rtl.dispatch_events(shrink.as_validated()));
    rtl.commit_to(FrameId(4), &mut backend)
        .expect("commit after shrink");

    let mut evs2 = EventBatchBuf::new();
    evs2.push_pointer(PointerEventInput {
        surface: SurfaceId::ROOT,
        node: c10,
        timestamp: TimestampUs(21),
        event: InteractionEvent::PointerDown,
        x: 180.0,
        y: 80.0,
        pointer_id: 3,
        buttons: 1,
        pointer_type: NV_POINTER_TYPE_MOUSE,
        primary: true,
        flags: EventFlags::EMPTY,
        norm: Some((0.60, 0.8)),
    });
    evs2.push_pointer(PointerEventInput {
        surface: SurfaceId::ROOT,
        node: body,
        timestamp: TimestampUs(22),
        event: InteractionEvent::PointerMove,
        x: 145.0,
        y: 80.0,
        pointer_id: 3,
        buttons: 1,
        pointer_type: NV_POINTER_TYPE_MOUSE,
        primary: true,
        flags: EventFlags::EMPTY,
        norm: Some((145.0 / 300.0, 0.8)),
    });
    evs2.push_pointer(PointerEventInput {
        surface: SurfaceId::ROOT,
        node: body,
        timestamp: TimestampUs(23),
        event: InteractionEvent::PointerUp,
        x: 145.0,
        y: 80.0,
        pointer_id: 3,
        buttons: 0,
        pointer_type: NV_POINTER_TYPE_MOUSE,
        primary: true,
        flags: EventFlags::EMPTY,
        norm: Some((145.0 / 300.0, 0.8)),
    });
    assert!(rtl.dispatch_events(evs2.as_validated()));
    rtl.commit_to(FrameId(5), &mut backend)
        .expect("commit after shrunk stroke");
    let painted2 = latest
        .lock()
        .expect("lock")
        .clone()
        .expect("rtl on_change fired 2");
    assert_eq!(
        painted2[4], 1,
        "shrunk header width shifts 145px across boundary into RTL cell (1,1)"
    );
}

#[test]
fn alt_shortcut_ignored_and_show_palette_is_reactive() {
    use crate::components::cell_paint_grid::{CellBrush, CellPaintGrid, CellPaintTone};
    use nativeview_abi::{
        EventBatchBuf, EventFlags, FrameId, InteractionEvent, KeyEventInput, SurfaceId, TimestampUs,
    };
    use std::cell::Cell;
    use std::rc::Rc;
    use nativeview_backend_headless::HeadlessBackend;
    use nativeview_reactive::LocalSignal;
    use nativeview_view::{ReactiveSurface, view};

    let show_slot: Rc<Cell<Option<LocalSignal<bool>>>> = Rc::new(Cell::new(None));
    let show_capture = Rc::clone(&show_slot);
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let show = LocalSignal::new(true);
        show_capture.set(Some(show));
        view! {
            CellPaintGrid(
                test_id: "cpg-alt",
                rows: 2usize,
                cols: 2usize,
                brushes: vec![CellBrush::new(1, "On", Some('1'), CellPaintTone::Accent)],
                show_palette: show,
            )
        }
    });
    let mut backend = HeadlessBackend::new();
    surface
        .commit_to(FrameId(1), &mut backend)
        .expect("commit 1");
    assert!(
        surface
            .store()
            .find_by_test_id("cell-paint-brush-1")
            .is_some()
    );

    // Alt+1 must be ignored (no crash / brush switch or stroke interference).
    let root = surface.store().find_by_test_id("cpg-alt").expect("root");
    let mut kb = EventBatchBuf::new();
    kb.push_key(
        InteractionEvent::KeyDown,
        KeyEventInput {
            surface: SurfaceId::ROOT,
            node: root,
            timestamp: TimestampUs(10),
            key: "1",
            code: "Digit1",
            flags: EventFlags::MOD_ALT,
            key_code: 0,
        },
    );
    let _ = surface.dispatch_events(kb.as_validated());

    // Toggling `show_palette` signal unmounts palette buttons reactively.
    let show = show_slot.get().expect("show signal created");
    surface.run_in_runtime(|| show.set(false));
    surface
        .commit_to(FrameId(2), &mut backend)
        .expect("commit 2");
    assert!(
        surface
            .store()
            .find_by_test_id("cell-paint-brush-1")
            .is_none()
    );
}
