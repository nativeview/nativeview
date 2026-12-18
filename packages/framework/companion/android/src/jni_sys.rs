//! Minimal zero-dependency JNI 1.6 C-ABI definitions and UTF-16 <-> UTF-8 conversion helpers.
//!
//! The vtable layout is derived from the standard JDK / Android NDK `JNINativeInterface_` slot
//! indices in [`slot`].

use core::ffi::c_void;
use core::mem::size_of;

/// Opaque JNI `jobject` pointer.
pub type JObject = *mut c_void;
/// Opaque JNI `jclass` pointer.
pub type JClass = JObject;
/// Opaque JNI `jstring` pointer.
pub type JString = JObject;
/// Opaque JNI `jarray` pointer.
pub type JArray = JObject;
/// Opaque JNI `jbyteArray` pointer.
pub type JByteArray = JArray;

/// JNI `jboolean` (`0` = false, `1` = true).
pub type JBoolean = u8;
/// JNI `jbyte` (signed 8-bit integer).
pub type JByte = i8;
/// JNI `jchar` (UTF-16 code unit).
pub type JChar = u16;
/// JNI `jint` (signed 32-bit integer).
pub type JInt = i32;
/// JNI `jlong` (signed 64-bit integer).
pub type JLong = i64;
/// JNI `jsize` (signed 32-bit length).
pub type JSize = i32;

/// JNI `JNI_FALSE`.
pub const JNI_FALSE: JBoolean = 0;
/// JNI `JNI_TRUE`.
pub const JNI_TRUE: JBoolean = 1;

/// JNI `JNIEnv*` pointer (points to a pointer to [`JniNativeInterface`]).
pub type JniEnvPtr = *mut *const JniNativeInterface;

/// Error returned when a JNI helper call fails (null `JNIEnv`, missing vtable slot, or pending
/// Java exception).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JniCallError;

type FnExceptionClear = unsafe extern "system" fn(env: JniEnvPtr);
type FnNewString =
    unsafe extern "system" fn(env: JniEnvPtr, unicode: *const JChar, len: JSize) -> JString;
type FnGetStringLength = unsafe extern "system" fn(env: JniEnvPtr, s: JString) -> JSize;
type FnGetArrayLength = unsafe extern "system" fn(env: JniEnvPtr, arr: JArray) -> JSize;
type FnNewByteArray = unsafe extern "system" fn(env: JniEnvPtr, len: JSize) -> JByteArray;
type FnGetByteArrayRegion = unsafe extern "system" fn(
    env: JniEnvPtr,
    arr: JByteArray,
    start: JSize,
    len: JSize,
    buf: *mut JByte,
);
type FnSetByteArrayRegion = unsafe extern "system" fn(
    env: JniEnvPtr,
    arr: JByteArray,
    start: JSize,
    len: JSize,
    buf: *const JByte,
);
type FnGetStringRegion = unsafe extern "system" fn(
    env: JniEnvPtr,
    s: JString,
    start: JSize,
    len: JSize,
    buf: *mut JChar,
);
type FnExceptionCheck = unsafe extern "system" fn(env: JniEnvPtr) -> JBoolean;
type FnGetDirectBufferAddress =
    unsafe extern "system" fn(env: JniEnvPtr, buf: JObject) -> *mut c_void;
type FnGetDirectBufferCapacity = unsafe extern "system" fn(env: JniEnvPtr, buf: JObject) -> JLong;

