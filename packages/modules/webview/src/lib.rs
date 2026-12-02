//! Standalone embedded WebView capability (`packages/modules/webview`,
//! `NVE_MOD_WEB_VIEW_SERVICE_ID = 0x001B`, `SLOT_WEBVIEW`).
//!
//! Splits the WebView into:
//! - **Control plane** (`spec/webview.nve.rs`, `0x001B`, `surface_scoped = true`): Synchronous-Handle
//!   Direct-FFI OS service (`DirectWebViewClient`, `NveModWebViewHostOps`, [`WebViewBackend`],
//!   [`WebViewAsyncBackend`], [`MemoryWebView`]).
//! - **Presentation / SSR-bootstrap table** ([`WebView`], `"nve.web_view"`, 0 commands, 0 table
//!   events): `session_id`, `scrollable`, and SSR-only `initial_url`.
//! - **Single-source pure-Rust policy** ([`policy`]): URL allowlist (`https://`, `http://`,
//!   exact `about:blank`) and script-message byte bounds.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

pub mod generated {
    include!(concat!(env!("OUT_DIR"), "/webview_hybrid.generated.rs"));
}

pub mod memory;
pub mod policy;
pub mod table;

use core::mem::{align_of, size_of};

use nve_host_services::{ServiceSlot, ServiceSlotId, SLOT_WEBVIEW};

pub use generated::{
    box_web_view_host_ops, decode_web_view_error, decode_web_view_load_end,
    decode_web_view_load_start, decode_web_view_message, emit_web_view_error,
    emit_web_view_load_end, emit_web_view_load_start, emit_web_view_message,
    register_web_view_wire_bridge, DirectWebViewClient, NveModWebViewHostOps,
    WebViewAsyncBackend, WebViewBackend, WebViewCapabilities, WebViewConfig, WebViewErrorEvent,
    WebViewLoadEndEvent, WebViewLoadStartEvent, WebViewMessageEvent, WebViewNavigationState,
    NVE_MOD_WEB_VIEW_EVENT_ERROR, NVE_MOD_WEB_VIEW_EVENT_LOAD_END,
    NVE_MOD_WEB_VIEW_EVENT_LOAD_START, NVE_MOD_WEB_VIEW_EVENT_MESSAGE,
    NVE_MOD_WEB_VIEW_SCHEMA_HASH, NVE_MOD_WEB_VIEW_SERVICE_ID,
};
pub use memory::{MemoryScriptEvaluator, MemoryWebView, MemoryWebViewSessionSnapshot};
pub use policy::{
    clamp_message_body, is_safe_webview_url, validate_message_body, validate_webview_url,
    MAX_MESSAGE_BYTES, MAX_URL_BYTES,
};
pub use table::WebView;

pub const EVENT_LOAD_START: u32 = NVE_MOD_WEB_VIEW_EVENT_LOAD_START;
pub const EVENT_LOAD_END: u32 = NVE_MOD_WEB_VIEW_EVENT_LOAD_END;
pub const EVENT_ERROR: u32 = NVE_MOD_WEB_VIEW_EVENT_ERROR;
pub const EVENT_MESSAGE: u32 = NVE_MOD_WEB_VIEW_EVENT_MESSAGE;

/// Exact C-ABI POD size in bytes of [`WebViewCapabilities`].
pub const WEBVIEW_CAPABILITIES_REPR_C_LEN: usize = 8;

/// Exact C-ABI POD size in bytes of [`WebViewNavigationState`].
pub const WEBVIEW_NAVIGATION_STATE_REPR_C_LEN: usize = 8;

const _: () = {
    assert!(size_of::<WebViewCapabilities>() == WEBVIEW_CAPABILITIES_REPR_C_LEN);
    assert!(align_of::<WebViewCapabilities>() == 1);
    assert!(size_of::<WebViewNavigationState>() == WEBVIEW_NAVIGATION_STATE_REPR_C_LEN);
    assert!(align_of::<WebViewNavigationState>() == 4);
};

