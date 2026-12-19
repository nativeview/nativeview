//! Rust and C-ABI spellings of hybrid types, and which types cross as `NvBinValue`.

use std::collections::BTreeSet;

use crate::error::SpecError;
use crate::naming::escape_c_like_string;
use crate::schema::{
    HybridDefaultValue, HybridFileSpec, HybridMethodSpec, HybridType, DefaultLiteral,
};

/// Prelude items generated code names by path, so a spec type of the same name never shadows them.
pub(super) const RESULT: &str = "::core::result::Result";
pub(super) const DEFAULT: &str = "::core::default::Default";
pub(super) const FROM: &str = "::core::convert::From";

pub(super) fn rust_owned_type(ty: &HybridType) -> String {
    rust_owned_type_with_prefix(ty, "")
}

pub(super) fn rust_owned_type_with_prefix(ty: &HybridType, prefix: &str) -> String {
    match ty {
        HybridType::Void => "()".to_owned(),
        HybridType::Bool => "bool".to_owned(),
        HybridType::U8 => "u8".to_owned(),
        HybridType::U16 => "u16".to_owned(),
        HybridType::Usize => "usize".to_owned(),
        HybridType::I32 => "i32".to_owned(),
        HybridType::U32 => "u32".to_owned(),
        HybridType::I64 => "i64".to_owned(),
        HybridType::U64 => "u64".to_owned(),
        HybridType::F32 => "f32".to_owned(),
        HybridType::F64 => "f64".to_owned(),
        HybridType::String => "::std::string::String".to_owned(),
        HybridType::Bytes => "::std::vec::Vec<u8>".to_owned(),
        HybridType::Value => format!("{prefix}NvHybridValue"),
        HybridType::ModStatus => "nativeview_abi::NvModStatus".to_owned(),
        HybridType::Optional(inner) => {
            format!("::core::option::Option<{}>", rust_owned_type_with_prefix(inner, prefix))
        }
        HybridType::Vec(inner) => format!("::std::vec::Vec<{}>", rust_owned_type_with_prefix(inner, prefix)),
        HybridType::Box(inner) => format!("::std::boxed::Box<{}>", rust_owned_type_with_prefix(inner, prefix)),
        HybridType::Result { ok, err } => {
            format!(
                "{RESULT}<{}, {}>",
                rust_owned_type_with_prefix(ok, prefix),
                rust_owned_type_with_prefix(err, prefix)
            )
        }
        HybridType::Struct(name)
        | HybridType::Enum(name)
        | HybridType::TaggedEnum(name)
        | HybridType::Handle(name) => {
            format!("{prefix}{name}")
        }
        HybridType::ConstPtr(inner) => format!("*const {}", pointee_with_prefix(inner, prefix)),
        HybridType::MutPtr(inner) => format!("*mut {}", pointee_with_prefix(inner, prefix)),
        HybridType::FixedArray { elem, len } => {
            format!("[{}; {len}]", rust_owned_type_with_prefix(elem, prefix))
        }
    }
}

fn pointee_with_prefix(ty: &HybridType, prefix: &str) -> String {
    match ty {
        HybridType::Void => "std::ffi::c_void".to_owned(),
        other => rust_owned_type_with_prefix(other, prefix),
    }
}

/// Trait-method parameter type: strings and bytes are borrowed from the caller's buffer.
pub(super) fn rust_param_type(ty: &HybridType) -> String {
    match ty {
        HybridType::String => "&str".to_owned(),
        HybridType::Bytes => "&[u8]".to_owned(),
        other => rust_owned_type(other),
    }
}

/// Whether a by-value POD type has bit patterns a C caller may pass that are undefined behavior
/// for its Rust type (`bool`, enums, and aggregates holding one), so it crosses as a raw carrier.
pub(super) fn needs_raw(ty: &HybridType, spec: &HybridFileSpec) -> bool {
    match ty {
        HybridType::Bool | HybridType::Enum(_) | HybridType::ModStatus => true,
        HybridType::Handle(name) if spec.is_serializable_handle(name) => true,
        HybridType::Struct(name) => spec
            .find_struct(name)
            .is_some_and(|s| s.fields.iter().any(|f| needs_raw(&f.ty, spec))),
        HybridType::FixedArray { elem, .. } => needs_raw(elem, spec),
        _ => false,
    }
}

/// C-ABI carrier of a POD type: `bool` as `u8`, enums as their `u32` discriminant, structs that
/// hold either as their generated `NvHybridRaw<Name>`.
pub(super) fn raw_c_type(ty: &HybridType, spec: &HybridFileSpec) -> String {
    raw_c_type_with_prefix(ty, spec, "")
}

