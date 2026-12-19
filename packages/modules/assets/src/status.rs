//! The `NvAssetStatus` codes of `cxx/include/nv/assets/path.h` (the C policy native
//! resolvers share) and their [`AssetError`] mapping; parity with the header is tested.

use nativeview_resources::AssetError;

/// `NvAssetStatus` codes matching `cxx/include/nv/assets/path.h`.
#[cfg(not(target_arch = "wasm32"))]
pub const NV_ASSET_INVALID_URI: i32 = 2;
#[cfg(not(target_arch = "wasm32"))]
pub const NV_ASSET_INVALID_ENCODING: i32 = 3;
#[cfg(not(target_arch = "wasm32"))]
pub const NV_ASSET_PATH_TRAVERSAL: i32 = 4;
#[cfg(not(target_arch = "wasm32"))]
pub const NV_ASSET_NOT_FOUND: i32 = 5;
#[cfg(not(target_arch = "wasm32"))]
pub const NV_ASSET_NOT_REGULAR_FILE: i32 = 6;
#[cfg(not(target_arch = "wasm32"))]
pub const NV_ASSET_TOO_LARGE: i32 = 7;
#[cfg(not(target_arch = "wasm32"))]
pub const NV_ASSET_IO: i32 = 8;

/// `NvAssetStatus` enumerators in code order (`NV_ASSET_<NAME>` = index).
pub const NV_ASSET_STATUS_NAMES: [&str; 9] = [
    "OK",
    "NOT_HANDLED",
    "INVALID_URI",
    "INVALID_ENCODING",
    "PATH_TRAVERSAL",
    "NOT_FOUND",
    "NOT_REGULAR_FILE",
    "TOO_LARGE",
    "IO",
];

/// Maps an `NvAssetStatus` `code` to `Ok(())` or its [`AssetError`]; `size`/`limit` fill
/// [`AssetError::TooLarge`].
pub fn asset_status_result(code: i32, size: u64, limit: usize) -> Result<(), AssetError> {
    match code {
        0 => Ok(()),
        1 => Err(AssetError::Unsupported),
        2 => Err(AssetError::InvalidUri("malformed asset:// path".into())),
        3 => Err(AssetError::InvalidEncoding),
        4 => Err(AssetError::PathTraversal),
        5 => Err(AssetError::NotFound),
        6 => Err(AssetError::NotRegularFile),
        7 => Err(AssetError::TooLarge { size: usize::try_from(size).unwrap_or(usize::MAX), limit }),
        other => Err(AssetError::Io(format!("asset core status {other}"))),
    }
}