/// `JNINativeInterface_` slot indices (JNI 1.6 specification order) of the functions this crate
/// calls. [`JniNativeInterface`] derives every padding run from these, so each field sits at
/// `slot * size_of::<*const c_void>()` by construction.
pub mod slot {
    /// `ExceptionClear`.
    pub const EXCEPTION_CLEAR: usize = 17;
    /// `NewString`.
    pub const NEW_STRING: usize = 163;
    /// `GetStringLength`.
    pub const GET_STRING_LENGTH: usize = 164;
    /// `GetArrayLength`.
    pub const GET_ARRAY_LENGTH: usize = 171;
    /// `NewByteArray`.
    pub const NEW_BYTE_ARRAY: usize = 176;
    /// `GetByteArrayRegion`.
    pub const GET_BYTE_ARRAY_REGION: usize = 200;
    /// `SetByteArrayRegion`.
    pub const SET_BYTE_ARRAY_REGION: usize = 208;
    /// `GetStringRegion`.
    pub const GET_STRING_REGION: usize = 220;
    /// `ExceptionCheck`.
    pub const EXCEPTION_CHECK: usize = 228;
    /// `GetDirectBufferAddress`.
    pub const GET_DIRECT_BUFFER_ADDRESS: usize = 230;
    /// `GetDirectBufferCapacity` (the last slot this crate reads).
    pub const GET_DIRECT_BUFFER_CAPACITY: usize = 231;
}

/// Opaque padding covering the unused slots strictly between `prev` and `next`.
const fn gap(prev: usize, next: usize) -> usize {
    next - prev - 1
}

/// Prefix of the JNI 1.6 `JNINativeInterface_` function pointer table up through
/// [`slot::EXCEPTION_CHECK`]. Unused slots are opaque `*const c_void` padding sized from [`slot`].
#[repr(C)]
pub struct JniNativeInterface {
    /// Slots before [`slot::EXCEPTION_CLEAR`] (`reserved0..3` through `ExceptionDescribe`).
    pub _pad0: [*const c_void; slot::EXCEPTION_CLEAR],
    /// [`slot::EXCEPTION_CLEAR`]: `ExceptionClear`.
    pub exception_clear: Option<FnExceptionClear>,
    /// Unused slots.
    pub _pad1: [*const c_void; gap(slot::EXCEPTION_CLEAR, slot::NEW_STRING)],
    /// [`slot::NEW_STRING`]: `NewString`.
    pub new_string: Option<FnNewString>,
    /// [`slot::GET_STRING_LENGTH`]: `GetStringLength` (directly follows `NewString`).
    pub get_string_length: Option<FnGetStringLength>,
    /// Unused slots.
    pub _pad2: [*const c_void; gap(slot::GET_STRING_LENGTH, slot::GET_ARRAY_LENGTH)],
    /// [`slot::GET_ARRAY_LENGTH`]: `GetArrayLength`.
    pub get_array_length: Option<FnGetArrayLength>,
    /// Unused slots.
    pub _pad3: [*const c_void; gap(slot::GET_ARRAY_LENGTH, slot::NEW_BYTE_ARRAY)],
    /// [`slot::NEW_BYTE_ARRAY`]: `NewByteArray`.
    pub new_byte_array: Option<FnNewByteArray>,
    /// Unused slots.
    pub _pad4: [*const c_void; gap(slot::NEW_BYTE_ARRAY, slot::GET_BYTE_ARRAY_REGION)],
    /// [`slot::GET_BYTE_ARRAY_REGION`]: `GetByteArrayRegion`.
    pub get_byte_array_region: Option<FnGetByteArrayRegion>,
    /// Unused slots.
    pub _pad5: [*const c_void; gap(slot::GET_BYTE_ARRAY_REGION, slot::SET_BYTE_ARRAY_REGION)],
    /// [`slot::SET_BYTE_ARRAY_REGION`]: `SetByteArrayRegion`.
    pub set_byte_array_region: Option<FnSetByteArrayRegion>,
    /// Unused slots.
    pub _pad6: [*const c_void; gap(slot::SET_BYTE_ARRAY_REGION, slot::GET_STRING_REGION)],
    /// [`slot::GET_STRING_REGION`]: `GetStringRegion`.
    pub get_string_region: Option<FnGetStringRegion>,
    /// Unused slots.
    pub _pad7: [*const c_void; gap(slot::GET_STRING_REGION, slot::EXCEPTION_CHECK)],
    /// [`slot::EXCEPTION_CHECK`]: `ExceptionCheck`.
    pub exception_check: Option<FnExceptionCheck>,
    /// Unused slot (`NewDirectByteBuffer`, slot 229).
    pub _pad8: [*const c_void; gap(slot::EXCEPTION_CHECK, slot::GET_DIRECT_BUFFER_ADDRESS)],
    /// [`slot::GET_DIRECT_BUFFER_ADDRESS`]: `GetDirectBufferAddress`.
    pub get_direct_buffer_address: Option<FnGetDirectBufferAddress>,
    /// [`slot::GET_DIRECT_BUFFER_CAPACITY`]: `GetDirectBufferCapacity`.
    pub get_direct_buffer_capacity: Option<FnGetDirectBufferCapacity>,
}

