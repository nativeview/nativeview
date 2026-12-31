//! Engine-agnostic code-split boundary contract (`nv_split`) and deduplicated chunk loader.
//!
//! Defines the canonical symbol prefix ([`SPLIT_SYMBOL_PREFIX`]), chunk ID validation,
//! the host loader registration seam (`document.__nvHost.loadChunk` / `prefetchChunk`),
//! deduplicated in-flight chunk loading, [`SplitChunk`], and the [`define_split_view!`] /
//! [`lazy_split_view!`] macros shared across both `nativeview-web-pack`'s `wasm-split` pass and
//! dynamic JS chunk backends.
//!
//! - On **native** (`not(target_arch = "wasm32")`), [`SplitChunk`] resolves synchronously on
//!   Frame 0 with zero async overhead and records its `chunk_id` on `MountCx` so SSR/SSG emits
//!   route-scoped preload hints automatically.
//! - On **`wasm32`**, [`define_split_view!`] emits an `#[inline(never)]` export named
//!   `__nv_split_<chunk_id>` and awaits [`load_wasm_chunk`] before invoking it (or resolves
//!   synchronously on Frame 0 when already preloaded).

mod loader;

use core::fmt;
use core::panic::Location;

use crate::context::{ChildTarget, MountCx};
use crate::control::lazy::LazyView;
use crate::view::{AnyView, View};

pub use loader::{
    clear_split_chunk_prefetcher, clear_wasm_chunk_loader, is_wasm_chunk_loaded, load_wasm_chunk,
    mark_split_chunk_loaded, prefetch_split_chunk, reset_wasm_chunk_cache,
    set_default_split_chunk_is_loaded, set_default_split_chunk_prefetcher,
    set_default_wasm_chunk_loader, set_split_chunk_prefetcher, set_wasm_chunk_loader,
    ChunkLoadFuture, ChunkLoaderFn, ChunkPrefetcherFn, LoadWasmChunkFuture,
};

/// Canonical export symbol prefix for split view root functions.
///
/// Both `nativeview-web-pack`'s `wasm-split` pass and JS chunk emitters discover exports matching
/// `{SPLIT_SYMBOL_PREFIX}<chunk_id>` and partition their exclusive transitive call graph and data
/// into `{SPLIT_CHUNK_FILE_PREFIX}<chunk_id>.<hash>.*`.
pub const SPLIT_SYMBOL_PREFIX: &str = "__nv_split_";

/// Browser `document` property hosting the Native View web runtime rendezvous object.
pub const SPLIT_HOST_OBJECT: &str = "__nvHost";

/// Method name on `document.__nvHost` invoked to fetch and instantiate a split chunk.
pub const SPLIT_HOST_FN: &str = "loadChunk";

/// Method name on `document.__nvHost` invoked to prefetch a split chunk without blocking render.
pub const SPLIT_HOST_PREFETCH_FN: &str = "prefetchChunk";

/// Filename prefix for emitted split chunks (`chunk_<chunk_id>.<hash>.wasm`).
pub const SPLIT_CHUNK_FILE_PREFIX: &str = "chunk_";

pub use nativeview_abi::{is_valid_chunk_id, MAX_CHUNK_ID_LEN};

/// Validation error returned when a split `chunk_id` violates the canonical naming rules.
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

/// Validates `id` against the canonical split chunk naming contract.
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

/// Formats the canonical export symbol name (`__nv_split_<chunk_id>`) after validating `id`.
pub fn split_export_symbol(chunk_id: &str) -> Result<String, SplitChunkError> {
    validate_chunk_id(chunk_id)?;
    let mut sym = String::with_capacity(SPLIT_SYMBOL_PREFIX.len() + chunk_id.len());
    sym.push_str(SPLIT_SYMBOL_PREFIX);
    sym.push_str(chunk_id);
    Ok(sym)
}

// ===========================================================================
// SplitChunk & Macros
// ===========================================================================

