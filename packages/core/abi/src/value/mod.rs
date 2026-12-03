//! Zero-copy `#[repr(C)]` FFI value & direct event ABI types,
//! plus optional compact binary `NveBinValue` codec (`feature = "wire"`).

#[cfg(feature = "wire")]
mod bin;
mod ffi_types;
mod ffi_views;
#[cfg(test)]
mod tests;
#[cfg(feature = "wire")]
mod value_tree;

nve_abi_macros::abi_consts! {
    pub(crate) const VALUE_ABI_CONSTS;

    /// Maximum permitted container nesting depth for `NveBinValue` encoding & decoding.
    pub const NVE_BIN_VALUE_MAX_DEPTH: usize = 64;
}

#[cfg(feature = "wire")]
pub use bin::codec::{encode_bin_value, encode_bin_value_to_vec};
#[cfg(feature = "wire")]
pub use bin::view::{BinArrayIter, BinMapIter, BinValueView};
#[cfg(feature = "wire")]
pub use bin::writer::{BinArrayWriter, BinMapWriter, BinWriter};
#[cfg(feature = "wire")]
pub use value_tree::NveValueTree;
pub(crate) use ffi_types::guarded_slice;
pub use ffi_types::{
    NveMapEntry, NveStrSlice, NveValue, NveValueArray, NveValueData, NveValueMap, NveValueTag,
};
pub use ffi_views::{NveArrayRef, NveMapRef, NvePropsRef, NveValueRef};
