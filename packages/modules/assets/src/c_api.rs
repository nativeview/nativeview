//! Zero-copy owned C ABI (`NvAssetOwnedBytes`, `nv_assets_hybrid_load_owned`,
//! `nv_assets_hybrid_resolve_default_owned`) and default process-global resolver retained for
//! Flutter `dart:ffi` external typed-data asset loading (`packages/modules/image/flutter`).
//!
//! The legacy copying callback `nv_assets_hybrid_load` has been retired in favor of the
//! generated Direct-FFI spec in [`crate::spec`] (`open_source`, `load`, `load_async`,
//! `lookup_manifest`, `remote_url_for`, `asset_web_url`) and the zero-copy owned API below.
//!
//! Status codes match `NvAssetStatus` in `cxx/include/nv/assets/path.h` and `crate::status`.

use std::ffi::{c_char, c_void};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::sync::OnceLock;

use nativeview_resources::{AssetBytes, AssetError};

use crate::remote::HybridAssetSource;
use crate::source::{bundle_asset_root, BundleAssetSource};

/// C callback receiving asset bytes synchronously when a load succeeds.
pub type NvAssetBytesCb = unsafe extern "C" fn(ctx: *mut c_void, ptr: *const u8, len: usize);

/// Owned asset buffer transferred across C / Dart FFI without copying.
///
/// The caller owns `(ptr, len)` until calling [`nv_assets_owned_bytes_release`] with `token`
/// (compatible with `dart:ffi` `Pointer.asTypedList(len, finalizer:, token:)`).
#[repr(C)]
pub struct NvAssetOwnedBytes {
    pub ptr: *const u8,
    pub len: usize,
    pub token: *mut c_void,
}

/// Releases an [`NvAssetOwnedBytes::token`] returned by [`nv_assets_hybrid_load_owned`] or
/// [`nv_assets_hybrid_resolve_default_owned`]. No-op on NULL.
///
/// # Safety
/// `token` must be NULL or a live token returned by an `*_owned` load function, released at most once.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_assets_owned_bytes_release(token: *mut c_void) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        if !token.is_null() {
            // SAFETY: `token` was allocated via `Box::into_raw(Box::new(AssetBytes))` below.
            unsafe { drop(Box::from_raw(token.cast::<AssetBytes>())) };
        }
    }));
}

enum ResolvedSource {
    Hybrid(HybridAssetSource),
    Bundle(BundleAssetSource),
}

impl ResolvedSource {
    fn load_with_max_bytes(
        &self,
        uri: &str,
        max_bytes: usize,
    ) -> Option<Result<nativeview_resources::AssetPayload, AssetError>> {
        match self {
            Self::Hybrid(h) => h.load_with_max_bytes(uri, max_bytes),
            Self::Bundle(b) => b.load_with_max_bytes(uri, max_bytes),
        }
    }
}

/// Opaque C ABI handle owning a [`HybridAssetSource`] (or [`BundleAssetSource`] when no
/// `assets.nvmanifest` is present).
pub struct NvHybridAssetSource {
    inner: ResolvedSource,
}

fn build_source(root: Option<PathBuf>, cache_dir: Option<PathBuf>) -> Option<NvHybridAssetSource> {
    let root = root.or_else(bundle_asset_root)?;
    if let Ok(Some(hybrid)) = HybridAssetSource::try_from_bundle_root(&root, cache_dir) {
        return Some(NvHybridAssetSource {
            inner: ResolvedSource::Hybrid(hybrid),
        });
    }
    Some(NvHybridAssetSource {
        inner: ResolvedSource::Bundle(BundleAssetSource::from_dir(root)),
    })
}

