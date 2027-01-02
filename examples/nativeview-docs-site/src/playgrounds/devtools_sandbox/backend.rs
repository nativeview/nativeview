//! Sandbox layout/hit-test backend for [`super::DevToolsSandboxDemo`].
//!
//! Native builds run `HeadlessBackend` (Taffy layout + hit-testing); `wasm32` builds query live
//! browser DOM geometry (`getBoundingClientRect`, `getComputedStyle`, `elementsFromPoint`) inside
//! `#pg-devtools-app-preview` / `[data-testid="pg-devtools-app-preview"]` so browser bundles never
//! link `taffy` (`[INV:web-no-taffy]`) while keeping live rect badges, box models, and hit-testing.

use std::cell::Cell;

use nativeview_abi::{NodeId, SurfaceId};
#[cfg(not(target_arch = "wasm32"))]
use nativeview_backend_headless::HeadlessBackend;
#[cfg(target_arch = "wasm32")]
use nativeview_engine::BackendApplyStats;
use nativeview_engine::semantics::{SemanticStyleOracle, StaticSemanticOracle};
use nativeview_engine::{BackendError, LayoutRect, StoreBackend, Viewport};
use nativeview_layout::ResolvedBoxEdges;
use nativeview_store::{ChangeSet, NodeStore, Rgba};
use nativeview_view::devtools::PluginSurfaceMirrorHandle;

pub(super) struct SandboxBackend {
    /// Gates live layout/box-model/background measurement so Frame 0 SSR (native `HeadlessBackend`)
    /// and browser `wasm32` pre-mount hydration render the exact same DOM structure with zero
    /// mismatches, then enables live geometry post-mount.
    layout_ready: Cell<bool>,
    #[cfg(not(target_arch = "wasm32"))]
    inner: HeadlessBackend,
    #[cfg(all(target_arch = "wasm32", feature = "web"))]
    mirror: PluginSurfaceMirrorHandle,
}

impl SandboxBackend {
    pub(super) fn new(_mirror: PluginSurfaceMirrorHandle) -> Self {
        Self {
            layout_ready: Cell::new(false),
            #[cfg(not(target_arch = "wasm32"))]
            inner: HeadlessBackend::new(),
            #[cfg(all(target_arch = "wasm32", feature = "web"))]
            mirror: _mirror,
        }
    }

    pub(super) fn set_layout_ready(&self, ready: bool) {
        self.layout_ready.set(ready);
    }

    pub(super) fn box_edges_of(&self, id: NodeId) -> Option<ResolvedBoxEdges> {
        if !self.layout_ready.get() {
            return None;
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.inner.layout_engine().box_edges_of(id)
        }
        #[cfg(all(target_arch = "wasm32", feature = "web"))]
        {
            wasm_dom::box_edges_of(&self.mirror, id)
        }
        #[cfg(all(target_arch = "wasm32", not(feature = "web")))]
        {
            let _ = id;
            None
        }
    }

    /// What the sandbox knows about styles: the cascade of the native layout, or the rows alone in a
    /// browser, where the page has no laid-out scene.
    pub(super) fn styles(&self) -> Box<dyn SemanticStyleOracle + '_> {
        #[cfg(not(target_arch = "wasm32"))]
        if self.layout_ready.get() {
            return Box::new(self.inner.scene().style_cascade());
        }
        Box::new(StaticSemanticOracle)
    }

    pub(super) fn background_of(&self, _store: &NodeStore, id: NodeId) -> Option<Rgba> {
        if !self.layout_ready.get() {
            return None;
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            Some(self.inner.scene().style_cascade().scalar(
                _store,
                id,
                nativeview_tables::tables::Visual::BACKGROUND,
            ))
        }
        #[cfg(all(target_arch = "wasm32", feature = "web"))]
        {
            wasm_dom::background_of(&self.mirror, id)
        }
        #[cfg(all(target_arch = "wasm32", not(feature = "web")))]
        {
            let _ = id;
            None
        }
    }

    pub(super) fn hit_test_painted(&self, store: &NodeStore, x: f32, y: f32) -> Option<NodeId> {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.inner.scene().hit_test_painted(store, x, y)
        }
        #[cfg(all(target_arch = "wasm32", feature = "web"))]
        {
            wasm_dom::hit_test_painted(&self.mirror, store, x, y)
        }
        #[cfg(all(target_arch = "wasm32", not(feature = "web")))]
        {
            let _ = (store, x, y);
            None
        }
    }
}

