//! Browser `wasm32` leaf provider for `nativeview-clipboard` (`NV_MOD_CLIPBOARD_SERVICE_ID`).
//!
//! Uses a synchronous shadow buffer + DOM `copy`/`cut`/`paste` listeners alongside asynchronous
//! `ClipboardAsyncBackend::{read_text_async, write_text_async}` paths for
//! `navigator.clipboard.{readText, writeText}()` managed through
//! `nativeview_host_services::ReentrantSlotSlab` keyed by globally unique atomic tokens (zero
//! `unsafe impl Send`, zero cross-surface ID collisions, zero re-entrant closure UAF, zero leaked
//! closures).

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use nativeview_abi::NvModStatus;
use nativeview_clipboard::spec::{
    ClipboardAsyncBackend, ClipboardBackend as GeneratedClipboardBackend,
};
use nativeview_clipboard::{has_non_empty_text, validate_clipboard_text, ClipboardBackend};
use nativeview_host_services::ServiceError;

pub(crate) type AsyncReadDone = Box<dyn FnOnce(Result<Option<String>, NvModStatus>) + Send>;
pub(crate) type AsyncWriteDone = Box<dyn FnOnce(Result<(), NvModStatus>) + Send>;

#[cfg(any(target_arch = "wasm32", test))]
pub(crate) enum PendingCallback {
    Read(AsyncReadDone),
    Write(AsyncWriteDone),
}

#[cfg(any(target_arch = "wasm32", test))]
impl PendingCallback {
    pub(crate) fn cancel(self) {
        match self {
            Self::Read(cb) => cb(Err(NvModStatus::Cancelled)),
            Self::Write(cb) => cb(Err(NvModStatus::Cancelled)),
        }
    }
}

static NEXT_INSTANCE_ID: AtomicU64 = AtomicU64::new(1);
#[cfg(any(target_arch = "wasm32", test))]
static NEXT_OP_TOKEN: AtomicU64 = AtomicU64::new(1);

/// Snapshot of live clipboard closure/listener slab counts (for leak regression guards).
/// `pending_reads` / `js_pending_reads` count all in-flight async clipboard Promise ops (reads + writes).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ClipboardSlabCounts {
    pub pending_reads: usize,
    pub dom_listeners: usize,
    pub js_pending_reads: usize,
    pub js_dom_listeners: usize,
}

/// Maps a browser `DOMException.name` from `navigator.clipboard.writeText()` to [`NvModStatus`].
#[inline]
pub fn map_web_write_error_name(name: &str) -> NvModStatus {
    if name.eq_ignore_ascii_case("NotAllowedError") || name.eq_ignore_ascii_case("SecurityError") {
        NvModStatus::PermissionDenied
    } else {
        NvModStatus::IoError
    }
}

/// Browser clipboard [`ClipboardBackend`] & [`ClipboardAsyncBackend`].
///
/// All `!Send` JS closures live in a `thread_local!` [`nativeview_host_services::ReentrantSlotSlab`]
/// indexed by `instance_id` / global op `token`, so `WebClipboard` is safely `Send + Sync`
/// without any `unsafe impl`.
pub struct WebClipboard {
    instance_id: u64,
    shadow: Arc<Mutex<Option<String>>>,
    #[cfg(all(test, not(target_arch = "wasm32")))]
    force_async_ops: std::sync::atomic::AtomicBool,
}

impl Default for WebClipboard {
    fn default() -> Self {
        Self::new()
    }
}

impl WebClipboard {
    /// Creates a browser clipboard handler and (on `wasm32`) attaches DOM `copy`/`cut`/`paste`
    /// listeners keeping the shadow buffer synchronized.
    pub fn new() -> Self {
        let instance_id = NEXT_INSTANCE_ID.fetch_add(1, Ordering::Relaxed);
        let shadow = Arc::new(Mutex::new(None));
        drop(shadow.lock());
        #[cfg(target_arch = "wasm32")]
        wasm_impl::attach_dom_listeners(instance_id, Arc::clone(&shadow));
        Self {
            instance_id,
            shadow,
            #[cfg(all(test, not(target_arch = "wasm32")))]
            force_async_ops: std::sync::atomic::AtomicBool::new(false),
        }
    }

