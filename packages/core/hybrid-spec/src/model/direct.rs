//! Shared Direct-First Hybrid FFI lowering model used across all 7 target emitters (Rust, C11,
//! C++20, Swift 6, Kotlin/JNI, TypeScript/WASM, and Dart) so every language agrees on C ABI
//! signatures, enum widths, `NvBytesSink` / `NvAsyncBytesDone` calling conventions, and
//! zero-waste `wire` payload shapes.

use crate::naming::{to_pascal_case, to_snake_case};
pub use super::client::{DirectClientEvent, DirectClientMethod, DirectClientModel};
use crate::schema::{
    HybridBinding, HybridEnumSpec, HybridFileSpec, HybridImpl, HybridMethodSpec, HybridModuleSpec,
    HybridParamSpec, HybridType,
};

/// C11 integer typedef matching a `HybridEnumSpec::repr_str()`.
#[inline]
pub fn enum_repr_c_type(repr: &str) -> &'static str {
    match repr {
        "u8" => "uint8_t",
        "u16" => "uint16_t",
        "i32" => "int32_t",
        _ => "uint32_t",
    }
}

/// Rust integer repr matching a `HybridEnumSpec::repr_str()`.
#[inline]
pub fn enum_repr_rust_type(repr: &str) -> &'static str {
    match repr {
        "u8" => "u8",
        "u16" => "u16",
        "i32" => "i32",
        _ => "u32",
    }
}

/// Swift integer raw type matching a `HybridEnumSpec::repr_str()`.
#[inline]
pub fn enum_repr_swift_type(repr: &str) -> &'static str {
    match repr {
        "u8" => "UInt8",
        "u16" => "UInt16",
        "i32" => "Int32",
        _ => "UInt32",
    }
}

/// Dart `dart:ffi` native integer type matching a `HybridEnumSpec::repr_str()`.
#[inline]
pub fn enum_repr_dart_ffi_type(repr: &str) -> &'static str {
    match repr {
        "u8" => "ffi.Uint8",
        "u16" => "ffi.Uint16",
        "i32" => "ffi.Int32",
        _ => "ffi.Uint32",
    }
}

/// Dart `dart:ffi` struct field annotation matching a `HybridEnumSpec::repr_str()`.
#[inline]
pub fn enum_repr_dart_ann(repr: &str) -> &'static str {
    match repr {
        "u8" => "@ffi.Uint8()",
        "u16" => "@ffi.Uint16()",
        "i32" => "@ffi.Int32()",
        _ => "@ffi.Uint32()",
    }
}

/// Looks up the effective integer repr string (`"u8"`/`"u16"`/`"u32"`/`"i32"`) of enum `name`.
#[inline]
pub fn enum_repr<'a>(spec: &'a HybridFileSpec, name: &str) -> &'a str {
    spec.find_enum(name)
        .map_or("u32", HybridEnumSpec::repr_str)
}

/// Positional `nativeview-codec` wire byte size if `ty` has a fixed, statically known encoded size.
pub fn fixed_wire_size(ty: &HybridType, spec: &HybridFileSpec) -> Option<usize> {
    match ty {
        HybridType::Bool | HybridType::U8 => Some(1),
        HybridType::U16 => Some(2),
        HybridType::I32 | HybridType::U32 | HybridType::F32 | HybridType::ModStatus => Some(4),
        HybridType::I64 | HybridType::U64 | HybridType::Usize | HybridType::F64 => Some(8),
        HybridType::Handle(name) if spec.is_serializable_handle(name) => Some(8),
        HybridType::Enum(name) => Some(match enum_repr(spec, name) {
            "u8" => 1,
            "u16" => 2,
            _ => 4,
        }),
        HybridType::Struct(name) => {
            let s = spec.find_struct(name)?;
            if s.is_union {
                return None;
            }
            let mut total = 0usize;
            for f in &s.fields {
                total = total.checked_add(fixed_wire_size(&f.ty, spec)?)?;
            }
            Some(total)
        }
        HybridType::FixedArray { elem, len } => fixed_wire_size(elem, spec)?.checked_mul(*len),
        _ => None,
    }
}