impl StoreBackend for SandboxBackend {
    fn name(&self) -> &'static str {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.inner.name()
        }
        #[cfg(target_arch = "wasm32")]
        {
            "sandbox-wasm"
        }
    }

    fn set_viewport(&mut self, _surface_id: SurfaceId, _viewport: Viewport) {
        #[cfg(not(target_arch = "wasm32"))]
        self.inner.set_viewport(_surface_id, _viewport);
    }

    fn commit(
        &mut self,
        _store: &NodeStore,
        _changes: &ChangeSet,
    ) -> Result<nativeview_engine::BackendApplyStats, BackendError> {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.inner.commit(_store, _changes)
        }
        #[cfg(target_arch = "wasm32")]
        {
            Ok(BackendApplyStats::default())
        }
    }

    fn layout_of(&self, node_id: NodeId) -> Option<LayoutRect> {
        if !self.layout_ready.get() {
            return None;
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.inner.layout_of(node_id)
        }
        #[cfg(all(target_arch = "wasm32", feature = "web"))]
        {
            wasm_dom::layout_of(&self.mirror, node_id)
        }
        #[cfg(all(target_arch = "wasm32", not(feature = "web")))]
        {
            let _ = node_id;
            None
        }
    }

    fn reset(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        self.inner.reset();
    }
}

#[cfg(all(target_arch = "wasm32", feature = "web"))]
mod wasm_dom {
    use nativeview_abi::NodeId;
    use nativeview_engine::LayoutRect;
    use nativeview_layout::ResolvedBoxEdges;
    use nativeview_store::NodeStore;
    use nativeview_view::devtools::PluginSurfaceMirrorHandle;
    use wasm_bindgen::JsCast;

    const PREVIEW_SELECTOR: &str =
        r#"[data-testid="pg-devtools-app-preview"], #pg-devtools-app-preview"#;

    fn preview_container() -> Option<(web_sys::Window, web_sys::Document, web_sys::Element)> {
        let win = web_sys::window()?;
        let doc = win.document()?;
        let preview = doc.query_selector(PREVIEW_SELECTOR).ok().flatten()?;
        Some((win, doc, preview))
    }

