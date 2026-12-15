//! Single-source WASM split-point boundary contract (`nv_split`) and deduplicated chunk loader.
//!
//! Defines the canonical symbol prefix ([`SPLIT_SYMBOL_PREFIX`]), browser host hook
//! (`document.__nvHost.loadWasmChunk`), chunk ID validation, deduplicated in-flight chunk
//! loading, [`SplitChunk`], and the [`define_split_view!`] / [`lazy_split_view!`] macros shared
//! with `nativeview-web-pack`'s multi-chunk `wasm-split` pass.
//!
//! - On **native** (`not(target_arch = "wasm32")`), [`SplitChunk`] resolves synchronously on
//!   Frame 0 with zero async overhead.
//! - On **`wasm32`**, [`define_split_view!`] emits an `#[inline(never)]` export named
//!   `__nv_split_<chunk_id>` and awaits [`load_wasm_chunk`] before invoking it. In unsplit
//!   dev/debug builds where `document.__nvHost?.loadWasmChunk` is absent, [`load_wasm_chunk`]
//!   resolves immediately and invokes the view constructor in-process.

use core::cell::RefCell;
use core::fmt;
use core::future::Future;
use core::pin::Pin;
use core::task::{Context, Poll, Waker};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::task::Wake;

use rustc_hash::{FxHashMap, FxHashSet};

use crate::context::{ChildTarget, MountCx};
use crate::control::lazy::LazyView;
use crate::view::{AnyView, View};

/// Canonical WASM export symbol prefix for split view root functions.
///
/// `nativeview-web-pack`'s `wasm-split` pass discovers exports matching
/// `{SPLIT_SYMBOL_PREFIX}<chunk_id>` and cuts their exclusive transitive call graph into
/// `{SPLIT_CHUNK_FILE_PREFIX}<chunk_id>.<hash>.wasm`.
pub const SPLIT_SYMBOL_PREFIX: &str = "__nv_split_";

/// Browser `document` property hosting the Native View web runtime rendezvous object.
pub const SPLIT_HOST_OBJECT: &str = "__nvHost";

/// Method name on `document.__nvHost` invoked to fetch and instantiate a split WASM chunk.
pub const SPLIT_HOST_FN: &str = "loadWasmChunk";

/// Filename prefix for emitted WASM split chunks (`chunk_<chunk_id>.<hash>.wasm`).
pub const SPLIT_CHUNK_FILE_PREFIX: &str = "chunk_";

/// Maximum byte length of a valid WASM split `chunk_id`.
pub const MAX_CHUNK_ID_LEN: usize = 128;

/// Validation error returned when a WASM split `chunk_id` violates the canonical naming rules.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SplitChunkError {
    /// `chunk_id` was empty.
    Empty,
    /// `chunk_id` exceeded [`MAX_CHUNK_ID_LEN`] bytes.
    TooLong {
        /// Actual byte length.
        len: usize,
        /// Maximum allowed byte length.
        max: usize,
    },
    /// `chunk_id` contained a byte outside `[a-z0-9_-]`.
    InvalidChar {
        /// Zero-based byte offset of the invalid character.
        index: usize,
        /// Invalid byte value.
        byte: u8,
    },
}

impl fmt::Display for SplitChunkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("split chunk_id must not be empty"),
            Self::TooLong { len, max } => {
                write!(f, "split chunk_id length {len} exceeds maximum {max}")
            }
            Self::InvalidChar { index, byte } => write!(
                f,
                "split chunk_id contains invalid byte 0x{byte:02x} at index {index}; allowed: [a-z0-9_-]"
            ),
        }
    }
}

impl std::error::Error for SplitChunkError {}

/// Returns `true` iff `id` is a valid non-empty WASM split chunk identifier:
/// ASCII lowercase alphanumeric (`a-z`, `0-9`), `_`, or `-`, and at most [`MAX_CHUNK_ID_LEN`] bytes.
#[inline]
#[must_use]
pub const fn is_valid_chunk_id(id: &str) -> bool {
    let bytes = id.as_bytes();
    if bytes.is_empty() || bytes.len() > MAX_CHUNK_ID_LEN {
        return false;
    }
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        let ok = b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-';
        if !ok {
            return false;
        }
        i += 1;
    }
    true
}

