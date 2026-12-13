//! Minimal pure-C FFI bindings to Apple's public `JavaScriptCore.framework` C API
//! (`JavaScriptCore/JavaScript.h`, available on iOS 15+, macOS 12+, tvOS 16+, visionOS 1+).

use core::ffi::{c_char, c_int, c_uint, c_void, CStr};
use std::ffi::CString;

#[repr(C)]
pub(crate) struct OpaqueJSContextGroup {
    _private: [u8; 0],
}

#[repr(C)]
pub(crate) struct OpaqueJSContext {
    _private: [u8; 0],
}

#[repr(C)]
pub(crate) struct OpaqueJSValue {
    _private: [u8; 0],
}

#[repr(C)]
pub(crate) struct OpaqueJSString {
    _private: [u8; 0],
}

#[repr(C)]
pub(crate) struct OpaqueJSClass {
    _private: [u8; 0],
}

pub(crate) type JSContextGroupRef = *const OpaqueJSContextGroup;
pub(crate) type JSContextRef = *const OpaqueJSContext;
pub(crate) type JSGlobalContextRef = *mut OpaqueJSContext;
pub(crate) type JSValueRef = *const OpaqueJSValue;
pub(crate) type JSObjectRef = *mut OpaqueJSValue;
pub(crate) type JSStringRef = *mut OpaqueJSString;
pub(crate) type JSClassRef = *mut OpaqueJSClass;

pub(crate) type JSPropertyAttributes = c_uint;
pub(crate) type JSClassAttributes = c_uint;

pub(crate) const K_JS_PROPERTY_ATTRIBUTE_NONE: JSPropertyAttributes = 0;

/// Public `JSTypedArrayType` enum matching `JavaScriptCore/JSValueRef.h`.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
pub(crate) enum JSTypedArrayType {
    Int8Array = 0,
    Int16Array = 1,
    Int32Array = 2,
    Uint8Array = 3,
    Uint8ClampedArray = 4,
    Uint16Array = 5,
    Uint32Array = 6,
    Float32Array = 7,
    Float64Array = 8,
    ArrayBuffer = 9,
    None = 10,
    BigInt64Array = 11,
    BigUint64Array = 12,
}

/// Public `JSObjectCallAsFunctionCallback` signature from `JavaScriptCore/JSObjectRef.h`.
pub(crate) type JSObjectCallAsFunctionCallback = unsafe extern "C" fn(
    ctx: JSContextRef,
    function: JSObjectRef,
    this_object: JSObjectRef,
    argument_count: usize,
    arguments: *const JSValueRef,
    exception: *mut JSValueRef,
) -> JSValueRef;

/// Public `JSClassDefinition` layout matching `JavaScriptCore/JSObjectRef.h`.
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct JSClassDefinition {
    pub(crate) version: c_int,
    pub(crate) attributes: JSClassAttributes,
    pub(crate) class_name: *const c_char,
    pub(crate) parent_class: JSClassRef,
    pub(crate) static_values: *const c_void,
    pub(crate) static_functions: *const c_void,
    pub(crate) initialize: *const c_void,
    pub(crate) finalize: *const c_void,
    pub(crate) has_property: *const c_void,
    pub(crate) get_property: *const c_void,
    pub(crate) set_property: *const c_void,
    pub(crate) delete_property: *const c_void,
    pub(crate) get_property_names: *const c_void,
    pub(crate) call_as_function: Option<JSObjectCallAsFunctionCallback>,
    pub(crate) call_as_constructor: *const c_void,
    pub(crate) has_instance: *const c_void,
    pub(crate) convert_to_type: *const c_void,
}

