//! Browser `wasm32` popup windows (`open_popup_window` / `close_popup_window`) and
//! `BroadcastChannel` window coordination.

use std::cell::RefCell;
use std::collections::BTreeMap;

use nativeview_abi::SurfaceId;
use nativeview_interop::WindowManager;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

use crate::multi_window::{
    register_mounted_window, teardown_window_handle, PopupWindowError, PopupWindowSpec,
    DEFAULT_WINDOW_SYNC_CHANNEL,
};
use crate::wasm_api::{primary_surface_id_if_mounted, remove_active_shell};

#[wasm_bindgen(inline_js = "export function nv_slice_to_uint8array(bytes) {
  return bytes;
}")]
extern "C" {
    fn nv_slice_to_uint8array(bytes: &[u8]) -> JsValue;
}

struct ActivePopupWindow {
    surface_id: SurfaceId,
    window: web_sys::Window,
}

struct WindowSyncChannel {
    channel: web_sys::BroadcastChannel,
    _on_message: Closure<dyn FnMut(web_sys::MessageEvent)>,
}

impl Drop for WindowSyncChannel {
    fn drop(&mut self) {
        self.channel.set_onmessage(None);
        self.channel.close();
    }
}

thread_local! {
    static POPUP_WINDOWS: RefCell<BTreeMap<SurfaceId, ActivePopupWindow>> = const { RefCell::new(BTreeMap::new()) };
    static WINDOW_MANAGER: RefCell<WindowManager> = RefCell::new(WindowManager::new());
    static SYNC_CHANNEL: RefCell<Option<WindowSyncChannel>> = const { RefCell::new(None) };
}

pub(crate) fn popup_window_for_surface(surface_id: SurfaceId) -> Option<web_sys::Window> {
    POPUP_WINDOWS.with(|popups| popups.borrow().get(&surface_id).map(|e| e.window.clone()))
}

pub(crate) fn register_mounted_surface_window(
    surface_id: SurfaceId,
    title: &str,
    width: f32,
    height: f32,
) -> Option<SurfaceId> {
    WINDOW_MANAGER.with(|wm| {
        register_mounted_window(&mut wm.borrow_mut(), surface_id, title, width, height)
    })
}

pub(crate) fn unregister_surface_window(surface_id: SurfaceId) {
    WINDOW_MANAGER.with(|wm| teardown_window_handle(&mut wm.borrow_mut(), Some(surface_id), true));
}

fn ensure_sync_channel(channel_name: &str) -> Result<(), PopupWindowError> {
    SYNC_CHANNEL.with(|slot| {
        if slot.borrow().is_some() {
            return Ok(());
        }
        let channel = web_sys::BroadcastChannel::new(channel_name)
            .map_err(|err| PopupWindowError::BroadcastChannelUnavailable(format!("{err:?}")))?;
        let on_message = Closure::<dyn FnMut(web_sys::MessageEvent)>::new(
            move |_ev: web_sys::MessageEvent| {},
        );
        channel.set_onmessage(Some(on_message.as_ref().unchecked_ref()));
        *slot.borrow_mut() = Some(WindowSyncChannel {
            channel,
            _on_message: on_message,
        });
        Ok(())
    })
}

fn post_sync_bytes(bytes: &[u8]) {
    if bytes.is_empty() {
        return;
    }
    SYNC_CHANNEL.with(|slot| {
        if let Some(sync) = slot.borrow().as_ref() {
            let js_payload = nv_slice_to_uint8array(bytes);
            let _ = sync.channel.post_message(&js_payload);
        }
    });
}

/// Broadcasts raw bytes across sibling browser windows via `BroadcastChannel`.
#[cfg_attr(feature = "wasm-bindgen-exports", wasm_bindgen)]
pub fn broadcast_window_commands(payload: &[u8]) -> Result<(), JsValue> {
    ensure_sync_channel(DEFAULT_WINDOW_SYNC_CHANNEL)
        .map_err(|e| JsValue::from_str(&e.to_string()))?;
    post_sync_bytes(payload);
    Ok(())
}

/// Handle to a secondary browser popup window opened via [`open_popup_window`].
#[cfg_attr(feature = "wasm-bindgen-exports", wasm_bindgen)]
pub struct WebPopupController {
    surface_id: SurfaceId,
    mount_root_id: String,
    channel_name: String,
}

#[cfg_attr(feature = "wasm-bindgen-exports", wasm_bindgen)]
impl WebPopupController {
    /// The number of the surface in the popup.
    #[cfg_attr(feature = "wasm-bindgen-exports", wasm_bindgen(getter))]
    pub fn surface_id(&self) -> u32 {
        self.surface_id.raw()
    }

