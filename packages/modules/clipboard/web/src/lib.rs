//! Browser `wasm32` leaf provider for `SERVICE_CLIPBOARD` (`0x0010`).
//!
//! Uses a synchronous shadow buffer + DOM `copy`/`paste` listeners alongside an asynchronous
//! `HandlerReply::Pending` path for `navigator.clipboard.readText()` managed through a
//! `thread_local!` closure slab keyed by a globally unique atomic token mapped to
//! `(instance_id, request_id)` (zero `unsafe impl Send`, zero cross-surface ID collisions,
//! zero re-entrant closure UAF, zero leaked closures).

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

use std::any::{Any, TypeId};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use nve_abi::SERVICE_CLIPBOARD;
use nve_clipboard::{
    decode_write_text_request, encode_read_text_response, ClipboardBackend, METHOD_CLEAR,
    METHOD_HAS_TEXT, METHOD_READ_TEXT, METHOD_WRITE_TEXT,
};
use nve_host_services::{
    pack_typed, CompletionSink, HandlerReply, HostServiceHandler, ResponseBuf, ServiceError,
};

static NEXT_INSTANCE_ID: AtomicU64 = AtomicU64::new(1);
static NEXT_READ_TOKEN: AtomicU64 = AtomicU64::new(1);

/// Global-token registry mapping unique read tokens to `(instance_id, request_id)` across all
/// mounted [`WebClipboard`] surfaces (used directly on native for deterministic multi-surface
/// and re-entrant cancellation tests, and mirrored by the wasm32 closure slab).
#[derive(Debug, Clone)]
struct PendingReadEntry {
    instance_id: u64,
    request_id: u64,
    shadow: Arc<Mutex<Option<String>>>,
    done: CompletionSink,
}

#[derive(Default)]
struct NativePendingReads {
    entries: BTreeMap<u64, PendingReadEntry>,
    active_token: Option<u64>,
    deferred_drops: Vec<u64>,
}

static NATIVE_PENDING_READS: Mutex<NativePendingReads> = Mutex::new(NativePendingReads {
    entries: BTreeMap::new(),
    active_token: None,
    deferred_drops: Vec::new(),
});

/// Snapshot of live clipboard closure/listener slab counts (for leak regression guards).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ClipboardSlabCounts {
    pub pending_reads: usize,
    pub dom_listeners: usize,
    pub js_pending_reads: usize,
    pub js_dom_listeners: usize,
}

/// Browser clipboard [`HostServiceHandler`] for [`SERVICE_CLIPBOARD`].
///
/// All `!Send` JS closures live in a `thread_local!` slab indexed by `instance_id` / global
/// read `token`, so `WebClipboard` is safely `Send + Sync` without any `unsafe impl`.
pub struct WebClipboard {
    instance_id: u64,
    shadow: Arc<Mutex<Option<String>>>,
    force_async_read: AtomicBool,
}

impl Default for WebClipboard {
    fn default() -> Self {
        Self::new()
    }
}

impl WebClipboard {
    /// Creates a browser clipboard handler and (on `wasm32`) attaches DOM `copy`/`paste` listeners
    /// keeping the shadow buffer synchronized.
    pub fn new() -> Self {
        let instance_id = NEXT_INSTANCE_ID.fetch_add(1, Ordering::Relaxed);
        let shadow = Arc::new(Mutex::new(None));
        drop(shadow.lock());
        #[cfg(target_arch = "wasm32")]
        wasm_impl::attach_dom_listeners(instance_id, Arc::clone(&shadow));
        Self {
            instance_id,
            shadow,
            force_async_read: AtomicBool::new(false),
        }
    }

    /// Creates a deterministic instance without attaching global DOM listeners (useful for tests).
    pub fn headless() -> Self {
        let shadow = Arc::new(Mutex::new(None));
        drop(shadow.lock());
        Self {
            instance_id: NEXT_INSTANCE_ID.fetch_add(1, Ordering::Relaxed),
            shadow,
            force_async_read: AtomicBool::new(false),
        }
    }

