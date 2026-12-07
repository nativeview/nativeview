//! Dev-only (`dev-probes`) `StoreWireReplica<WebBackend>` probe for the single-sourced
//! host conformance suite ([INV:host-conformance-single-source]). Zero bytes in production bundles.

use nativeview_abi::{EventBatchBuf, SurfaceId};
use nativeview_backend_web::WebBackend;
use nativeview_engine::{StoreBackend, StoreWireReplica, Viewport};
use nativeview_tables::tables::{AriaRole, core_realization_order, register_core_tables};
use wasm_bindgen::prelude::*;

/// Live browser `StoreWireReplica` + `WebBackend` mount driven by `hosts/web-shell/e2e/conformance.mjs`.
#[wasm_bindgen]
pub struct NvWebConformanceProbe {
    replica: StoreWireReplica<WebBackend>,
    batch: EventBatchBuf,
}

#[wasm_bindgen]
impl NvWebConformanceProbe {
    /// Mounts a fresh `WebBackend` into `#<container_id>` at `(width, height)` DIPs.
    #[wasm_bindgen(constructor)]
    pub fn new(container_id: &str, width: f32, height: f32) -> Result<Self, JsValue> {
        register_core_tables();
        let doc = web_sys::window()
            .and_then(|w| w.document())
            .ok_or_else(|| JsValue::from_str("missing document"))?;
        let container = doc
            .get_element_by_id(container_id)
            .ok_or_else(|| JsValue::from_str(&format!("mount '#{container_id}' not found")))?;
        let mut web = WebBackend::mount_into(container);
        web.set_viewport(SurfaceId::ROOT, Viewport { width, height, scale_factor: 1.0 });
        Ok(Self {
            replica: StoreWireReplica::new(web, core_realization_order()),
            batch: EventBatchBuf::new(),
        })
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
        self.batch.clear();
        self.replica.backend_mut().drain_events(&mut self.batch);
        let mut out = Vec::new();
        for ev in self.batch.as_validated().iter() {
            if let Some(kind) = ev.interaction() {
                out.push(ev.node().raw());
                out.push(kind as u32);
            }
        }
        out
    }

    /// Detaches DOM event listeners and clears live state.
    pub fn destroy(&mut self) {
        self.replica.backend_mut().detach_dom();
    }
}

/// Maps Chrome's computed AXTree role string through the canonical Rust `AriaRole::parse` (`-1`: unknown).
#[wasm_bindgen]
pub fn nv_conformance_parse_aria_role(role: &str) -> i32 {
    AriaRole::parse(role).map_or(-1, |r| i32::from(r as u8))
}