/// Validates `id` against the canonical WASM split chunk naming contract.
pub const fn validate_chunk_id(id: &str) -> Result<(), SplitChunkError> {
    let bytes = id.as_bytes();
    if bytes.is_empty() {
        return Err(SplitChunkError::Empty);
    }
    if bytes.len() > MAX_CHUNK_ID_LEN {
        return Err(SplitChunkError::TooLong {
            len: bytes.len(),
            max: MAX_CHUNK_ID_LEN,
        });
    }
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        let ok = b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-';
        if !ok {
            return Err(SplitChunkError::InvalidChar { index: i, byte: b });
        }
        i += 1;
    }
    Ok(())
}

/// Formats the canonical WASM export symbol name (`__nv_split_<chunk_id>`) after validating `id`.
pub fn split_export_symbol(chunk_id: &str) -> Result<String, SplitChunkError> {
    validate_chunk_id(chunk_id)?;
    let mut sym = String::with_capacity(SPLIT_SYMBOL_PREFIX.len() + chunk_id.len());
    sym.push_str(SPLIT_SYMBOL_PREFIX);
    sym.push_str(chunk_id);
    Ok(sym)
}

// ===========================================================================
// Deduplicated Chunk Loader Registry
// ===========================================================================

/// Boxed `!Send` future resolving when a WASM split chunk finishes loading.
pub type ChunkLoadFuture = Pin<Box<dyn Future<Output = Result<(), String>> + 'static>>;

/// Custom chunk loader function signature used by hosts and tests.
pub type ChunkLoaderFn = Rc<dyn Fn(&str) -> ChunkLoadFuture>;

struct FanoutWaker {
    waiters: Mutex<Vec<Waker>>,
}

impl FanoutWaker {
    fn new() -> Self {
        Self {
            waiters: Mutex::new(Vec::new()),
        }
    }

    fn register(&self, waker: &Waker) {
        let mut guard = self.waiters.lock().unwrap_or_else(|e| e.into_inner());
        if !guard.iter().any(|w| w.will_wake(waker)) {
            guard.push(waker.clone());
        }
    }

    fn wake_all(&self) {
        let waiters: Vec<Waker> = {
            let mut guard = self.waiters.lock().unwrap_or_else(|e| e.into_inner());
            core::mem::take(&mut *guard)
        };
        for w in waiters {
            w.wake();
        }
    }
}

impl Wake for FanoutWaker {
    fn wake(self: Arc<Self>) {
        self.wake_all();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        self.wake_all();
    }
}

struct InFlightChunk {
    chunk_id: Box<str>,
    fut: Option<ChunkLoadFuture>,
    outcome: Option<Result<(), String>>,
    fanout: Arc<FanoutWaker>,
    fanout_waker: Waker,
    polling: bool,
}

impl InFlightChunk {
    fn new(chunk_id: Box<str>, fut: ChunkLoadFuture) -> Self {
        let fanout = Arc::new(FanoutWaker::new());
        let fanout_waker = Waker::from(Arc::clone(&fanout));
        Self {
            chunk_id,
            fut: Some(fut),
            outcome: None,
            fanout,
            fanout_waker,
            polling: false,
        }
    }
}

#[derive(Default)]
struct ChunkRegistry {
    loaded: FxHashSet<Box<str>>,
    in_flight: FxHashMap<Box<str>, Rc<RefCell<InFlightChunk>>>,
    custom_loader: Option<ChunkLoaderFn>,
}

thread_local! {
    static CHUNK_REGISTRY: RefCell<ChunkRegistry> = RefCell::new(ChunkRegistry::default());
}

/// Returns `true` if `chunk_id` has already been loaded in the current runtime.
#[inline]
#[must_use]
pub fn is_wasm_chunk_loaded(chunk_id: &str) -> bool {
    CHUNK_REGISTRY.with(|reg| reg.borrow().loaded.contains(chunk_id))
}