    /// Creates a deterministic instance without attaching global DOM listeners (useful for tests).
    pub fn headless() -> Self {
        let shadow = Arc::new(Mutex::new(None));
        drop(shadow.lock());
        Self {
            instance_id: NEXT_INSTANCE_ID.fetch_add(1, Ordering::Relaxed),
            shadow,
            #[cfg(all(test, not(target_arch = "wasm32")))]
            force_async_ops: std::sync::atomic::AtomicBool::new(false),
        }
    }

    /// Returns this instance's globally unique identifier.
    #[inline]
    pub fn instance_id(&self) -> u64 {
        self.instance_id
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
        has_non_empty_text(
            self.shadow
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .as_deref(),
        )
    }

    /// Cancels all in-flight browser clipboard `readText()`/`writeText()` Promises owned by this
    /// instance, completing their callbacks with `NvModStatus::Cancelled` and dropping closures.
    pub fn cancel_pending(&self) {
        #[cfg(target_arch = "wasm32")]
        wasm_impl::cancel_for_instance(self.instance_id);
        #[cfg(all(test, not(target_arch = "wasm32")))]
        native_test_slab::cancel_for_instance(self.instance_id);
    }

    /// Cancels a single in-flight async clipboard call by its returned token.
    pub fn cancel_token(&self, token: u64) {
        #[cfg(target_arch = "wasm32")]
        wasm_impl::cancel_token(token);
        #[cfg(all(test, not(target_arch = "wasm32")))]
        native_test_slab::cancel_token(token);
        #[cfg(not(any(target_arch = "wasm32", test)))]
        let _ = token;
    }

    /// Drops `wasm-bindgen` closures for Promises that have already settled outside JS callbacks.
    pub fn reap_settled_closures() {
        #[cfg(target_arch = "wasm32")]
        wasm_impl::reap_settled();
        #[cfg(all(test, not(target_arch = "wasm32")))]
        native_test_slab::reap_settled();
    }

