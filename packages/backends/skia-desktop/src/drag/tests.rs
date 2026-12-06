//! End-to-end `DesktopSession` tests for internal drag-and-drop (4px slop, `:active` cancellation,
//! `:drag-over` pixel mutation, ghost pill overlay, `Escape`/blur cancel) and multi-file external
//! OS drops (`HoveredFile`/`DroppedFile` coalescing).

use std::sync::{Arc, Mutex};

use nativeview_abi::{ColorRgba, DragDropEvent, DragSourceKind, SurfaceId};
use nativeview_backend_skia::CursorKind;
use nativeview_engine::Viewport;
use nativeview_reactive::{LocalSignal, Signal};
use nativeview_style::TypedStyle;
use nativeview_tables::StylePatchExt;
use nativeview_tables::tables::{DebugId, DragAcceptMask, DragDrop, DropEffect, Interaction};
use nativeview_view::{table_effect, DragProps, Node, Show, Text};
use winit::keyboard::{Key, ModifiersState, NamedKey};

use crate::{DesktopSession, ReactiveSkiaApp};

#[derive(Clone, Default)]
struct DragLog {
    events: Arc<Mutex<Vec<String>>>,
}

impl DragLog {
    fn push(&self, entry: impl Into<String>) {
        self.events.lock().unwrap().push(entry.into());
    }

    fn snapshot(&self) -> Vec<String> {
        self.events.lock().unwrap().clone()
    }
}

fn find_debug_id(store: &nativeview_store::NodeStore, target: &str) -> nativeview_abi::NodeId {
    store
        .live_nodes()
        .find(|&id| {
            store
                .try_row::<DebugId>(id)
                .is_some_and(|d| d.id() == target)
        })
        .unwrap_or_else(|| panic!("missing DebugId '{target}'"))
}

fn center_of(
    session: &DesktopSession<ReactiveSkiaApp>,
    id: &str,
) -> (f32, f32) {
    let nid = find_debug_id(session.store(), id);
    let r = session.layout_of(nid).expect("node layout");
    (r.x + r.width * 0.5, r.y + r.height * 0.5)
}

fn drag_end_entry(ecx: &nativeview_view::EventCx<'_, nativeview_abi::ValidatedEvent<'_>>) -> String {
    let ev = ecx.event();
    format!("end:dropped={}:cancelled={}", ev.drag_dropped(), ev.drag_cancelled())
}

fn drag_test_app(log: DragLog) -> Node {
    let dropped_label = LocalSignal::new("waiting".to_owned());
    let (l_press, l_start, l_end) = (log.clone(), log.clone(), log.clone());
    let (l_enter, l_leave, l_drop) = (log.clone(), log.clone(), log);

    let card_style = TypedStyle::new()
        .width_px(160.0)
        .height_px(60.0)
        .background(ColorRgba::rgb(30, 64, 175))
        .border_radius(8.0);
    let zone_style = TypedStyle::new()
        .width_px(220.0)
        .height_px(90.0)
        .background(ColorRgba::rgb(30, 41, 59))
        .border_radius(8.0)
        .on_drag_over_with(|p| p.bg(ColorRgba::rgb(16, 185, 129)));

    Node::new()
        .style(
            TypedStyle::new()
                .width_px(360.0)
                .height_px(260.0)
                .flex_col()
                .gap(20.0)
                .padding(16.0)
                .background(ColorRgba::rgb(15, 23, 42)),
        )
        .child(
            Node::new()
                .debug_id("drag-card")
                .style(card_style)
                .with(
                    DragProps::new()
                        .draggable(true)
                        .drag_mime("application/x-nv-card")
                        .drag_data("card-alpha")
                        .drop_effect(DropEffect::Move),
                )
                .on_press(move |_| l_press.push("press"))
                .on_drag(DragDropEvent::DragStart, move |ecx| {
                    if let Some(p) = ecx.decode_drag_payload() {
                        l_start.push(format!(
                            "start:{}:{}",
                            p.mime(),
                            String::from_utf8_lossy(p.custom())
                        ));
                    }
                })
                .on_drag(DragDropEvent::DragEnd, move |ecx| l_end.push(drag_end_entry(ecx)))
                .child(Text("Alpha")),
        )
        .child(
            Node::new()
                .debug_id("drop-zone")
                .style(zone_style)
                .with(
                    DragProps::new()
                        .accept(DragAcceptMask::INTERNAL | DragAcceptMask::FILES)
                        .drop_effect(DropEffect::Copy),
                )
                .on_drag(DragDropEvent::DragEnter, move |ecx| {
                    let ev = ecx.event();
                    l_enter.push(format!(
                        "enter:{:?}:{}",
                        ev.drag_source_kind(),
                        ev.drag_item_count()
                    ));
                })
                .on_drag(DragDropEvent::DragLeave, move |_| l_leave.push("leave"))
                .on_drag(DragDropEvent::Drop, move |ecx| {
                    let external = ecx.event().drag_source_kind() == DragSourceKind::ExternalOs;
                    let Some(p) = ecx.decode_drag_payload() else { return };
                    if external {
                        let names: Vec<String> = p
                            .files()
                            .iter()
                            .map(|f| format!("{}({}:{})", f.name, f.size_bytes, f.mime))
                            .collect();
                        let joined = names.join(",");
                        l_drop.push(format!("drop-files:{}:{}", p.files().len(), joined));
                        dropped_label.set(joined);
                    } else {
                        let val = String::from_utf8_lossy(p.custom()).into_owned();
                        l_drop.push(format!("drop-internal:{}:{}", p.mime(), val));
                        dropped_label.set(val);
                    }
                })
                .child(Text(move || dropped_label.get())),
        )
}