/// Conservative minimum encoded byte size of `ty` on the positional `nativeview-codec` wire
/// (used across Rust and foreign hosts to bound `Vec<T>` pre-allocation against DoS).
pub fn wire_min_bytes(ty: &HybridType, spec: &HybridFileSpec) -> usize {
    if let Some(fixed) = fixed_wire_size(ty, spec) {
        return fixed;
    }
    match ty {
        HybridType::Void | HybridType::Box(_) => 0,
        HybridType::Optional(_) | HybridType::TaggedEnum(_) => 1,
        HybridType::String | HybridType::Bytes | HybridType::Vec(_) => 4,
        HybridType::Struct(name) => spec
            .find_struct(name)
            .map_or(0, |s| s.fields.iter().map(|f| wire_min_bytes(&f.ty, spec)).sum()),
        HybridType::FixedArray { elem, len } => wire_min_bytes(elem, spec).saturating_mul(*len),
        _ => 1,
    }
}

/// How one method parameter crosses a Direct-First C ABI boundary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DirectParamKind {
    /// Fixed scalar, bool (`u8`), enum (repr int), `NvModStatus` (`i32`), or POD struct by value.
    Scalar,
    /// `Option<POD>` passed by value as `NvHybridOpt<Suffix>`.
    OptPod {
        /// Deterministic C-ABI option struct suffix (e.g. `"I64"`, `"ThemeInfo"`).
        suffix: String,
        /// Inner POD type wrapped by the option.
        inner: HybridType,
    },
    /// Borrowed UTF-8 `&str` / `String` passed as `(ptr, len)` (2 registers, zero framing).
    Str,
    /// Borrowed `&[u8]` / `Vec<u8>` passed as `(ptr, len)` (2 registers, zero framing).
    Bytes,
    /// `Option<String>` passed as `(is_some: u8, ptr, len)` (3 registers, distinguishes `Some("")`).
    OptStr,
    /// `Option<Vec<u8>>` passed as `(is_some: u8, ptr, len)` (3 registers, distinguishes `Some(&[])`).
    OptBytes,
    /// Non-POD struct / `Vec<T>` / `[T; N]` / `Option<NonPod>` passed as positional `nativeview-codec` `(ptr, len)`.
    WireEncoded,
}

/// Classifies a parameter type for Direct-First C ABI lowering.
pub fn classify_direct_param(ty: &HybridType, spec: &HybridFileSpec) -> DirectParamKind {
    match ty {
        HybridType::String => DirectParamKind::Str,
        HybridType::Bytes => DirectParamKind::Bytes,
        HybridType::Optional(inner) => match inner.as_ref() {
            HybridType::String => DirectParamKind::OptStr,
            HybridType::Bytes => DirectParamKind::OptBytes,
            other => {
                if let Some(suffix) = other.pod_opt_suffix_for(spec) {
                    DirectParamKind::OptPod {
                        suffix: suffix.into_owned(),
                        inner: other.clone(),
                    }
                } else {
                    DirectParamKind::WireEncoded
                }
            }
        },
        HybridType::Handle(name) if spec.is_serializable_handle(name) => DirectParamKind::Scalar,
        other if other.is_pod(spec) && !matches!(other, HybridType::FixedArray { .. }) => {
            DirectParamKind::Scalar
        }
        _ => DirectParamKind::WireEncoded,
    }
}

/// Error channel of a Direct-First method return.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DirectErrKind {
    /// Bare infallible return (`impl = "rust"` only).
    None,
    /// `Result<_, NvModStatus>` (negative `i32` return code).
    ModStatus,
    /// `Result<_, CustomNegEnum>` (negative `i32` `#[repr(i32)]` error enum).
    CustomEnum(String),
    /// `Result<_, String>` (negative `i32` return code + `on_err: NvBytesSink` UTF-8 detail).
    String,
}

