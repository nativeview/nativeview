//! The skia-shell runner of the host conformance spec ([INV:host-conformance-single-source]): a
//! replay [`DesktopApp`] serves each case's `NV02` frames to a real [`DesktopSession`], and the
//! probe observes it through the session's own layout, hit test, input path, AccessKit tree and
//! CPU raster.

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;

use accesskit::Toggled;
use nativeview_abi::{ColorRgba, FrameId, NodeId, SurfaceId, ValidatedEvents};
use nativeview_accessibility::{AccessKitTreeBridge, aria_role_to_accesskit};
use nativeview_engine::Viewport;
use nativeview_host_conformance::{
    A11y, CaseVector, DirectPackProbe, Event, Host, MenuItemDump, Probe, Rect, ThemeSnapshotDump,
    cases, pack_cases, run, run_direct_pack,
};
use nativeview_engine::semantics::SemanticStyleOracle;
use nativeview_tables::tables::{AriaRole, AriaTriState};
use winit::keyboard::{Key, ModifiersState, NamedKey};

use super::{DesktopApp, DesktopHostError, DesktopSession, DesktopSessionTestExt};

#[derive(Default)]
struct Shared {
    pending: Option<Vec<u8>>,
    events: Vec<Event>,
    close_events: Vec<u32>,
    close_request: bool,
}

/// Serves the frame the probe queued once, and records every interaction event.
struct ReplayApp {
    shared: Rc<RefCell<Shared>>,
    current: Vec<u8>,
}

impl DesktopApp for ReplayApp {
    fn generation(&self) -> u64 {
        1
    }

    fn render(&mut self, _frame_id: FrameId) -> &[u8] {
        self.current = self.shared.borrow_mut().pending.take().unwrap_or_default();
        &self.current
    }

    fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
        let mut shared = self.shared.borrow_mut();
        for ev in events.iter() {
            if let Some(kind) = ev.interaction() {
                if ev.is_close_request_key_down() {
                    shared.close_request = true;
                }
                shared.events.push((ev.node().raw(), kind as u32));
            } else if ev.is_custom() && ev.custom_name() == "close" {
                shared.close_events.push(ev.node().raw());
            }
        }
        false
    }

    fn take_close_request(&mut self) -> bool {
        std::mem::take(&mut self.shared.borrow_mut().close_request)
    }

    fn apply_hot_patch(&mut self, _patch: &[u8]) -> bool {
        false
    }

    fn reload(&mut self, _path: &Path, _surface_id: SurfaceId, _g: u64, _b: u64, _r: &[u8]) -> Result<u64, DesktopHostError> {
        Ok(1)
    }
}

struct SkiaProbe {
    session: DesktopSession<ReplayApp>,
    shared: Rc<RefCell<Shared>>,
}

impl SkiaProbe {
    fn new(case: &CaseVector) -> Self {
        let shared = Rc::new(RefCell::new(Shared::default()));
        let app = ReplayApp { shared: Rc::clone(&shared), current: Vec::new() };
        let (width, height) = case.viewport;
        let viewport = Viewport { width, height, scale_factor: 1.0 };
        let mut session = DesktopSession::new(app, SurfaceId::ROOT, viewport, ColorRgba::BLACK, false);
        session.attach_shell_capabilities();
        Self { session, shared }
    }
}

fn node(raw: u32) -> NodeId {
    NodeId::from_raw_or_null(raw)
}

impl Probe for SkiaProbe {
    fn deliver(&mut self, frame: &[u8]) {
        self.shared.borrow_mut().pending = Some(frame.to_vec());
        self.session.render_and_rasterize().expect("replay frame applies");
    }

    fn frame(&mut self, raw: u32) -> Option<Rect> {
        let id = node(raw);
        let store = self.session.store();
        let scene = self.session.backend().layout_tree().scene();
        let mut cur = id;
        if !store.is_live(cur) || scene.style_cascade().is_display_contents(store, id) {
            return None;
        }
        while !cur.is_null() {
            if !scene.is_displayed(store, cur) {
                return None;
            }
            cur = store.parent(cur).unwrap_or(NodeId::NULL);
        }
        let r = self.session.layout_of(id)?;
        Some(Rect { x: r.x, y: r.y, width: r.width, height: r.height })
    }

    fn hit(&mut self, x: f32, y: f32) -> u32 {
        let store = self.session.store();
        let scene = self.session.backend().layout_tree().scene();
        scene.hit_test_painted(store, x, y).map_or(0, |n| n.raw())
    }

