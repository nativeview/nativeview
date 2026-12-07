//! JS value conversions used by generated web host bindings. Every `*_from_js` validates its input
//! and maps a mismatch to `NvModStatus::Codec`, so a misbehaving JS host never produces an
//! out-of-range Rust value.

use js_sys::{Array, BigInt, Error, JsString, Object, Reflect, Uint8Array};
use nativeview_abi::NvModStatus;
use wasm_bindgen::{JsCast, JsValue};

const CODEC: NvModStatus = NvModStatus::Codec;

#[wasm_bindgen::prelude::wasm_bindgen(inline_js = "
const DOM_STATUS = {
  NotAllowedError: 'PermissionDenied', SecurityError: 'PermissionDenied', PermissionDeniedError: 'PermissionDenied',
  NotFoundError: 'NotFound', DevicesNotFoundError: 'NotFound',
  OverconstrainedError: 'InvalidArg', TypeError: 'InvalidArg',
  NotSupportedError: 'Unsupported', AbortError: 'Cancelled',
};
export function nv_host_runtime(status) {
  const fail = (code, message) => Object.assign(new Error(message), { code });
  const fromDomError = (err, fallback) => {
    const isObj = err !== null && typeof err === 'object';
    const name = isObj && 'name' in err ? String(err.name) : '';
    const message = isObj && 'message' in err ? String(err.message) : String(err);
    const key = DOM_STATUS[name];
    return fail(key === undefined ? fallback : status[key], name ? name + ': ' + message : message);
  };
  const utf8ByteLen = (s) => {
    let bytes = 0;
    for (let i = 0; i < s.length; i += 1) {
      const c = s.charCodeAt(i);
      if (c <= 0x7f) bytes += 1;
      else if (c <= 0x7ff) bytes += 2;
      else if (c >= 0xd800 && c <= 0xdbff && i + 1 < s.length) {
        const next = s.charCodeAt(i + 1);
        if (next >= 0xdc00 && next <= 0xdfff) { bytes += 4; i += 1; } else bytes += 3;
      } else bytes += 3;
    }
    return bytes;
  };
  const ownedSession = (sessions, surface, sessionId, notFoundError) => {
    const s = sessions.get(sessionId);
    if (!s || (surface !== 0n && s.owner !== 0n && s.owner !== surface)) throw notFoundError;
    return s;
  };
  return Object.freeze({ ...status, fail, fromDomError, utf8ByteLen, ownedSession });
}
")]
extern "C" {
    fn nv_host_runtime(status: &JsValue) -> JsValue;
}

thread_local! {
    static RUNTIME: JsValue = {
        let status = Object::new();
        for s in NvModStatus::ALL {
            let _ = Reflect::set(&status, &JsValue::from_str(&format!("{s:?}")), &JsValue::from(s.as_i32()));
        }
        nv_host_runtime(&status.into())
    };
}

/// The frozen runtime handed to `create<Cap>Host(events, rt)` (`HybridHostRuntime`): every
/// `ModStatus` from [`NvModStatus::ALL`] (so JS never spells a number), `fail(code, message)`, and
/// `fromDomError(err, fallback)` mapping DOM exception names to statuses in one place.
pub fn host_runtime() -> JsValue {
    RUNTIME.with(Clone::clone)
}

/// The `NvModStatus` a JS host threw: its numeric `code` when that is a negative status, else
/// `InternalError`.
pub fn status_of(err: &JsValue) -> NvModStatus {
    Reflect::get(err, &JsValue::from_str("code"))
        .ok()
        .and_then(|c| c.as_f64())
        .filter(|c| c.fract() == 0.0 && *c < 0.0 && *c >= f64::from(i32::MIN))
        .and_then(|c| NvModStatus::try_from_i32(c as i32))
        .unwrap_or(NvModStatus::InternalError)
}

/// The message of a thrown JS value (`Error.message`, a thrown string, else its status name), for
/// `Result<_, String>` methods.
pub fn message_of(err: &JsValue) -> String {
    Reflect::get(err, &JsValue::from_str("message"))
        .ok()
        .and_then(|m| m.as_string())
        .or_else(|| err.as_string())
        .unwrap_or_else(|| format!("{:?}", status_of(err)))
}

/// A JS `Error` carrying `code = status`.
pub fn error(status: NvModStatus, message: &str) -> JsValue {
    let err: JsValue = Error::new(message).into();
    set(&err, "code", JsValue::from(status.as_i32()));
    err
}

/// A fresh plain object.
pub fn object() -> JsValue {
    Object::new().into()
}

/// `obj[key]`.
pub fn get(obj: &JsValue, key: &str) -> Result<JsValue, NvModStatus> {
    if !obj.is_object() {
        return Err(CODEC);
    }
    Reflect::get(obj, &JsValue::from_str(key)).map_err(|_| CODEC)
}

/// `obj[key] = value`.
pub fn set(obj: &JsValue, key: &str, value: JsValue) {
    let _ = Reflect::set(obj, &JsValue::from_str(key), &value);
}

pub fn bool_from_js(v: &JsValue) -> Result<bool, NvModStatus> {
    v.as_bool().ok_or(CODEC)
}

