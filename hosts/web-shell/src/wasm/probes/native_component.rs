//! Dev-only (`dev-probes`) live browser probe for `packages/modules/native-component/web`.

use nativeview_abi::{EventBatchBuf, SurfaceId};
use nativeview_backend_web::WebBackend;
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_native_component::{NativeComponent, NativeComponentProps};
use nativeview_native_component_web::NativeComponentWebSystem;
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_tables::tables::register_core_tables;
use wasm_bindgen::prelude::*;

/// Live `WebBackend` + `NativeComponentWebSystem` mount driven by `e2e/native_component.mjs`.
#[wasm_bindgen]
pub struct NvNativeComponentWebProbe {
    web: WebBackend,
    store: NodeStore,
    changes: ChangeSet,
    batch: EventBatchBuf,
    dial: NodeId,
    missing: NodeId,
    outer: NodeId,
    inner: NodeId,
}

#[wasm_bindgen]
impl NvNativeComponentWebProbe {
    #[wasm_bindgen(constructor)]
    pub fn new(container_id: &str) -> Result<Self, JsValue> {
        register_core_tables();
        let doc = web_sys::window()
            .and_then(|w| w.document())
            .ok_or_else(|| JsValue::from_str("missing document"))?;
        let container = doc
            .get_element_by_id(container_id)
            .ok_or_else(|| JsValue::from_str(&format!("mount '#{container_id}' not found")))?;
        let mut web = WebBackend::mount_into(container);
        nativeview_native_component_web::register(
            web.table_registry_mut(),
            NativeComponentWebSystem::new()
                .with_element("TestDial", "nv-test-dial")
                .with_element("TestBox", "nv-test-box"),
        );
        web.set_viewport(SurfaceId::ROOT, Viewport { width: 400.0, height: 240.0, scale_factor: 1.0 });

        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let (dial, missing, outer, inner) = {
            let mut tx = store.tx();
            let dial = tx.create();
            let props = NativeComponentProps::from_map(|m| {
                m.key("value").i64(42);
                m.key("label").str("Volume");
                m.key("enabled").bool(true);
            })
            .map_err(|e| JsValue::from_str(&format!("{e}")))?;
            tx.edit::<NativeComponent>(dial).component("TestDial").props(Some(&props));
            let missing = tx.create();
            tx.edit::<NativeComponent>(missing).component("MissingWidget");
            let outer = tx.create();
            tx.edit::<NativeComponent>(outer).component("TestBox");
            let inner = tx.create();
            tx.edit::<NativeComponent>(inner).component("TestDial").props(Some(&props));
            tx.set_children(outer, &[inner]);
            tx.set_children(NodeId::ROOT, &[dial, missing, outer]);
            tx.commit_into(&mut changes);
            (dial, missing, outer, inner)
        };
        web.commit(&store, &changes).map_err(|e| JsValue::from_str(&format!("{e}")))?;
        Ok(Self { web, store, changes, batch: EventBatchBuf::new(), dial, missing, outer, inner })
    }

    pub fn dial_node_id(&self) -> u32 { self.dial.raw() }
    pub fn missing_node_id(&self) -> u32 { self.missing.raw() }
    pub fn outer_node_id(&self) -> u32 { self.outer.raw() }
    pub fn inner_node_id(&self) -> u32 { self.inner.raw() }

    pub fn update_dial_props(&mut self, value: i64, label: &str, enabled: bool) -> Result<(), JsValue> {
        let props = NativeComponentProps::from_map(|m| {
            m.key("value").i64(value);
            m.key("label").str(label);
            m.key("enabled").bool(enabled);
        })
        .map_err(|e| JsValue::from_str(&format!("{e}")))?;
        let mut tx = self.store.tx();
        tx.edit::<NativeComponent>(self.dial).props(Some(&props));
        tx.commit_into(&mut self.changes);
        self.web.commit(&self.store, &self.changes).map(|_| ()).map_err(|e| JsValue::from_str(&format!("{e}")))
    }

    pub fn clear_dial_props(&mut self) -> Result<(), JsValue> {
        let mut tx = self.store.tx();
        tx.edit::<NativeComponent>(self.dial).props(None);
        tx.commit_into(&mut self.changes);
        self.web.commit(&self.store, &self.changes).map(|_| ()).map_err(|e| JsValue::from_str(&format!("{e}")))
    }

    pub fn rename_dial(&mut self, component: &str) -> Result<(), JsValue> {
        let mut tx = self.store.tx();
        tx.edit::<NativeComponent>(self.dial).component(component);
        tx.commit_into(&mut self.changes);
        self.web.commit(&self.store, &self.changes).map(|_| ()).map_err(|e| JsValue::from_str(&format!("{e}")))
    }

    pub fn remove_dial(&mut self) -> Result<(), JsValue> {
        let mut tx = self.store.tx();
        tx.set_children(NodeId::ROOT, &[self.missing, self.outer]);
        tx.remove(self.dial);
        tx.commit_into(&mut self.changes);
        self.web.commit(&self.store, &self.changes).map(|_| ()).map_err(|e| JsValue::from_str(&format!("{e}")))
    }

    /// Drains custom events as `Array<[node_id, name, Uint8Array, bubbles]>`.
    pub fn take_custom_events(&mut self) -> js_sys::Array {
        self.batch.clear();
        self.web.drain_events(&mut self.batch);
        let out = js_sys::Array::new();
        for ev in self.batch.as_validated().iter() {
            if !ev.is_custom() {
                continue;
            }
            let entry = js_sys::Array::new();
            entry.push(&JsValue::from(ev.node().raw()));
            entry.push(&JsValue::from_str(ev.custom_name()));
            entry.push(&js_sys::Uint8Array::from(ev.custom_data()).into());
            entry.push(&JsValue::from_bool(ev.bubbles()));
            out.push(&entry);
        }
        out
    }

    pub fn destroy(&mut self) {
        self.web.detach_dom();
    }
}
