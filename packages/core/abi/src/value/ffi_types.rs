use core::mem::{align_of, size_of};

use nativeview_abi_macros::{NvAbi, ReprEnum};

use crate::{DecodeError, NvBufferSlice};

use super::ffi_views::NvValueRef;

/// Validates raw FFI slice preconditions before calling `std::slice::from_raw_parts`:
/// - Non-null pointers must satisfy `ptr.is_aligned()` whenever `align_of::<T>() > 1`.
/// - `len == 0` with a null or aligned pointer safely returns `Some(&[])`.
/// - `len > 0` requires `!ptr.is_null()` and `len * size_of::<T>() <= isize::MAX as usize`
///   without overflow.
///
/// # Safety
/// When `len > 0` and structural preconditions hold, caller must guarantee `ptr` points to `len`
/// valid, initialized, immutable `T` values for lifetime `'a`.
#[inline]
pub(crate) unsafe fn guarded_slice<'a, T>(ptr: *const T, len: usize) -> Option<&'a [T]> {
    if !ptr.is_null() && align_of::<T>() > 1 && !ptr.is_aligned() {
        return None;
    }
    if len == 0 {
        return Some(&[]);
    }
    if ptr.is_null() {
        return None;
    }
    let byte_len = len.checked_mul(size_of::<T>())?;
    if byte_len > isize::MAX as usize {
        return None;
    }
    // SAFETY: Non-null, alignment, and `isize::MAX` byte-length checks succeeded above;
    // caller guarantees `ptr` points to `len` valid initialized `T` elements for `'a`.
    Some(unsafe { std::slice::from_raw_parts(ptr, len) })
}

/// Borrowed UTF-8 string slice matching `NvStrSlice` in `nv_abi.generated.h`.
#[repr(C)]
#[derive(Debug, Clone, Copy, NvAbi)]
#[nativeview_abi(size_64 = 16)]
pub struct NvStrSlice {
    pub ptr: *const u8,
    pub len: usize,
}

impl NvStrSlice {
    pub const EMPTY: Self = Self {
        ptr: std::ptr::null(),
        len: 0,
    };

    #[inline]
    pub const fn from_str(s: &str) -> Self {
        Self {
            ptr: s.as_ptr(),
            len: s.len(),
        }
    }

    /// Validated raw-slice view returning `None` on null pointer with `len > 0` or `len > isize::MAX`.
    ///
    /// # Safety
    /// Caller must ensure `ptr` is valid for `len` bytes for the returned lifetime when `len > 0`.
    #[inline]
    pub unsafe fn try_as_bytes<'a>(self) -> Option<&'a [u8]> {
        // SAFETY: Caller guarantees `self.ptr` is valid for `self.len` bytes for `'a`.
        unsafe { guarded_slice(self.ptr, self.len) }
    }

    /// # Safety
    /// Caller must ensure `ptr` is valid for `len` bytes for the returned lifetime.
    #[inline]
    pub unsafe fn as_bytes<'a>(self) -> &'a [u8] {
        // SAFETY: Caller guarantees `self.ptr` is valid for `self.len` bytes for `'a`.
        unsafe { self.try_as_bytes() }.unwrap_or(&[])
    }

    /// # Safety
    /// Caller must ensure `ptr` is valid for `len` bytes for the returned lifetime.
    #[inline]
    pub unsafe fn as_str<'a>(self) -> Result<&'a str, DecodeError> {
        // SAFETY: Caller guarantees `self.ptr` is valid for `self.len` bytes for `'a`.
        let bytes = unsafe { self.try_as_bytes() }.ok_or(DecodeError::Truncated)?;
        std::str::from_utf8(bytes).map_err(|_| DecodeError::InvalidUtf8)
    }
}

/// Discriminant tags shared between `NvValue::tag` and the binary `NvBinValue` wire format.
#[repr(u32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, NvAbi, ReprEnum)]
#[nativeview_abi(c_prefix = "NV_VAL_")]
pub enum NvValueTag {
    Null = 0,
    Bool = 1,
    I64 = 2,
    F64 = 3,
    Str = 4,
    Bytes = 5,
    Array = 6,
    Map = 7,
}

/// Contiguous slice of `NvValue` items.
#[repr(C)]
#[derive(Debug, Clone, Copy, NvAbi)]
#[nativeview_abi(size_64 = 16)]
pub struct NvValueArray {
    pub ptr: *const NvValue,
    pub len: usize,
}