/// A code-split view boundary bound to a validated `chunk_id` and its view constructor.
///
/// - On **native** (`not(target_arch = "wasm32")`), [`SplitChunk::into_lazy_view`] and
///   [`View::mount`] invoke the constructor synchronously on Frame 0 with zero async overhead.
/// - On **`wasm32`**, [`SplitChunk::into_lazy_view`] resolves synchronously when `chunk_id` is
///   already loaded (e.g. cold-load preloaded) and otherwise awaits [`load_wasm_chunk`] once
///   before invoking the split root function.
pub struct SplitChunk {
    chunk_id: &'static str,
    build: Box<dyn FnOnce() -> AnyView>,
    place: &'static Location<'static>,
}

impl SplitChunk {
    /// Creates a [`SplitChunk`] for `chunk_id` wrapping view constructor `build`.
    #[track_caller]
    #[inline]
    pub fn new(chunk_id: &'static str, build: impl FnOnce() -> AnyView + 'static) -> Self {
        debug_assert!(
            is_valid_chunk_id(chunk_id),
            "invalid split chunk_id `{chunk_id}`: expected non-empty [a-z0-9_-]"
        );
        Self {
            chunk_id,
            build: Box::new(build),
            place: Location::caller(),
        }
    }

    /// Returns the canonical chunk identifier (`<chunk_id>`).
    #[inline]
    #[must_use]
    pub const fn chunk_id(&self) -> &'static str {
        self.chunk_id
    }

    /// Returns the canonical export symbol (`__nv_split_<chunk_id>`).
    #[inline]
    pub fn export_symbol(&self) -> Result<String, SplitChunkError> {
        split_export_symbol(self.chunk_id)
    }

    /// Converts this split boundary into a [`LazyView`] anchored at `place`.
    pub(crate) fn into_lazy_view_at(self, place: &'static Location<'static>) -> LazyView {
        #[cfg(not(target_arch = "wasm32"))]
        {
            LazyView::sync(self.build).with_place(place)
        }
        #[cfg(target_arch = "wasm32")]
        {
            let (chunk_id, build) = (self.chunk_id, self.build);
            if is_wasm_chunk_loaded(chunk_id) {
                LazyView::sync(build).with_place(place)
            } else {
                LazyView::try_new(move || async move {
                    load_wasm_chunk(chunk_id).await?;
                    // Defer invoking `build()` until `View::mount` runs inside `content_scope` so
                    // split-chunk state allocates in the exact same scope whether loaded async or
                    // resolved synchronously when preloaded.
                    Ok::<SplitMountView<_>, String>(SplitMountView(
                        move |cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>| {
                            (build)().mount(cx, target);
                        },
                    ))
                })
                .with_place(place)
            }
        }
    }

    /// Converts this split boundary into a [`LazyView`].
    ///
    /// - On native targets (`not(target_arch = "wasm32")`), resolves synchronously on Frame 0.
    /// - On `wasm32`, resolves synchronously if `chunk_id` is already loaded; otherwise loads
    ///   the chunk asynchronously via [`load_wasm_chunk`].
    pub fn into_lazy_view(self) -> LazyView {
        let place = self.place;
        self.into_lazy_view_at(place)
    }

    /// Converts this split boundary into a [`LazyView`] with a loading `fallback`.
    #[inline]
    pub fn with_fallback<FV: View + 'static>(
        self,
        fallback: impl Fn() -> FV + 'static,
    ) -> LazyView {
        let place = self.place;
        self.into_lazy_view_at(place).fallback(fallback)
    }
}