fn error_to_status(err: &AssetError, size_out: *mut u64) -> i32 {
    use crate::status::{
        NV_ASSET_INVALID_ENCODING, NV_ASSET_INVALID_URI, NV_ASSET_IO, NV_ASSET_NOT_FOUND,
        NV_ASSET_NOT_REGULAR_FILE, NV_ASSET_PATH_TRAVERSAL, NV_ASSET_TOO_LARGE,
    };
    match *err {
        AssetError::InvalidUri(_) => NV_ASSET_INVALID_URI,
        AssetError::InvalidEncoding => NV_ASSET_INVALID_ENCODING,
        AssetError::PathTraversal => NV_ASSET_PATH_TRAVERSAL,
        AssetError::NotFound => NV_ASSET_NOT_FOUND,
        AssetError::NotRegularFile => NV_ASSET_NOT_REGULAR_FILE,
        AssetError::TooLarge { size, .. } => {
            if !size_out.is_null() {
                // SAFETY: caller provided a valid writable pointer (or NULL).
                unsafe { *size_out = size as u64 };
            }
            NV_ASSET_TOO_LARGE
        }
        AssetError::Io(_) | AssetError::Unsupported => NV_ASSET_IO,
    }
}

unsafe fn slice_str<'a>(ptr: *const c_char, len: usize) -> Option<&'a str> {
    if ptr.is_null() || len == 0 {
        return None;
    }
    // SAFETY: caller guarantees `ptr..ptr+len` is valid for the duration of the FFI call.
    let bytes = unsafe { std::slice::from_raw_parts(ptr.cast::<u8>(), len) };
    std::str::from_utf8(bytes).ok()
}

/// Creates a new [`NvHybridAssetSource`] rooted at `(root_ptr, root_len)` (or auto-discovered
/// bundle root when NULL/empty) with optional disk cache directory `(cache_dir_ptr, cache_dir_len)`.
/// Returns NULL if no bundle root can be discovered.
///
/// # Safety
/// Non-null pointers must be valid for their declared byte lengths.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_assets_hybrid_create(
    root_ptr: *const c_char,
    root_len: usize,
    cache_dir_ptr: *const c_char,
    cache_dir_len: usize,
) -> *mut NvHybridAssetSource {
    catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: caller guarantees valid slices when pointers are non-null.
        let root = unsafe { slice_str(root_ptr, root_len) }.map(PathBuf::from);
        let cache_dir = unsafe { slice_str(cache_dir_ptr, cache_dir_len) }.map(PathBuf::from);
        match build_source(root, cache_dir) {
            Some(src) => Box::into_raw(Box::new(src)),
            None => std::ptr::null_mut(),
        }
    }))
    .unwrap_or(std::ptr::null_mut())
}

/// Destroys a handle previously returned by [`nv_assets_hybrid_create`]. No-op on NULL.
///
/// # Safety
/// `handle` must be NULL or a live pointer returned by [`nv_assets_hybrid_create`] not yet freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_assets_hybrid_destroy(handle: *mut NvHybridAssetSource) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        if !handle.is_null() {
            // SAFETY: `handle` was allocated by `Box::into_raw` in `nv_assets_hybrid_create`.
            unsafe { drop(Box::from_raw(handle)) };
        }
    }));
}

/// Zero-copy owned-buffer load: moves the resolved [`AssetBytes`] out without copying its payload
/// into `out`. Caller must release `out.token` via [`nv_assets_owned_bytes_release`].
///
/// # Safety
/// `handle`, `(uri_ptr, uri_len)`, and `out` must be valid; `size_out` may be NULL.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_assets_hybrid_load_owned(
    handle: *const NvHybridAssetSource,
    uri_ptr: *const c_char,
    uri_len: usize,
    max_bytes: u64,
    size_out: *mut u64,
    out: *mut NvAssetOwnedBytes,
) -> i32 {
    if !out.is_null() {
        // SAFETY: caller guarantees `out` is writable when non-null.
        unsafe {
            *out = NvAssetOwnedBytes {
                ptr: std::ptr::null(),
                len: 0,
                token: std::ptr::null_mut(),
            };
        }
    }
    catch_unwind(AssertUnwindSafe(|| {
        if handle.is_null() || uri_ptr.is_null() || out.is_null() {
            return 2; // NV_ASSET_INVALID_URI
        }
        // SAFETY: `uri_ptr` is non-null and caller guarantees `uri_len` readable bytes.
        let Some(uri) = (unsafe { slice_str(uri_ptr, uri_len) }) else {
            return 3; // NV_ASSET_INVALID_ENCODING
        };
        let max_bytes_usize = usize::try_from(max_bytes).unwrap_or(usize::MAX);
        // SAFETY: `handle` is non-null and valid for this call.
        let src = unsafe { &*handle };
        match src.inner.load_with_max_bytes(uri, max_bytes_usize) {
            None => 1, // NV_ASSET_NOT_HANDLED
            Some(Err(err)) => error_to_status(&err, size_out),
            Some(Ok(payload)) => {
                let len = payload.bytes.len();
                if (len as u64) > max_bytes {
                    if !size_out.is_null() {
                        // SAFETY: `size_out` is non-null.
                        unsafe { *size_out = len as u64 };
                    }
                    return 7; // NV_ASSET_TOO_LARGE
                }
                if len > 0 {
                    let boxed = Box::new(payload.bytes);
                    let ptr = boxed.as_ptr();
                    let token = Box::into_raw(boxed).cast::<c_void>();
                    // SAFETY: `out` is non-null and writable.
                    unsafe {
                        *out = NvAssetOwnedBytes { ptr, len, token };
                    }
                }
                0 // NV_ASSET_OK
            }
        }
    }))
    .unwrap_or(8) // NV_ASSET_IO
}