pub(super) fn raw_c_type_with_prefix(
    ty: &HybridType,
    spec: &HybridFileSpec,
    prefix: &str,
) -> String {
    match ty {
        HybridType::Bool => "u8".to_owned(),
        HybridType::ModStatus => "i32".to_owned(),
        HybridType::Handle(name) if spec.is_serializable_handle(name) => "u64".to_owned(),
        HybridType::Enum(name) => spec
            .find_enum(name)
            .map_or("u32", |e| e.repr_str())
            .to_owned(),
        HybridType::Struct(name) if needs_raw(ty, spec) => format!("{prefix}NvHybridRaw{name}"),
        HybridType::FixedArray { elem, len } => {
            format!("[{}; {len}]", raw_c_type_with_prefix(elem, spec, prefix))
        }
        other => rust_owned_type_with_prefix(other, prefix),
    }
}

/// `Result<T, DecodeError>` expression validating carrier `expr` into its Rust type, or `None`
/// when the carrier already is the Rust type. 100% wire-free (zero `nativeview_abi::hybrid` dependency).
pub(super) fn raw_decode_expr(
    expr: &str,
    ty: &HybridType,
    spec: &HybridFileSpec,
) -> Option<String> {
    raw_decode_expr_with_prefix(expr, ty, spec, "")
}

pub(super) fn raw_decode_expr_with_prefix(
    expr: &str,
    ty: &HybridType,
    spec: &HybridFileSpec,
    prefix: &str,
) -> Option<String> {
    if !needs_raw(ty, spec) {
        return None;
    }
    Some(match ty {
        HybridType::Bool => format!(
            "match {expr} {{ 0 => {RESULT}::Ok(false), 1 => {RESULT}::Ok(true), _ => {RESULT}::Err(nativeview_abi::DecodeError::OutOfRange(\"bool\")) }}"
        ),
        HybridType::ModStatus => format!(
            "nativeview_abi::NvModStatus::try_from_i32({expr}).ok_or(nativeview_abi::DecodeError::InvalidEnum(\"NvModStatus\", ({expr}) as u32))"
        ),
        HybridType::Handle(name) if spec.is_serializable_handle(name) => format!(
            "{prefix}{name}::from_raw({expr}).ok_or(nativeview_abi::DecodeError::OutOfRange(\"{name}\"))"
        ),
        HybridType::Enum(e) => {
            let repr = spec.find_enum(e).map_or("u32", |en| en.repr_str());
            format!(
                "{prefix}{e}::try_from_{repr}({expr}).ok_or(nativeview_abi::DecodeError::InvalidEnum(\"{e}\", ({expr}) as u32))"
            )
        }
        HybridType::FixedArray { elem, len } => {
            let elem_def = default_expr(elem);
            let elem_dec = raw_decode_expr_with_prefix("_nv_e", elem, spec, prefix)?;
            format!(
                "{{ let mut _nv_out = [{elem_def}; {len}]; let mut _nv_err: ::core::option::Option<nativeview_abi::DecodeError> = ::core::option::Option::None; let mut _nv_i = 0usize; while _nv_i < {len} {{ let _nv_e = {expr}[_nv_i]; match {elem_dec} {{ {RESULT}::Ok(_nv_v) => _nv_out[_nv_i] = _nv_v, {RESULT}::Err(_nv_er) => {{ _nv_err = ::core::option::Option::Some(_nv_er); break; }} }} _nv_i += 1; }} match _nv_err {{ ::core::option::Option::Some(_nv_er) => {RESULT}::Err(_nv_er), ::core::option::Option::None => {RESULT}::Ok(_nv_out) }} }}"
            )
        }
        _ => format!("{expr}.decode()"),
    })
}

/// Carrier of Rust value `expr` (infallible: Rust values are always valid).
pub(super) fn raw_encode_expr(expr: &str, ty: &HybridType, spec: &HybridFileSpec) -> String {
    raw_encode_expr_with_prefix(expr, ty, spec, "")
}