#[link(name = "JavaScriptCore", kind = "framework")]
#[allow(dead_code)]
unsafe extern "C" {
    pub(crate) static kJSClassDefinitionEmpty: JSClassDefinition;

    pub(crate) fn JSContextGroupCreate() -> JSContextGroupRef;
    pub(crate) fn JSContextGroupRelease(group: JSContextGroupRef);
    pub(crate) fn JSGlobalContextCreateInGroup(
        group: JSContextGroupRef,
        global_object_class: JSClassRef,
    ) -> JSGlobalContextRef;
    pub(crate) fn JSGlobalContextRelease(ctx: JSGlobalContextRef);
    pub(crate) fn JSContextGetGlobalObject(ctx: JSContextRef) -> JSObjectRef;

    pub(crate) fn JSStringCreateWithUTF8CString(string: *const c_char) -> JSStringRef;
    pub(crate) fn JSStringRelease(string: JSStringRef);
    pub(crate) fn JSStringGetMaximumUTF8CStringSize(string: JSStringRef) -> usize;
    pub(crate) fn JSStringGetUTF8CString(
        string: JSStringRef,
        buffer: *mut c_char,
        buffer_size: usize,
    ) -> usize;

    pub(crate) fn JSValueMakeUndefined(ctx: JSContextRef) -> JSValueRef;
    pub(crate) fn JSValueMakeNumber(ctx: JSContextRef, number: f64) -> JSValueRef;
    pub(crate) fn JSValueToNumber(
        ctx: JSContextRef,
        value: JSValueRef,
        exception: *mut JSValueRef,
    ) -> f64;
    pub(crate) fn JSValueToStringCopy(
        ctx: JSContextRef,
        value: JSValueRef,
        exception: *mut JSValueRef,
    ) -> JSStringRef;
    pub(crate) fn JSValueProtect(ctx: JSContextRef, value: JSValueRef);
    pub(crate) fn JSValueUnprotect(ctx: JSContextRef, value: JSValueRef);
    pub(crate) fn JSValueIsObject(ctx: JSContextRef, value: JSValueRef) -> bool;
    pub(crate) fn JSValueToObject(
        ctx: JSContextRef,
        value: JSValueRef,
        exception: *mut JSValueRef,
    ) -> JSObjectRef;
    pub(crate) fn JSValueIsUndefined(ctx: JSContextRef, value: JSValueRef) -> bool;
    pub(crate) fn JSValueIsNull(ctx: JSContextRef, value: JSValueRef) -> bool;

    pub(crate) fn JSClassCreate(definition: *const JSClassDefinition) -> JSClassRef;
    pub(crate) fn JSClassRelease(js_class: JSClassRef);
    pub(crate) fn JSObjectMake(
        ctx: JSContextRef,
        js_class: JSClassRef,
        data: *mut c_void,
    ) -> JSObjectRef;
    pub(crate) fn JSObjectMakeFunctionWithCallback(
        ctx: JSContextRef,
        name: JSStringRef,
        call_as_function: JSObjectCallAsFunctionCallback,
    ) -> JSObjectRef;
    pub(crate) fn JSObjectGetProperty(
        ctx: JSContextRef,
        object: JSObjectRef,
        property_name: JSStringRef,
        exception: *mut JSValueRef,
    ) -> JSValueRef;
    pub(crate) fn JSObjectSetProperty(
        ctx: JSContextRef,
        object: JSObjectRef,
        property_name: JSStringRef,
        value: JSValueRef,
        attributes: JSPropertyAttributes,
        exception: *mut JSValueRef,
    );
    pub(crate) fn JSObjectGetPrivate(object: JSObjectRef) -> *mut c_void;
    pub(crate) fn JSObjectSetPrivate(object: JSObjectRef, data: *mut c_void) -> bool;
    pub(crate) fn JSObjectCallAsFunction(
        ctx: JSContextRef,
        object: JSObjectRef,
        this_object: JSObjectRef,
        argument_count: usize,
        arguments: *const JSValueRef,
        exception: *mut JSValueRef,
    ) -> JSValueRef;
    pub(crate) fn JSObjectIsFunction(ctx: JSContextRef, object: JSObjectRef) -> bool;

    pub(crate) fn JSObjectMakeTypedArray(
        ctx: JSContextRef,
        array_type: JSTypedArrayType,
        length: usize,
        exception: *mut JSValueRef,
    ) -> JSObjectRef;
    pub(crate) fn JSObjectMakeTypedArrayWithArrayBuffer(
        ctx: JSContextRef,
        array_type: JSTypedArrayType,
        buffer: JSObjectRef,
        exception: *mut JSValueRef,
    ) -> JSObjectRef;
    pub(crate) fn JSObjectGetTypedArrayBytesPtr(
        ctx: JSContextRef,
        object: JSObjectRef,
        exception: *mut JSValueRef,
    ) -> *mut c_void;
    pub(crate) fn JSObjectGetTypedArrayByteLength(
        ctx: JSContextRef,
        object: JSObjectRef,
        exception: *mut JSValueRef,
    ) -> usize;
    pub(crate) fn JSObjectGetArrayBufferBytesPtr(
        ctx: JSContextRef,
        object: JSObjectRef,
        exception: *mut JSValueRef,
    ) -> *mut c_void;
    pub(crate) fn JSObjectGetArrayBufferByteLength(
        ctx: JSContextRef,
        object: JSObjectRef,
        exception: *mut JSValueRef,
    ) -> usize;

    pub(crate) fn JSEvaluateScript(
        ctx: JSContextRef,
        script: JSStringRef,
        this_object: JSObjectRef,
        source_url: JSStringRef,
        starting_line_number: c_int,
        exception: *mut JSValueRef,
    ) -> JSValueRef;
    pub(crate) fn JSGarbageCollect(ctx: JSContextRef);
}

