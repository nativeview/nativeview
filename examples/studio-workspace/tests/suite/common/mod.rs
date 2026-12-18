#![allow(dead_code)]

use nativeview_tables::TestIdExt;
use std::path::{Path, PathBuf};

use nativeview_abi::{ColorRgba, EventBatchBuf, FrameId, NodeId, SurfaceId, TimestampUs};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_backend_skia::{PixelBuffer, SkiaBackend};
use nativeview_backend_web::WebBackend;
use nativeview_canvas_skia::CanvasSkiaSystem;
use nativeview_canvas_web::CanvasWebSystem;
use nativeview_app::ReactiveRuntimeApp;
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_store::NodeStore;
use nativeview_studio_workspace_app::{
    StudioHostServices, StudioWorkspaceModule, create_surface_for_viewport,
};
use nativeview_tables::tables::TextContent;
use nativeview_web_html::{DataAttrList, HtmlDataAttrs};
use nativeview_web_html_web::register_web_html_systems;
use nv_runtime::RuntimeApp;

/// A module over the Studio-default host services (dark, `en-US`), independent of the OS the
/// tests run on (`NvApp::create` seeds from the OS appearance).
pub fn headless_module(surface_id: SurfaceId) -> StudioWorkspaceModule {
    StudioWorkspaceModule::with_services(surface_id, std::sync::Arc::new(StudioHostServices::new()))
}

pub fn register_studio_tables() {
    nativeview_tables::tables::register_core_tables();
    let _ = <nativeview_canvas::Canvas as nativeview_store::NvTable>::slot();
    nativeview_web_html::register_web_html_tables();
}

pub fn data_attr_in_store(store: &NodeStore, id: NodeId, key: &str) -> Option<String> {
    let res = store.try_row::<HtmlDataAttrs>(id)?.entries();
    let list = store.resource::<DataAttrList>(res)?;
    let stripped = key.strip_prefix("data-").unwrap_or(key);
    list.iter()
        .find(|(k, _)| *k == key || *k == stripped)
        .map(|(_, v)| v.to_owned())
}

pub fn live_node_ids(store: &NodeStore) -> Vec<NodeId> {
    let mut out = Vec::new();
    let mut stack = vec![NodeId::ROOT];
    while let Some(id) = stack.pop() {
        out.push(id);
        stack.extend_from_slice(store.children(id));
    }
    out
}

pub struct MultiBackendHarness {
    pub surface: ReactiveRuntimeApp,
    pub headless: HeadlessBackend,
    pub skia: SkiaBackend,
    pub web: WebBackend,
    pub viewport: Viewport,
    pub next_frame: u64,
}

impl MultiBackendHarness {
    pub fn new(width: f32, height: f32) -> Self {
        register_studio_tables();
        let viewport = Viewport {
            width,
            height,
            scale_factor: 1.0,
        };
        let mut headless = HeadlessBackend::new();
        let mut skia = SkiaBackend::new();
        skia.register_table_system(nativeview_image_skia::ImageSkiaSystem::new());
        skia.register_table_system(CanvasSkiaSystem::new());
        skia.register_table_system(nativeview_text_input_skia::TextInputSkiaSystem::new());
        let mut web = WebBackend::new();
        register_web_html_systems(web.table_registry_mut());
        nativeview_accessibility_web::register_accessibility_web_tables(web.table_registry_mut());
        nativeview_linking_web::register_linking_web_tables(web.table_registry_mut());
        web.register_table_system(nativeview_image_web::ImageWebSystem::new());
        web.register_table_system(CanvasWebSystem::new());
        web.register_table_system(nativeview_text_input_web::TextInputWebSystem::new());
        headless.set_viewport(SurfaceId::ROOT, viewport);
        skia.set_viewport(SurfaceId::ROOT, viewport);
        web.set_viewport(SurfaceId::ROOT, viewport);

        let mut h = Self {
            surface: create_surface_for_viewport(SurfaceId::ROOT, width, height),
            headless,
            skia,
            web,
            viewport,
            next_frame: 1,
        };
        h.render_next();
        h
    }

    pub fn render_next(&mut self) {
        let fid = self.next_frame;
        self.next_frame += 1;
        self.surface.reconcile(FrameId(fid));
        let store = self.surface.surface().store();
        let changes = self.surface.surface().last_changes();
        self.headless
            .commit(store, changes)
            .expect("headless commit");
        self.skia.commit(store, changes).expect("skia commit");
        self.web.commit(store, changes).expect("web commit");
    }

    pub fn find_by_test_id(&self, test_id: &str) -> Option<NodeId> {
        self.surface.surface().store().find_by_test_id(test_id)
    }

    pub fn data_attr(&self, id: NodeId, key: &str) -> Option<String> {
        data_attr_in_store(self.surface.surface().store(), id, key)
    }