    fn element_for_node(
        preview: &web_sys::Element,
        mirror: &PluginSurfaceMirrorHandle,
        id: NodeId,
    ) -> Option<web_sys::Element> {
        if id == NodeId::ROOT {
            return Some(preview.clone());
        }
        if let Some(local) = mirror.remote_to_local(id)
            && let Ok(Some(el)) =
                preview.query_selector(&format!(r#"[data-nv-id="{}"]"#, local.raw()))
        {
            return Some(el);
        }
        preview
            .query_selector(&format!(r#"[data-nv-id="{}"]"#, id.raw()))
            .ok()
            .flatten()
    }

    fn parse_px(cs: &web_sys::CssStyleDeclaration, prop: &str) -> f32 {
        let Ok(raw) = cs.get_property_value(prop) else {
            return 0.0;
        };
        let trimmed = raw.trim().strip_suffix("px").unwrap_or(raw.trim());
        trimmed
            .parse::<f32>()
            .ok()
            .filter(|v| v.is_finite())
            .unwrap_or(0.0)
    }

    fn remote_id_of_element(
        el: &web_sys::Element,
        mirror: &PluginSurfaceMirrorHandle,
        store: &NodeStore,
    ) -> Option<NodeId> {
        let raw = el.get_attribute("data-nv-id")?.parse::<u32>().ok()?;
        let local = NodeId::from_raw(raw)?;
        mirror
            .local_to_remote(local)
            .filter(|&id| store.is_live(id))
            .or_else(|| store.is_live(local).then_some(local))
    }

    pub(super) fn layout_of(
        mirror: &PluginSurfaceMirrorHandle,
        id: NodeId,
    ) -> Option<LayoutRect> {
        let (_, _, preview) = preview_container()?;
        let pr = preview.get_bounding_client_rect();
        if id == NodeId::ROOT {
            return Some(LayoutRect {
                x: 0.0,
                y: 0.0,
                width: pr.width() as f32,
                height: pr.height() as f32,
            });
        }
        let el = element_for_node(&preview, mirror, id)?;
        let er = el.get_bounding_client_rect();
        Some(LayoutRect {
            x: (er.left() - pr.left()) as f32,
            y: (er.top() - pr.top()) as f32,
            width: er.width() as f32,
            height: er.height() as f32,
        })
    }

    pub(super) fn background_of(
        mirror: &PluginSurfaceMirrorHandle,
        id: NodeId,
    ) -> Option<nativeview_store::Rgba> {
        let (_, _, preview) = preview_container()?;
        let element = element_for_node(&preview, mirror, id)?;
        nativeview_backend_web_runtime::wasm::computed_srgb_background(&element)
    }

    pub(super) fn box_edges_of(
        mirror: &PluginSurfaceMirrorHandle,
        id: NodeId,
    ) -> Option<ResolvedBoxEdges> {
        let (win, _, preview) = preview_container()?;
        let el = element_for_node(&preview, mirror, id)?;
        let er = el.get_bounding_client_rect();
        let cs = win.get_computed_style(&el).ok().flatten()?;
        let margin = [
            parse_px(&cs, "margin-top"),
            parse_px(&cs, "margin-right"),
            parse_px(&cs, "margin-bottom"),
            parse_px(&cs, "margin-left"),
        ];
        let border = [
            parse_px(&cs, "border-top-width").max(0.0),
            parse_px(&cs, "border-right-width").max(0.0),
            parse_px(&cs, "border-bottom-width").max(0.0),
            parse_px(&cs, "border-left-width").max(0.0),
        ];
        let padding = [
            parse_px(&cs, "padding-top").max(0.0),
            parse_px(&cs, "padding-right").max(0.0),
            parse_px(&cs, "padding-bottom").max(0.0),
            parse_px(&cs, "padding-left").max(0.0),
        ];
        let content_w =
            (er.width() as f32 - border[1] - border[3] - padding[1] - padding[3]).max(0.0);
        let content_h =
            (er.height() as f32 - border[0] - border[2] - padding[0] - padding[2]).max(0.0);
        Some(ResolvedBoxEdges {
            margin,
            border,
            padding,
            content_w,
            content_h,
        })
    }

    pub(super) fn hit_test_painted(
        mirror: &PluginSurfaceMirrorHandle,
        store: &NodeStore,
        x: f32,
        y: f32,
    ) -> Option<NodeId> {
        if !x.is_finite() || !y.is_finite() {
            return None;
        }
        let (_, doc, preview) = preview_container()?;
        let pr = preview.get_bounding_client_rect();
        let cx = pr.left() + f64::from(x);
        let cy = pr.top() + f64::from(y);

        let hits = doc.elements_from_point(cx as f32, cy as f32);
        for i in 0..hits.length() {
            let Ok(el) = hits.get(i).dyn_into::<web_sys::Element>() else {
                continue;
            };
            if !preview.contains(Some(el.as_ref())) {
                continue;
            }
            if let Ok(Some(nv_el)) = el.closest("[data-nv-id]")
                && preview.contains(Some(nv_el.as_ref()))
                && let Some(remote) = remote_id_of_element(&nv_el, mirror, store)
            {
                return Some(remote);
            }
        }

        // Fallback when `elementsFromPoint` misses (e.g. scrolled outside viewport): scan
        // mirrored `[data-nv-id]` descendants in reverse DOM paint order.
        if let Ok(nodes) = preview.query_selector_all("[data-nv-id]") {
            for idx in (0..nodes.length()).rev() {
                let Some(node) = nodes.item(idx) else {
                    continue;
                };
                let Ok(el) = node.dyn_into::<web_sys::Element>() else {
                    continue;
                };
                let r = el.get_bounding_client_rect();
                if cx >= r.left() && cx <= r.right() && cy >= r.top() && cy <= r.bottom()
                    && let Some(remote) = remote_id_of_element(&el, mirror, store)
                {
                    return Some(remote);
                }
            }
        }

        if x >= 0.0 && y >= 0.0 && f64::from(x) <= pr.width() && f64::from(y) <= pr.height() {
            Some(NodeId::ROOT)
        } else {
            None
        }
    }
}