impl JniNativeInterface {
    /// A table with every slot null (fill the used ones with struct-update syntax).
    pub const EMPTY: Self = Self {
        _pad0: [core::ptr::null(); slot::EXCEPTION_CLEAR],
        exception_clear: None,
        _pad1: [core::ptr::null(); gap(slot::EXCEPTION_CLEAR, slot::NEW_STRING)],
        new_string: None,
        get_string_length: None,
        _pad2: [core::ptr::null(); gap(slot::GET_STRING_LENGTH, slot::GET_ARRAY_LENGTH)],
        get_array_length: None,
        _pad3: [core::ptr::null(); gap(slot::GET_ARRAY_LENGTH, slot::NEW_BYTE_ARRAY)],
        new_byte_array: None,
        _pad4: [core::ptr::null(); gap(slot::NEW_BYTE_ARRAY, slot::GET_BYTE_ARRAY_REGION)],
        get_byte_array_region: None,
        _pad5: [core::ptr::null(); gap(slot::GET_BYTE_ARRAY_REGION, slot::SET_BYTE_ARRAY_REGION)],
        set_byte_array_region: None,
        _pad6: [core::ptr::null(); gap(slot::SET_BYTE_ARRAY_REGION, slot::GET_STRING_REGION)],
        get_string_region: None,
        _pad7: [core::ptr::null(); gap(slot::GET_STRING_REGION, slot::EXCEPTION_CHECK)],
        exception_check: None,
        _pad8: [core::ptr::null(); gap(slot::EXCEPTION_CHECK, slot::GET_DIRECT_BUFFER_ADDRESS)],
        get_direct_buffer_address: None,
        get_direct_buffer_capacity: None,
    };
}

// `NewString`/`GetStringLength` and `GetDirectBufferAddress`/`GetDirectBufferCapacity` are
// adjacent slots, and the table ends at `GetDirectBufferCapacity`.
const _: () = {
    assert!(slot::GET_STRING_LENGTH == slot::NEW_STRING + 1);
    assert!(slot::GET_DIRECT_BUFFER_CAPACITY == slot::GET_DIRECT_BUFFER_ADDRESS + 1);
    assert!(
        size_of::<JniNativeInterface>()
            == (slot::GET_DIRECT_BUFFER_CAPACITY + 1) * size_of::<*const c_void>()
    );
};

#[inline]
unsafe fn vtable<'a>(env: JniEnvPtr) -> Option<&'a JniNativeInterface> {
    if env.is_null() {
        return None;
    }
    // SAFETY: Caller passes a valid `JNIEnv*` whose first word points to `JNINativeInterface_`.
    let table = unsafe { *env };
    if table.is_null() {
        return None;
    }
    // SAFETY: `table` points to the JVM's immutable `JNINativeInterface_` table.
    Some(unsafe { &*table })
}

/// Returns `true` (and clears the pending exception) if `env` currently has a Java exception.
///
/// # Safety
/// `env` must be null or a valid `JNIEnv*` for the calling thread.
pub unsafe fn clear_exception(env: JniEnvPtr) -> bool {
    // SAFETY: `vtable` validates non-null `env` and table pointer.
    let Some(vt) = (unsafe { vtable(env) }) else {
        return false;
    };
    let Some(check) = vt.exception_check else {
        return false;
    };
    // SAFETY: `check` is JNI slot 228 (`ExceptionCheck`).
    if unsafe { check(env) } == JNI_FALSE {
        return false;
    }
    if let Some(clear) = vt.exception_clear {
        // SAFETY: `clear` is JNI slot 17 (`ExceptionClear`).
        unsafe { clear(env) };
    }
    true
}