pub(super) fn raw_encode_expr_with_prefix(
    expr: &str,
    ty: &HybridType,
    spec: &HybridFileSpec,
    prefix: &str,
) -> String {
    if !needs_raw(ty, spec) {
        return expr.to_owned();
    }
    match ty {
        HybridType::Bool => format!("<u8 as {FROM}<bool>>::from({expr})"),
        HybridType::ModStatus => format!("{expr}.as_i32()"),
        HybridType::Handle(name) if spec.is_serializable_handle(name) => format!("{expr}.raw()"),
        HybridType::Enum(e) => {
            let repr = spec.find_enum(e).map_or("u32", |en| en.repr_str());
            format!("{expr}.as_{repr}()")
        }
        HybridType::FixedArray { elem, .. } => format!(
            "{expr}.map(|_nv_e| {})",
            raw_encode_expr_with_prefix("_nv_e", elem, spec, prefix)
        ),
        _ => format!(
            "<{} as {FROM}<{}>>::from({expr})",
            raw_c_type_with_prefix(ty, spec, prefix),
            rust_owned_type_with_prefix(ty, prefix)
        ),
    }
}

/// Whether `#[derive(Default)]` cannot cover a field of type `ty`: std implements `Default` for
/// `[T; N]` only up to `N = 32`.
pub(super) fn needs_manual_default(ty: &HybridType) -> bool {
    match ty {
        HybridType::FixedArray { elem, len } => *len > 32 || needs_manual_default(elem),
        _ => false,
    }
}

/// Default value expression of a field, valid for fixed-size arrays of any length.
pub(super) fn default_expr(ty: &HybridType) -> String {
    match ty {
        HybridType::FixedArray { elem, .. } => {
            format!("::core::array::from_fn(|_| {})", default_expr(elem))
        }
        _ => format!("{DEFAULT}::default()"),
    }
}

/// Crosses a vtable signature by value (scalars, enums, POD structs, serializable handles).
/// A top-level fixed-size array does not (C passes arrays by pointer), so it crosses as
/// `NvBinValue` like other aggregates.
pub(super) fn is_by_value(ty: &HybridType, spec: &HybridFileSpec) -> bool {
    if matches!(ty, HybridType::Handle(name) if spec.is_serializable_handle(name)) {
        return true;
    }
    ty.is_pod(spec) && !matches!(ty, HybridType::FixedArray { .. })
}

pub(super) fn c_param_type(ty: &HybridType, spec: &HybridFileSpec) -> String {
    if let Some(suffix) = ty.optional_pod_suffix(spec) {
        return format!("NvHybridOpt{suffix}");
    }
    match ty {
        _ if is_by_value(ty, spec) => raw_c_type(ty, spec),
        HybridType::String => "nativeview_abi::NvStrSlice".to_owned(),
        HybridType::Value => "nativeview_abi::NvValue".to_owned(),
        _ => "nativeview_abi::NvBufferSlice".to_owned(),
    }
}

/// Whether `ty` returns through an owned `NvHybridOwnedBytes` buffer.
pub(super) fn returns_owned_bytes(ty: &HybridType, spec: &HybridFileSpec) -> bool {
    ty.optional_pod_suffix(spec).is_none() && *ty != HybridType::Void && !is_by_value(ty, spec)
}

pub(super) fn c_return_type(ty: &HybridType, spec: &HybridFileSpec) -> String {
    if let Some(suffix) = ty.optional_pod_suffix(spec) {
        return format!("NvHybridOpt{suffix}");
    }
    match ty {
        HybridType::Void => "()".to_owned(),
        _ if is_by_value(ty, spec) => raw_c_type(ty, spec),
        _ => "NvHybridOwnedBytes".to_owned(),
    }
}

/// Value a trampoline returns when it cannot call the implementation (null handle, bad argument).
pub(super) fn c_zero_value(ty: &HybridType, spec: &HybridFileSpec) -> String {
    if matches!(ty, HybridType::Handle(name) if spec.is_serializable_handle(name)) {
        return "0u64".to_owned();
    }
    if returns_owned_bytes(ty, spec) {
        "NvHybridOwnedBytes::EMPTY".to_owned()
    } else {
        default_expr(ty)
    }
}

pub(super) fn rust_prop_default_expr(ty: &HybridType, def: Option<&HybridDefaultValue>) -> String {
    let Some(def) = def else {
        return default_expr(ty);
    };
    if let HybridType::Optional(inner) = ty {
        return match def {
            HybridDefaultValue::None => "None".to_owned(),
            other => format!("Some({})", rust_prop_default_expr(inner, Some(other))),
        };
    }
    match def.literal(ty) {
        DefaultLiteral::Scalar(lit) => lit,
        DefaultLiteral::String(s) => format!(
            "<::std::string::String as {FROM}<&str>>::from(\"{}\")",
            escape_c_like_string(s)
        ),
        DefaultLiteral::EnumVariant { enum_name, variant } => {
            format!("{enum_name}::{variant}")
        }
        DefaultLiteral::None => default_expr(ty),
    }
}

