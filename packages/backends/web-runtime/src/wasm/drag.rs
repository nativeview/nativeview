//! Browser `wasm32` dropped-file byte reader and lazy drag-listener introspection on
//! [`WebSurfaceController`].

use wasm_bindgen::prelude::*;

use crate::wasm_controller::WebSurfaceController;

#[wasm_bindgen(inline_js = "export function nv_promise_to_uint8_array(promise) {
  return promise.then((buf) => new Uint8Array(buf));
}")]
extern "C" {
    fn nv_promise_to_uint8_array(promise: js_sys::Promise) -> js_sys::Promise;
}

impl WebSurfaceController {
    /// Capture this resolver before dispatch and pass it to
    /// `nativeview_filesystem_web::WebDroppedFile::resolve` inside a drop callback.
    /// It retains only the originating registry, which teardown clears.
    pub fn dropped_file_resolver(
        &self,
    ) -> impl Fn(nativeview_abi::DragFileHandle) -> Option<web_sys::File> + Clone + use<> {
        self.session.borrow().backend().dropped_file_resolver()
    }

    /// Reads the raw bytes of a sandboxed dropped `File` handle as `Promise<Uint8Array>`.
    pub fn read_dropped_file(&self, handle_id: u64) -> Result<js_sys::Promise, JsValue> {
        let file = self.dropped_file_resolver()(nativeview_abi::DragFileHandle(handle_id))
            .ok_or_else(|| {
                JsValue::from_str(&format!("unknown or evicted dropped file handle {handle_id}"))
            })?;
        Ok(nv_promise_to_uint8_array(file.array_buffer()))
    }

    /// Number of live sandboxed dropped `File` handles cached in this surface's registry.
    pub fn dropped_file_count(&self) -> usize {
        self.session.borrow().backend().dropped_file_count()
    }

    /// Returns `true` when lazy drag-source DOM listeners are attached on this surface.
    pub fn has_drag_source_listeners(&self) -> bool {
        self.session.borrow().backend().has_drag_source_listeners()
    }

    /// Returns `true` when lazy drop-target DOM listeners are attached on this surface.
    pub fn has_drop_target_listeners(&self) -> bool {
        self.session.borrow().backend().has_drop_target_listeners()
    }

    /// Returns `true` when any drag-and-drop DOM listener is attached on this surface.
    pub fn has_any_drag_listeners(&self) -> bool {
        let guard = self.session.borrow();
        let b = guard.backend();
        b.has_drag_source_listeners() || b.has_drop_target_listeners()
    }
}