/// Decodes a Java UTF-16 `jstring` into a valid Rust UTF-8 [`String`], replacing lone surrogates
/// with `U+FFFD` (never using JNI Modified UTF-8). Returns `Ok(None)` when `jstr` is null.
///
/// # Safety
/// `env` must be a valid `JNIEnv*` and `jstr` null or a valid `jstring` reference.
pub unsafe fn read_jstring(env: JniEnvPtr, jstr: JString) -> Result<Option<String>, JniCallError> {
    if jstr.is_null() {
        return Ok(None);
    }
    // SAFETY: Caller passes a valid `JNIEnv*`.
    let Some(vt) = (unsafe { vtable(env) }) else {
        return Err(JniCallError);
    };
    let (Some(get_len), Some(get_region)) = (vt.get_string_length, vt.get_string_region) else {
        return Err(JniCallError);
    };
    // SAFETY: `jstr` is non-null and valid in `env`.
    let len = unsafe { get_len(env, jstr) };
    // SAFETY: `env` is valid for checking pending JNI exceptions.
    if unsafe { clear_exception(env) } || len < 0 {
        return Err(JniCallError);
    }
    if len == 0 {
        return Ok(Some(String::new()));
    }
    let mut utf16 = vec![0u16; len as usize];
    // SAFETY: `utf16` has capacity `len` code units; `0..len` is within `jstr`.
    unsafe { get_region(env, jstr, 0, len, utf16.as_mut_ptr()) };
    // SAFETY: Check and clear any JNI exception thrown by `GetStringRegion`.
    if unsafe { clear_exception(env) } {
        return Err(JniCallError);
    }
    Ok(Some(decode_utf16_lossy(&utf16)))
}

/// Encodes a Rust UTF-8 string into a new Java UTF-16 `jstring` (`NewString`), avoiding Modified
/// UTF-8 hazards for astral codepoints and embedded NULs.
///
/// # Safety
/// `env` must be a valid `JNIEnv*` for the calling thread.
pub unsafe fn new_jstring(env: JniEnvPtr, s: &str) -> JString {
    // SAFETY: `vtable` validates non-null `env` and table pointer.
    let Some(vt) = (unsafe { vtable(env) }) else {
        return core::ptr::null_mut();
    };
    let Some(new_str) = vt.new_string else {
        return core::ptr::null_mut();
    };
    let utf16: Vec<u16> = s.encode_utf16().collect();
    let Ok(len) = JSize::try_from(utf16.len()) else {
        return core::ptr::null_mut();
    };
    // SAFETY: `utf16.as_ptr()` is readable for `len` `jchar` elements (even when `len == 0`).
    let out = unsafe { new_str(env, utf16.as_ptr(), len) };
    if out.is_null() {
        // SAFETY: Clear any OOM exception before returning null across JNI.
        let _ = unsafe { clear_exception(env) };
    }
    out
}

/// Copies a Java `jbyteArray` into a `Vec<u8>`. Returns `Ok(None)` when `arr` is null.
///
/// # Safety
/// `env` must be a valid `JNIEnv*` and `arr` null or a valid `jbyteArray` reference.
pub unsafe fn read_jbyte_array(
    env: JniEnvPtr,
    arr: JByteArray,
) -> Result<Option<Vec<u8>>, JniCallError> {
    if arr.is_null() {
        return Ok(None);
    }
    // SAFETY: `vtable` validates non-null `env` and table pointer.
    let Some(vt) = (unsafe { vtable(env) }) else {
        return Err(JniCallError);
    };
    let (Some(get_len), Some(get_region)) = (vt.get_array_length, vt.get_byte_array_region) else {
        return Err(JniCallError);
    };
    // SAFETY: `arr` is a valid non-null `jbyteArray`.
    let len = unsafe { get_len(env, arr) };
    // SAFETY: Check and clear any pending exception.
    if unsafe { clear_exception(env) } || len < 0 {
        return Err(JniCallError);
    }
    if len == 0 {
        return Ok(Some(Vec::new()));
    }
    let mut out = vec![0u8; len as usize];
    // SAFETY: `out` has `len` writable bytes; `JByte` and `u8` share layout and alignment 1.
    unsafe { get_region(env, arr, 0, len, out.as_mut_ptr().cast::<JByte>()) };
    // SAFETY: Check and clear any pending exception from `GetByteArrayRegion`.
    if unsafe { clear_exception(env) } {
        return Err(JniCallError);
    }
    Ok(Some(out))
}

