//! End-to-end `DesktopSession` tests for internal drag-and-drop (4px slop, `:active` cancellation,
//! `:drag-over` pixel mutation, ghost pill overlay, `Escape`/blur cancel) and multi-file external
//! OS drops (`HoveredFile`/`DroppedFile` coalescing).

use std::sync::{Arc, Mutex};

use nve_abi::{ColorRgba, DragDropEvent, DragSourceKind, SurfaceId};
use nve_backend_skia::CursorKind;
use nve_dioxus::prelude::*;
use nve_dioxus::{DioxusRuntimeApp, DioxusSurface};
use nve_engine::Viewport;
use nve_tables::tables::{DebugId, DragAcceptMask, DragDrop, DropEffect};
use winit::keyboard::{Key, ModifiersState, NamedKey};

use super::{DesktopSession, RuntimeAppDesktopBridge};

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

fn find_debug_id(store: &nve_store::NodeStore, target: &str) -> nve_abi::NodeId {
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
    session: &DesktopSession<RuntimeAppDesktopBridge<DioxusRuntimeApp>>,
    id: &str,
) -> (f32, f32) {
    let nid = find_debug_id(session.store(), id);
    let r = session.layout_of(nid).expect("node layout");
    (r.x + r.width * 0.5, r.y + r.height * 0.5)
}

#[component]
fn DragTestApp() -> Element {
    let log = dioxus_core::consume_context::<DragLog>();
    let mut dropped_label = use_signal(|| "waiting".to_owned());
    let l_press = log.clone();
    let l_start = log.clone();
    let l_end = log.clone();
    let l_enter = log.clone();
    let l_leave = log.clone();
    let l_drop = log.clone();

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
        .on_drag_over(RowPatch::new().background(ColorRgba::rgb(16, 185, 129)));

    rsx! {
        view {
            nve_style: TypedStyle::new()
                .width_px(360.0)
                .height_px(260.0)
                .flex_col()
                .gap(20.0)
                .padding(16.0)
                .background(ColorRgba::rgb(15, 23, 42)),
            view {
                id: "drag-card",
                nve_style: card_style,
                draggable: true,
                drag_mime: "application/x-nve-card",
                drag_data: "card-alpha",
                drop_effect: DropEffectAttr(DropEffect::Move),
                onpress: move |_| { l_press.push("press"); },
                ondragstart: move |ev: DragEvent| {
                    l_start.push(format!("start:{}:{}", ev.payload.mime, String::from_utf8_lossy(&ev.payload.custom)));
                },
                ondragend: move |ev: DragEvent| {
                    l_end.push(format!("end:dropped={}:cancelled={}", ev.dropped, ev.cancelled));
                },
                text { "Alpha" }
            }
            view {
                id: "drop-zone",
                nve_style: zone_style,
                drop_accept: DropAccept(DragAcceptMask::INTERNAL | DragAcceptMask::FILES),
                drop_effect: DropEffectAttr(DropEffect::Copy),
                ondragenter: move |ev: DragEvent| {
                    l_enter.push(format!("enter:{:?}:{}", ev.source_kind, ev.item_count));
                },
                ondragleave: move |_| { l_leave.push("leave"); },
                ondrop: move |ev: DragEvent| {
                    if ev.source_kind == DragSourceKind::ExternalOs {
                        let names: Vec<String> = ev
                            .payload
                            .files
                            .iter()
                            .map(|f| format!("{}({}:{})", f.name, f.size_bytes, f.mime))
                            .collect();
                        let joined = names.join(",");
                        dropped_label.set(joined.clone());
                        l_drop.push(format!("drop-files:{}:{}", ev.payload.files.len(), joined));
                    } else {
                        let val = String::from_utf8_lossy(&ev.payload.custom).into_owned();
                        dropped_label.set(val.clone());
                        l_drop.push(format!("drop-internal:{}:{}", ev.payload.mime, val));
                    }
                },
                text { "{dropped_label}" }
            }
        }
    }
}

fn build_session() -> (DesktopSession<RuntimeAppDesktopBridge<DioxusRuntimeApp>>, DragLog) {
    let log = DragLog::default();
    let surface = DioxusSurface::new(SurfaceId::ROOT, DragTestApp).with_context(log.clone());
    let app = RuntimeAppDesktopBridge::new(DioxusRuntimeApp::new(surface));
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
            "start:application/x-nve-card:card-alpha",
            "enter:Internal:1",
            "drop-internal:application/x-nve-card:card-alpha",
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
    assert!(session.handle_window_blur().unwrap());

    assert_eq!(
        log.snapshot(),
        vec![
            "start:application/x-nve-card:card-alpha",
            "enter:Internal:1",
            "leave",
            "end:dropped=false:cancelled=true",
            "start:application/x-nve-card:card-alpha",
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

    let dir = std::env::temp_dir().join(format!("nve_skia_drop_{}", std::process::id()));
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