/// Registers a custom chunk loader on the current thread (used by custom hosts and tests).
pub fn set_wasm_chunk_loader(loader: impl Fn(&str) -> ChunkLoadFuture + 'static) {
    CHUNK_REGISTRY.with(|reg| {
        reg.borrow_mut().custom_loader = Some(Rc::new(loader));
    });
}

/// Clears any custom chunk loader previously installed with [`set_wasm_chunk_loader`].
pub fn clear_wasm_chunk_loader() {
    CHUNK_REGISTRY.with(|reg| {
        reg.borrow_mut().custom_loader = None;
    });
}

/// Clears cached loaded/in-flight chunk states on the current thread (intended for tests).
pub fn reset_wasm_chunk_cache() {
    CHUNK_REGISTRY.with(|reg| {
        let mut r = reg.borrow_mut();
        r.loaded.clear();
        r.in_flight.clear();
    });
}

#[cfg(all(target_arch = "wasm32", not(target_os = "wasi"), feature = "web-dom"))]
mod browser_hook {
    use core::cell::RefCell;
    use core::future::Future;
    use core::pin::Pin;
    use core::task::{Context, Poll, Waker};
    use std::rc::Rc;

    use wasm_bindgen::closure::Closure;
    use wasm_bindgen::prelude::*;

    use super::ChunkLoadFuture;

    #[wasm_bindgen(inline_js = r#"
export function nvLoadWasmChunk(chunkId, onDone) {
  try {
    const host = typeof document !== "undefined" ? document.__nvHost : undefined;
    const loader = host && host.loadWasmChunk;
    if (typeof loader !== "function") {
      onDone(true, "");
      return;
    }
    Promise.resolve(loader.call(host, chunkId)).then(
      () => onDone(true, ""),
      (err) => onDone(false, err && err.message ? String(err.message) : String(err))
    );
  } catch (err) {
    onDone(false, err && err.message ? String(err.message) : String(err));
  }
}
"#)]
    extern "C" {
        #[wasm_bindgen(js_name = nvLoadWasmChunk)]
        fn nv_load_wasm_chunk_js(chunk_id: &str, on_done: &JsValue);
    }

    struct JsChunkState {
        outcome: Option<Result<(), String>>,
        waker: Option<Waker>,
    }

    struct JsChunkFuture {
        state: Rc<RefCell<JsChunkState>>,
    }

    impl Future for JsChunkFuture {
        type Output = Result<(), String>;

        fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
            let mut st = self.state.borrow_mut();
            if let Some(res) = st.outcome.take() {
                return Poll::Ready(res);
            }
            st.waker = Some(cx.waker().clone());
            Poll::Pending
        }
    }

    pub(super) fn load_via_browser_host(chunk_id: &str) -> ChunkLoadFuture {
        let state = Rc::new(RefCell::new(JsChunkState {
            outcome: None,
            waker: None,
        }));
        let state_cb = Rc::clone(&state);
        // `nvLoadWasmChunk` guarantees `onDone` is invoked exactly once on every path, so
        // `Closure::once_into_js` releases its Rust allocation immediately upon settlement.
        let on_done = Closure::once_into_js(move |ok: bool, err_msg: String| {
            let waker = {
                let mut st = state_cb.borrow_mut();
                st.outcome = Some(if ok { Ok(()) } else { Err(err_msg) });
                st.waker.take()
            };
            if let Some(w) = waker {
                w.wake();
            }
        });
        nv_load_wasm_chunk_js(chunk_id, &on_done);
        Box::pin(JsChunkFuture { state })
    }
}

fn start_raw_chunk_load(chunk_id: &str) -> ChunkLoadFuture {
    let custom = CHUNK_REGISTRY.with(|reg| reg.borrow().custom_loader.clone());
    if let Some(loader) = custom {
        return loader(chunk_id);
    }
    #[cfg(all(target_arch = "wasm32", not(target_os = "wasi"), feature = "web-dom"))]
    {
        browser_hook::load_via_browser_host(chunk_id)
    }
    #[cfg(not(all(target_arch = "wasm32", not(target_os = "wasi"), feature = "web-dom")))]
    {
        let _ = chunk_id;
        Box::pin(core::future::ready(Ok(())))
    }
}