    /// Returns raw live Rust and JS closure/listener slab counts WITHOUT triggering a hidden reap
    /// so leak tests verify automatic deferred reaping directly.
    pub fn debug_slab_counts() -> ClipboardSlabCounts {
        #[cfg(target_arch = "wasm32")]
        {
            wasm_impl::debug_slab_counts()
        }
        #[cfg(all(test, not(target_arch = "wasm32")))]
        {
            native_test_slab::debug_slab_counts()
        }
        #[cfg(not(any(target_arch = "wasm32", test)))]
        {
            ClipboardSlabCounts::default()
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
        let valid = validate_clipboard_text(text)?;
        *self.shadow.lock().unwrap_or_else(|e| e.into_inner()) = Some(valid.to_owned());
        #[cfg(target_arch = "wasm32")]
        wasm_impl::write_text(valid);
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

impl GeneratedClipboardBackend for WebClipboard {
    #[inline]
    fn read_text(&self) -> Result<Option<String>, NvModStatus> {
        <Self as ClipboardBackend>::read_text(self).map_err(NvModStatus::from)
    }

    #[inline]
    fn write_text(&self, text: &str) -> Result<(), NvModStatus> {
        <Self as ClipboardBackend>::write_text(self, text).map_err(NvModStatus::from)
    }

    #[inline]
    fn has_text(&self) -> Result<bool, NvModStatus> {
        <Self as ClipboardBackend>::has_text(self).map_err(NvModStatus::from)
    }

    #[inline]
    fn clear(&self) -> Result<(), NvModStatus> {
        <Self as ClipboardBackend>::clear(self).map_err(NvModStatus::from)
    }
}

impl ClipboardAsyncBackend for WebClipboard {
    fn read_text_async(&self, on_done: AsyncReadDone) -> Option<u64> {
        #[cfg(target_arch = "wasm32")]
        {
            let token = NEXT_OP_TOKEN.fetch_add(1, Ordering::Relaxed);
            match wasm_impl::start_async_read(
                token,
                self.instance_id,
                Arc::clone(&self.shadow),
                on_done,
            ) {
                Ok(tok) => Some(tok),
                Err(cb) => {
                    cb(Ok(self.shadow_text()));
                    None
                }
            }
        }
        #[cfg(all(test, not(target_arch = "wasm32")))]
        {
            if self.force_async_ops.load(Ordering::Acquire) {
                let token = NEXT_OP_TOKEN.fetch_add(1, Ordering::Relaxed);
                native_test_slab::insert_read(
                    token,
                    self.instance_id,
                    Arc::clone(&self.shadow),
                    on_done,
                );
                return Some(token);
            }
            on_done(Ok(self.shadow_text()));
            None
        }
        #[cfg(not(any(target_arch = "wasm32", test)))]
        {
            on_done(Ok(self.shadow_text()));
            None
        }
    }

    fn write_text_async(&self, text: &str, on_done: AsyncWriteDone) -> Option<u64> {
        let valid = match validate_clipboard_text(text) {
            Ok(v) => v,
            Err(err) => {
                on_done(Err(NvModStatus::from(err)));
                return None;
            }
        };
        #[cfg(target_arch = "wasm32")]
        {
            let token = NEXT_OP_TOKEN.fetch_add(1, Ordering::Relaxed);
            match wasm_impl::start_async_write(
                token,
                self.instance_id,
                Arc::clone(&self.shadow),
                valid,
                on_done,
            ) {
                Ok(tok) => Some(tok),
                Err(cb) => {
                    *self.shadow.lock().unwrap_or_else(|e| e.into_inner()) =
                        Some(valid.to_owned());
                    cb(Ok(()));
                    None
                }
            }
        }
        #[cfg(all(test, not(target_arch = "wasm32")))]
        {
            if self.force_async_ops.load(Ordering::Acquire) {
                let token = NEXT_OP_TOKEN.fetch_add(1, Ordering::Relaxed);
                native_test_slab::insert_write(
                    token,
                    self.instance_id,
                    Arc::clone(&self.shadow),
                    valid.to_owned(),
                    on_done,
                );
                return Some(token);
            }
            *self.shadow.lock().unwrap_or_else(|e| e.into_inner()) = Some(valid.to_owned());
            on_done(Ok(()));
            None
        }
        #[cfg(not(any(target_arch = "wasm32", test)))]
        {
            *self.shadow.lock().unwrap_or_else(|e| e.into_inner()) = Some(valid.to_owned());
            on_done(Ok(()));
            None
        }
    }

    fn cancel(&self, request_id: u64) {
        self.cancel_token(request_id);
    }
}

#[cfg(target_arch = "wasm32")]
mod wasm;
#[cfg(target_arch = "wasm32")]
use wasm as wasm_impl;

#[cfg(all(test, not(target_arch = "wasm32")))]
mod native_test_slab {
    use std::sync::atomic::Ordering;
    use std::sync::{Arc, Mutex};

    use nativeview_abi::NvModStatus;
    use nativeview_clipboard::spec::ClipboardAsyncBackend;
    use nativeview_host_services::ReentrantSlotSlab;

    use super::{
        map_web_write_error_name, AsyncReadDone, AsyncWriteDone, ClipboardSlabCounts,
        PendingCallback, WebClipboard,
    };

    #[derive(Clone)]
    struct PendingOpEntry {
        instance_id: u64,
        shadow: Arc<Mutex<Option<String>>>,
        write_text: Option<String>,
        on_done: Arc<Mutex<Option<PendingCallback>>>,
    }

    static SLAB: Mutex<ReentrantSlotSlab<u64, PendingOpEntry>> =
        Mutex::new(ReentrantSlotSlab::new());

    pub(super) fn insert_read(
        token: u64,
        instance_id: u64,
        shadow: Arc<Mutex<Option<String>>>,
        on_done: AsyncReadDone,
    ) {
        let evicted = SLAB.lock().unwrap_or_else(|e| e.into_inner()).insert(
            token,
            PendingOpEntry {
                instance_id,
                shadow,
                write_text: None,
                on_done: Arc::new(Mutex::new(Some(PendingCallback::Read(on_done)))),
            },
        );
        drop(evicted);
    }

    pub(super) fn insert_write(
        token: u64,
        instance_id: u64,
        shadow: Arc<Mutex<Option<String>>>,
        text: String,
        on_done: AsyncWriteDone,
    ) {
        let evicted = SLAB.lock().unwrap_or_else(|e| e.into_inner()).insert(
            token,
            PendingOpEntry {
                instance_id,
                shadow,
                write_text: Some(text),
                on_done: Arc::new(Mutex::new(Some(PendingCallback::Write(on_done)))),
            },
        );
        drop(evicted);
    }

    fn cancel_matching(mut pred: impl FnMut(u64, &PendingOpEntry) -> bool) {
        let mut cancel_targets: Vec<Arc<Mutex<Option<PendingCallback>>>> = Vec::new();
        let (_keys, evicted) = SLAB
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove_where(
                |tok, e| pred(tok, e),
                |_, e| {
                    cancel_targets.push(Arc::clone(&e.on_done));
                },
            );
        let mut to_cancel: Vec<PendingCallback> = Vec::with_capacity(cancel_targets.len());
        for on_done in cancel_targets {
            let cb = on_done.lock().unwrap_or_else(|er| er.into_inner()).take();
            if let Some(cb) = cb {
                to_cancel.push(cb);
            }
        }
        drop(evicted);
        for cb in to_cancel {
            cb.cancel();
        }
    }

    pub(super) fn cancel_for_instance(instance_id: u64) {
        cancel_matching(|_, e| e.instance_id == instance_id);
    }

    pub(super) fn cancel_token(token: u64) {
        cancel_matching(|tok, _| tok == token);
    }

    pub(super) fn reap_settled() {
        let evicted = SLAB
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .reap_deferred();
        drop(evicted);
    }

    pub(super) fn debug_slab_counts() -> ClipboardSlabCounts {
        ClipboardSlabCounts {
            pending_reads: SLAB.lock().unwrap_or_else(|e| e.into_inner()).len(),
            dom_listeners: 0,
            js_pending_reads: 0,
            js_dom_listeners: 0,
        }
    }

    fn tokens_for(instance_id: u64) -> Vec<u64> {
        SLAB.lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .filter_map(|(tok, e)| (e.instance_id == instance_id).then_some(*tok))
            .collect()
    }

    fn resolve_token(token: u64, outcome: Result<&str, &str>) -> bool {
        let entry = {
            let mut st = SLAB.lock().unwrap_or_else(|e| e.into_inner());
            let Some((_, e)) = st.iter().find(|(k, _)| **k == token) else {
                return false;
            };
            let cloned = e.clone();
            st.enter(token);
            cloned
        };
        struct LeaveGuard(u64);
        impl Drop for LeaveGuard {
            fn drop(&mut self) {
                let evicted = {
                    let mut st = SLAB.lock().unwrap_or_else(|e| e.into_inner());
                    if st.leave(self.0, true) {
                        st.reap_deferred()
                    } else {
                        Vec::new()
                    }
                };
                drop(evicted);
            }
        }
        let _guard = LeaveGuard(token);
        let cb = entry
            .on_done
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        match cb {
            Some(PendingCallback::Read(read_cb)) => match outcome {
                Ok(txt) => {
                    *entry.shadow.lock().unwrap_or_else(|e| e.into_inner()) = Some(txt.to_owned());
                    read_cb(Ok(Some(txt.to_owned())));
                }
                Err(name) => read_cb(Err(map_web_write_error_name(name))),
            },
            Some(PendingCallback::Write(write_cb)) => match outcome {
                Ok(_) => {
                    if let Some(written) = entry.write_text {
                        *entry.shadow.lock().unwrap_or_else(|e| e.into_inner()) = Some(written);
                    }
                    write_cb(Ok(()));
                }
                Err(name) => write_cb(Err(map_web_write_error_name(name))),
            },
            None => {}
        }
        true
    }

    static TEST_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn multi_surface_token_isolation_and_reentrant_cancel_with_panic_recovery() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let clip_a = Arc::new(WebClipboard::headless());
        let clip_b = Arc::new(WebClipboard::headless());
        clip_a.force_async_ops.store(true, Ordering::Release);
        clip_b.force_async_ops.store(true, Ordering::Release);

        let res_a = Arc::new(Mutex::new(None));
        let res_b = Arc::new(Mutex::new(None));
        let res_a_c = Arc::clone(&res_a);
        let res_b_c = Arc::clone(&res_b);
        let clip_a_reentrant = Arc::clone(&clip_a);

        let tok_a = clip_a
            .read_text_async(Box::new(move |r| {
                *res_a_c.lock().unwrap() = Some(r);
                clip_a_reentrant.cancel_pending();
                panic!("simulated callback panic");
            }))
            .expect("pending token A");
        let tok_b = clip_b
            .read_text_async(Box::new(move |r| {
                *res_b_c.lock().unwrap() = Some(r);
            }))
            .expect("pending token B");
        assert_ne!(tok_a, tok_b);

        let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            resolve_token(tok_a, Ok("from-surface-A"))
        }));
        assert!(caught.is_err());
        assert!(resolve_token(tok_b, Ok("from-surface-B")));

