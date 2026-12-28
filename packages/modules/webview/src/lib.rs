//! Cross-platform embedded WebView module for **Native View Engine**.
//!
//! Embed OS-native web views inside a `view!` layout with a shared Rust control plane for
//! navigation, inline HTML, bidirectional JavaScript messaging, single-source URL allowlist
//! enforcement, and deterministic headless testing.
//!
//! ## Quickstart
//!
//! ```rust
//! use std::sync::Arc;
//! use nativeview_abi::SurfaceToken;
//! use nativeview_webview::{
//!     box_web_view_host_ops, DirectWebViewClient, MemoryWebView, WebViewConfig,
//! };
//!
//! fn main() -> Result<(), Box<dyn std::error::Error>> {
//!     let ops = box_web_view_host_ops(Arc::new(MemoryWebView::new()));
//!     let client = DirectWebViewClient::from_owned_ops(&ops, SurfaceToken::NULL)
//!         .expect("create WebView client");
//!
//!     let sid = client
//!         .create_session(WebViewConfig {
//!             initial_url: "https://example.com".into(),
//!             allows_back_forward: true,
//!             javascript_enabled: true,
//!             user_agent: None,
//!             data_partition: None,
//!             ephemeral: false,
//!         })
//!         .expect("create WebView session");
//!
//!     client.navigate(sid, "https://example.com/docs").expect("navigate");
//!     assert_eq!(client.current_url(sid).expect("url"), "https://example.com/docs");
//!     client.close_session(sid).expect("close session");
//!     Ok(())
//! }
//! ```
//!
//! ## Platform Support
//!
//! - **iOS & macOS**: `WKWebView` (`WebKit`) + SwiftUI overlay (tvOS/watchOS report `supported = false`)
//! - **Android**: `android.webkit.WebView`
//! - **Windows**: `WebView2` (`ICoreWebView2`, requires `WebView2Loader.dll`)
//! - **Linux**: GTK4 (`WebKitGTK 6.0`) and Qt 6 (`Qt WebEngineWidgets` + `QWebChannel`)
//! - **Web (WASM)**: Sandboxed `<iframe>` (`nativeview-webview-web`, `post_message` + `load_html` supported; `evaluate_script` and history queries disabled by sandbox)
//! - **Dart & Flutter**: `nativeview_webview_dart` and `nativeview_webview_flutter`
//! - **Headless / Tests**: [`MemoryWebView`] deterministic pure-Rust backend
//!
//! ## Documentation & Example
//!
//! - Full module guides: `packages/modules/webview/docs/` (`index.mdx`, `getting-started.mdx`,
//!   `navigation-and-lifecycle.mdx`, `javascript-bridge.mdx`, `security-and-policy.mdx`, `testing.mdx`)
//! - Runnable showcase app: `packages/modules/webview/example/`

pub mod spec;

pub mod embed;
pub mod memory;
pub mod policy;
pub mod table;
#[cfg(feature = "devtools")]
pub mod devtools;

use core::mem::{align_of, size_of};

use nativeview_host_services::{ServiceSlot, ServiceSlotId, SLOT_WEBVIEW};

pub use spec::{
    box_web_view_host_ops, decode_web_view_error, decode_web_view_load_end,
    decode_web_view_load_start, decode_web_view_message, emit_web_view_error,
    emit_web_view_load_end, emit_web_view_load_start, emit_web_view_message,
    register_web_view_wire_bridge, DirectWebViewClient, NvModWebViewHostOps,
    WebViewAsyncBackend, WebViewBackend, WebViewCapabilities, WebViewConfig, WebViewContract,
    WebViewErrorEvent, WebViewLoadEndEvent, WebViewLoadStartEvent, WebViewMessageEvent,
    WebViewNavigationState, WebViewProvider, WebViewService,
    NV_MOD_WEB_VIEW_EVENT_ERROR, NV_MOD_WEB_VIEW_EVENT_LOAD_END,
    NV_MOD_WEB_VIEW_EVENT_LOAD_START, NV_MOD_WEB_VIEW_EVENT_MESSAGE,
    NV_MOD_WEB_VIEW_SCHEMA_HASH, NV_MOD_WEB_VIEW_SERVICE_ID,
};
pub use embed::{
    format_content_height_message, parse_content_height_message, sanitize_content_height_px,
    IframeAllowFlags, IframeContentHeightPx, IframeReferrerPolicy, IframeSandboxFlags,
    WEBVIEW_CONTENT_HEIGHT_MSG_TYPE,
};
pub use memory::{MemoryScriptEvaluator, MemoryWebView, MemoryWebViewSessionSnapshot};
pub use policy::{
    clamp_message_body, is_safe_webview_url, is_valid_data_partition, validate_data_partition,
    validate_message_body, validate_webview_url, MAX_CONTENT_HEIGHT_MSG_BYTES,
    MAX_CONTENT_HEIGHT_PX, MAX_DATA_PARTITION_BYTES, MAX_MESSAGE_BYTES, MAX_URL_BYTES,
};
pub use table::{WebView, WebViewSessionId};
#[cfg(feature = "devtools")]
pub use devtools::{
    WEBVIEW_PLUGIN_ID, WebViewBridgeMessage, WebViewDevToolsRecorder, register_webview_devtools,
    webview_devtools_plugin,
};

pub const EVENT_LOAD_START: u32 = NV_MOD_WEB_VIEW_EVENT_LOAD_START;
pub const EVENT_LOAD_END: u32 = NV_MOD_WEB_VIEW_EVENT_LOAD_END;
pub const EVENT_ERROR: u32 = NV_MOD_WEB_VIEW_EVENT_ERROR;
pub const EVENT_MESSAGE: u32 = NV_MOD_WEB_VIEW_EVENT_MESSAGE;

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

/// Typed discriminant for `NV_MOD_WEB_VIEW_SERVICE_ID` Direct-FFI push events.
#[repr(u32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, nativeview_abi::ReprEnum)]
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

/// Decoded Direct-FFI push event from `NV_MOD_WEB_VIEW_SERVICE_ID`.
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
    /// Decodes a `NV_MOD_WEB_VIEW_SERVICE_ID` Direct-FFI push event payload.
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

impl ServiceSlot for WebViewService {
    const SLOT: ServiceSlotId = SLOT_WEBVIEW;
}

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

#[cfg(doctest)]
mod mdx_doctests {
    #[doc = include_str!("../docs/index.mdx")]
    mod index {}

    #[doc = include_str!("../docs/getting-started.mdx")]
    mod getting_started {}

    #[doc = include_str!("../docs/navigation-and-lifecycle.mdx")]
    mod navigation_and_lifecycle {}

    #[doc = include_str!("../docs/javascript-bridge.mdx")]
    mod javascript_bridge {}

    #[doc = include_str!("../docs/security-and-policy.mdx")]
    mod security_and_policy {}

    #[doc = include_str!("../docs/testing.mdx")]
    mod testing {}
}