    fn click(&mut self, x: f32, y: f32) {
        self.session.handle_click_logical(x, y).expect("click dispatches");
    }

    fn key(&mut self, raw: u32, key: &str) {
        self.session.focus_node(Some(node(raw))).expect("focus dispatches");
        let winit_key = match key {
            "Tab" => Key::Named(NamedKey::Tab),
            "Escape" => Key::Named(NamedKey::Escape),
            "Enter" => Key::Named(NamedKey::Enter),
            "ArrowDown" => Key::Named(NamedKey::ArrowDown),
            "ArrowUp" => Key::Named(NamedKey::ArrowUp),
            "ArrowLeft" => Key::Named(NamedKey::ArrowLeft),
            "ArrowRight" => Key::Named(NamedKey::ArrowRight),
            "Backspace" => Key::Named(NamedKey::Backspace),
            " " => Key::Named(NamedKey::Space),
            other => Key::Character(other.into()),
        };
        self.session.handle_keyboard_input(&winit_key, None, ModifiersState::empty()).expect("key down dispatches");
        self.session.handle_keyup(key, "", ModifiersState::empty()).expect("key up dispatches");
    }

    fn take_events(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.shared.borrow_mut().events)
    }

    fn a11y(&mut self, raw: u32) -> Option<A11y> {
        let mut bridge = AccessKitTreeBridge::new();
        bridge.activate();
        let tree = self.session.build_a11y_full_tree(&mut bridge, "conformance");
        let key = bridge.encode_store_node_id(node(raw));
        let (_, n) = tree.nodes.into_iter().find(|(k, _)| *k == key)?;
        let role = AriaRole::ALL.iter().find(|&&r| aria_role_to_accesskit(r) == n.role()).map_or(u8::MAX, |&r| r as u8);
        let checked = n.toggled().map(|t| match t {
            Toggled::False => AriaTriState::False as u8,
            Toggled::True => AriaTriState::True as u8,
            Toggled::Mixed => AriaTriState::Mixed as u8,
        });
        let value_now = n.numeric_value().map(|v| v as f32);
        Some(A11y { role, label: n.label().unwrap_or_default().to_owned(), checked, value_now })
    }

    fn pixel(&mut self, x: f32, y: f32) -> Option<u32> {
        let (r, g, b) = self.session.render_and_rasterize().ok()?.get_rgb(x as u32, y as u32)?;
        Some(u32::from_be_bytes([r, g, b, 0xFF]))
    }

    fn focus(&mut self, raw: u32) {
        let _ = self.session.focus_node(Some(node(raw)));
    }

    fn focused(&mut self) -> u32 {
        self.session.focused_node().map_or(0, NodeId::raw)
    }

    fn take_close_events(&mut self) -> Vec<u32> {
        std::mem::take(&mut self.shared.borrow_mut().close_events)
    }

    fn scroll(&mut self, raw: u32, dx: f32, dy: f32) {
        let (store, backend) = self.session.replica_mut().store_and_backend_mut();
        let _ = backend.apply_scroll_delta(store, node(raw), dx, dy);
    }

    fn scroll_offset(&mut self, raw: u32) -> Option<(f32, f32)> {
        Some(self.session.backend().scroll_offset(node(raw)))
    }
}

#[test]
fn skia_shell_runs_every_conformance_case() {
    run(Host::SkiaShell, &cases(), SkiaProbe::new).assert_complete(Host::SkiaShell);
}

#[test]
fn skia_shell_runs_every_pack_conformance_case() {
    run(Host::SkiaShell, &pack_cases(), SkiaProbe::new).assert_complete(Host::SkiaShell);
}

struct SkiaDirectPackProbe {
    menu_backend: std::sync::Arc<nativeview_desktop_menu::MemoryDesktopMenu>,
    menu: nativeview_desktop_menu::DesktopMenuService,
    clipboard: nativeview_clipboard::ClipboardService,
    filesystem: nativeview_filesystem::FilesystemService,
    linking: nativeview_linking::LinkingService,
    system_env: nativeview_system_env::SystemEnvService,
}

