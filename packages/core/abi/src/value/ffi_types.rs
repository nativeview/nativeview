use core::mem::{align_of, size_of};

use nve_abi_macros::{NveAbi, ReprEnum};

use crate::{DecodeError, NveBufferSlice};

use super::ffi_views::NveValueRef;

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

/// Borrowed UTF-8 string slice matching `NveStrSlice` in `nve_abi.generated.h`.
#[repr(C)]
#[derive(Debug, Clone, Copy, NveAbi)]
#[nve_abi(size_64 = 16)]
pub struct NveStrSlice {
    pub ptr: *const u8,
    pub len: usize,
}

impl NveStrSlice {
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

/// Discriminant tags shared between `NveValue::tag` and the binary `NveBinValue` wire format.
#[repr(u32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, NveAbi, ReprEnum)]
#[nve_abi(c_prefix = "NVE_VAL_")]
pub enum NveValueTag {
    Null = 0,
    Bool = 1,
    I64 = 2,
    F64 = 3,
    Str = 4,
    Bytes = 5,
    Array = 6,
    Map = 7,
}

/// Contiguous slice of `NveValue` items.
#[repr(C)]
#[derive(Debug, Clone, Copy, NveAbi)]
#[nve_abi(size_64 = 16)]
pub struct NveValueArray {
    pub ptr: *const NveValue,
    pub len: usize,
}

/// Contiguous slice of `NveMapEntry` key/value pairs.
#[repr(C)]
#[derive(Debug, Clone, Copy, NveAbi)]
#[nve_abi(size_64 = 16)]
pub struct NveValueMap {
    pub ptr: *const NveMapEntry,
    pub len: usize,
}

/// Untagged union payload inside `NveValue`.
#[repr(C)]
#[derive(Clone, Copy, NveAbi)]
#[nve_abi(size_64 = 16)]
pub union NveValueData {
    pub bool_val: u8,
    pub i64_val: i64,
    pub f64_val: f64,
    pub str_val: NveStrSlice,
    pub bytes_val: NveBufferSlice,
    pub array_val: NveValueArray,
    pub map_val: NveValueMap,
}

/// Tagged union value matching `struct NveValue` in `nve_abi.generated.h` (24 bytes, align 8 on 64-bit).
#[repr(C)]
#[derive(Clone, Copy, NveAbi)]
#[nve_abi(size_64 = 24)]
pub struct NveValue {
    /// `NveValueTag` discriminant.
    pub tag: u32,
    pub data: NveValueData,
}

impl NveValue {
    #[inline]
    pub const fn null() -> Self {
        Self {
            tag: NveValueTag::Null as u32,
            data: NveValueData { i64_val: 0 },
        }
    }

    #[inline]
    pub const fn bool(v: bool) -> Self {
        Self {
            tag: NveValueTag::Bool as u32,
            data: NveValueData {
                bool_val: if v { 1 } else { 0 },
            },
        }
    }

    #[inline]
    pub const fn i64(v: i64) -> Self {
        Self {
            tag: NveValueTag::I64 as u32,
            data: NveValueData { i64_val: v },
        }
    }

    #[inline]
    pub const fn f64(v: f64) -> Self {
        Self {
            tag: NveValueTag::F64 as u32,
            data: NveValueData { f64_val: v },
        }
    }

    #[inline]
    pub const fn str(s: NveStrSlice) -> Self {
        Self {
            tag: NveValueTag::Str as u32,
            data: NveValueData { str_val: s },
        }
    }

    #[inline]
    pub const fn from_str(s: &str) -> Self {
        Self::str(NveStrSlice::from_str(s))
    }

    #[inline]
    pub const fn bytes(b: NveBufferSlice) -> Self {
        Self {
            tag: NveValueTag::Bytes as u32,
            data: NveValueData { bytes_val: b },
        }
    }

    #[inline]
    pub const fn from_bytes(b: &[u8]) -> Self {
        Self::bytes(NveBufferSlice {
            ptr: b.as_ptr(),
            len: b.len(),
        })
    }

    #[inline]
    pub const fn array(elems: &[NveValue]) -> Self {
        Self {
            tag: NveValueTag::Array as u32,
            data: NveValueData {
                array_val: NveValueArray {
                    ptr: elems.as_ptr(),
                    len: elems.len(),
                },
            },
        }
    }

    #[inline]
    pub const fn map(entries: &[NveMapEntry]) -> Self {
        Self {
            tag: NveValueTag::Map as u32,
            data: NveValueData {
                map_val: NveValueMap {
                    ptr: entries.as_ptr(),
                    len: entries.len(),
                },
            },
        }
    }

    /// Borrow a zero-copy `NveValueRef<'a>` view over this FFI value.
    ///
    /// # Safety
    /// All nested pointers reachable from `self` (`str_val`, `bytes_val`, `array_val`, `map_val`)
    /// must remain valid and immutable for `'a`.
    #[inline]
    pub unsafe fn as_ref<'a>(&'a self) -> NveValueRef<'a> {
        // SAFETY: Caller guarantees all nested pointers reachable from `self` remain valid for `'a`.
        unsafe { NveValueRef::from_raw(self) }
    }
}

impl Default for NveValue {
    #[inline]
    fn default() -> Self {
        Self::null()
    }
}

/// Key/value entry matching `struct NveMapEntry` in `nve_abi.generated.h` (40 bytes, align 8 on 64-bit).
#[repr(C)]
#[derive(Clone, Copy, NveAbi)]
#[nve_abi(size_64 = 40)]
pub struct NveMapEntry {
    pub key: NveStrSlice,
    pub value: NveValue,
}

impl NveMapEntry {
    #[inline]
    pub const fn new(key: &str, value: NveValue) -> Self {
        Self {
            key: NveStrSlice::from_str(key),
            value,
        }
    }
}

