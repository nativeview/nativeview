//! The `NvAssetStatus` codes of `cxx/include/nv/assets/nv_asset_path.h` (the C policy native
//! resolvers share) and their [`AssetError`] mapping; parity with the header is tested.

use nativeview_resources::AssetError;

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