/// Zero-copy owned-buffer variant of [`nv_assets_hybrid_load`]: moves the resolved [`AssetBytes`]
/// out without copying its payload into `out`. Caller must release `out.token` via
/// [`nv_assets_owned_bytes_release`].
///
/// # Safety
/// `handle`, `(uri_ptr, uri_len)`, and `out` must be valid; `size_out` may be NULL.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_assets_hybrid_load_owned(
    handle: *const NvHybridAssetSource,
    uri_ptr: *const c_char,
    uri_len: usize,
    max_bytes: u64,
    size_out: *mut u64,
    out: *mut NvAssetOwnedBytes,
) -> i32 {
    if !out.is_null() {
        // SAFETY: caller guarantees `out` is writable when non-null.
        unsafe {
            *out = NvAssetOwnedBytes {
                ptr: std::ptr::null(),
                len: 0,
                token: std::ptr::null_mut(),
            };
        }
    }
    catch_unwind(AssertUnwindSafe(|| {
        if handle.is_null() || uri_ptr.is_null() || out.is_null() {
            return 2; // NV_ASSET_INVALID_URI
        }
        // SAFETY: `uri_ptr` is non-null and caller guarantees `uri_len` readable bytes.
        let Some(uri) = (unsafe { slice_str(uri_ptr, uri_len) }) else {
            return 3; // NV_ASSET_INVALID_ENCODING
        };
        let max_bytes_usize = usize::try_from(max_bytes).unwrap_or(usize::MAX);
        // SAFETY: `handle` is non-null and valid for this call.
        let src = unsafe { &*handle };
        match src.inner.load_with_max_bytes(uri, max_bytes_usize) {
            None => 1, // NV_ASSET_NOT_HANDLED
            Some(Err(err)) => error_to_status(&err, size_out),
            Some(Ok(payload)) => {
                let len = payload.bytes.len();
                if (len as u64) > max_bytes {
                    if !size_out.is_null() {
                        // SAFETY: `size_out` is non-null.
                        unsafe { *size_out = len as u64 };
                    }
                    return 7; // NV_ASSET_TOO_LARGE
                }
                if len > 0 {
                    let boxed = Box::new(payload.bytes);
                    let ptr = boxed.as_ptr();
                    let token = Box::into_raw(boxed).cast::<c_void>();
                    // SAFETY: `out` is non-null and writable.
                    unsafe {
                        *out = NvAssetOwnedBytes { ptr, len, token };
                    }
                }
                0 // NV_ASSET_OK
            }
        }
    }))
    .unwrap_or(8) // NV_ASSET_IO
}

