//! End-to-end `DesktopSession` Tab focus traversal test for the Component Page modal overlay.

use std::path::Path;

use nativeview_abi::{ColorRgba, FrameId, KeyOutcome, NodeId, SurfaceId, ValidatedEvents};
use nativeview_backend_skia_desktop::{DesktopApp, DesktopHostError, DesktopSession};
use nativeview_engine::devtools::{ComponentPageRequest, ComponentPageSurroundings};
use nativeview_engine::Viewport;
use nativeview_tables::tables::{DebugId, Interaction};
use nativeview_view::{component, view, Node, ReactiveSurface, Text, View};
use winit::keyboard::{Key, ModifiersState, NamedKey};

#[component]
fn SampleTile() -> impl View {
    view! { Node(test_id: "sample-tile") { Text("Tile") } }
}

struct SurfaceApp {
    surface: ReactiveSurface,
    wire: Vec<u8>,
}

impl SurfaceApp {
    fn new() -> Self {
        let surface = ReactiveSurface::new(SurfaceId::ROOT, || {
            Node::new()
                .child(
                    Node::new()
                        .test_id("bg-app-button")
                        .aria(nativeview_view::AriaProps::new().role(nativeview_tables::tables::AriaRole::Button))
                        .on_press(|_| {})
                        .child(Text("Bg")),
                )
                .child(view! { SampleTile() })
        });
        Self {
            surface,
            wire: Vec::new(),
        }
    }
}

impl DesktopApp for SurfaceApp {
    fn generation(&self) -> u64 {
        1
    }

    fn render(&mut self, frame_id: FrameId) -> &[u8] {
        self.wire.clear();
        self.surface.render_nv02(frame_id, &mut self.wire);
        &self.wire
    }

    fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
        self.surface.dispatch_events(events)
    }

    fn take_close_request(&mut self) -> bool {
        self.surface.take_close_request()
    }

    fn drain_pointer_capture_requests(
        &mut self,
        sink: &mut dyn FnMut(nativeview_engine::tracker::PointerCaptureRequest),
    ) {
        self.surface.drain_pointer_capture_requests(sink);
    }

    fn take_key_outcome(&mut self) -> KeyOutcome {
        self.surface.take_key_outcome()
    }

    fn take_default_prevented(&mut self) -> bool {
        self.surface.take_default_prevented()
    }

    fn apply_hot_patch(&mut self, _patch: &[u8]) -> bool {
        false
    }

    fn reload(
        &mut self,
        _p: &Path,
        _s: SurfaceId,
        _g: u64,
        _b: u64,
        _r: &[u8],
    ) -> Result<u64, DesktopHostError> {
        Ok(1)
    }
}

fn find_by_test_id(session: &DesktopSession<SurfaceApp>, tid: &str) -> NodeId {
    session
        .store()
        .live_nodes()
        .find(|&id| {
            session
                .store()
                .try_row::<DebugId>(id)
                .is_some_and(|d| d.test_id() == tid)
        })
        .unwrap_or_else(|| panic!("missing test_id {tid}"))
}

#[test]
fn component_page_modal_tab_cycles_across_interactive_close_and_overlay_on_skia() {
    let mut session = DesktopSession::new(
        SurfaceApp::new(),
        SurfaceId::ROOT,
        Viewport {
            width: 1024.0,
            height: 768.0,
            scale_factor: 1.0,
        },
        ColorRgba::rgb(255, 255, 255),
        false,
    );
    session.ingest_frame().expect("initial frame");
    let bg_btn = find_by_test_id(&session, "bg-app-button");
    let tile = find_by_test_id(&session, "sample-tile");

    // Focus the background button first, then open the Component Page overlay.
    session.focus_node(Some(bg_btn)).expect("focus bg");
    assert_eq!(session.focused_node(), Some(bg_btn));

    session
        .app_mut()
        .surface
        .component_page(&ComponentPageRequest::Open {
            node_id: Some(tile.raw()),
            defined: None,
            stack_index: None,
            surroundings: ComponentPageSurroundings::default(),
            meta: None,
        })
        .expect("open Component Page");
    session.ingest_frame().expect("overlay frame");

    let overlay = find_by_test_id(&session, "nv-comp-page-overlay");
    let btn_interactive = find_by_test_id(&session, "nv-comp-page-interactive");
    let btn_close = find_by_test_id(&session, "nv-comp-page-close");
    assert!(session.store().row::<Interaction>(overlay).autofocus());

    // Place initial focus on the overlay root (as on modal open), then press Tab 3 times via
    // `DesktopSession::handle_keyboard_input` and verify focus cycles Interactive -> Close -> overlay
    // without ever getting stuck on `overlay` or escaping to `bg_btn`.
    session.focus_node(Some(overlay)).expect("focus overlay");
    assert_eq!(session.focused_node(), Some(overlay));

    let tab = Key::Named(NamedKey::Tab);
    session
        .handle_keyboard_input(&tab, None, ModifiersState::empty())
        .expect("Tab 1");
    assert_eq!(
        session.focused_node(),
        Some(btn_interactive),
        "Tab 1 must move focus from overlay to Interactive"
    );

    session
        .handle_keyboard_input(&tab, None, ModifiersState::empty())
        .expect("Tab 2");
    assert_eq!(
        session.focused_node(),
        Some(btn_close),
        "Tab 2 must move focus from Interactive to Close"
    );

    session
        .handle_keyboard_input(&tab, None, ModifiersState::empty())
        .expect("Tab 3");
    assert_eq!(
        session.focused_node(),
        Some(overlay),
        "Tab 3 must wrap back to overlay inside modal (never escaping to bg_btn)"
    );
    assert_ne!(session.focused_node(), Some(bg_btn));
}