/// Ok payload shape of a Direct-First method return.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DirectOkKind {
    /// Unit / void return carrying no payload.
    Void,
    /// By-value scalar / enum / `NvModStatus` / POD struct (direct return if infallible; `*mut Raw` out-ptr if fallible).
    Scalar(HybridType),
    /// `Option<POD>` (direct `NvHybridOpt*` return if infallible; `*mut Raw` + `status == 0/1` if fallible).
    OptPod {
        /// Deterministic C-ABI option struct suffix (e.g. `"I64"`, `"ThemeInfo"`).
        suffix: String,
        /// Inner POD type wrapped by the option.
        inner: HybridType,
    },
    /// Raw UTF-8 bytes delivered via `NvBytesSink` / `NvAsyncBytesDone`.
    Str,
    /// Raw bytes delivered via `NvBytesSink` / `NvAsyncBytesDone`.
    Bytes,
    /// `Option<String>`: `status == 0` + sink(raw UTF-8), `status == 1` (`OkNone`) + 0 calls.
    OptStr,
    /// `Option<Vec<u8>>`: `status == 0` + sink(raw bytes), `status == 1` (`OkNone`) + 0 calls.
    OptBytes,
    /// Non-POD `T` delivered as positional `nativeview-codec` bytes via `NvBytesSink` / `NvAsyncBytesDone`.
    WireEncoded(HybridType),
    /// `Option<NonPod>`: `status == 0` + sink(positional `T`), `status == 1` (`OkNone`) + 0 calls.
    OptWireEncoded(HybridType),
}

/// Complete lowered return contract for a Direct-First method.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirectReturnSpec {
    /// Lowered success payload transport shape.
    pub ok: DirectOkKind,
    /// Lowered error channel (`None`, `ModStatus`, `CustomEnum`, or `String`).
    pub err: DirectErrKind,
    /// True when the method is declared `async fn`.
    pub is_async: bool,
}

impl DirectReturnSpec {
    /// Classifies `method`'s return type and async flag against `spec`.
    pub fn classify(method: &HybridMethodSpec, spec: &HybridFileSpec) -> Self {
        let (ok_ty, err) = match &method.return_type {
            HybridType::Result { ok, err } => {
                let err_kind = match err.as_ref() {
                    HybridType::String => DirectErrKind::String,
                    HybridType::ModStatus => DirectErrKind::ModStatus,
                    HybridType::Enum(name) => DirectErrKind::CustomEnum(name.clone()),
                    _ => DirectErrKind::ModStatus,
                };
                (ok.as_ref(), err_kind)
            }
            other => (other, DirectErrKind::None),
        };
        let ok = classify_direct_ok(ok_ty, spec);
        Self {
            ok,
            err,
            is_async: method.is_async,
        }
    }

    /// True when the Ok payload crosses via a byte-sink callback (`NvBytesSink`).
    pub fn ok_uses_sink(&self) -> bool {
        matches!(
            self.ok,
            DirectOkKind::Str
                | DirectOkKind::Bytes
                | DirectOkKind::OptStr
                | DirectOkKind::OptBytes
                | DirectOkKind::WireEncoded(_)
                | DirectOkKind::OptWireEncoded(_)
        )
    }

    /// True when the C function returns `i32` (`NvModStatus` / negative custom error code).
    pub fn returns_status_i32(&self) -> bool {
        self.is_async || self.err != DirectErrKind::None || self.ok_uses_sink()
    }

    /// True when a synchronous call takes an `(on_ok: NvBytesSink, ok_ctx: *mut c_void)` pair.
    pub fn uses_sync_ok_sink(&self) -> bool {
        !self.is_async && self.ok_uses_sink()
    }

    /// True when a synchronous call takes an `(on_err: NvBytesSink, err_ctx: *mut c_void)` pair.
    pub fn uses_sync_err_sink(&self) -> bool {
        !self.is_async && self.err == DirectErrKind::String
    }

    /// Returns the inner POD type when a synchronous call writes its Ok value through `out: *mut Raw`.
    pub fn sync_out_pod(&self) -> Option<&HybridType> {
        if self.is_async || self.err == DirectErrKind::None {
            return None;
        }
        match &self.ok {
            DirectOkKind::Scalar(ty) => Some(ty),
            DirectOkKind::OptPod { inner, .. } => Some(inner),
            _ => None,
        }
    }

    /// True when `status == 1` (`NV_MOD_OK_NONE`) encodes `Ok(None)`.
    pub fn is_option_ok(&self) -> bool {
        matches!(
            self.ok,
            DirectOkKind::OptPod { .. }
                | DirectOkKind::OptStr
                | DirectOkKind::OptBytes
                | DirectOkKind::OptWireEncoded(_)
        )
    }

    /// True when the `wasm32` direct export returns `void` or a single numeric scalar directly
    /// (zero out-pointer, zero sink callback).
    pub fn wasm_direct_scalar_ok(&self) -> bool {
        if self.returns_status_i32() {
            return false;
        }
        match &self.ok {
            DirectOkKind::Void => true,
            DirectOkKind::Scalar(t) => !matches!(t, HybridType::Struct(_)),
            _ => false,
        }
    }