/// Process-global one-shot resolver backed by auto-discovered [`HybridAssetSource`] (or
/// [`BundleAssetSource`] when no `assets.nvmanifest` exists).
///
/// # Safety
/// `(uri_ptr, uri_len)` and `on_bytes` must be valid; `size_out` may be NULL.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_assets_hybrid_resolve_default(
    uri_ptr: *const c_char,
    uri_len: usize,
    max_bytes: u64,
    size_out: *mut u64,
    on_bytes: Option<NvAssetBytesCb>,
    ctx: *mut c_void,
) -> i32 {
    catch_unwind(AssertUnwindSafe(|| {
        let Some(cb) = on_bytes else {
            return 2; // NV_ASSET_INVALID_URI
        };
        if uri_ptr.is_null() {
            return 2;
        }
        // SAFETY: `uri_ptr` is non-null (checked above) and caller guarantees `uri_len` bytes.
        let Some(uri) = (unsafe { slice_str(uri_ptr, uri_len) }) else {
            return 3; // NV_ASSET_INVALID_ENCODING
        };
        static DEFAULT_SOURCE: OnceLock<Option<NvHybridAssetSource>> = OnceLock::new();
        let Some(src) = DEFAULT_SOURCE.get_or_init(|| build_source(None, None)).as_ref() else {
            return 5; // NV_ASSET_NOT_FOUND
        };
        let max_bytes_usize = usize::try_from(max_bytes).unwrap_or(usize::MAX);
        match src.inner.load_with_max_bytes(uri, max_bytes_usize) {
            None => 1, // NV_ASSET_NOT_HANDLED
            Some(Err(err)) => error_to_status(&err, size_out),
            Some(Ok(payload)) => {
                let bytes: &[u8] = &payload.bytes;
                if (bytes.len() as u64) > max_bytes {
                    if !size_out.is_null() {
                        // SAFETY: `size_out` is non-null.
                        unsafe { *size_out = bytes.len() as u64 };
                    }
                    return 7; // NV_ASSET_TOO_LARGE
                }
                // SAFETY: `bytes` is live for the synchronous callback invocation.
                unsafe { cb(ctx, bytes.as_ptr(), bytes.len()) };
                0 // NV_ASSET_OK
            }
        }
    }))
    .unwrap_or(8) // NV_ASSET_IO
}

/// Zero-copy owned-buffer variant of [`nv_assets_hybrid_resolve_default`].
///
/// # Safety
/// `(uri_ptr, uri_len)` and `out` must be valid; `size_out` may be NULL.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_assets_hybrid_resolve_default_owned(
    uri_ptr: *const c_char,
    uri_len: usize,
    max_bytes: u64,
    size_out: *mut u64,
    out: *mut NvAssetOwnedBytes,
) -> i32 {
    catch_unwind(AssertUnwindSafe(|| {
        static DEFAULT_SOURCE: OnceLock<Option<NvHybridAssetSource>> = OnceLock::new();
        let Some(src) = DEFAULT_SOURCE.get_or_init(|| build_source(None, None)).as_ref() else {
            return 5; // NV_ASSET_NOT_FOUND
        };
        // SAFETY: forwarded to `nv_assets_hybrid_load_owned` with valid static reference.
        unsafe { nv_assets_hybrid_load_owned(src, uri_ptr, uri_len, max_bytes, size_out, out) }
    }))
    .unwrap_or(8) // NV_ASSET_IO
}

/// Zero-copy owned-buffer variant of [`nv_assets_hybrid_resolve_default`].
///
/// # Safety
/// `(uri_ptr, uri_len)` and `out` must be valid; `size_out` may be NULL.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_assets_hybrid_resolve_default_owned(
    uri_ptr: *const c_char,
    uri_len: usize,
    max_bytes: u64,
    size_out: *mut u64,
    out: *mut NvAssetOwnedBytes,
) -> i32 {
    catch_unwind(AssertUnwindSafe(|| {
        static DEFAULT_SOURCE: OnceLock<Option<NvHybridAssetSource>> = OnceLock::new();
        let Some(src) = DEFAULT_SOURCE.get_or_init(|| build_source(None, None)).as_ref() else {
            return 5; // NV_ASSET_NOT_FOUND
        };
        // SAFETY: forwarded to `nv_assets_hybrid_load_owned` with valid static reference.
        unsafe { nv_assets_hybrid_load_owned(src, uri_ptr, uri_len, max_bytes, size_out, out) }
    }))
    .unwrap_or(8) // NV_ASSET_IO
}