#[cfg(test)]
mod layout_locks {
    use core::mem::offset_of;

    use super::{WebViewCapabilities, WebViewNavigationState};

    const _: () = {
        assert!(offset_of!(WebViewCapabilities, supported) == 0);
        assert!(offset_of!(WebViewCapabilities, supports_evaluate_script) == 1);
        assert!(offset_of!(WebViewCapabilities, supports_post_message) == 2);
        assert!(offset_of!(WebViewCapabilities, supports_history_query) == 3);
        assert!(offset_of!(WebViewCapabilities, supports_load_html) == 4);
        assert!(offset_of!(WebViewCapabilities, reserved0) == 5);
        assert!(offset_of!(WebViewCapabilities, reserved1) == 6);
        assert!(offset_of!(WebViewCapabilities, reserved2) == 7);

        assert!(offset_of!(WebViewNavigationState, progress_bps) == 0);
        assert!(offset_of!(WebViewNavigationState, can_go_back) == 4);
        assert!(offset_of!(WebViewNavigationState, can_go_forward) == 5);
        assert!(offset_of!(WebViewNavigationState, is_loading) == 6);
        assert!(offset_of!(WebViewNavigationState, attached) == 7);
    };
}

/// Typed discriminant for `NVE_MOD_WEB_VIEW_SERVICE_ID` Direct-FFI push events.
#[repr(u32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, nve_abi::ReprEnum)]
pub enum WebViewEventKind {
    LoadStart = 1,
    LoadEnd = 2,
    Error = 3,
    Message = 4,
}

const _: () = {
    assert!(WebViewEventKind::LoadStart as u32 == EVENT_LOAD_START);
    assert!(WebViewEventKind::LoadEnd as u32 == EVENT_LOAD_END);
    assert!(WebViewEventKind::Error as u32 == EVENT_ERROR);
    assert!(WebViewEventKind::Message as u32 == EVENT_MESSAGE);
};

/// Decoded Direct-FFI push event from `NVE_MOD_WEB_VIEW_SERVICE_ID`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WebViewDirectEvent {
    LoadStart {
        session_id: u32,
        url: String,
    },
    LoadEnd {
        session_id: u32,
        url: String,
        can_go_back: bool,
        can_go_forward: bool,
    },
    Error {
        session_id: u32,
        code: i32,
        message: String,
    },
    Message {
        session_id: u32,
        body: String,
    },
}

impl WebViewDirectEvent {
    /// Decodes a `NVE_MOD_WEB_VIEW_SERVICE_ID` Direct-FFI push event payload.
    #[inline]
    pub fn read_direct(event_id: u32, payload: &[u8]) -> Option<Self> {
        match WebViewEventKind::try_from_u32(event_id)? {
            WebViewEventKind::LoadStart => {
                decode_web_view_load_start(payload).ok().map(|ev| Self::LoadStart {
                    session_id: ev.session_id,
                    url: ev.url,
                })
            }
            WebViewEventKind::LoadEnd => {
                decode_web_view_load_end(payload).ok().map(|ev| Self::LoadEnd {
                    session_id: ev.session_id,
                    url: ev.url,
                    can_go_back: ev.can_go_back,
                    can_go_forward: ev.can_go_forward,
                })
            }
            WebViewEventKind::Error => decode_web_view_error(payload).ok().map(|ev| Self::Error {
                session_id: ev.session_id,
                code: ev.code,
                message: ev.message,
            }),
            WebViewEventKind::Message => {
                decode_web_view_message(payload).ok().map(|ev| Self::Message {
                    session_id: ev.session_id,
                    body: ev.body,
                })
            }
        }
    }
}

impl ServiceSlot for dyn WebViewBackend {
    const SLOT: ServiceSlotId = SLOT_WEBVIEW;
}