/// A well-formed JS string (a lone surrogate is `Codec`, never replaced by U+FFFD).
pub fn string_from_js(v: &JsValue) -> Result<String, NvModStatus> {
    let s = v.dyn_ref::<JsString>().ok_or(CODEC)?;
    if !s.is_valid_utf16() {
        return Err(CODEC);
    }
    v.as_string().ok_or(CODEC)
}

/// `undefined` or `null` (a void method returned nothing).
pub fn void_from_js(v: &JsValue) -> Result<(), NvModStatus> {
    if v.is_undefined() || v.is_null() { Ok(()) } else { Err(CODEC) }
}

/// A `Uint8Array` copied into Rust memory.
pub fn bytes_from_js(v: &JsValue) -> Result<Vec<u8>, NvModStatus> {
    v.dyn_ref::<Uint8Array>().map(Uint8Array::to_vec).ok_or(CODEC)
}

pub fn bytes_to_js(b: &[u8]) -> JsValue {
    Uint8Array::from(b).into()
}

/// A JS number (or `bigint` for 64-bit integers) that is exactly representable as `T`.
pub trait JsNumber: Sized {
    fn from_js(v: &JsValue) -> Result<Self, NvModStatus>;
    /// `f` when exactly representable (64-bit integers never cross as numbers).
    fn from_f64(f: f64) -> Result<Self, NvModStatus>;
    fn to_js(self) -> JsValue;
}

macro_rules! js_number_via_f64 {
    ($($t:ty),*) => {$(
        impl JsNumber for $t {
            fn from_js(v: &JsValue) -> Result<Self, NvModStatus> {
                Self::from_f64(v.as_f64().ok_or(CODEC)?)
            }
            fn from_f64(f: f64) -> Result<Self, NvModStatus> {
                let n = f as $t;
                if (n as f64) == f || (f.is_nan() && (n as f64).is_nan()) { Ok(n) } else { Err(CODEC) }
            }
            fn to_js(self) -> JsValue {
                JsValue::from_f64(self as f64)
            }
        }
    )*};
}
js_number_via_f64!(u8, u16, u32, i32, usize, f64);

impl JsNumber for f32 {
    fn from_js(v: &JsValue) -> Result<Self, NvModStatus> {
        Self::from_f64(v.as_f64().ok_or(CODEC)?)
    }
    /// Any JS number, rounded to `f32` (`0.1` is not exactly representable but is a valid `f32`).
    fn from_f64(f: f64) -> Result<Self, NvModStatus> {
        Ok(f as f32)
    }
    fn to_js(self) -> JsValue {
        JsValue::from_f64(f64::from(self))
    }
}

macro_rules! js_number_via_bigint {
    ($($t:ty),*) => {$(
        impl JsNumber for $t {
            fn from_js(v: &JsValue) -> Result<Self, NvModStatus> {
                let b = v.dyn_ref::<BigInt>().ok_or(CODEC)?;
                <$t>::try_from(b.clone()).map_err(|_| CODEC)
            }
            fn from_f64(_: f64) -> Result<Self, NvModStatus> {
                Err(CODEC)
            }
            fn to_js(self) -> JsValue {
                BigInt::from(self).into()
            }
        }
    )*};
}
js_number_via_bigint!(u64, i64);

pub fn number_from_js<T: JsNumber>(v: &JsValue) -> Result<T, NvModStatus> {
    T::from_js(v)
}

/// A numeric struct slot written by a generated `nv_rd_<struct>` reader.
pub fn number_from_f64<T: JsNumber>(f: f64) -> Result<T, NvModStatus> {
    T::from_f64(f)
}

/// A bool struct slot (`1` / `0`; the reader flags anything else).
pub fn bool_from_f64(f: f64) -> Result<bool, NvModStatus> {
    Ok(f == 1.0)
}

pub fn number_to_js<T: JsNumber>(n: T) -> JsValue {
    n.to_js()
}

/// `null` / `undefined` as `None`, else `Some(inner(v))`.
pub fn option_from_js<T>(
    v: &JsValue,
    inner: impl FnOnce(&JsValue) -> Result<T, NvModStatus>,
) -> Result<Option<T>, NvModStatus> {
    if v.is_null() || v.is_undefined() { Ok(None) } else { inner(v).map(Some) }
}

pub fn option_to_js<T>(v: Option<&T>, inner: impl FnOnce(&T) -> JsValue) -> JsValue {
    v.map_or(JsValue::NULL, inner)
}

/// A JS array mapped element-wise.
pub fn vec_from_js<T>(
    v: &JsValue,
    mut inner: impl FnMut(&JsValue) -> Result<T, NvModStatus>,
) -> Result<Vec<T>, NvModStatus> {
    let arr = v.dyn_ref::<Array>().ok_or(CODEC)?;
    let mut out = Vec::with_capacity(arr.length() as usize);
    for i in 0..arr.length() {
        out.push(inner(&arr.get(i))?);
    }
    Ok(out)
}

pub fn vec_to_js<T>(v: &[T], mut inner: impl FnMut(&T) -> JsValue) -> JsValue {
    let arr = Array::new_with_length(v.len() as u32);
    for (i, e) in v.iter().enumerate() {
        arr.set(i as u32, inner(e));
    }
    arr.into()
}