    /// Returns this instance's globally unique identifier.
    #[inline]
    pub fn instance_id(&self) -> u64 {
        self.instance_id
    }

    /// Enables simulated `HandlerReply::Pending` reads on native hosts for async lifecycle tests.
    pub fn set_force_async_read(&self, enabled: bool) {
        self.force_async_read.store(enabled, Ordering::Release);
    }

    /// Returns a snapshot of the synchronous shadow clipboard buffer.
    pub fn shadow_text(&self) -> Option<String> {
        self.shadow
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Updates the synchronous shadow clipboard buffer directly (e.g. from DOM `paste` events).
    pub fn set_shadow_text(&self, text: Option<String>) {
        *self.shadow.lock().unwrap_or_else(|e| e.into_inner()) = text;
    }

    /// Returns whether the shadow buffer currently holds non-empty text (zero heap allocation).
    #[inline]
    pub fn has_shadow_text(&self) -> bool {
        self.shadow
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_deref()
            .is_some_and(|s| !s.is_empty())
    }

    /// Lists globally unique in-flight async read tokens owned by this instance (native test helper).
    pub fn pending_read_tokens(&self) -> Vec<u64> {
        let st = NATIVE_PENDING_READS.lock().unwrap_or_else(|e| e.into_inner());
        st.entries
            .iter()
            .filter_map(|(&token, e)| (e.instance_id == self.instance_id).then_some(token))
            .collect()
    }

    /// Resolves a simulated native async read by its globally unique `token` (even when multiple
    /// `WebClipboard` instances share the same per-app `request_id`), guarding against re-entrant
    /// cancellation from inside completion wake callbacks.
    pub fn resolve_pending_read_token(token: u64, text: Result<&str, ServiceError>) -> bool {
        let entry = {
            let mut st = NATIVE_PENDING_READS.lock().unwrap_or_else(|e| e.into_inner());
            let Some(e) = st.entries.get(&token).cloned() else {
                return false;
            };
            st.active_token = Some(token);
            e
        };
        match text {
            Ok(txt) => {
                *entry.shadow.lock().unwrap_or_else(|e| e.into_inner()) = Some(txt.to_owned());
                match encode_read_text_response(Some(txt)) {
                    Ok(payload) => {
                        let _ = entry.done.complete_ok(entry.request_id, payload);
                    }
                    Err(err) => {
                        let _ = entry.done.complete_err(entry.request_id, &err);
                    }
                }
            }
            Err(err) => {
                let _ = entry.done.complete_err(entry.request_id, &err);
            }
        }
        let mut st = NATIVE_PENDING_READS.lock().unwrap_or_else(|e| e.into_inner());
        st.active_token = None;
        let _ = st.entries.remove(&token);
        let deferred = std::mem::take(&mut st.deferred_drops);
        for id in deferred {
            let _ = st.entries.remove(&id);
        }
        true
    }

    /// Cancels all in-flight browser clipboard `readText()` Promises owned by this instance and
    /// drops their `Closure` entries without leaking (deferring any actively executing callback).
    pub fn cancel_pending(&self) {
        #[cfg(target_arch = "wasm32")]
        wasm_impl::cancel_for_instance(self.instance_id);
        #[cfg(not(target_arch = "wasm32"))]
        {
            let mut st = NATIVE_PENDING_READS.lock().unwrap_or_else(|e| e.into_inner());
            let active = st.active_token;
            let tokens: Vec<u64> = st
                .entries
                .iter()
                .filter_map(|(&tok, e)| (e.instance_id == self.instance_id).then_some(tok))
                .collect();
            for tok in tokens {
                if active == Some(tok) {
                    st.deferred_drops.push(tok);
                } else {
                    let _ = st.entries.remove(&tok);
                }
            }
        }
    }

    /// Drops `wasm-bindgen` closures for Promises that have already settled outside JS callbacks.
    pub fn reap_settled_closures() {
        #[cfg(target_arch = "wasm32")]
        wasm_impl::reap_settled();
    }

    /// Returns current Rust and JS closure/listener slab counts (for leak verification).
    pub fn debug_slab_counts() -> ClipboardSlabCounts {
        #[cfg(target_arch = "wasm32")]
        {
            wasm_impl::reap_settled();
            wasm_impl::debug_slab_counts()
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let st = NATIVE_PENDING_READS.lock().unwrap_or_else(|e| e.into_inner());
            ClipboardSlabCounts {
                pending_reads: st.entries.len(),
                dom_listeners: 0,
                js_pending_reads: 0,
                js_dom_listeners: 0,
            }
        }
    }
}

impl Drop for WebClipboard {
    fn drop(&mut self) {
        self.cancel_pending();
        #[cfg(target_arch = "wasm32")]
        wasm_impl::detach_dom_listeners(self.instance_id);
    }
}

impl ClipboardBackend for WebClipboard {
    fn read_text(&self) -> Result<Option<String>, ServiceError> {
        Ok(self.shadow_text())
    }