fn build_session() -> (DesktopSession<ReactiveSkiaApp>, DragLog) {
    let log = DragLog::default();
    let app_log = log.clone();
    let app = ReactiveSkiaApp::from_reactive_view(SurfaceId::ROOT, move || drag_test_app(app_log));
    let mut session = DesktopSession::new(
        app,
        SurfaceId::ROOT,
        Viewport {
            width: 360.0,
            height: 260.0,
            scale_factor: 1.0,
        },
        ColorRgba::rgb(15, 23, 42),
        false,
    );
    session.render_and_rasterize().expect("initial render");
    (session, log)
}

#[test]
fn slop_below_4px_fires_press_without_starting_drag() {
    let (mut session, log) = build_session();
    let (cx, cy) = center_of(&session, "drag-card");

    session
        .handle_pointer_down_logical(cx, cy, 0, ModifiersState::empty())
        .unwrap();
    session.handle_pointer_move_logical(cx + 2.0, cy + 2.0).unwrap();
    session
        .handle_pointer_up_logical_ex(cx + 2.0, cy + 2.0, 0, ModifiersState::empty())
        .unwrap();

    assert_eq!(log.snapshot(), vec!["press"]);
}

#[test]
fn internal_drag_cancels_press_mutates_drag_over_pixels_and_drops() {
    let (mut session, log) = build_session();
    let (cx, cy) = center_of(&session, "drag-card");
    let (zx, zy) = center_of(&session, "drop-zone");
    let zone_id = find_debug_id(session.store(), "drop-zone");
    let zone_rect = session.layout_of(zone_id).unwrap();
    let sample_x = (zone_rect.x + zone_rect.width - 8.0) as u32;
    let sample_y = (zone_rect.y + zone_rect.height - 8.0) as u32;

    assert_eq!(session.pixel_buffer().get_rgb(sample_x, sample_y).unwrap(), (30, 41, 59));

    session
        .handle_pointer_down_logical(cx, cy, 0, ModifiersState::empty())
        .unwrap();
    session.handle_pointer_move_logical(cx + 12.0, cy + 12.0).unwrap();
    assert_eq!(session.active_cursor(), CursorKind::NotAllowed);
    // The drag took over the press (W3C `pointercancel`): the core mouse slot ended with it.
    assert!(session.backend().interaction_tracker().pointers().is_empty(), "the mouse slot must end at drag start");
    assert_eq!(session.backend().interaction_tracker().active(), None);

    session.handle_pointer_move_logical(zx, zy).unwrap();
    assert_eq!(session.active_cursor(), CursorKind::Copy);
    assert_eq!(
        session.pixel_buffer().get_rgb(sample_x, sample_y).unwrap(),
        (16, 185, 129),
        "drop zone must repaint to :drag-over emerald color"
    );

    session
        .handle_pointer_up_logical_ex(zx, zy, 0, ModifiersState::empty())
        .unwrap();
    assert_eq!(
        session.pixel_buffer().get_rgb(sample_x, sample_y).unwrap(),
        (30, 41, 59),
        ":drag-over must clear after drop"
    );

    let events = log.snapshot();
    assert!(!events.iter().any(|e| e == "press"), "stray Press fired: {events:?}");
    assert_eq!(
        events,
        vec![
            "start:application/x-nv-card:card-alpha",
            "enter:Internal:1",
            "drop-internal:application/x-nv-card:card-alpha",
            "end:dropped=true:cancelled=false",
        ]
    );
}