    /// Returns the inner non-struct, fixed-width POD scalar type when a synchronous `wasm32` direct
    /// export writes its Ok value through `out_ok: *mut RawScalar`.
    ///
    /// Excludes `HybridType::Usize` because `usize` is 4 bytes on `wasm32` while `fixed_wire_size`
    /// is 8 bytes; routing fallible `usize` through the wire sink avoids pointer-width mismatch and
    /// uninitialized heap reads across JS linear memory.
    pub fn wasm_sync_out_scalar(&self) -> Option<&HybridType> {
        self.sync_out_pod()
            .filter(|t| !matches!(t, HybridType::Struct(_) | HybridType::Usize))
    }

    /// True when a synchronous `wasm32` direct export delivers its Ok payload through an integer
    /// `on_ok_cb: u32` sink handle (covers `Str`/`Bytes`/wire types, POD structs, and infallible
    /// `OptPod` so `wasm32` never relies on C struct padding across JS linear memory).
    pub fn wasm_uses_sync_ok_sink(&self) -> bool {
        !self.is_async
            && !self.wasm_direct_scalar_ok()
            && self.wasm_sync_out_scalar().is_none()
            && !matches!(self.ok, DirectOkKind::Void)
    }

    /// The underlying ok `HybridType` (unwrapped from `Result<ok, err>`).
    pub fn ok_hybrid_type<'a>(&self, method: &'a HybridMethodSpec) -> &'a HybridType {
        match &method.return_type {
            HybridType::Result { ok, .. } => ok.as_ref(),
            other => other,
        }
    }
}

fn classify_direct_ok(ty: &HybridType, spec: &HybridFileSpec) -> DirectOkKind {
    match ty {
        HybridType::Void => DirectOkKind::Void,
        HybridType::String => DirectOkKind::Str,
        HybridType::Bytes => DirectOkKind::Bytes,
        HybridType::Optional(inner) => match inner.as_ref() {
            HybridType::String => DirectOkKind::OptStr,
            HybridType::Bytes => DirectOkKind::OptBytes,
            other => {
                if let Some(suffix) = other.pod_opt_suffix_for(spec) {
                    DirectOkKind::OptPod {
                        suffix: suffix.into_owned(),
                        inner: other.clone(),
                    }
                } else {
                    DirectOkKind::OptWireEncoded(other.clone())
                }
            }
        },
        HybridType::Handle(name) if spec.is_serializable_handle(name) => {
            DirectOkKind::Scalar(ty.clone())
        }
        other if other.is_pod(spec) && !matches!(other, HybridType::FixedArray { .. }) => {
            DirectOkKind::Scalar(other.clone())
        }
        other => DirectOkKind::WireEncoded(other.clone()),
    }
}

/// Zero-waste wire payload encoding strategy for `ByteTransport` requests, replies, and push events.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WirePayloadShape {
    /// Zero bytes (`&[]`).
    Empty,
    /// Single raw UTF-8 slice (zero length prefix; slice length IS string length).
    RawStr,
    /// Single raw byte slice (zero length prefix; slice length IS byte length).
    RawBytes,
    /// `Option<String>`: `&[0]` for `None`, `[1, utf8...]` for `Some` (zero 4-byte len prefix).
    OptRawStr,
    /// `Option<Vec<u8>>`: `&[0]` for `None`, `[1, bytes...]` for `Some` (zero 4-byte len prefix).
    OptRawBytes,
    /// Single fixed scalar/enum/bool encoded directly into a stack `[u8; 1|2|4|8]`.
    FixedScalar(HybridType),
    /// Single fixed-size struct encoded into a stack `[u8; N]` (`N <= 512`).
    FixedStruct {
        /// Spec struct name.
        name: String,
        /// Fixed positional wire byte size (`<= 512`).
        size: usize,
    },
    /// General positional `nativeview-codec` stream (uses `try_with_stack_writer::<512>`).
    Positional,
}