    fn write_text(&self, text: &str) -> Result<(), ServiceError> {
        *self.shadow.lock().unwrap_or_else(|e| e.into_inner()) = Some(text.to_owned());
        #[cfg(target_arch = "wasm32")]
        wasm_impl::write_text(text);
        Ok(())
    }

    fn has_text(&self) -> Result<bool, ServiceError> {
        Ok(self.has_shadow_text())
    }

    fn clear(&self) -> Result<(), ServiceError> {
        *self.shadow.lock().unwrap_or_else(|e| e.into_inner()) = None;
        #[cfg(target_arch = "wasm32")]
        wasm_impl::write_text("");
        Ok(())
    }
}

impl HostServiceHandler for WebClipboard {
    fn service_id(&self) -> u32 {
        SERVICE_CLIPBOARD
    }

    fn handle(
        &self,
        method_id: u32,
        request_id: u64,
        request: &[u8],
        done: &CompletionSink,
    ) -> Result<HandlerReply, ServiceError> {
        match method_id {
            METHOD_WRITE_TEXT => {
                let text = decode_write_text_request(request)?;
                self.write_text(&text)?;
                Ok(HandlerReply::empty())
            }
            METHOD_HAS_TEXT => {
                let flag = [u8::from(self.has_shadow_text())];
                Ok(HandlerReply::Ready(ResponseBuf::from_slice_or_vec(&flag)))
            }
            METHOD_CLEAR => {
                self.clear()?;
                Ok(HandlerReply::empty())
            }
            METHOD_READ_TEXT => {
                #[cfg(target_arch = "wasm32")]
                {
                    let token = NEXT_READ_TOKEN.fetch_add(1, Ordering::Relaxed);
                    if wasm_impl::start_async_read(
                        token,
                        self.instance_id,
                        request_id,
                        Arc::clone(&self.shadow),
                        done.clone(),
                    ) {
                        return Ok(HandlerReply::Pending);
                    }
                }
                #[cfg(not(target_arch = "wasm32"))]
                {
                    if self.force_async_read.load(Ordering::Acquire) {
                        let token = NEXT_READ_TOKEN.fetch_add(1, Ordering::Relaxed);
                        let mut st =
                            NATIVE_PENDING_READS.lock().unwrap_or_else(|e| e.into_inner());
                        st.entries.insert(
                            token,
                            PendingReadEntry {
                                instance_id: self.instance_id,
                                request_id,
                                shadow: Arc::clone(&self.shadow),
                                done: done.clone(),
                            },
                        );
                        return Ok(HandlerReply::Pending);
                    }
                }
                let text = self.shadow_text();
                let bytes = encode_read_text_response(text.as_deref())?;
                Ok(HandlerReply::ready(bytes))
            }
            _ => Err(ServiceError::Unsupported),
        }
    }

    fn typed_backend(self: Arc<Self>) -> Option<(TypeId, Arc<dyn Any + Send + Sync>)> {
        Some(pack_typed::<dyn ClipboardBackend>(self))
    }
}

#[cfg(target_arch = "wasm32")]
mod wasm;
#[cfg(target_arch = "wasm32")]
use wasm as wasm_impl;
