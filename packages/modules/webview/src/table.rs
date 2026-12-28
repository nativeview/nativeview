//! Slim SSR-bootstrap presentation table (`nv.web_view`, 0 commands, 0 table events).

use core::fmt;

use nativeview_store::{word_newtype, NvTable, Str};

use crate::embed::{IframeAllowFlags, IframeReferrerPolicy, IframeSandboxFlags};

word_newtype! {
    /// Typed embedded WebView session identifier (`0` = SSR / unbound).
    pub struct WebViewSessionId(pub u32);
}

impl WebViewSessionId {
    /// Unbound / SSR bootstrap WebView session (`0`).
    pub const NONE: Self = Self(0);

    /// Returns `true` when no WebView session is bound (`0`).
    #[inline]
    pub const fn is_none(self) -> bool {
        self.0 == 0
    }

    /// Returns the raw `u32` session identifier.
    #[inline]
    pub const fn raw(self) -> u32 {
        self.0
    }

    /// Returns the raw `u32` session identifier.
    #[inline]
    pub const fn get(self) -> u32 {
        self.0
    }

    /// Encodes the session identifier into its `NvTable` word representation.
    #[inline(always)]
    pub const fn to_word(self) -> u32 {
        self.0
    }
}

impl fmt::Display for WebViewSessionId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// Embedded WebView presentation table (`nv.web_view`).
///
/// All imperative control-plane operations (session lifecycle, navigation, script evaluation,
/// messaging, and events) live on the Direct-FFI service (`0x001B`, `SLOT_WEBVIEW`).
/// `initial_url` is strictly an SSR / `session_id == 0` bootstrap attribute.
#[derive(NvTable)]
#[nv_table(
    name = "nv.web_view",
    storage = "sparse",
    flags = "publish",
    priority = 120
)]
pub struct WebView {
    #[effect(realize, paint)]
    #[default(WebViewSessionId::NONE)]
    pub session_id: WebViewSessionId,
    #[effect(paint)]
    #[default(true)]
    pub scrollable: bool,
    #[effect(realize, paint)]
    pub initial_url: Str,
    #[effect(realize, paint)]
    #[default(IframeAllowFlags::NONE)]
    pub allow: IframeAllowFlags,
    #[effect(realize, paint)]
    #[default(IframeSandboxFlags::DEFAULT)]
    pub sandbox: IframeSandboxFlags,
    #[effect(realize, paint)]
    #[default(IframeReferrerPolicy::NoReferrer)]
    pub referrer_policy: IframeReferrerPolicy,
    #[effect(realize, paint)]
    #[default(false)]
    pub measure_content_height: bool,
}