/// Which declared types the `nativeview_abi::hybrid` codec can encode: everything except unions, raw
/// pointers, and handles (C-only), and structs that contain one transitively.
pub(super) struct CodecSupport<'a> {
    spec: &'a HybridFileSpec,
    blocked: BTreeSet<&'a str>,
}

impl<'a> CodecSupport<'a> {
    pub(super) fn new(spec: &'a HybridFileSpec) -> Self {
        let mut blocked: BTreeSet<&str> = spec
            .structs
            .iter()
            .filter(|s| s.is_union)
            .map(|s| s.name.as_str())
            .collect();
        loop {
            let mut newly: Vec<&str> = spec
                .structs
                .iter()
                .filter(|s| !blocked.contains(s.name.as_str()))
                .filter(|s| s.fields.iter().any(|f| !encodable(spec, &blocked, &f.ty)))
                .map(|s| s.name.as_str())
                .collect();
            newly.extend(
                spec.tagged_enums
                    .iter()
                    .filter(|te| !blocked.contains(te.name.as_str()))
                    .filter(|te| {
                        te.variants.iter().any(|v| {
                            v.field_types()
                                .into_iter()
                                .any(|ty| !encodable(spec, &blocked, ty))
                        })
                    })
                    .map(|te| te.name.as_str()),
            );
            if newly.is_empty() {
                return Self { spec, blocked };
            }
            blocked.extend(newly);
        }
    }

    pub(super) fn encodes_struct(&self, name: &str) -> bool {
        !self.blocked.contains(name)
    }

    pub(super) fn encodes_tagged_enum(&self, name: &str) -> bool {
        !self.blocked.contains(name)
    }

    /// Every prop, event parameter, and method signature of a module or view must cross a Rust
    /// vtable by value or as `NvBinValue`.
    pub(super) fn check_members(&self, spec: &HybridFileSpec) -> Result<(), SpecError> {
        for m in &spec.modules {
            let owner = format!("module '{}'", m.name);
            for ev in &m.events {
                for p in &ev.params {
                    self.check(
                        &p.ty,
                        &format!("{owner} event '{}' param '{}'", ev.name, p.name),
                    )?;
                }
            }
            self.check_methods(&m.methods, &owner)?;
        }
        for v in &spec.views {
            let owner = format!("view '{}'", v.name);
            for p in &v.props {
                self.check(&p.ty, &format!("{owner} prop '{}'", p.name))?;
            }
            for ev in &v.events {
                for p in &ev.params {
                    self.check(
                        &p.ty,
                        &format!("{owner} event '{}' param '{}'", ev.name, p.name),
                    )?;
                }
            }
            self.check_methods(&v.methods, &owner)?;
        }
        Ok(())
    }

    fn check_methods(&self, methods: &[HybridMethodSpec], owner: &str) -> Result<(), SpecError> {
        for m in methods {
            for p in &m.params {
                self.check(
                    &p.ty,
                    &format!("{owner} method '{}' param '{}'", m.name, p.name),
                )?;
            }
            let ret = match &m.return_type {
                HybridType::Result { ok, err } => {
                    self.check(err, &format!("{owner} method '{}' error", m.name))?;
                    ok.as_ref()
                }
                other => other,
            };
            if *ret != HybridType::Void {
                self.check(ret, &format!("{owner} method '{}' return", m.name))?;
            }
        }
        Ok(())
    }

    fn check(&self, ty: &HybridType, ctx: &str) -> Result<(), SpecError> {
        if encodable(self.spec, &self.blocked, ty) {
            return Ok(());
        }
        Err(SpecError::validation(format!(
            "Rust hybrid target: {ctx} has type '{}', which holds a union, raw pointer, or non-u64 handle \
             and cannot cross a Rust hybrid boundary",
            ty.canonical_signature()
        )))
    }
}

fn encodable(spec: &HybridFileSpec, blocked: &BTreeSet<&str>, ty: &HybridType) -> bool {
    match ty {
        HybridType::Void
        | HybridType::Result { .. }
        | HybridType::ConstPtr(_)
        | HybridType::MutPtr(_) => false,
        HybridType::Handle(name) => spec.is_serializable_handle(name),
        HybridType::Struct(name) | HybridType::TaggedEnum(name) => !blocked.contains(name.as_str()),
        HybridType::Optional(inner)
        | HybridType::Vec(inner)
        | HybridType::Box(inner)
        | HybridType::FixedArray { elem: inner, .. } => encodable(spec, blocked, inner),
        _ => true,
    }
}
