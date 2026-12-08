//! Dev-only (`dev-probes`) `StoreWireReplica<WebBackend>` probe for the single-sourced
//! host conformance suite ([INV:host-conformance-single-source]). Zero bytes in production bundles.

use nativeview_abi::{EventBatchBuf, SurfaceId};
use nativeview_backend_web::WebBackend;
use nativeview_engine::{StoreBackend, StoreWireReplica, Viewport};
use nativeview_store::NvTable as _;
use nativeview_tables::tables::{AriaRole, core_realization_order, register_core_tables};
use wasm_bindgen::prelude::*;

/// Live browser `StoreWireReplica` + `WebBackend` mount driven by `hosts/web-shell/e2e/conformance.mjs`.
#[wasm_bindgen]
pub struct NvWebConformanceProbe {
    replica: StoreWireReplica<WebBackend>,
    batch: EventBatchBuf,
    interaction_events: Vec<u32>,
    close_events: Vec<u32>,
}

#[wasm_bindgen]
impl NvWebConformanceProbe {
    /// Mounts a fresh zero-module `WebBackend` into `#<container_id>` at `(width, height)` DIPs.
    #[wasm_bindgen(constructor)]
    pub fn new(container_id: &str, width: f32, height: f32) -> Result<Self, JsValue> {
        Self::mount(container_id, width, height, false)
    }

    /// Mounts a `WebBackend` with the opt-in module pack (`nv.canvas`, `nv.svg`, `nv.shader`,
    /// `nv.gauge`, `nv.chart`) registered for `PackConformance` verification.
    pub fn new_pack(container_id: &str, width: f32, height: f32) -> Result<Self, JsValue> {
        Self::mount(container_id, width, height, true)
    }

    fn mount(container_id: &str, width: f32, height: f32, register_pack: bool) -> Result<Self, JsValue> {
        register_core_tables();
        nativeview_web_html::register_web_html_tables();
        if register_pack {
            let _ = nativeview_canvas::Canvas::slot();
            let _ = nativeview_svg::Svg::slot();
            let _ = nativeview_shader::Shader::slot();
            let _ = nativeview_gauge::Gauge::slot();
            let _ = nativeview_charts::Chart::slot();
        }
        let doc = web_sys::window()
            .and_then(|w| w.document())
            .ok_or_else(|| JsValue::from_str("missing document"))?;
        let container = doc
            .get_element_by_id(container_id)
            .ok_or_else(|| JsValue::from_str(&format!("mount '#{container_id}' not found")))?;
        let mut web = WebBackend::mount_into(container);
        nativeview_web_html_web::register_web_html_systems(web.table_registry_mut());
        if register_pack {
            web.register_table_system(nativeview_canvas_web::CanvasWebSystem::new())
                .register_table_system(nativeview_svg_web::SvgWebSystem)
                .register_table_system(nativeview_shader_web::ShaderWebSystem::new())
                .register_table_system(nativeview_gauge_web::GaugeWebSystem)
                .register_table_system(nativeview_charts_web::ChartWebSystem);
        }
        web.set_viewport(SurfaceId::ROOT, Viewport { width, height, scale_factor: 1.0 });
        Ok(Self {
            replica: StoreWireReplica::new(web, core_realization_order()),
            batch: EventBatchBuf::new(),
            interaction_events: Vec::new(),
            close_events: Vec::new(),
        })
    }

    fn drain_into_queues(&mut self) {
        self.batch.clear();
        self.replica.backend_mut().drain_events(&mut self.batch);
        for ev in self.batch.as_validated().iter() {
            if let Some(kind) = ev.interaction() {
                self.interaction_events.push(ev.node().raw());
                self.interaction_events.push(kind as u32);
            } else if ev.is_custom() && ev.custom_name() == "close" {
                self.close_events.push(ev.node().raw());
            }
        }
    }

    /// Applies one `NV02` keyframe or delta frame directly to the live DOM.
    pub fn deliver(&mut self, frame: &[u8]) -> Result<(), JsValue> {
        self.replica
            .submit_nv02_frame(frame)
            .map(|_| ())
            .map_err(|e| JsValue::from_str(&format!("conformance deliver failed: {e}")))
    }

    /// Drains received interaction events as flat `[node_id, event_kind, ...]` pairs.
    pub fn take_events(&mut self) -> Vec<u32> {
        self.drain_into_queues();
        std::mem::take(&mut self.interaction_events)
    }

    /// Drains received custom `"close"` events as raw node ids in order.
    pub fn take_close_events(&mut self) -> Vec<u32> {
        self.drain_into_queues();
        std::mem::take(&mut self.close_events)
    }

    /// Detaches DOM event listeners and clears live state.
    pub fn destroy(&mut self) {
        self.replica.backend_mut().detach_dom();
    }
}

/// Maps Chrome's computed AXTree role string through the canonical Rust `AriaRole::parse` (`-1`: unknown).
#[wasm_bindgen]
pub fn nv_conformance_parse_aria_role(role: &str) -> i32 {
    if role.eq_ignore_ascii_case("progressindicator") {
        return i32::from(AriaRole::ProgressBar as u8);
    }
    AriaRole::parse(role).map_or(-1, |r| i32::from(r as u8))
}
