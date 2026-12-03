//! Slim SSR-bootstrap presentation table (`nve.web_view`, 0 commands, 0 table events).

use nve_store::{NveTable, Str};

/// Embedded WebView presentation table (`nve.web_view`).
///
/// All imperative control-plane operations (session lifecycle, navigation, script evaluation,
/// messaging, and events) live on the Direct-FFI service (`0x001B`, `SLOT_WEBVIEW`).
/// `initial_url` is strictly an SSR / `session_id == 0` bootstrap attribute.
#[derive(NveTable)]
#[nve_table(
    name = "nve.web_view",
    storage = "sparse",
    flags = "publish",
    priority = 120
)]
pub struct WebView {
    #[effect(realize, paint)]
    #[default(0u32)]
    pub session_id: u32,
    #[effect(paint)]
    #[default(true)]
    pub scrollable: bool,
    #[effect(realize, paint)]
    pub initial_url: Str,
}