impl SkiaDirectPackProbe {
    fn new() -> Self {
        use std::sync::Arc;
        // `cargo test` runs tests on worker threads while libtest holds the main thread, so
        // AppKit's main-queue `NativeDesktopMenu` cannot synchronously pump here (`macos-shell`,
        // `gtk-shell`, and `qt-shell` exercise the live native menu cores on their main threads).
        // `DesktopMenuService::new(MemoryDesktopMenu)` still executes production `DesktopMenuRules`
        // validation and full tree/patch snapshots on every OS.
        let menu_backend = Arc::new(nativeview_desktop_menu::MemoryDesktopMenu::new());

        #[cfg(target_os = "macos")]
        let clipboard = {
            use std::sync::atomic::{AtomicU64, Ordering};
            static PASTEBOARD_SEQ: AtomicU64 = AtomicU64::new(1);
            let seq = PASTEBOARD_SEQ.fetch_add(1, Ordering::Relaxed);
            nativeview_clipboard::ClipboardService::new(Arc::new(
                nativeview_clipboard::NativeClipboard::with_pasteboard_name(format!(
                    "io.github.nativeview.skia.pack_direct.{}.{}",
                    std::process::id(),
                    seq
                )),
            ))
        };
        #[cfg(not(target_os = "macos"))]
        let clipboard = nativeview_clipboard::ClipboardService::new(Arc::new(
            nativeview_clipboard::MemoryClipboard::new(),
        ));

        Self {
            menu: nativeview_desktop_menu::DesktopMenuService::new(Arc::clone(&menu_backend)),
            menu_backend,
            clipboard,
            filesystem: nativeview_filesystem::FilesystemService::new(Arc::new(
                nativeview_filesystem::NativeFilesystem::new(),
            )),
            linking: nativeview_linking::LinkingService::new(Arc::new(
                nativeview_linking::NativeLinking::new(),
            )),
            system_env: nativeview_system_env::SystemEnvService::new(Arc::new(
                nativeview_system_env::NativeSystemEnv::new(),
            )),
        }
    }
}

impl DirectPackProbe for SkiaDirectPackProbe {
    fn set_app_menu(&mut self, items: Vec<nativeview_desktop_menu::MenuItemSpec>) -> Result<(), nativeview_abi::NvModStatus> {
        self.menu.set_app_menu(items)
    }

    fn update_menu_item(&mut self, patch: nativeview_desktop_menu::MenuItemPatch) -> Result<(), nativeview_abi::NvModStatus> {
        self.menu.update_item(patch)
    }

    fn inspect_menu_item(&mut self, item_id: u32) -> Option<MenuItemDump> {
        self.menu_backend.app_menu().into_iter().find(|i| i.id == item_id).map(|i| MenuItemDump {
            label: i.label,
            enabled: i.enabled,
            checked: i.checked,
        })
    }

    fn clipboard_clear(&mut self) -> Result<(), nativeview_abi::NvModStatus> {
        self.clipboard.clear()
    }

    fn clipboard_has_text(&mut self) -> Result<bool, nativeview_abi::NvModStatus> {
        self.clipboard.has_text()
    }

    fn clipboard_read_text(&mut self) -> Result<Option<String>, nativeview_abi::NvModStatus> {
        self.clipboard.read_text()
    }

    fn clipboard_write_text_raw(&mut self, bytes: &[u8]) -> Result<(), nativeview_abi::NvModStatus> {
        let s = core::str::from_utf8(bytes).map_err(|_| nativeview_abi::NvModStatus::InvalidArg)?;
        self.clipboard.write_text(s)
    }

    fn filesystem_standard_path(&mut self, kind: u8) -> Result<String, nativeview_abi::NvModStatus> {
        let k = nativeview_filesystem::StandardPathKind::try_from_u8(kind)
            .ok_or(nativeview_abi::NvModStatus::InvalidArg)?;
        self.filesystem.standard_path(k)
    }

    fn linking_can_open_url(&mut self, url: &str) -> Result<bool, nativeview_abi::NvModStatus> {
        self.linking.can_open_url(url)
    }

    fn linking_open_url(&mut self, url: &str) -> Result<(), nativeview_abi::NvModStatus> {
        self.linking.open_url(url)
    }

    fn system_env_theme(&mut self) -> Result<ThemeSnapshotDump, nativeview_abi::NvModStatus> {
        let t = self.system_env.get_theme()?;
        Ok(ThemeSnapshotDump {
            color_scheme: t.color_scheme as u8,
            scale_factor_x100: t.scale_factor_x100,
            font_scale_x1000: t.font_scale_x1000,
        })
    }

    fn system_env_locale(&mut self) -> Result<String, nativeview_abi::NvModStatus> {
        Ok(self.system_env.get_locale()?.language)
    }
}

#[test]
fn skia_shell_runs_every_direct_pack_conformance_case() {
    let mut probe = SkiaDirectPackProbe::new();
    run_direct_pack(Host::SkiaShell, &mut probe).assert_complete(Host::SkiaShell);
}