impl View for SplitChunk {
    #[inline]
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        let place = self.place;
        self.into_lazy_view_at(place).mount(cx, target);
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

/// Declares a code-split view constructor bound to a compile-time-validated `chunk_id`.
///
/// Supports an optional `setup: |cx| { ... }` hook executed inside `__nv_split_<chunk_id>` right
/// before mounting `$body` so chunk-exclusive backend extensions (such as lazy `WebTableSystem`s
/// or Direct-FFI ops) stay strictly inside the split chunk's call graph.
///
/// - On native (`not(target_arch = "wasm32")`), mounts synchronously on Frame 0 and records
///   `$chunk_id` on `MountCx` for SSR preload discovery.
/// - On `wasm32`, emits an `#[inline(never)]` export named `__nv_split_<chunk_id>` that directly
///   runs `setup` and mounts `$body` so splitters isolate its exclusive call graph and data.
///
/// ```rust
/// use nativeview_view::{define_split_view, lazy_split_view, Text};
/// define_split_view!(pub settings_view, "settings", || Text("Settings"));
/// define_split_view!(
///     pub profile_view,
///     "profile",
///     |name: String| Text(name),
///     setup: |cx| { cx.register_backend_extension_once("profile_ext", |_| {}); }
/// );
/// let _lazy = lazy_split_view!(settings_view(), || Text("Loading..."));
/// let _profile = profile_view("Ada".to_string()).into_lazy_view();
/// ```
#[macro_export]
macro_rules! define_split_view {
    // 0-arg without setup
    ($vis:vis $name:ident, $chunk_id:literal, || $body:expr $(,)?) => {
        $crate::define_split_view!($vis $name, $chunk_id, || $body, setup: |_cx| {});
    };
    // 0-arg with setup before body
    ($vis:vis $name:ident, $chunk_id:literal, setup: |$cx:ident| $setup:expr, || $body:expr $(,)?) => {
        $crate::define_split_view!($vis $name, $chunk_id, || $body, setup: |$cx| $setup);
    };
    // 0-arg with setup after body (canonical)
    ($vis:vis $name:ident, $chunk_id:literal, || $body:expr, setup: |$cx:ident| $setup:expr $(,)?) => {
        #[track_caller]
        $vis fn $name() -> $crate::control::SplitChunk {
            const _: () = assert!(
                $crate::control::split::is_valid_chunk_id($chunk_id),
                "invalid split chunk_id: must be non-empty ASCII lowercase alphanumeric, `_`, or `-`"
            );
            #[cfg(target_arch = "wasm32")]
            #[inline(never)]
            #[unsafe(export_name = concat!("__nv_split_", $chunk_id))]
            pub fn __nv_split_entry(
                cx: &mut $crate::context::MountCx<'_>,
                target: &mut $crate::context::ChildTarget<'_>,
            ) {
                cx.record_split_chunk($chunk_id);
                {
                    let $cx: &mut $crate::context::MountCx<'_> = cx;
                    $setup;
                }
                $crate::view::View::mount($body, cx, target);
            }
            #[cfg(not(target_arch = "wasm32"))]
            #[inline]
            fn __nv_split_entry(
                cx: &mut $crate::context::MountCx<'_>,
                target: &mut $crate::context::ChildTarget<'_>,
            ) {
                cx.record_split_chunk($chunk_id);
                {
                    let $cx: &mut $crate::context::MountCx<'_> = cx;
                    $setup;
                }
                $crate::view::View::mount($body, cx, target);
            }
            $crate::control::SplitChunk::new($chunk_id, || {
                $crate::view::AnyView::new($crate::control::split::SplitMountView(
                    __nv_split_entry,
                ))
            })
        }
    };
    // N-arg without setup
    ($vis:vis $name:ident, $chunk_id:literal, |$($arg:ident : $arg_ty:ty),+ $(,)?| $body:expr $(,)?) => {
        $crate::define_split_view!($vis $name, $chunk_id, |$($arg : $arg_ty),+| $body, setup: |_cx| {});
    };
    // N-arg with setup before body
    ($vis:vis $name:ident, $chunk_id:literal, setup: |$cx:ident| $setup:expr, |$($arg:ident : $arg_ty:ty),+ $(,)?| $body:expr $(,)?) => {
        $crate::define_split_view!($vis $name, $chunk_id, |$($arg : $arg_ty),+| $body, setup: |$cx| $setup);
    };
    // N-arg with setup after body (canonical)
    ($vis:vis $name:ident, $chunk_id:literal, |$($arg:ident : $arg_ty:ty),+ $(,)?| $body:expr, setup: |$cx:ident| $setup:expr $(,)?) => {
        #[track_caller]
        $vis fn $name($($arg: $arg_ty),+) -> $crate::control::SplitChunk {
            const _: () = assert!(
                $crate::control::split::is_valid_chunk_id($chunk_id),
                "invalid split chunk_id: must be non-empty ASCII lowercase alphanumeric, `_`, or `-`"
            );
            #[cfg(target_arch = "wasm32")]
            #[inline(never)]
            #[unsafe(export_name = concat!("__nv_split_", $chunk_id))]
            pub fn __nv_split_entry(
                $($arg: $arg_ty,)+
                cx: &mut $crate::context::MountCx<'_>,
                target: &mut $crate::context::ChildTarget<'_>,
            ) {
                cx.record_split_chunk($chunk_id);
                {
                    let $cx: &mut $crate::context::MountCx<'_> = cx;
                    $setup;
                }
                $crate::view::View::mount($body, cx, target);
            }
            #[cfg(not(target_arch = "wasm32"))]
            #[inline]
            fn __nv_split_entry(
                $($arg: $arg_ty,)+
                cx: &mut $crate::context::MountCx<'_>,
                target: &mut $crate::context::ChildTarget<'_>,
            ) {
                cx.record_split_chunk($chunk_id);
                {
                    let $cx: &mut $crate::context::MountCx<'_> = cx;
                    $setup;
                }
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

/// Declares a code-split async function bound to a compile-time-validated `chunk_id`.
///
/// Shares the exact same `__nv_split_<chunk_id>` symbol contract and deduplicated
/// [`load_wasm_chunk`] loader as [`define_split_view!`], allowing heavy non-view code (such as
/// document parsers, codecs, or compute modules) to be carved out of the Primary WebAssembly
/// module into a lazy `chunk_<chunk_id>.<hash>.wasm` loaded only on first invocation:
///
/// - On **native** (`not(target_arch = "wasm32")`), runs the body directly with zero async
///   overhead and returns `Ok(value)`.
/// - On **`wasm32`**, awaits [`load_wasm_chunk`] once (no-op if already loaded), then invokes
///   the `#[inline(never)] #[unsafe(export_name = "__nv_split_<chunk_id>")]` entry function.
///
/// ```rust
/// use nativeview_view::define_split_fn;
///
/// define_split_fn!(
///     pub parse_payload,
///     "payload_parser",
///     |input: String| -> usize { input.len() }
/// );
/// ```
#[macro_export]
macro_rules! define_split_fn {
    ($vis:vis $name:ident, $chunk_id:literal, |$($arg:ident : $arg_ty:ty),* $(,)?| -> $ret:ty $body:block) => {
        $vis async fn $name($($arg: $arg_ty),*) -> ::core::result::Result<$ret, ::std::string::String> {
            const _: () = assert!(
                $crate::control::split::is_valid_chunk_id($chunk_id),
                "invalid split chunk_id: must be non-empty ASCII lowercase alphanumeric, `_`, or `-`"
            );
            #[cfg(target_arch = "wasm32")]
            #[inline(never)]
            #[unsafe(export_name = concat!("__nv_split_", $chunk_id))]
            pub fn __nv_split_fn_entry($($arg: $arg_ty),*) -> $ret $body

            #[cfg(not(target_arch = "wasm32"))]
            #[inline]
            fn __nv_split_fn_entry($($arg: $arg_ty),*) -> $ret $body

            #[cfg(target_arch = "wasm32")]
            {
                if !$crate::control::split::is_wasm_chunk_loaded($chunk_id) {
                    $crate::control::split::load_wasm_chunk($chunk_id).await?;
                }
            }
            ::core::result::Result::Ok(__nv_split_fn_entry($($arg),*))
        }
    };
}