/// Classifies a single `HybridType` payload (reply or single-param request/event).
pub fn classify_wire_single(ty: &HybridType, spec: &HybridFileSpec) -> WirePayloadShape {
    match ty {
        HybridType::Void => WirePayloadShape::Empty,
        HybridType::String => WirePayloadShape::RawStr,
        HybridType::Bytes => WirePayloadShape::RawBytes,
        HybridType::Optional(inner) => match inner.as_ref() {
            HybridType::String => WirePayloadShape::OptRawStr,
            HybridType::Bytes => WirePayloadShape::OptRawBytes,
            _ => WirePayloadShape::Positional,
        },
        HybridType::Handle(name) if spec.is_serializable_handle(name) => {
            WirePayloadShape::FixedScalar(ty.clone())
        }
        HybridType::Bool
        | HybridType::U8
        | HybridType::U16
        | HybridType::Usize
        | HybridType::I32
        | HybridType::U32
        | HybridType::I64
        | HybridType::U64
        | HybridType::F32
        | HybridType::F64
        | HybridType::Enum(_)
        | HybridType::ModStatus => WirePayloadShape::FixedScalar(ty.clone()),
        HybridType::Struct(name) => match fixed_wire_size(ty, spec) {
            Some(size) if size <= 512 => WirePayloadShape::FixedStruct {
                name: name.clone(),
                size,
            },
            _ => WirePayloadShape::Positional,
        },
        _ => WirePayloadShape::Positional,
    }
}

/// Classifies a parameter list (request or event) into a zero-waste wire shape.
pub fn classify_wire_params(params: &[HybridParamSpec], spec: &HybridFileSpec) -> WirePayloadShape {
    match params {
        [] => WirePayloadShape::Empty,
        [only] => classify_wire_single(&only.ty, spec),
        _ => WirePayloadShape::Positional,
    }
}

/// Returns `true` iff any module uses `binding = "vtable"`, any view is present (views use
/// `nativeview_abi::hybrid` props/events), or any signature references `HybridType::Value`.
pub fn spec_uses_legacy_hybrid_runtime(spec: &HybridFileSpec) -> bool {
    if spec.modules.iter().any(|m| m.binding == HybridBinding::Vtable) || !spec.views.is_empty() {
        return true;
    }
    fn has_value(ty: &HybridType) -> bool {
        match ty {
            HybridType::Value => true,
            HybridType::Optional(i)
            | HybridType::Vec(i)
            | HybridType::Box(i)
            | HybridType::ConstPtr(i)
            | HybridType::MutPtr(i)
            | HybridType::FixedArray { elem: i, .. } => has_value(i),
            HybridType::Result { ok, err } => has_value(ok) || has_value(err),
            _ => false,
        }
    }
    spec.structs
        .iter()
        .flat_map(|s| s.fields.iter().map(|f| &f.ty))
        .chain(
            spec.tagged_enums
                .iter()
                .flat_map(|te| te.variants.iter().flat_map(|v| v.field_types().into_iter())),
        )
        .chain(spec.modules.iter().flat_map(|m| {
            m.methods
                .iter()
                .flat_map(|mt| mt.params.iter().map(|p| &p.ty).chain([&mt.return_type]))
                .chain(m.events.iter().flat_map(|e| e.params.iter().map(|p| &p.ty)))
        }))
        .chain(spec.views.iter().flat_map(|v| {
            v.props
                .iter()
                .map(|p| &p.ty)
                .chain(v.events.iter().flat_map(|e| e.params.iter().map(|p| &p.ty)))
                .chain(
                    v.methods
                        .iter()
                        .flat_map(|mt| mt.params.iter().map(|p| &p.ty).chain([&mt.return_type])),
                )
        }))
        .any(has_value)
}

/// Returns `true` iff any module in `spec` uses `binding = "direct"`.
pub fn spec_has_direct_modules(spec: &HybridFileSpec) -> bool {
    spec.modules
        .iter()
        .any(|m| m.binding == HybridBinding::Direct)
}

/// Returns `true` iff `m` is `binding = "direct"` and `impl = "host"`.
#[inline]
pub fn is_direct_host(m: &HybridModuleSpec) -> bool {
    m.binding == HybridBinding::Direct && m.implementation == HybridImpl::Host
}

/// Returns `true` iff `m` is `binding = "direct"` and `impl = "rust"`.
#[inline]
pub fn is_direct_rust(m: &HybridModuleSpec) -> bool {
    m.binding == HybridBinding::Direct && m.implementation == HybridImpl::Rust
}