/// Allocates a new Java `jbyteArray` containing `bytes`.
///
/// # Safety
/// `env` must be a valid `JNIEnv*` for the calling thread.
pub unsafe fn new_jbyte_array(env: JniEnvPtr, bytes: &[u8]) -> JByteArray {
    // SAFETY: `vtable` validates non-null `env` and table pointer.
    let Some(vt) = (unsafe { vtable(env) }) else {
        return core::ptr::null_mut();
    };
    let (Some(new_arr), Some(set_region)) = (vt.new_byte_array, vt.set_byte_array_region) else {
        return core::ptr::null_mut();
    };
    let Ok(len) = JSize::try_from(bytes.len()) else {
        return core::ptr::null_mut();
    };
    // SAFETY: `len >= 0` validated via `JSize::try_from`.
    let arr = unsafe { new_arr(env, len) };
    // SAFETY: Check and clear OOM exceptions before writing.
    if arr.is_null() || unsafe { clear_exception(env) } {
        return core::ptr::null_mut();
    }
    if len > 0 {
        // SAFETY: `arr` has length `len` and `bytes` is readable for `len` bytes.
        unsafe { set_region(env, arr, 0, len, bytes.as_ptr().cast::<JByte>()) };
        // SAFETY: Clear any exception and return null on failure.
        if unsafe { clear_exception(env) } {
            return core::ptr::null_mut();
        }
    }
    arr
}

/// Returns `(ptr, capacity)` for a Java `java.nio.DirectByteBuffer` with zero allocation and zero
/// copy. Returns `Err(JniCallError)` when `buf` is null, non-direct, or a JNI call fails.
///
/// # Safety
/// `env` must be a valid `JNIEnv*` and `buf` null or a valid `jobject` reference.
pub unsafe fn direct_buffer_parts(
    env: JniEnvPtr,
    buf: JObject,
) -> Result<(*mut u8, usize), JniCallError> {
    if buf.is_null() {
        return Err(JniCallError);
    }
    // SAFETY: `vtable` validates non-null `env` and table pointer.
    let Some(vt) = (unsafe { vtable(env) }) else {
        return Err(JniCallError);
    };
    let (Some(get_addr), Some(get_cap)) =
        (vt.get_direct_buffer_address, vt.get_direct_buffer_capacity)
    else {
        return Err(JniCallError);
    };
    // SAFETY: `buf` is a non-null `jobject` valid in `env`.
    let cap = unsafe { get_cap(env, buf) };
    // SAFETY: Check and clear any pending exception.
    if unsafe { clear_exception(env) } || cap < 0 {
        return Err(JniCallError);
    }
    // SAFETY: `buf` is a non-null `jobject` valid in `env`.
    let addr = unsafe { get_addr(env, buf) };
    // SAFETY: Check and clear any pending exception.
    if unsafe { clear_exception(env) } || addr.is_null() {
        return Err(JniCallError);
    }
    let Ok(cap_usize) = usize::try_from(cap) else {
        return Err(JniCallError);
    };
    Ok((addr.cast::<u8>(), cap_usize))
}

/// Converts a UTF-16 slice to a valid Rust UTF-8 [`String`], replacing unpaired surrogates with
/// `U+FFFD`.
#[must_use]
pub fn decode_utf16_lossy(units: &[u16]) -> String {
    char::decode_utf16(units.iter().copied())
        .map(|r| r.unwrap_or(char::REPLACEMENT_CHARACTER))
        .collect()
}