        assert_eq!(
            res_a.lock().unwrap().take(),
            Some(Ok(Some("from-surface-A".to_owned())))
        );
        assert_eq!(
            res_b.lock().unwrap().take(),
            Some(Ok(Some("from-surface-B".to_owned())))
        );
        assert!(tokens_for(clip_a.instance_id()).is_empty());
        assert!(tokens_for(clip_b.instance_id()).is_empty());
        assert_eq!(WebClipboard::debug_slab_counts().pending_reads, 0);
    }

    #[test]
    fn write_text_async_surfaces_permission_denied_and_supports_cancel() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let clip = Arc::new(WebClipboard::headless());
        clip.set_shadow_text(Some("existing".to_owned()));
        clip.force_async_ops.store(true, Ordering::Release);

        // 1. NotAllowedError surfaces as PermissionDenied without corrupting shadow buffer.
        let denied = Arc::new(Mutex::new(None));
        let denied_c = Arc::clone(&denied);
        let t_denied = clip
            .write_text_async("secret", Box::new(move |r| *denied_c.lock().unwrap() = Some(r)))
            .expect("pending write token");
        assert!(resolve_token(t_denied, Err("NotAllowedError")));
        assert_eq!(
            denied.lock().unwrap().take(),
            Some(Err(NvModStatus::PermissionDenied))
        );
        assert_eq!(clip.shadow_text().as_deref(), Some("existing"));

        // 2. Successful write_text_async updates shadow buffer.
        let ok = Arc::new(Mutex::new(None));
        let ok_c = Arc::clone(&ok);
        let t_ok = clip
            .write_text_async("updated", Box::new(move |r| *ok_c.lock().unwrap() = Some(r)))
            .expect("pending write token");
        assert!(resolve_token(t_ok, Ok("")));
        assert_eq!(ok.lock().unwrap().take(), Some(Ok(())));
        assert_eq!(clip.shadow_text().as_deref(), Some("updated"));

        // 3. Embedded NUL rejected synchronously before inserting into slab.
        let nul = Arc::new(Mutex::new(None));
        let nul_c = Arc::clone(&nul);
        assert_eq!(
            clip.write_text_async("a\0b", Box::new(move |r| *nul_c.lock().unwrap() = Some(r))),
            None
        );
        assert_eq!(nul.lock().unwrap().take(), Some(Err(NvModStatus::InvalidArg)));

        // 4. Cancel single write token preserves sibling and drop cancels remaining.
        let w1 = Arc::new(Mutex::new(None));
        let w2 = Arc::new(Mutex::new(None));
        let w1_c = Arc::clone(&w1);
        let w2_c = Arc::clone(&w2);
        let tw1 = clip
            .write_text_async("one", Box::new(move |r| *w1_c.lock().unwrap() = Some(r)))
            .expect("tw1");
        let _tw2 = clip
            .write_text_async("two", Box::new(move |r| *w2_c.lock().unwrap() = Some(r)))
            .expect("tw2");
        clip.cancel(tw1);
        assert_eq!(w1.lock().unwrap().take(), Some(Err(NvModStatus::Cancelled)));
        drop(clip);
        assert_eq!(w2.lock().unwrap().take(), Some(Err(NvModStatus::Cancelled)));
        assert_eq!(WebClipboard::debug_slab_counts().pending_reads, 0);
    }
}