/// Contiguous slice of `NvMapEntry` key/value pairs.
#[repr(C)]
#[derive(Debug, Clone, Copy, NvAbi)]
#[nativeview_abi(size_64 = 16)]
pub struct NvValueMap {
    pub ptr: *const NvMapEntry,
    pub len: usize,
}

/// Untagged union payload inside `NvValue`.
#[repr(C)]
#[derive(Clone, Copy, NvAbi)]
#[nativeview_abi(size_64 = 16)]
pub union NvValueData {
    pub bool_val: u8,
    pub i64_val: i64,
    pub f64_val: f64,
    pub str_val: NvStrSlice,
    pub bytes_val: NvBufferSlice,
    pub array_val: NvValueArray,
    pub map_val: NvValueMap,
}

/// Tagged union value matching `struct NvValue` in `nv_abi.generated.h` (24 bytes, align 8 on 64-bit).
#[repr(C)]
#[derive(Clone, Copy, NvAbi)]
#[nativeview_abi(size_64 = 24)]
pub struct NvValue {
    /// `NvValueTag` discriminant.
    pub tag: u32,
    pub data: NvValueData,
}

impl NvValue {
    #[inline]
    pub const fn null() -> Self {
        Self {
            tag: NvValueTag::Null as u32,
            data: NvValueData { i64_val: 0 },
        }
    }

    #[inline]
    pub const fn bool(v: bool) -> Self {
        Self {
            tag: NvValueTag::Bool as u32,
            data: NvValueData {
                bool_val: if v { 1 } else { 0 },
            },
        }
    }

    #[inline]
    pub const fn i64(v: i64) -> Self {
        Self {
            tag: NvValueTag::I64 as u32,
            data: NvValueData { i64_val: v },
        }
    }

    #[inline]
    pub const fn f64(v: f64) -> Self {
        Self {
            tag: NvValueTag::F64 as u32,
            data: NvValueData { f64_val: v },
        }
    }

    #[inline]
    pub const fn str(s: NvStrSlice) -> Self {
        Self {
            tag: NvValueTag::Str as u32,
            data: NvValueData { str_val: s },
        }
    }

    #[inline]
    pub const fn from_str(s: &str) -> Self {
        Self::str(NvStrSlice::from_str(s))
    }

    #[inline]
    pub const fn bytes(b: NvBufferSlice) -> Self {
        Self {
            tag: NvValueTag::Bytes as u32,
            data: NvValueData { bytes_val: b },
        }
    }

    #[inline]
    pub const fn from_bytes(b: &[u8]) -> Self {
        Self::bytes(NvBufferSlice {
            ptr: b.as_ptr(),
            len: b.len(),
        })
    }

    #[inline]
    pub const fn array(elems: &[NvValue]) -> Self {
        Self {
            tag: NvValueTag::Array as u32,
            data: NvValueData {
                array_val: NvValueArray {
                    ptr: elems.as_ptr(),
                    len: elems.len(),
                },
            },
        }
    }

    #[inline]
    pub const fn map(entries: &[NvMapEntry]) -> Self {
        Self {
            tag: NvValueTag::Map as u32,
            data: NvValueData {
                map_val: NvValueMap {
                    ptr: entries.as_ptr(),
                    len: entries.len(),
                },
            },
        }
    }

    /// Borrow a zero-copy `NvValueRef<'a>` view over this FFI value.
    ///
    /// # Safety
    /// All nested pointers reachable from `self` (`str_val`, `bytes_val`, `array_val`, `map_val`)
    /// must remain valid and immutable for `'a`.
    #[inline]
    pub unsafe fn as_ref<'a>(&'a self) -> NvValueRef<'a> {
        // SAFETY: Caller guarantees all nested pointers reachable from `self` remain valid for `'a`.
        unsafe { NvValueRef::from_raw(self) }
    }
}

impl Default for NvValue {
    #[inline]
    fn default() -> Self {
        Self::null()
    }
}

/// Key/value entry matching `struct NvMapEntry` in `nv_abi.generated.h` (40 bytes, align 8 on 64-bit).
#[repr(C)]
#[derive(Clone, Copy, NvAbi)]
#[nativeview_abi(size_64 = 40)]
pub struct NvMapEntry {
    pub key: NvStrSlice,
    pub value: NvValue,
}

impl NvMapEntry {
    #[inline]
    pub const fn new(key: &str, value: NvValue) -> Self {
        Self {
            key: NvStrSlice::from_str(key),
            value,
        }
    }
}