/// Future returned by [`load_wasm_chunk`].
pub struct LoadWasmChunkFuture {
    state: LoadChunkFutureState,
}

enum LoadChunkFutureState {
    Immediate(Option<Result<(), String>>),
    InFlight(Rc<RefCell<InFlightChunk>>),
}

impl Future for LoadWasmChunkFuture {
    type Output = Result<(), String>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        match &mut self.state {
            LoadChunkFutureState::Immediate(res) => {
                Poll::Ready(res.take().unwrap_or(Ok(())))
            }
            LoadChunkFutureState::InFlight(shared) => {
                let fanout_waker = {
                    let mut st = shared.borrow_mut();
                    if let Some(ref outcome) = st.outcome {
                        return Poll::Ready(outcome.clone());
                    }
                    st.fanout.register(cx.waker());
                    if st.polling {
                        return Poll::Pending;
                    }
                    st.polling = true;
                    st.fanout_waker.clone()
                };

                // Take the underlying future out of the `RefCell` before polling so re-entrant
                // calls to `CHUNK_REGISTRY` or `load_wasm_chunk` never trigger a borrow panic.
                let mut fut = shared.borrow_mut().fut.take();
                let poll_res = if let Some(ref mut f) = fut {
                    let mut sub_cx = Context::from_waker(&fanout_waker);
                    f.as_mut().poll(&mut sub_cx)
                } else {
                    let st = shared.borrow();
                    return match &st.outcome {
                        Some(res) => Poll::Ready(res.clone()),
                        None => Poll::Pending,
                    };
                };

                match poll_res {
                    Poll::Pending => {
                        let mut st = shared.borrow_mut();
                        st.fut = fut;
                        st.polling = false;
                        Poll::Pending
                    }
                    Poll::Ready(outcome) => {
                        let (chunk_id, fanout) = {
                            let mut st = shared.borrow_mut();
                            st.outcome = Some(outcome.clone());
                            st.polling = false;
                            (st.chunk_id.clone(), Arc::clone(&st.fanout))
                        };
                        CHUNK_REGISTRY.with(|reg| {
                            let mut r = reg.borrow_mut();
                            r.in_flight.remove(&chunk_id);
                            if outcome.is_ok() {
                                r.loaded.insert(chunk_id);
                            }
                        });
                        fanout.wake_all();
                        Poll::Ready(outcome)
                    }
                }
            }
        }
    }
}

/// Ensures WASM split chunk `chunk_id` is loaded, deduplicating concurrent in-flight requests
/// and caching successful loads.
///
/// - Rejects invalid `chunk_id`s immediately with an error message.
/// - Returns immediately if `chunk_id` is already loaded.
/// - Concurrent callers awaiting the same `chunk_id` share one underlying load call.
/// - On failure, removes the in-flight entry so subsequent callers can retry.
pub fn load_wasm_chunk(chunk_id: &str) -> LoadWasmChunkFuture {
    if let Err(err) = validate_chunk_id(chunk_id) {
        return LoadWasmChunkFuture {
            state: LoadChunkFutureState::Immediate(Some(Err(err.to_string()))),
        };
    }

    let existing = CHUNK_REGISTRY.with(|reg| {
        let r = reg.borrow();
        if r.loaded.contains(chunk_id) {
            return Some(LoadChunkFutureState::Immediate(Some(Ok(()))));
        }
        r.in_flight
            .get(chunk_id)
            .map(|entry| LoadChunkFutureState::InFlight(Rc::clone(entry)))
    });
    if let Some(state) = existing {
        return LoadWasmChunkFuture { state };
    }

    let key: Box<str> = chunk_id.into();
    let fut = start_raw_chunk_load(chunk_id);
    let entry = Rc::new(RefCell::new(InFlightChunk::new(key.clone(), fut)));
    CHUNK_REGISTRY.with(|reg| {
        reg.borrow_mut().in_flight.insert(key, Rc::clone(&entry));
    });
    LoadWasmChunkFuture {
        state: LoadChunkFutureState::InFlight(entry),
    }
}