#[test]
fn escape_and_window_blur_cancel_active_drag_cleanly() {
    let (mut session, log) = build_session();
    let (cx, cy) = center_of(&session, "drag-card");
    let (zx, zy) = center_of(&session, "drop-zone");

    session
        .handle_pointer_down_logical(cx, cy, 0, ModifiersState::empty())
        .unwrap();
    session.handle_pointer_move_logical(zx, zy).unwrap();
    let consumed = session
        .handle_keyboard_input(&Key::Named(NamedKey::Escape), None, ModifiersState::empty())
        .unwrap();
    assert!(consumed);

    session
        .handle_pointer_down_logical(cx, cy, 0, ModifiersState::empty())
        .unwrap();
    session.handle_pointer_move_logical(zx, zy).unwrap();
    assert!(session.handle_window_unfocus().unwrap());

    assert_eq!(
        log.snapshot(),
        vec![
            "start:application/x-nv-card:card-alpha",
            "enter:Internal:1",
            "leave",
            "end:dropped=false:cancelled=true",
            "start:application/x-nv-card:card-alpha",
            "enter:Internal:1",
            "leave",
            "end:dropped=false:cancelled=true",
        ]
    );
}

#[test]
fn external_multi_file_drop_coalesces_into_single_drop_with_metadata() {
    let (mut session, log) = build_session();
    let (zx, zy) = center_of(&session, "drop-zone");
    let zone_id = find_debug_id(session.store(), "drop-zone");
    assert!(
        session
            .store()
            .try_row::<DragDrop>(zone_id)
            .unwrap()
            .listeners()
            .contains(DragDropEvent::Drop)
    );

    let dir = std::env::temp_dir().join(format!("nv_skia_drop_{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let f1 = dir.join("notes.txt");
    let f2 = dir.join("data.json");
    let f3 = dir.join("pic.png");
    std::fs::write(&f1, b"hello").unwrap();
    std::fs::write(&f2, b"{\"ok\":true}").unwrap();
    std::fs::write(&f3, b"\x89PNG").unwrap();

    session.queue_hovered_file(f1.clone());
    session.queue_hovered_file(f2.clone());
    session.queue_hovered_file(f3.clone());
    assert!(session.flush_pending_os_file_events(Some((zx, zy))).unwrap());
    assert_eq!(session.active_cursor(), CursorKind::Copy);

    session.queue_dropped_file(f1.clone());
    session.queue_dropped_file(f2.clone());
    session.queue_dropped_file(f3.clone());
    assert!(session.flush_pending_os_file_events(Some((zx, zy))).unwrap());

    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(
        log.snapshot(),
        vec![
            "enter:ExternalOs:3",
            "drop-files:3:notes.txt(5:text/plain),data.json(11:application/json),pic.png(4:image/png)",
        ]
    );
}

#[test]
fn os_drop_outside_zone_emits_leave_without_falling_back_to_prev_target() {
    let (mut session, log) = build_session();
    let (zx, zy) = center_of(&session, "drop-zone");

    let dir = std::env::temp_dir().join(format!("nv_skia_drop_miss_{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let f1 = dir.join("outside.txt");
    std::fs::write(&f1, b"hi").unwrap();

    // Hover inside drop-zone -> DragEnter.
    session.queue_hovered_file(f1.clone());
    assert!(session.flush_pending_os_file_events(Some((zx, zy))).unwrap());
    // Drop OUTSIDE the drop-zone with live cursor coordinates -> DragLeave, ZERO Drop.
    session.queue_dropped_file(f1);
    assert!(session.flush_pending_os_file_events(Some((5.0, 5.0))).unwrap());

    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(log.snapshot(), vec!["enter:ExternalOs:1", "leave"]);
}

#[test]
fn accept_empty_rejects_drops_and_mid_drag_source_unmount_or_disabled_target_cancels() {
    #[derive(Clone, Default)]
    struct DynFlags {
        unmount_source: Arc<Mutex<bool>>,
        disable_zone: Arc<Mutex<bool>>,
    }

    fn dyn_drag_app(log: DragLog, flags: DynFlags) -> Node {
        let tick = Signal::new(0u32);
        let hide_src = Signal::new(false);
        let dis_zone = Signal::new(false);
        let (l_enter, l_leave, l_drop) = (log.clone(), log.clone(), log.clone());
        let (l_end, l_empty) = (log.clone(), log);

        Node::new()
            .style(TypedStyle::new().width_px(360.0).height_px(280.0).flex_col().gap(8.0).padding(10.0))
            .child(
                Node::new()
                    .debug_id("bump-btn")
                    .style(TypedStyle::new().width_px(40.0).height_px(20.0))
                    .on_press(move |_| {
                        hide_src.set(*flags.unmount_source.lock().unwrap());
                        dis_zone.set(*flags.disable_zone.lock().unwrap());
                        tick.set(tick.get() + 1);
                    })
                    .child(Text(move || tick.get().to_string())),
            )
            .child(Show::new(move || !hide_src.get(), move || {
                let l_end = l_end.clone();
                Node::new()
                    .debug_id("dyn-src")
                    .style(TypedStyle::new().width_px(120.0).height_px(40.0))
                    .with(DragProps::new().draggable(true).drag_mime("text/plain").drag_data("payload"))
                    .on_drag(DragDropEvent::DragEnd, move |ecx| l_end.push(drag_end_entry(ecx)))
                    .child(Text("Src"))
            }))
            .child(
                Node::new()
                    .debug_id("dyn-zone")
                    .with(table_effect(move || dis_zone.get(), |tx, n, &disabled| {
                        tx.edit::<Interaction>(n).disabled(disabled);
                    }))
                    .style(TypedStyle::new().width_px(160.0).height_px(60.0))
                    .with(DragProps::new().accept(DragAcceptMask::INTERNAL))
                    .on_drag(DragDropEvent::DragEnter, move |_| l_enter.push("enter"))
                    .on_drag(DragDropEvent::DragLeave, move |_| l_leave.push("leave"))
                    .on_drag(DragDropEvent::Drop, move |_| l_drop.push("drop"))
                    .child(Text("Zone")),
            )
            .child(
                Node::new()
                    .debug_id("empty-zone")
                    .style(TypedStyle::new().width_px(160.0).height_px(60.0))
                    .with(DragProps::new().accept(DragAcceptMask::EMPTY))
                    .on_drag(DragDropEvent::Drop, move |_| l_empty.push("empty-drop"))
                    .child(Text("Empty")),
            )
    }

    let log = DragLog::default();
    let flags = DynFlags::default();
    let (app_log, app_flags) = (log.clone(), flags.clone());
    let app =
        ReactiveSkiaApp::from_reactive_view(SurfaceId::ROOT, move || dyn_drag_app(app_log, app_flags));
    let mut session = DesktopSession::new(
        app,
        SurfaceId::ROOT,
        Viewport { width: 360.0, height: 280.0, scale_factor: 1.0 },
        ColorRgba::rgb(15, 23, 42),
        false,
    );
    session.render_and_rasterize().unwrap();

    let (sx, sy) = center_of(&session, "dyn-src");
    let (zx, zy) = center_of(&session, "dyn-zone");
    let (ex, ey) = center_of(&session, "empty-zone");
    let (bx, by) = center_of(&session, "bump-btn");

    // 1. Dropping onto accept=EMPTY rejects drop and reports dropped=false.
    session.handle_pointer_down_logical(sx, sy, 0, ModifiersState::empty()).unwrap();
    session.handle_pointer_move_logical(ex, ey).unwrap();
    assert_eq!(session.active_cursor(), CursorKind::NotAllowed);
    session.handle_pointer_up_logical_ex(ex, ey, 0, ModifiersState::empty()).unwrap();
    assert_eq!(log.snapshot(), vec!["end:dropped=false:cancelled=false"]);

    // 2. Disabling target mid-drag before pointer-up rejects drop & emits DragLeave.
    session.handle_pointer_down_logical(sx, sy, 0, ModifiersState::empty()).unwrap();
    session.handle_pointer_move_logical(zx, zy).unwrap();
    *flags.disable_zone.lock().unwrap() = true;
    // Trigger recomposition so dyn-zone becomes disabled before pointer-up.
    let btn_id = find_debug_id(session.store(), "bump-btn");
    let mut evs = nativeview_abi::EventBatchBuf::with_capacity(1, 0);
    evs.push_press(SurfaceId::ROOT, btn_id, nativeview_abi::TimestampUs(1), bx, by);
    session.dispatch_and_redraw(&evs).unwrap();
    session.handle_pointer_up_logical_ex(zx, zy, 0, ModifiersState::empty()).unwrap();
    assert!(
        !log.snapshot().iter().any(|e| e == "drop"),
        "disabled target must not receive drop: {:?}",
        log.snapshot()
    );
    assert!(log.snapshot().ends_with(&["end:dropped=false:cancelled=false".to_owned()]));

    // 3. Unmounting source mid-drag cancels cleanly on next pointer move.
    *flags.disable_zone.lock().unwrap() = false;
    session.dispatch_and_redraw(&evs).unwrap();
    session.handle_pointer_down_logical(sx, sy, 0, ModifiersState::empty()).unwrap();
    session.handle_pointer_move_logical(zx, zy).unwrap();
    *flags.unmount_source.lock().unwrap() = true;
    session.dispatch_and_redraw(&evs).unwrap();
    session.handle_pointer_move_logical(zx + 2.0, zy + 2.0).unwrap();
    assert_eq!(session.active_cursor(), CursorKind::Default);
}
