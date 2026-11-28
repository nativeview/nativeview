//! Enums, structs, their raw C-ABI carriers (`NveHybridRaw<Name>`), and POD `NveHybridOpt*`
//! options.

use crate::naming::{escape_c_like_string, rust_ident};
use crate::schema::hybrid::{HybridEnumSpec, HybridFileSpec, HybridStructSpec, HybridType, PodOptionScope};
use crate::writer::CodeWriter;

use super::{emit_doc_comments, GENERATED_ALLOW_ATTR};
use super::type_map::{
    CodecSupport, DEFAULT, FROM, RESULT, default_expr, needs_manual_default, needs_raw, raw_c_type,
    raw_decode_expr, raw_encode_expr, rust_owned_type,
};
use super::wire_codec_gen::{ValAccess, emit_wire_encode_stmt, wire_decode_expr};

/// One field of an emitted Rust struct.
pub(super) struct RecordField<'a> {
    pub(super) ident: String,
    pub(super) ty: String,
    pub(super) hybrid: &'a HybridType,
    pub(super) doc: Option<&'a str>,
}

/// Emits `pub struct name { fields }` with `derives`, plus `Default`: derived when every field
/// supports it, else written out (std has no `Default` for `[T; N > 32]`).
pub(super) fn emit_record(
    out: &mut CodeWriter,
    attrs: &[&str],
    derives: &str,
    name: &str,
    fields: &[RecordField<'_>],
) {
    emit_record_with_default(out, attrs, derives, name, fields, true);
}

/// Same as [`emit_record`], optionally suppressing `Default` generation (`default = false`).
pub(super) fn emit_record_with_default(
    out: &mut CodeWriter,
    attrs: &[&str],
    derives: &str,
    name: &str,
    fields: &[RecordField<'_>],
    emit_default: bool,
) {
    let manual_default = emit_default && fields.iter().any(|f| needs_manual_default(f.hybrid));
    for attr in attrs {
        writeln!(out, "{attr}");
    }
    if !emit_default || manual_default {
        writeln!(out, "#[derive({derives})]");
    } else {
        writeln!(out, "#[derive({derives}, Default)]");
    }
    writeln!(out, "pub struct {name} {{");
    for f in fields {
        emit_doc_comments(out, "    ", f.doc);
        writeln!(out, "    pub {}: {},", f.ident, f.ty);
    }
    writeln!(out, "}}");
    writeln!(out);
    if !manual_default {
        return;
    }
    writeln!(out, "impl {DEFAULT} for {name} {{");
    writeln!(out, "    fn default() -> Self {{");
    writeln!(out, "        Self {{");
    for f in fields {
        writeln!(out, "            {}: {},", f.ident, default_expr(f.hybrid));
    }
    writeln!(out, "        }}");
    writeln!(out, "    }}");
    writeln!(out, "}}");
    writeln!(out);
}

pub(super) fn emit_rust_enum(
    out: &mut CodeWriter,
    e: &HybridEnumSpec,
    uses_legacy: bool,
    has_direct: bool,
) {
    let name = &e.name;
    let repr = e.repr_str();
    let is_err = e.is_signed_error_enum();
    emit_doc_comments(out, "", e.doc.as_deref());
    writeln!(out, "#[repr({repr})]");
    writeln!(
        out,
        "#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]"
    );
    writeln!(out, "pub enum {name} {{");
    for (idx, v) in e.variants.iter().enumerate() {
        emit_doc_comments(out, "    ", v.doc.as_deref());
        if idx == 0 {
            writeln!(out, "    #[default]");
        }
        writeln!(out, "    {} = {},", v.name, v.value);
    }
    writeln!(out, "}}");
    writeln!(out);
    writeln!(out, "impl {name} {{");
    writeln!(out, "    #[inline]");
    writeln!(out, "    pub const fn to_{repr}(self) -> {repr} {{");
    writeln!(out, "        self as {repr}");
    writeln!(out, "    }}");
    writeln!(out);
    writeln!(out, "    #[inline]");
    writeln!(
        out,
        "    pub const fn from_{repr}(raw: {repr}) -> ::core::option::Option<Self> {{"
    );
    writeln!(out, "        match raw {{");
    for v in &e.variants {
        writeln!(out, "            {} => ::core::option::Option::Some(Self::{}),", v.value, v.name);
    }
    writeln!(out, "            _ => ::core::option::Option::None,");
    writeln!(out, "        }}");
    writeln!(out, "    }}");
    if uses_legacy && !is_err && repr != "u32" {
        writeln!(out);
        writeln!(out, "    #[inline]");
        writeln!(out, "    pub const fn to_u32(self) -> u32 {{ self as u32 }}");
        writeln!(out, "    #[inline]");
        writeln!(out, "    pub const fn from_u32(raw: u32) -> ::core::option::Option<Self> {{");
        writeln!(out, "        if raw > {repr}::MAX as u32 {{ return ::core::option::Option::None; }}");
        writeln!(out, "        Self::from_{repr}(raw as {repr})");
        writeln!(out, "    }}");
    }
    if is_err {
        let fallback = e
            .variants
            .iter()
            .find(|v| matches!(v.name.as_str(), "Internal" | "InternalError" | "Codec" | "Unsupported"))
            .or_else(|| e.variants.first())
            .map_or("Unsupported", |v| v.name.as_str());
        let cancelled = e.variants.iter().find(|v| v.name == "Cancelled").map(|v| v.name.as_str());
        let unsupported = e.variants.iter().find(|v| v.name == "Unsupported").map(|v| v.name.as_str());
        writeln!(out);
        writeln!(out, "    #[inline]");
        writeln!(out, "    pub const fn from_status_code(raw: i32) -> Self {{");
        writeln!(out, "        if let ::core::option::Option::Some(v) = Self::from_i32(raw) {{ return v; }}");
        if let Some(c) = cancelled {
            writeln!(out, "        if raw == nve_abi::NveModStatus::Cancelled.as_i32() {{ return Self::{c}; }}");
        }
        if let Some(u) = unsupported {
            writeln!(out, "        if raw == nve_abi::NveModStatus::Unsupported.as_i32() {{ return Self::{u}; }}");
        }
        writeln!(out, "        Self::{fallback}");
        writeln!(out, "    }}");
    }
    if has_direct {
        let (put_fn, read_fn) = match repr {
            "u8" => ("put_u8", "read_u8"),
            "u16" => ("put_u16", "read_u16"),
            "i32" => ("put_i32", "read_i32"),
            _ => ("put_u32", "read_u32"),
        };
        writeln!(out);
        writeln!(out, "    #[inline]");
        writeln!(out, "    pub fn encode_wire(&self, w: &mut impl nve_abi::codec::ByteSink) -> {RESULT}<(), nve_abi::codec::CodecError> {{");
        writeln!(out, "        nve_abi::codec::ByteSink::{put_fn}(w, self.to_{repr}())");
        writeln!(out, "    }}");
        writeln!(out);
        writeln!(out, "    #[inline]");
        writeln!(out, "    pub fn decode_wire(r: &mut nve_abi::codec::ByteReader<'_>) -> {RESULT}<Self, nve_abi::codec::CodecError> {{");
        writeln!(out, "        let raw = r.{read_fn}()?;");
        writeln!(out, "        Self::from_{repr}(raw).ok_or(nve_abi::codec::CodecError::BadEnum {{ ty: \"{name}\", raw: raw as i64 }})");
        writeln!(out, "    }}");
    }
    writeln!(out, "}}");
    writeln!(out);
    if is_err {
        writeln!(out, "impl ::core::fmt::Display for {name} {{");
        writeln!(out, "    fn fmt(&self, f: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {{");
        writeln!(out, "        ::core::fmt::Debug::fmt(self, f)");
        writeln!(out, "    }}");
        writeln!(out, "}}");
        writeln!(out, "impl ::std::error::Error for {name} {{}}");
        writeln!(out);
    }
    if uses_legacy && !is_err {
        writeln!(out, "nve_abi::hybrid_enum_codec!({name});");
        writeln!(out);
    }
}

pub(super) fn emit_rust_struct(
    out: &mut CodeWriter,
    s: &HybridStructSpec,
    spec: &HybridFileSpec,
    codec: &CodecSupport<'_>,
    uses_legacy: bool,
    has_direct: bool,
) {
    let name = &s.name;
    // C-only records (unions, raw pointers, handles) never cross a Rust vtable.
    if !codec.encodes_struct(name) {
        return;
    }
    emit_doc_comments(out, "", s.doc.as_deref());
    let fields: Vec<_> = s
        .fields
        .iter()
        .map(|f| RecordField {
            ident: rust_ident(&f.name),
            ty: rust_owned_type(&f.ty),
            hybrid: &f.ty,
            doc: f.doc.as_deref(),
        })
        .collect();
    let is_pod = s.is_pod(spec);
    let eq_hash = s.supports_eq_and_hash(spec);
    let derives = match (is_pod, eq_hash) {
        (true, true) => "Debug, Clone, Copy, PartialEq, Eq, Hash",
        (true, false) => "Debug, Clone, Copy, PartialEq",
        (false, true) => "Debug, Clone, PartialEq, Eq, Hash",
        (false, false) => "Debug, Clone, PartialEq",
    };
    let attrs: &[&str] = if is_pod { &["#[repr(C)]"] } else { &[] };
    emit_record_with_default(out, attrs, derives, name, &fields, s.supports_default(spec));
    let struct_ty = HybridType::Struct(name.clone());
    if is_pod && needs_raw(&struct_ty, spec) {
        emit_raw_carrier(out, s, spec);
    }

    if has_direct {
        let w_arg = if s.fields.is_empty() { "_nve_w" } else { "w" };
        let r_arg = if s.fields.is_empty() { "_nve_r" } else { "r" };
        writeln!(out, "{GENERATED_ALLOW_ATTR}");
        writeln!(out, "impl {name} {{");
        writeln!(
            out,
            "    pub fn encode_wire(&self, {w_arg}: &mut impl nve_abi::codec::ByteSink) -> {RESULT}<(), nve_abi::codec::CodecError> {{"
        );
        for f in &s.fields {
            let ident = rust_ident(&f.name);
            emit_wire_encode_stmt(
                out,
                "        ",
                w_arg,
                &format!("&self.{ident}"),
                &f.ty,
                ValAccess::Ref,
            );
        }
        writeln!(out, "        {RESULT}::Ok(())");
        writeln!(out, "    }}");
        writeln!(out);
        writeln!(
            out,
            "    pub fn decode_wire({r_arg}: &mut nve_abi::codec::ByteReader<'_>) -> {RESULT}<Self, nve_abi::codec::CodecError> {{"
        );
        writeln!(out, "        {RESULT}::Ok(Self {{");
        for f in &s.fields {
            let ident = rust_ident(&f.name);
            writeln!(
                out,
                "            {ident}: {},",
                wire_decode_expr(r_arg, &f.ty, spec, false)
            );
        }
        writeln!(out, "        }})");
        writeln!(out, "    }}");
        writeln!(out, "}}");
        writeln!(out);
    }

    if uses_legacy {
        let keys: Vec<&str> = s.fields.iter().map(|f| f.name.as_str()).collect();
        emit_struct_codec(out, name, &keys);
    }
}

/// `HybridStruct` + `HybridCodec` of a record whose fields are spelled `rust_ident(key)`: an
/// `NveBinValue` map keyed by `keys`; the runtime derives the full codec from these two.
pub(super) fn emit_struct_codec(out: &mut CodeWriter, name: &str, keys: &[&str]) {
    let m_arg = if keys.is_empty() { "_m" } else { "m" };
    let fields_arg = if keys.is_empty() { "_fields" } else { "fields" };
    writeln!(out, "impl nve_abi::hybrid::HybridStruct for {name} {{");
    writeln!(
        out,
        "    fn encode_fields(&self, {m_arg}: &mut nve_abi::BinMapWriter<'_>) {{"
    );
    for key in keys {
        writeln!(
            out,
            "        nve_abi::hybrid::HybridCodec::encode_bin(&self.{}, m.key(\"{}\"));",
            rust_ident(key),
            escape_c_like_string(key)
        );
    }
    writeln!(out, "    }}");
    writeln!(out);
    writeln!(
        out,
        "    fn decode_fields({fields_arg}: &impl nve_abi::hybrid::HybridFields) -> {RESULT}<Self, nve_abi::DecodeError> {{"
    );
    writeln!(out, "        Ok(Self {{");
    for key in keys {
        writeln!(
            out,
            "            {}: fields.field(\"{}\")?,",
            rust_ident(key),
            escape_c_like_string(key)
        );
    }
    writeln!(out, "        }})");
    writeln!(out, "    }}");
    writeln!(out, "}}");
    writeln!(out);
    writeln!(out, "nve_abi::hybrid_struct_codec!({name});");
    writeln!(out);
}

/// `NveHybridRaw<Name>`: the C layout of POD struct `Name` with `bool` as `u8` and enums as `u32`,
/// so any bits a C caller passes are valid on entry; `decode` checks them.
fn emit_raw_carrier(out: &mut CodeWriter, s: &HybridStructSpec, spec: &HybridFileSpec) {
    let name = &s.name;
    let raw = format!("NveHybridRaw{name}");
    let fields: Vec<_> = s
        .fields
        .iter()
        .map(|f| RecordField {
            ident: rust_ident(&f.name),
            ty: raw_c_type(&f.ty, spec),
            hybrid: &f.ty,
            doc: None,
        })
        .collect();
    writeln!(
        out,
        "/// C-ABI carrier of [`{name}`]; [`{raw}::decode`] validates it."
    );
    emit_record(out, &["#[repr(C)]"], "Debug, Clone, Copy", &raw, &fields);
    // Same C layout as `name` (`bool` / `u8`, `#[repr(u32)]` enum / `u32`), checked by rustc.
    writeln!(out, "const _: () = {{");
    for probe in ["size_of", "align_of"] {
        writeln!(
            out,
            "    ::core::assert!(::core::mem::{probe}::<{raw}>() == ::core::mem::{probe}::<{name}>());"
        );
    }
    writeln!(out, "}};");
    writeln!(out);

    writeln!(out, "impl {raw} {{");
    writeln!(
        out,
        "    pub fn decode(self) -> {RESULT}<{name}, nve_abi::DecodeError> {{"
    );
    writeln!(out, "        Ok({name} {{");
    for f in &s.fields {
        let field = rust_ident(&f.name);
        let value = format!("self.{field}");
        match raw_decode_expr(&value, &f.ty, spec) {
            Some(expr) => writeln!(out, "            {field}: {expr}?,"),
            None => writeln!(out, "            {field}: {value},"),
        }
    }
    writeln!(out, "        }})");
    writeln!(out, "    }}");
    writeln!(out, "}}");
    writeln!(out);

    writeln!(out, "impl {FROM}<{name}> for {raw} {{");
    writeln!(out, "    fn from(value: {name}) -> Self {{");
    writeln!(out, "        Self {{");
    for f in &s.fields {
        let field = rust_ident(&f.name);
        let expr = raw_encode_expr(&format!("value.{field}"), &f.ty, spec);
        writeln!(out, "            {field}: {expr},");
    }
    writeln!(out, "        }}");
    writeln!(out, "    }}");
    writeln!(out, "}}");
    writeln!(out);
}

/// `NveHybridOpt<T>`: `is_some` crosses as a `u8` and `value` as its raw carrier.
pub(super) fn emit_pod_option_structs(out: &mut CodeWriter, spec: &HybridFileSpec) {
    for (suffix, inner) in spec.collect_pod_option_types(PodOptionScope::Interfaces) {
        let fields = [
            RecordField {
                ident: "is_some".to_owned(),
                ty: "u8".to_owned(),
                hybrid: &HybridType::U8,
                doc: None,
            },
            RecordField {
                ident: "value".to_owned(),
                ty: raw_c_type(&inner, spec),
                hybrid: &inner,
                doc: None,
            },
        ];
        let name = format!("NveHybridOpt{suffix}");
        emit_record(out, &["#[repr(C)]"], "Debug, Clone, Copy", &name, &fields);
    }
}
