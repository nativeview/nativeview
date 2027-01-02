//! Zero-copy `#[repr(C)]` FFI value & direct event ABI types,
//! plus optional compact binary `NvBinValue` codec (`feature = "wire"`).

#[cfg(feature = "wire")]
mod bin;
mod ffi_types;
mod ffi_views;
#[cfg(test)]
mod tests;
#[cfg(feature = "wire")]
mod tree;

nativeview_abi_macros::abi_consts! {
    pub(crate) const VALUE_ABI_CONSTS;

    /// Maximum permitted container nesting depth for `NvBinValue` encoding & decoding.
    pub const NV_BIN_VALUE_MAX_DEPTH: usize = 64;
}

#[cfg(feature = "wire")]
pub use bin::codec::{encode_bin_value, encode_bin_value_to_vec};
#[cfg(feature = "wire")]
pub use bin::view::{BinArrayIter, BinMapIter, BinValueView, EMPTY_BIN_MAP};
#[cfg(feature = "wire")]
pub use bin::writer::{BinArrayWriter, BinMapWriter, BinWriter};
#[cfg(feature = "wire")]
pub use tree::NvValueTree;
pub(crate) use ffi_types::guarded_slice;
pub use ffi_types::{
    utf8_from_raw, NvMapEntry, NvStrSlice, NvValue, NvValueArray, NvValueData, NvValueMap,
    NvValueTag,
};
pub use ffi_views::{NvArrayRef, NvMapRef, NvPropsRef, NvValueRef};