/// RAII owner for a `JSStringRef` created via `JSStringCreateWithUTF8CString` or
/// `JSValueToStringCopy`.
pub(crate) struct JsString(JSStringRef);

impl JsString {
    /// Creates a `JsString` from a static NUL-terminated `CStr`.
    pub(crate) fn from_cstr(s: &CStr) -> Self {
        // SAFETY: `s.as_ptr()` is a valid NUL-terminated UTF-8 C string.
        let raw = unsafe { JSStringCreateWithUTF8CString(s.as_ptr()) };
        Self(raw)
    }

    /// Creates a `JsString` from a Rust `&str` (stripping any embedded NUL bytes).
    pub(crate) fn from_str(s: &str) -> Self {
        if let Ok(cstr) = CString::new(s) {
            Self::from_cstr(&cstr)
        } else {
            let sanitized = s.replace('\0', "");
            let cstr = CString::new(sanitized).unwrap_or_default();
            Self::from_cstr(&cstr)
        }
    }

    /// Wraps an already-retained `JSStringRef` returned by `JSValueToStringCopy`.
    pub(crate) fn from_raw(raw: JSStringRef) -> Self {
        Self(raw)
    }

    #[inline]
    pub(crate) fn as_raw(&self) -> JSStringRef {
        self.0
    }
}

impl Drop for JsString {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: `self.0` is an owned `JSStringRef` released exactly once on drop.
            unsafe { JSStringRelease(self.0) };
        }
    }
}

/// Converts any `JSValueRef` (e.g. a thrown exception) into a Rust `String`.
pub(crate) fn js_value_to_string(ctx: JSContextRef, val: JSValueRef) -> String {
    if ctx.is_null() || val.is_null() {
        return String::new();
    }
    let mut exc: JSValueRef = core::ptr::null();
    // SAFETY: `ctx` and `val` are non-null JSC handles valid for this call.
    let js_str = unsafe { JSValueToStringCopy(ctx, val, &raw mut exc) };
    if js_str.is_null() {
        return "<unprintable JS value>".into();
    }
    let owned = JsString::from_raw(js_str);
    // SAFETY: `owned.as_raw()` is a valid non-null `JSStringRef`.
    let max_size = unsafe { JSStringGetMaximumUTF8CStringSize(owned.as_raw()) };
    if max_size == 0 {
        return String::new();
    }
    let mut buf = vec![0u8; max_size];
    // SAFETY: `buf` has capacity `max_size` bytes as required by `JSStringGetUTF8CString`.
    let written = unsafe {
        JSStringGetUTF8CString(owned.as_raw(), buf.as_mut_ptr().cast::<c_char>(), max_size)
    };
    let len = written.saturating_sub(1).min(buf.len());
    String::from_utf8_lossy(&buf[..len]).into_owned()
}
