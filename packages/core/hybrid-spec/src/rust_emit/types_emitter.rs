//! Enums, structs, their raw C-ABI carriers (`NvHybridRaw<Name>`), and POD `NvHybridOpt*`
//! options.

use crate::naming::{escape_c_like_string, rust_ident};
use crate::schema::{
    HybridAliasSpec, HybridEnumSpec, HybridFileSpec, HybridStructSpec, HybridTaggedEnumSpec,
    HybridTaggedVariantFields, HybridType, PodOptionScope,
};
use crate::writer::CodeWriter;

use super::emit_doc_comments;
use super::type_map::{
    CodecSupport, DEFAULT, FROM, RESULT, default_expr, needs_manual_default, needs_raw, raw_c_type,
    raw_decode_expr, raw_encode_expr, rust_owned_type,
};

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
        if attr.starts_with("#[repr(") {
            writeln!(out, "{attr}");
        }
    }
    if !emit_default || manual_default {
        writeln!(out, "#[derive({derives})]");
    } else {
        writeln!(out, "#[derive({derives}, Default)]");
    }
    for attr in attrs {
        if !attr.starts_with("#[repr(") {
            writeln!(out, "{attr}");
        }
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
    if has_direct {
        writeln!(
            out,
            "#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, nativeview_abi::ReprEnum, nativeview_abi::NvCodec)]"
        );
        writeln!(out, "#[nativeview_codec(crate_path = \"nativeview_abi::codec\")]");
    } else {
        writeln!(
            out,
            "#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, nativeview_abi::ReprEnum)]"
        );
    }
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
    if is_err {
        let fallback = e
            .variants
            .iter()
            .find(|v| matches!(v.name.as_str(), "Internal" | "InternalError" | "Codec" | "Unsupported"))
            .or_else(|| e.variants.first())
            .map_or("Unsupported", |v| v.name.as_str());
        let cancelled = e.variants.iter().find(|v| v.name == "Cancelled").map(|v| v.name.as_str());
        let unsupported = e.variants.iter().find(|v| v.name == "Unsupported").map(|v| v.name.as_str());
        writeln!(out, "impl {name} {{");
        writeln!(out, "    #[inline]");
        writeln!(out, "    pub const fn from_status_code(raw: i32) -> Self {{");
        writeln!(out, "        if let ::core::option::Option::Some(v) = Self::try_from_i32(raw) {{ return v; }}");
        if let Some(c) = cancelled {
            writeln!(out, "        if raw == nativeview_abi::NvModStatus::Cancelled.as_i32() {{ return Self::{c}; }}");
        }
        if let Some(u) = unsupported {
            writeln!(out, "        if raw == nativeview_abi::NvModStatus::Unsupported.as_i32() {{ return Self::{u}; }}");
        }
        writeln!(out, "        Self::{fallback}");
        writeln!(out, "    }}");
        writeln!(out, "}}");
        writeln!(out);
        writeln!(out, "impl ::core::fmt::Display for {name} {{");
        writeln!(out, "    fn fmt(&self, f: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {{");
        writeln!(out, "        ::core::fmt::Debug::fmt(self, f)");
        writeln!(out, "    }}");
        writeln!(out, "}}");
        writeln!(out, "impl ::std::error::Error for {name} {{}}");
        writeln!(out);
    }
    if uses_legacy && !is_err {
        if repr == "u32" {
            writeln!(out, "nativeview_abi::hybrid_enum_codec!({name});");
        } else {
            writeln!(
                out,
                "nativeview_abi::hybrid_enum_codec!({name}, {repr}, as_{repr}, try_from_{repr});"
            );
        }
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
    let derives = match (is_pod, eq_hash, has_direct) {
        (true, true, true) => "Debug, Clone, Copy, PartialEq, Eq, Hash, nativeview_abi::NvCodec",
        (true, false, true) => "Debug, Clone, Copy, PartialEq, nativeview_abi::NvCodec",
        (false, true, true) => "Debug, Clone, PartialEq, Eq, Hash, nativeview_abi::NvCodec",
        (false, false, true) => "Debug, Clone, PartialEq, nativeview_abi::NvCodec",
        (true, true, false) => "Debug, Clone, Copy, PartialEq, Eq, Hash",
        (true, false, false) => "Debug, Clone, Copy, PartialEq",
        (false, true, false) => "Debug, Clone, PartialEq, Eq, Hash",
        (false, false, false) => "Debug, Clone, PartialEq",
    };
    let attrs: &[&str] = match (is_pod, has_direct) {
        (true, true) => &["#[repr(C)]", "#[nativeview_codec(crate_path = \"nativeview_abi::codec\")]"],
        (true, false) => &["#[repr(C)]"],
        (false, true) => &["#[nativeview_codec(crate_path = \"nativeview_abi::codec\")]"],
        (false, false) => &[],
    };
    emit_record_with_default(out, attrs, derives, name, &fields, s.supports_default(spec));
    if is_pod {
        emit_pod_layout_assertions(out, s);
    }
    let struct_ty = HybridType::Struct(name.clone());
    if is_pod && needs_raw(&struct_ty, spec) {
        emit_raw_carrier(out, s, spec);
    }

    if uses_legacy {
        let keys: Vec<&str> = s.fields.iter().map(|f| f.name.as_str()).collect();
        emit_struct_codec(out, name, &keys);
    }
}

/// Emits compile-time Rust `size_of`/`offset_of!` assertions for POD `#[nv_hybrid_struct]` items
/// declaring explicit `size`/`size_64` or per-field `#[offset]`/`#[offset64]` locks.
fn emit_pod_layout_assertions(out: &mut CodeWriter, s: &HybridStructSpec) {
    let has_any = s.expected_size.is_some()
        || s.expected_size_64.is_some()
        || s.fields.iter().any(|f| f.offset.is_some() || f.offset_64.is_some());
    if !has_any {
        return;
    }
    let name = &s.name;
    writeln!(out, "const _: () = {{");
    if let Some(sz) = s.expected_size {
        writeln!(out, "    ::core::assert!(::core::mem::size_of::<{name}>() == {sz});");
    }
    if let Some(sz64) = s.expected_size_64 {
        writeln!(out, "    #[cfg(target_pointer_width = \"64\")]");
        writeln!(out, "    ::core::assert!(::core::mem::size_of::<{name}>() == {sz64});");
    }
    for f in &s.fields {
        let field = rust_ident(&f.name);
        if let Some(off) = f.offset {
            writeln!(
                out,
                "    ::core::assert!(::core::mem::offset_of!({name}, {field}) == {off});"
            );
        }
        if let Some(off64) = f.offset_64 {
            writeln!(out, "    #[cfg(target_pointer_width = \"64\")]");
            writeln!(
                out,
                "    ::core::assert!(::core::mem::offset_of!({name}, {field}) == {off64});"
            );
        }
    }
    writeln!(out, "}};");
    writeln!(out);
}

/// `HybridStruct` + `HybridCodec` of a record whose fields are spelled `rust_ident(key)`: an
/// `NvBinValue` map keyed by `keys`; the runtime derives the full codec from these two.
pub(super) fn emit_struct_codec(out: &mut CodeWriter, name: &str, keys: &[&str]) {
    let m_arg = if keys.is_empty() { "_m" } else { "m" };
    let fields_arg = if keys.is_empty() { "_fields" } else { "fields" };
    writeln!(out, "impl nativeview_abi::hybrid::HybridStruct for {name} {{");
    writeln!(
        out,
        "    fn encode_fields(&self, {m_arg}: &mut nativeview_abi::BinMapWriter<'_>) {{"
    );
    for key in keys {
        writeln!(
            out,
            "        nativeview_abi::hybrid::HybridCodec::encode_bin(&self.{}, m.key(\"{}\"));",
            rust_ident(key),
            escape_c_like_string(key)
        );
    }
    writeln!(out, "    }}");
    writeln!(out);
    writeln!(
        out,
        "    fn decode_fields({fields_arg}: &impl nativeview_abi::hybrid::HybridFields) -> {RESULT}<Self, nativeview_abi::DecodeError> {{"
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
    writeln!(out, "nativeview_abi::hybrid_struct_codec!({name});");
    writeln!(out);
}

/// `NvHybridRaw<Name>`: the C layout of POD struct `Name` with `bool` as `u8` and enums as `u32`,
/// so any bits a C caller passes are valid on entry; `decode` checks them.
fn emit_raw_carrier(out: &mut CodeWriter, s: &HybridStructSpec, spec: &HybridFileSpec) {
    let name = &s.name;
    let raw = format!("NvHybridRaw{name}");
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
        "    pub fn decode(self) -> {RESULT}<{name}, nativeview_abi::DecodeError> {{"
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

/// `NvHybridOpt<T>`: `is_some` crosses as a `u8` and `value` as its raw carrier.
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
        let name = format!("NvHybridOpt{suffix}");
        emit_record(out, &["#[repr(C)]"], "Debug, Clone, Copy", &name, &fields);
    }
}

/// Emits a `#[repr(transparent)]` serializable `u64` handle wrapper (`EXT-4`) with zero-alloc
/// non-zero wire validation.
pub(super) fn emit_rust_handle(out: &mut CodeWriter, alias: &HybridAliasSpec, has_direct: bool) {
    if !alias.is_serializable_handle() {
        return;
    }
    let name = &alias.name;
    emit_doc_comments(out, "", alias.doc.as_deref());
    writeln!(out, "#[repr(transparent)]");
    writeln!(
        out,
        "#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]"
    );
    writeln!(out, "pub struct {name}(pub u64);");
    writeln!(out);
    writeln!(out, "impl {name} {{");
    writeln!(out, "    /// Null / closed handle sentinel (`0`).");
    writeln!(out, "    pub const NULL: Self = Self(0);");
    writeln!(out);
    writeln!(
        out,
        "    /// Wraps a non-zero raw handle ID, returning `None` for `0`."
    );
    writeln!(out, "    #[inline(always)]");
    writeln!(
        out,
        "    pub const fn from_raw(raw: u64) -> ::core::option::Option<Self> {{"
    );
    writeln!(
        out,
        "        if raw == 0 {{ ::core::option::Option::None }} else {{ ::core::option::Option::Some(Self(raw)) }}"
    );
    writeln!(out, "    }}");
    writeln!(out);
    writeln!(out, "    /// Returns the raw `u64` handle ID.");
    writeln!(out, "    #[inline(always)]");
    writeln!(out, "    pub const fn raw(self) -> u64 {{");
    writeln!(out, "        self.0");
    writeln!(out, "    }}");
    writeln!(out);
    writeln!(out, "    /// True when the raw ID is `0`.");
    writeln!(out, "    #[inline(always)]");
    writeln!(out, "    pub const fn is_null(self) -> bool {{");
    writeln!(out, "        self.0 == 0");
    writeln!(out, "    }}");
    writeln!(out, "}}");
    writeln!(out);
    if has_direct {
        writeln!(out, "impl nativeview_abi::codec::NvEncode for {name} {{");
        writeln!(out, "    #[inline]");
        writeln!(
            out,
            "    fn encode<W: nativeview_abi::codec::ByteSink + ?Sized>(&self, w: &mut W) -> {RESULT}<(), nativeview_abi::codec::CodecError> {{"
        );
        writeln!(out, "        if self.0 == 0 {{");
        writeln!(
            out,
            "            return {RESULT}::Err(nativeview_abi::codec::CodecError::BadEnum {{ ty: \"{name}\", raw: 0 }});"
        );
        writeln!(out, "        }}");
        writeln!(out, "        w.put_u64(self.0)");
        writeln!(out, "    }}");
        writeln!(out, "}}");
        writeln!(out);
        writeln!(out, "impl nativeview_abi::codec::NvDecode for {name} {{");
        writeln!(out, "    const MIN_ENCODED_BYTES: usize = 8;");
        writeln!(out, "    #[inline]");
        writeln!(
            out,
            "    fn decode(r: &mut nativeview_abi::codec::ByteReader<'_>) -> {RESULT}<Self, nativeview_abi::codec::CodecError> {{"
        );
        writeln!(out, "        let raw = r.read_u64()?;");
        writeln!(
            out,
            "        Self::from_raw(raw).ok_or(nativeview_abi::codec::CodecError::BadEnum {{ ty: \"{name}\", raw: 0 }})"
        );
        writeln!(out, "    }}");
        writeln!(out, "}}");
        writeln!(out);
    }
}

/// Emits an algebraic tagged union (`#[nv_hybrid_tagged_enum]`, EXT-5) with `#[derive(NvCodec)]`
/// and explicit `#[nativeview_codec(tag = N)]` wire tags.
pub(super) fn emit_rust_tagged_enum(
    out: &mut CodeWriter,
    te: &HybridTaggedEnumSpec,
    spec: &HybridFileSpec,
    codec: &CodecSupport<'_>,
    has_direct: bool,
) {
    if !codec.encodes_tagged_enum(&te.name) {
        return;
    }
    let name = &te.name;
    let eq_hash = te.supports_eq_and_hash(spec);
    emit_doc_comments(out, "", te.doc.as_deref());
    let derives = match (eq_hash, has_direct) {
        (true, true) => "Debug, Clone, PartialEq, Eq, Hash, nativeview_abi::NvCodec",
        (false, true) => "Debug, Clone, PartialEq, nativeview_abi::NvCodec",
        (true, false) => "Debug, Clone, PartialEq, Eq, Hash",
        (false, false) => "Debug, Clone, PartialEq",
    };
    writeln!(out, "#[derive({derives})]");
    if has_direct {
        writeln!(
            out,
            "#[nativeview_codec(crate_path = \"nativeview_abi::codec\")]"
        );
    }
    writeln!(out, "pub enum {name} {{");
    for v in &te.variants {
        emit_doc_comments(out, "    ", v.doc.as_deref());
        if has_direct {
            writeln!(out, "    #[nativeview_codec(tag = {})]", v.tag);
        }
        match &v.fields {
            HybridTaggedVariantFields::Unit => {
                writeln!(out, "    {},", v.name);
            }
            HybridTaggedVariantFields::Tuple(tys) => {
                let parts: Vec<String> = tys.iter().map(rust_owned_type).collect();
                writeln!(out, "    {}({}),", v.name, parts.join(", "));
            }
            HybridTaggedVariantFields::Struct(fields) => {
                writeln!(out, "    {} {{", v.name);
                for f in fields {
                    emit_doc_comments(out, "        ", f.doc.as_deref());
                    writeln!(
                        out,
                        "        {}: {},",
                        rust_ident(&f.name),
                        rust_owned_type(&f.ty)
                    );
                }
                writeln!(out, "    }},");
            }
        }
    }
    writeln!(out, "}}");
    writeln!(out);
}