// ===========================================================================
// SplitChunk & Macros
// ===========================================================================

/// A code-split view boundary bound to a validated `chunk_id` and its view constructor.
///
/// - On **native** (`not(target_arch = "wasm32")`), [`SplitChunk::into_lazy_view`] and
///   [`View::mount`] invoke the constructor synchronously on Frame 0 with zero async overhead.
/// - On **`wasm32`**, [`SplitChunk::into_lazy_view`] awaits [`load_wasm_chunk`] once (unless
///   already cached as loaded) before invoking the split root function.
pub struct SplitChunk {
    chunk_id: &'static str,
    build: Box<dyn FnOnce() -> AnyView>,
}

impl SplitChunk {
    /// Creates a [`SplitChunk`] for `chunk_id` wrapping view constructor `build`.
    #[inline]
    pub fn new(chunk_id: &'static str, build: impl FnOnce() -> AnyView + 'static) -> Self {
        debug_assert!(
            is_valid_chunk_id(chunk_id),
            "invalid WASM split chunk_id `{chunk_id}`: expected non-empty [a-z0-9_-]"
        );
        Self {
            chunk_id,
            build: Box::new(build),
        }
    }

    /// Returns the canonical chunk identifier (`<chunk_id>`).
    #[inline]
    #[must_use]
    pub const fn chunk_id(&self) -> &'static str {
        self.chunk_id
    }

    /// Returns the canonical WASM export symbol (`__nv_split_<chunk_id>`).
    #[inline]
    pub fn export_symbol(&self) -> Result<String, SplitChunkError> {
        split_export_symbol(self.chunk_id)
    }

    /// Converts this split boundary into a [`LazyView`].
    ///
    /// - On native targets (`not(target_arch = "wasm32")`), resolves synchronously on Frame 0.
    /// - On `wasm32`, resolves synchronously if `chunk_id` is already loaded; otherwise loads
    ///   the chunk asynchronously via [`load_wasm_chunk`].
    pub fn into_lazy_view(self) -> LazyView {
        #[cfg(not(target_arch = "wasm32"))]
        {
            LazyView::sync(self.build)
        }
        #[cfg(target_arch = "wasm32")]
        {
            let (chunk_id, build) = (self.chunk_id, self.build);
            if is_wasm_chunk_loaded(chunk_id) {
                LazyView::sync(build)
            } else {
                LazyView::try_new(move || async move {
                    load_wasm_chunk(chunk_id).await?;
                    Ok::<AnyView, String>((build)())
                })
            }
        }
    }

    /// Converts this split boundary into a [`LazyView`] with a loading `fallback`.
    #[inline]
    pub fn with_fallback<FV: View + 'static>(
        self,
        fallback: impl Fn() -> FV + 'static,
    ) -> LazyView {
        self.into_lazy_view().fallback(fallback)
    }
}

impl View for SplitChunk {
    #[inline]
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        self.into_lazy_view().mount(cx, target);
    }
}

/// Internal [`View`] adapter delegating [`View::mount`] to a closure so `define_split_view!`
/// executes `View::mount` inside `__nv_split_<chunk_id>` rather than behind an `AnyView` vtable.
#[doc(hidden)]
pub struct SplitMountView<F>(pub F);

impl<F: FnOnce(&mut MountCx<'_>, &mut ChildTarget<'_>) + 'static> View for SplitMountView<F> {
    #[inline]
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        (self.0)(cx, target);
    }
}

