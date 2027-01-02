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

/// The UTF-8 text a C caller passes as pointer and length (`""` for length 0), or `None` for null,
/// oversized or invalid input.
///
/// # Safety
/// A non-null `ptr` must be readable for `len` bytes that stay unchanged for `'a`.
#[inline]
pub unsafe fn utf8_from_raw<'a>(ptr: *const u8, len: usize) -> Option<&'a str> {
    // SAFETY: the caller's contract is that of `guarded_slice`.
    core::str::from_utf8(unsafe { guarded_slice(ptr, len) }?).ok()
}

/// Borrowed UTF-8 string slice matching `NvStrSlice` in `nv_abi.generated.h`.
#[repr(C)]
#[derive(Debug, Clone, Copy, NvAbi)]
#[nativeview_abi(size_64 = 16)]
pub struct NvStrSlice {
    /// Pointer to UTF-8 bytes (null when `len == 0`).
    pub ptr: *const u8,
    /// Byte length of the UTF-8 string.
    pub len: usize,
}

impl NvStrSlice {
    /// Empty string slice (`ptr = null`, `len = 0`).
    pub const EMPTY: Self = Self {
        ptr: std::ptr::null(),
        len: 0,
    };

    /// Borrows a Rust `&str` as an [`NvStrSlice`].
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

    /// Returns the underlying bytes, falling back to an empty slice if the pointer/length is invalid.
    ///
    /// # Safety
    /// Caller must ensure `ptr` is valid for `len` bytes for the returned lifetime.
    #[inline]
    pub unsafe fn as_bytes<'a>(self) -> &'a [u8] {
        // SAFETY: Caller guarantees `self.ptr` is valid for `self.len` bytes for `'a`.
        unsafe { self.try_as_bytes() }.unwrap_or(&[])
    }

    /// Validates pointer bounds and UTF-8 encoding, returning a borrowed `&str`.
    ///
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
    /// Null / absent value (`0`).
    Null = 0,
    /// Boolean value (`1`).
    Bool = 1,
    /// Signed 64-bit integer (`2`).
    I64 = 2,
    /// 64-bit IEEE 754 floating-point number (`3`).
    F64 = 3,
    /// UTF-8 string (`4`).
    Str = 4,
    /// Arbitrary binary byte slice (`5`).
    Bytes = 5,
    /// Ordered sequence of nested [`NvValue`] elements (`6`).
    Array = 6,
    /// Ordered sequence of UTF-8 key / [`NvValue`] pairs (`7`).
    Map = 7,
}

/// Contiguous slice of `NvValue` items.
#[repr(C)]
#[derive(Debug, Clone, Copy, NvAbi)]
#[nativeview_abi(size_64 = 16)]
pub struct NvValueArray {
    /// Pointer to the first [`NvValue`] element (null when `len == 0`).
    pub ptr: *const NvValue,
    /// Number of elements in the array.
    pub len: usize,
}

/// Contiguous slice of `NvMapEntry` key/value pairs.
#[repr(C)]
#[derive(Debug, Clone, Copy, NvAbi)]
#[nativeview_abi(size_64 = 16)]
pub struct NvValueMap {
    /// Pointer to the first [`NvMapEntry`] (null when `len == 0`).
    pub ptr: *const NvMapEntry,
    /// Number of key/value entries in the map.
    pub len: usize,
}

/// Untagged union payload inside `NvValue`.
#[repr(C)]
#[derive(Clone, Copy, NvAbi)]
#[nativeview_abi(size_64 = 16)]
pub union NvValueData {
    /// Active when `tag == NvValueTag::Bool` (`0` = false, non-zero = true).
    pub bool_val: u8,
    /// Active when `tag == NvValueTag::I64`.
    pub i64_val: i64,
    /// Active when `tag == NvValueTag::F64`.
    pub f64_val: f64,
    /// Active when `tag == NvValueTag::Str`.
    pub str_val: NvStrSlice,
    /// Active when `tag == NvValueTag::Bytes`.
    pub bytes_val: NvBufferSlice,
    /// Active when `tag == NvValueTag::Array`.
    pub array_val: NvValueArray,
    /// Active when `tag == NvValueTag::Map`.
    pub map_val: NvValueMap,
}

/// Tagged union value matching `struct NvValue` in `nv_abi.generated.h` (24 bytes, align 8 on 64-bit).
#[repr(C)]
#[derive(Clone, Copy, NvAbi)]
#[nativeview_abi(size_64 = 24)]
pub struct NvValue {
    /// `NvValueTag` discriminant.
    pub tag: u32,
    /// Union payload selected by `tag`.
    pub data: NvValueData,
}

impl NvValue {
    /// Creates an [`NvValueTag::Null`] value.
    #[inline]
    pub const fn null() -> Self {
        Self {
            tag: NvValueTag::Null as u32,
            data: NvValueData { i64_val: 0 },
        }
    }

    /// Creates an [`NvValueTag::Bool`] value.
    #[inline]
    pub const fn bool(v: bool) -> Self {
        Self {
            tag: NvValueTag::Bool as u32,
            data: NvValueData {
                bool_val: if v { 1 } else { 0 },
            },
        }
    }

    /// Creates an [`NvValueTag::I64`] value.
    #[inline]
    pub const fn i64(v: i64) -> Self {
        Self {
            tag: NvValueTag::I64 as u32,
            data: NvValueData { i64_val: v },
        }
    }

    /// Creates an [`NvValueTag::F64`] value.
    #[inline]
    pub const fn f64(v: f64) -> Self {
        Self {
            tag: NvValueTag::F64 as u32,
            data: NvValueData { f64_val: v },
        }
    }

    /// Creates an [`NvValueTag::Str`] value from an [`NvStrSlice`].
    #[inline]
    pub const fn str(s: NvStrSlice) -> Self {
        Self {
            tag: NvValueTag::Str as u32,
            data: NvValueData { str_val: s },
        }
    }

    /// Creates an [`NvValueTag::Str`] value borrowing a Rust `&str`.
    #[inline]
    pub const fn from_str(s: &str) -> Self {
        Self::str(NvStrSlice::from_str(s))
    }

    /// Creates an [`NvValueTag::Bytes`] value from an [`NvBufferSlice`].
    #[inline]
    pub const fn bytes(b: NvBufferSlice) -> Self {
        Self {
            tag: NvValueTag::Bytes as u32,
            data: NvValueData { bytes_val: b },
        }
    }

    /// Creates an [`NvValueTag::Bytes`] value borrowing a byte slice.
    #[inline]
    pub const fn from_bytes(b: &[u8]) -> Self {
        Self::bytes(NvBufferSlice {
            ptr: b.as_ptr(),
            len: b.len(),
        })
    }

    /// Creates an [`NvValueTag::Array`] value borrowing a slice of [`NvValue`]s.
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

    /// Creates an [`NvValueTag::Map`] value borrowing a slice of [`NvMapEntry`] pairs.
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
    /// UTF-8 map entry key slice.
    pub key: NvStrSlice,
    /// Associated [`NvValue`] payload.
    pub value: NvValue,
}

impl NvMapEntry {
    /// Creates a map entry borrowing `key` with the given `value`.
    #[inline]
    pub const fn new(key: &str, value: NvValue) -> Self {
        Self {
            key: NvStrSlice::from_str(key),
            value,
        }
    }
}

