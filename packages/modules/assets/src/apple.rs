//! FFI to the Apple core (`apple/Sources/NativeViewAssetsAppleCore`): NSBundle root discovery and
//! the contained, bounded read shared with the Apple image leaf (`apple.h`).

use std::ffi::{c_char, c_void};
use std::path::{Path, PathBuf};

use nativeview_resources::{AssetError, AssetPayload};

use crate::asset_status_result;

type BytesCb = unsafe extern "C" fn(ctx: *mut c_void, ptr: *const u8, len: usize);

unsafe extern "C" {
    fn nv_assets_apple_rs_root(on_root: BytesCb, ctx: *mut c_void) -> i32;
    #[allow(clippy::too_many_arguments)]
    fn nv_assets_apple_rs_read(
        root: *const c_char,
        root_len: usize,
        uri: *const c_char,
        uri_len: usize,
        max_bytes: u64,
        size_out: *mut u64,
        on_bytes: BytesCb,
        ctx: *mut c_void,
    ) -> i32;
    fn nv_assets_apple_rs_register_font_bytes(bytes: *const u8, len: usize) -> i32;
}

unsafe extern "C" fn collect(ctx: *mut c_void, ptr: *const u8, len: usize) {
    // SAFETY: `ctx` is the `&mut Vec<u8>` passed synchronously below; `ptr..ptr+len` is the core's
    // live buffer for the duration of this call.
    unsafe {
        let out = &mut *ctx.cast::<Vec<u8>>();
        out.reserve_exact(len);
        out.extend_from_slice(std::slice::from_raw_parts(ptr, len));
    }
}

/// The `asset://` root of an `.app` (macOS `Contents/Resources`, iOS `<bundle>/assets`), else
/// `<exe dir>/assets`.
pub(crate) fn root() -> Option<PathBuf> {
    let mut buf = Vec::new();
    // SAFETY: `collect` only appends to `buf`, which outlives the synchronous call.
    let rc = unsafe { nv_assets_apple_rs_root(collect, (&raw mut buf).cast()) };
    (rc == 0).then(|| String::from_utf8(buf).ok().map(PathBuf::from)).flatten()
}

/// Reads `uri` (`asset://<rel>`) under `root` through the Apple core.
pub(crate) fn read(root: &Path, uri: &str, max_bytes: usize) -> Result<AssetPayload, AssetError> {
    let root = root.to_str().ok_or(AssetError::InvalidEncoding)?;
    let mut buf = Vec::new();
    let mut size = 0u64;
    // SAFETY: pointer/length pairs come from live `&str`s; `collect` appends to `buf`, which
    // outlives the synchronous call.
    let rc = unsafe {
        nv_assets_apple_rs_read(
            root.as_ptr().cast(),
            root.len(),
            uri.as_ptr().cast(),
            uri.len(),
            max_bytes as u64,
            &raw mut size,
            collect,
            (&raw mut buf).cast(),
        )
    };
    asset_status_result(rc, size, max_bytes).map(|()| AssetPayload::new(buf))
}

/// Registers raw TrueType/OpenType font bytes into CoreText (`CTFontManagerRegisterGraphicsFont`).
#[must_use]
pub fn register_apple_font_bytes(bytes: &[u8]) -> bool {
    if bytes.is_empty() {
        return false;
    }
    // SAFETY: `bytes` is a valid slice for the synchronous FFI call.
    unsafe { nv_assets_apple_rs_register_font_bytes(bytes.as_ptr(), bytes.len()) != 0 }
}