    pub fn press(&mut self, test_id: &str) {
        let node_id = self.find_by_test_id(test_id);
        assert!(
            node_id.is_some(),
            "expected node with testID='{test_id}'\n{}",
            self.ascii()
        );
        let node_id = node_id.expect("checked above");
        let store = self.surface.surface().store();
        let rect_of = |h: &HeadlessBackend, s: &nativeview_store::NodeStore| {
            h.scene()
                .visual_rect_of(s, node_id)
                .or_else(|| h.layout_of(node_id))
        };
        let rect_opt = rect_of(&self.headless, store);
        assert!(rect_opt.is_some(), "missing layout rect for testID='{test_id}'");
        let mut rect = rect_opt.expect("checked above");
        assert!(
            rect.width > 0.0 && rect.height > 0.0,
            "zero-sized control '{test_id}': {rect:?}"
        );
        let is_target_or_descendant = |h: Option<NodeId>| {
            let Some(mut cur) = h else {
                return false;
            };
            for _ in 0..=nativeview_layout::MAX_TREE_DEPTH {
                if cur == node_id {
                    return true;
                }
                let Some(parent) = store.parent(cur) else {
                    break;
                };
                cur = parent;
            }
            false
        };
        let mut cx = rect.x + rect.width * 0.5;
        let mut cy = rect.y + rect.height * 0.5;
        let mut hit = self.headless.hit_test(store, cx, cy);
        if !is_target_or_descendant(hit)
            && let Some(layout_rect) = self.headless.layout_of(node_id)
            && self.headless.scene_mut().scroll_into_view_box_with_transform(
                store,
                node_id,
                layout_rect,
                layout_rect,
                |_, tf| tf,
                |scene, sid, tx, ty| {
                    let (sx, sy, _) = scene.set_scroll_offset_clamped(store, sid, tx, ty);
                    (sx, sy)
                },
                None,
            )
        {
            rect = rect_of(&self.headless, store).expect("scrolled rect");
            cx = rect.x + rect.width * 0.5;
            cy = rect.y + rect.height * 0.5;
            hit = self.headless.hit_test(store, cx, cy);
        }
        assert!(
            hit.is_some(),
            "hit_test missed '{test_id}' at ({cx}, {cy}) rect={rect:?}"
        );
        let hit = hit.expect("checked above");
        assert!(
            is_target_or_descendant(Some(hit)),
            "hit_test at center of '{test_id}' hit unrelated Node#{hit} instead of Node#{node_id} (or a descendant)"
        );

        let mut batch = EventBatchBuf::new();
        batch.push_press(
            SurfaceId::ROOT,
            hit,
            TimestampUs(self.next_frame * 16_000),
            cx,
            cy,
        );
        let handled = RuntimeApp::dispatch_events(&mut self.surface, batch.as_validated());
        assert!(handled, "press on '{test_id}' was not handled");
        self.render_next();
    }

    pub fn type_text(&mut self, test_id: &str, text: &str) {
        let node_id = self.find_by_test_id(test_id);
        assert!(
            node_id.is_some(),
            "expected textinput with testID='{test_id}'\n{}",
            self.ascii()
        );
        let node_id = node_id.expect("checked above");
        use nativeview_text_input::TextInputEventBufExt;
        let mut batch = EventBatchBuf::new();
        batch.push_text_change(
            SurfaceId::ROOT,
            node_id,
            TimestampUs(self.next_frame * 16_000),
            text,
        );
        let handled = RuntimeApp::dispatch_events(&mut self.surface, batch.as_validated());
        assert!(handled, "text change on '{test_id}' was not handled");
        self.render_next();
    }

    pub fn ascii(&self) -> String {
        self.headless.render_ascii_tree(self.surface.surface().store())
    }

    pub fn html(&self) -> String {
        self.web.render_html(self.surface.surface().store())
    }

    pub fn rasterize(&self) -> PixelBuffer {
        let mut buf = PixelBuffer::new(self.viewport.width as u32, self.viewport.height as u32);
        self.skia.rasterize(&mut buf, ColorRgba::rgb(11, 17, 32));
        buf
    }

    pub fn assert_no_horizontal_overflow(&self, label: &str) {
        let vp_w = self.viewport.width;
        let store = self.surface.surface().store();
        for id in live_node_ids(store) {
            if id == NodeId::ROOT {
                continue;
            }
            let Some(r) = self.headless.layout_of(id) else {
                continue;
            };
            if r.width <= 0.0 || r.height <= 0.0 {
                continue;
            }
            let text = store.try_row::<TextContent>(id).map(|tc| tc.text());
            assert!(
                r.x >= -0.5,
                "[{label}] node #{} (text={text:?}) has negative x: {r:?}",
                id.raw()
            );
            assert!(
                r.x + r.width <= vp_w + 1.0,
                "[{label}] node #{} (text={text:?}) overflows right edge ({vp_w}): {r:?}",
                id.raw()
            );
        }
    }
}

pub fn write_ppm(path: &Path, buf: &PixelBuffer) {
    let w = buf.width();
    let h = buf.height();
    let mut out = Vec::with_capacity((w * h * 3) as usize + 32);
    out.extend_from_slice(format!("P6\n{w} {h}\n255\n").as_bytes());
    for y in 0..h {
        for x in 0..w {
            let (r, g, b) = buf.get_rgb(x, y).unwrap_or((0, 0, 0));
            out.push(r);
            out.push(g);
            out.push(b);
        }
    }
    std::fs::write(path, out).expect("write ppm screenshot");
}

pub fn unique_test_dir(tag: &str) -> PathBuf {
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let n = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "nv-studio-wave10-{tag}-{}-{n}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

/// Freshly built `nativeview-studio-workspace` cdylib for hot-load tests.
pub fn studio_cdylib_path() -> PathBuf {
    use nativeview_test_support::cargo_artifact::build_workspace_cdylib;
    let root = nativeview_cargo::find_workspace_root(Path::new(env!("CARGO_MANIFEST_DIR"))).expect("workspace root");
    build_workspace_cdylib(&root, "nativeview-studio-workspace").expect("studio cdylib")
}
