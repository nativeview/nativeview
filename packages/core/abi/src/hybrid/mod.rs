//! Static runtime of generated Rust hybrid bindings.
//!
//! Holds the `NvBinValue` codec of every hybrid type ([`HybridCodec`]), [`NvHybridValue`],
//! [`NvHybridStatus`], raw-carrier decoding helpers, and Direct-FFI byte-sink re-exports.

mod args;
mod codec;
#[cfg(test)]
mod tests;
mod value;

use core::mem::{align_of, size_of};

use nativeview_abi_macros::ReprEnum;

pub use crate::sink;
pub use args::{decode_array, decode_bool};
pub use codec::{
    HybridCodec, HybridElem, HybridFields, HybridStruct, decode_bin_arg, decode_enum,
    decode_enum_repr, decode_struct_bin, decode_struct_value_ref, encode_struct, encode_to_vec,
};
pub use crate::sink::{
    into_async_bytes_done, invoke_async_bytes_done, invoke_bytes_sink, sink_bytes,
    try_with_bytes_sink, try_with_bytes_sink_once, with_bytes_sink, with_bytes_sink_once,
    AsyncBytesDoneGuard, BytesSinkError, NvAsyncBytesDone, NvBytesSink, SurfaceToken,
};
pub use value::NvHybridValue;

/// Hybrid ABI version constant.
pub const NV_HYBRID_ABI_VERSION: u32 = 1;

/// Status code shared across hybrid host runtimes (`#[repr(i32)]`).
#[repr(i32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, ReprEnum)]
pub enum NvHybridStatus {
    /// Call succeeded (`0`).
    Ok = 0,
    /// Application or host returned an error message (`1`).
    Err = 1,
    /// Caller supplied an invalid argument or malformed buffer (`2`).
    InvalidArg = 2,
    /// Binding schema hash did not match the loaded hybrid module (`3`).
    SchemaMismatch = 3,
    /// Target opaque hybrid object handle was null (`4`).
    NullHandle = 4,
}

impl NvHybridStatus {
    /// The variant name host runtimes spell (in their own case convention).
    pub const fn name(self) -> &'static str {
        match self {
            Self::Ok => "Ok",
            Self::Err => "Err",
            Self::InvalidArg => "InvalidArg",
            Self::SchemaMismatch => "SchemaMismatch",
            Self::NullHandle => "NullHandle",
        }
    }
}

const _: () = {
    assert!(size_of::<NvHybridStatus>() == 4);
    assert!(align_of::<NvHybridStatus>() == 4);
};