/// Returns `mod_name` converted to `SCREAMING_SNAKE_CASE`.
pub fn mod_upper(mod_name: &str) -> String {
    to_snake_case(mod_name).to_ascii_uppercase()
}

/// Returns the service-ID constant name `NV_MOD_<UPPER>_SERVICE_ID` for `mod_name`.
pub fn mod_service_id_const(mod_name: &str) -> String {
    format!("NV_MOD_{}_SERVICE_ID", mod_upper(mod_name))
}

/// Returns the schema-hash constant name `NV_MOD_<UPPER>_SCHEMA_HASH` for `mod_name`.
pub fn mod_schema_hash_const(mod_name: &str) -> String {
    format!("NV_MOD_{}_SCHEMA_HASH", mod_upper(mod_name))
}

/// Returns the method-opcode constant name `NV_MOD_<UPPER>_METHOD_<NAME>`.
pub fn mod_method_id_const(mod_name: &str, method_name: &str) -> String {
    format!(
        "NV_MOD_{}_METHOD_{}",
        mod_upper(mod_name),
        to_snake_case(method_name).to_ascii_uppercase()
    )
}

/// Returns the event-ID constant name `NV_MOD_<UPPER>_EVENT_<NAME>`.
pub fn mod_event_id_const(mod_name: &str, event_name: &str) -> String {
    format!(
        "NV_MOD_{}_EVENT_{}",
        mod_upper(mod_name),
        to_snake_case(event_name).to_ascii_uppercase()
    )
}

/// Returns the C-ABI symbol name `nv_mod_<snake_mod>_<snake_fn>`.
pub fn mod_c_fn_name(mod_name: &str, fn_name: &str) -> String {
    format!("nv_mod_{}_{}", to_snake_case(mod_name), to_snake_case(fn_name))
}

/// Returns the host-ops struct name `NvMod<Pascal>HostOps`.
pub fn mod_host_ops_name(mod_name: &str) -> String {
    format!("NvMod{}HostOps", to_pascal_case(mod_name))
}

/// Canonical camelCase `WireWriter` scalar/string/bytes method name shared across
/// Dart, TypeScript, and Kotlin emitters (single source of truth).
pub fn camel_wire_write_method(ty: &HybridType) -> Option<&'static str> {
    Some(match ty {
        HybridType::Bool => "putBool",
        HybridType::U8 => "putU8",
        HybridType::U16 => "putU16",
        HybridType::U32 => "putU32",
        HybridType::I32 | HybridType::ModStatus => "putI32",
        HybridType::Usize => "putUsize",
        HybridType::U64 => "putU64",
        HybridType::I64 => "putI64",
        HybridType::F32 => "putF32",
        HybridType::F64 => "putF64",
        HybridType::String => "putStr",
        HybridType::Bytes => "putBytes",
        _ => return None,
    })
}

/// Canonical camelCase `WireWriter` method name for an enum's underlying integer repr.
pub fn camel_enum_wire_write_method(spec: &HybridFileSpec, name: &str) -> &'static str {
    match enum_repr(spec, name) {
        "u8" => "putU8",
        "u16" => "putU16",
        "i32" => "putI32",
        _ => "putU32",
    }
}

/// Returns the serializable handle alias whose `close_method` matches `cm.spec.name`, if any.
pub fn handle_closed_by<'a>(
    cm: &DirectClientMethod<'_>,
    spec: &'a HybridFileSpec,
) -> Option<&'a crate::schema::HybridAliasSpec> {
    spec.serializable_handles()
        .find(|a| a.close_method.as_deref() == Some(cm.spec.name.as_str()))
}

/// True when `ty` contains a serializable handle whose `close_method` is declared on `model.module`.
pub fn type_has_bound_handle(
    ty: &HybridType,
    model: &DirectClientModel<'_>,
    spec: &HybridFileSpec,
) -> bool {
    match ty {
        HybridType::Handle(name) => spec
            .find_alias(name)
            .and_then(|a| a.close_method.as_deref())
            .is_some_and(|cm| model.module.methods.iter().any(|m| m.name == cm)),
        HybridType::Optional(inner) | HybridType::Vec(inner) | HybridType::Box(inner) => {
            type_has_bound_handle(inner, model, spec)
        }
        _ => false,
    }
}