    /// The number of the window, which is that of its surface.
    #[cfg_attr(feature = "wasm-bindgen-exports", wasm_bindgen(getter))]
    pub fn window_handle(&self) -> u32 {
        self.surface_id.raw()
    }

    /// The id of the element in the popup that holds the surface.
    #[cfg_attr(feature = "wasm-bindgen-exports", wasm_bindgen(getter))]
    pub fn mount_root_id(&self) -> String {
        self.mount_root_id.clone()
    }

    /// The name of the `BroadcastChannel` between the page and the popup.
    #[cfg_attr(feature = "wasm-bindgen-exports", wasm_bindgen(getter))]
    pub fn channel_name(&self) -> String {
        self.channel_name.clone()
    }

    /// Brings the popup to the front. Returns `false` when it is closed.
    pub fn focus(&self) -> bool {
        let ok = WINDOW_MANAGER.with(|wm| wm.borrow_mut().focus_window(self.surface_id).is_ok());
        if !ok {
            return false;
        }
        POPUP_WINDOWS.with(|popups| {
            if let Some(entry) = popups.borrow().get(&self.surface_id) {
                let _ = entry.window.focus();
            }
        });
        true
    }

    /// Gives the popup another title.
    pub fn set_title(&self, title: &str) {
        let _ = WINDOW_MANAGER
            .with(|wm| wm.borrow_mut().set_title(self.surface_id, title.to_owned()));
        POPUP_WINDOWS.with(|popups| {
            if let Some(entry) = popups.borrow().get(&self.surface_id)
                && let Some(doc) = entry.window.document()
            {
                doc.set_title(title);
            }
        });
    }

    /// Closes the popup.
    pub fn close(&self) {
        close_popup_window(self.surface_id.raw());
    }
}

/// Opens a secondary browser popup window for `surface_id` using `window.open(..., features)`
/// and registers its lifecycle in the browser `WindowManager`, returning a clear error if blocked.
#[cfg_attr(feature = "wasm-bindgen-exports", wasm_bindgen)]
pub fn open_popup_window(
    surface_id: u32,
    title: &str,
    width: u32,
    height: u32,
) -> Result<WebPopupController, JsValue> {
    let surface_id = SurfaceId::from_raw(surface_id)
        .ok_or_else(|| JsValue::from_str(&PopupWindowError::InvalidSurfaceId.to_string()))?;
    let spec = PopupWindowSpec::new(surface_id, title, width, height)
        .map_err(|e| JsValue::from_str(&e.to_string()))?;

    let host_window =
        web_sys::window().ok_or_else(|| JsValue::from_str("missing global window"))?;
    let popup = host_window
        .open_with_url_and_target_and_features(
            "",
            &spec.target_name(),
            &spec.format_window_features(),
        )
        .ok()
        .flatten()
        .ok_or_else(|| {
            JsValue::from_str(
                &PopupWindowError::PopupBlocked {
                    surface_id,
                    title: spec.title.clone(),
                }
                .to_string(),
            )
        })?;

    let mount_root_id = spec.mount_root_id();
    if let Some(doc) = popup.document() {
        doc.set_title(&spec.title);
        if doc.get_element_by_id(&mount_root_id).is_none()
            && let Some(body) = doc.body()
            && let Ok(root) = doc.create_element("div")
        {
            root.set_id(&mount_root_id);
            let _ = body.append_child(&root);
        }
    }

    let presentation = spec.to_presentation(primary_surface_id_if_mounted());
    let _opened = WINDOW_MANAGER
        .with(|wm| wm.borrow_mut().open_window(surface_id, presentation))
        .map_err(|e| {
            let _ = popup.close();
            JsValue::from_str(&PopupWindowError::WindowManager(e).to_string())
        })?;

    let _ = ensure_sync_channel(&spec.channel_name);

    POPUP_WINDOWS.with(|popups| {
        popups.borrow_mut().insert(
            surface_id,
            ActivePopupWindow {
                surface_id,
                window: popup,
            },
        );
    });

    Ok(WebPopupController {
        surface_id,
        mount_root_id,
        channel_name: spec.channel_name,
    })
}

/// Closes a previously opened popup window and unregisters its surface.
#[cfg_attr(feature = "wasm-bindgen-exports", wasm_bindgen)]
pub fn close_popup_window(surface_id: u32) {
    let Some(surface_id) = SurfaceId::from_raw(surface_id) else {
        return;
    };
    if let Some(entry) = POPUP_WINDOWS.with(|popups| popups.borrow_mut().remove(&surface_id)) {
        let _ = entry.window.close();
        let _ = WINDOW_MANAGER.with(|wm| wm.borrow_mut().close_window(entry.surface_id));
    }
    remove_active_shell(surface_id);
}
