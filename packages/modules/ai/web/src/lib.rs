//! Browser leaf of `nativeview-ai`: generated `export_ai_web_host!` binding over `js/host.js`,
//! which bridges Chrome's built-in Prompt API (`LanguageModel.availability()`, `create()`,
//! `prompt()`).
//!
//! On non-`wasm32` targets [`WebAi`] aliases [`nativeview_ai::MemoryAiBackend`] so cross-platform
//! hosts name one type and box it with [`web_ai_host_ops`].

#![cfg_attr(doctest, doc = include_str!("../README.md"))]
#![warn(missing_docs)]

use std::sync::Arc;

use nativeview_abi::OwnedHostOps;
use nativeview_ai::{AiService, NvModAiHostOps};

nativeview_ai::export_ai_web_host!(nativeview_ai::spec, "/js/host.js");

/// Browser AI backend for `wasm32` backed by `js/host.js` (`LanguageModel` Prompt API).
#[cfg(target_arch = "wasm32")]
pub type WebAi = WebAiHost;

/// Browser AI backend for non-wasm targets (deterministic in-memory backend).
#[cfg(not(target_arch = "wasm32"))]
pub type WebAi = nativeview_ai::MemoryAiBackend;

/// Creates the page's browser AI backend.
pub fn web_ai() -> Arc<WebAi> {
    #[cfg(target_arch = "wasm32")]
    {
        let _ = WebAiHost::ensure();
        Arc::new(WebAiHost)
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        Arc::new(WebAi::default())
    }
}

/// Wraps [`web_ai`] in an [`AiService`] for `ServiceSlots`.
pub fn web_ai_service() -> AiService {
    AiService::new(web_ai())
}

/// Boxes [`WebAi`] into a Direct-FFI `NvModAiHostOps` table.
pub fn web_ai_host_ops(ai: Arc<WebAi>) -> OwnedHostOps<NvModAiHostOps> {
    nativeview_ai::box_ai_host_ops(ai)
}