/// Declares a WASM code-split view constructor bound to a compile-time-validated `chunk_id`.
///
/// - On native (`not(target_arch = "wasm32")`), mounts synchronously on Frame 0.
/// - On `wasm32`, emits an `#[inline(never)]` export named `__nv_split_<chunk_id>` that directly
///   mounts `$body` so `nativeview-web-pack`'s `wasm-split` pass can isolate its exclusive call
///   graph into `chunk_<chunk_id>.<hash>.wasm`.
///
/// ```rust
/// use nativeview_view::{define_split_view, lazy_split_view, Text};
/// define_split_view!(pub settings_view, "settings", || Text("Settings"));
/// define_split_view!(pub profile_view, "profile", |name: String| Text(name));
/// let _lazy = lazy_split_view!(settings_view(), || Text("Loading..."));
/// let _profile = profile_view("Ada".to_string()).into_lazy_view();
/// ```
#[macro_export]
macro_rules! define_split_view {
    ($vis:vis $name:ident, $chunk_id:literal, || $body:expr $(,)?) => {
        $vis fn $name() -> $crate::control::SplitChunk {
            const _: () = assert!(
                $crate::control::split::is_valid_chunk_id($chunk_id),
                "invalid WASM split chunk_id: must be non-empty ASCII lowercase alphanumeric, `_`, or `-`"
            );
            #[cfg(target_arch = "wasm32")]
            #[inline(never)]
            #[unsafe(export_name = concat!("__nv_split_", $chunk_id))]
            pub fn __nv_split_entry(
                cx: &mut $crate::context::MountCx<'_>,
                target: &mut $crate::context::ChildTarget<'_>,
            ) {
                $crate::view::View::mount($body, cx, target);
            }
            #[cfg(not(target_arch = "wasm32"))]
            #[inline]
            fn __nv_split_entry(
                cx: &mut $crate::context::MountCx<'_>,
                target: &mut $crate::context::ChildTarget<'_>,
            ) {
                $crate::view::View::mount($body, cx, target);
            }
            $crate::control::SplitChunk::new($chunk_id, || {
                $crate::view::AnyView::new($crate::control::split::SplitMountView(
                    __nv_split_entry,
                ))
            })
        }
    };
    ($vis:vis $name:ident, $chunk_id:literal, |$($arg:ident : $arg_ty:ty),+ $(,)?| $body:expr $(,)?) => {
        $vis fn $name($($arg: $arg_ty),+) -> $crate::control::SplitChunk {
            const _: () = assert!(
                $crate::control::split::is_valid_chunk_id($chunk_id),
                "invalid WASM split chunk_id: must be non-empty ASCII lowercase alphanumeric, `_`, or `-`"
            );
            #[cfg(target_arch = "wasm32")]
            #[inline(never)]
            #[unsafe(export_name = concat!("__nv_split_", $chunk_id))]
            pub fn __nv_split_entry(
                $($arg: $arg_ty,)+
                cx: &mut $crate::context::MountCx<'_>,
                target: &mut $crate::context::ChildTarget<'_>,
            ) {
                $crate::view::View::mount($body, cx, target);
            }
            #[cfg(not(target_arch = "wasm32"))]
            #[inline]
            fn __nv_split_entry(
                $($arg: $arg_ty,)+
                cx: &mut $crate::context::MountCx<'_>,
                target: &mut $crate::context::ChildTarget<'_>,
            ) {
                $crate::view::View::mount($body, cx, target);
            }
            $crate::control::SplitChunk::new($chunk_id, move || {
                $crate::view::AnyView::new($crate::control::split::SplitMountView(
                    move |cx: &mut $crate::context::MountCx<'_>,
                          target: &mut $crate::context::ChildTarget<'_>| {
                        __nv_split_entry($($arg,)+ cx, target);
                    },
                ))
            })
        }
    };
}

/// Convenience helper wrapping a [`SplitChunk`] into a [`LazyView`] with an optional fallback.
#[macro_export]
macro_rules! lazy_split_view {
    ($chunk:expr $(,)?) => { $crate::control::SplitChunk::into_lazy_view($chunk) };
    ($chunk:expr, $fallback:expr $(,)?) => { $crate::control::SplitChunk::into_lazy_view($chunk).fallback($fallback) };
}
