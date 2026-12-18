//! C++20 hybrid enum, serializable handle (EXT-4), and tagged union (EXT-5) emitters with
//! [`GeneratedApi`] recording.

use crate::naming::cpp_ident;
use crate::schema::api::{GeneratedApi, GeneratedApiKind, write_triple_slash_doc};
use crate::schema::hybrid::{
    HybridAliasSpec, HybridEnumSpec, HybridFileSpec, HybridTaggedEnumSpec,
    HybridTaggedVariantFields,
};
use crate::targets::direct_model::enum_repr_c_type;
use crate::writer::CodeWriter;

use super::direct::codec::{emit_cpp_wire_read, emit_cpp_wire_write};
use super::type_helpers::cpp_owned_type;

pub(super) fn emit_cpp_enum(
    out: &mut CodeWriter,
    api: &mut GeneratedApi,
    e: &HybridEnumSpec,
    has_direct: bool,
) {
    let c_repr = enum_repr_c_type(e.repr_str());
    let suffix = if e.repr_str() == "i32" { "" } else { "u" };
    let sig = format!("enum class {} : {c_repr}", e.name);
    write_triple_slash_doc(out, "", e.doc.as_deref());
    writeln!(out, "{sig} {{");
    api.push(&e.name, GeneratedApiKind::Enum, sig, e.doc.as_deref());
    for v in &e.variants {
        let vsig = format!("{} = {}{suffix}", v.name, v.value);
        write_triple_slash_doc(out, "  ", v.doc.as_deref());
        writeln!(out, "  {vsig},");
        api.push_member(&e.name, &v.name, GeneratedApiKind::Variant, vsig, v.doc.as_deref());
    }
    writeln!(out, "}};");
    writeln!(out);
    writeln!(
        out,
        "[[nodiscard]] inline bool is_valid_{}(NvHybrid{} raw) noexcept {{",
        e.name, e.name
    );
    writeln!(out, "  switch (raw) {{");
    for v in &e.variants {
        writeln!(out, "    case {}{suffix}:", v.value);
    }
    writeln!(out, "      return true;");
    writeln!(out, "    default: return false;");
    writeln!(out, "  }}");
    writeln!(out, "}}");
    writeln!(out);
    writeln!(
        out,
        "[[nodiscard]] inline {} decode_{}(NvHybrid{} raw) {{",
        e.name, e.name, e.name
    );
    if has_direct {
        writeln!(
            out,
            "  if (!is_valid_{}(raw)) throw nv::host::DirectError(NV_MOD_CODEC, \"invalid enum discriminant for {}\");",
            e.name, e.name
        );
    } else {
        writeln!(
            out,
            "  if (!is_valid_{}(raw)) throw std::invalid_argument(\"invalid enum discriminant for {}\");",
            e.name, e.name
        );
    }
    writeln!(out, "  return static_cast<{}>(raw);", e.name);
    writeln!(out, "}}");
    writeln!(out);
}

/// Emits a zero-alloc move-only RAII `nv::host::Handle<Tag>` alias (EXT-4).
pub(super) fn emit_cpp_handle(
    out: &mut CodeWriter,
    api: &mut GeneratedApi,
    alias: &HybridAliasSpec,
) {
    let name = &alias.name;
    let tag = format!("{name}Tag");
    write_triple_slash_doc(out, "", alias.doc.as_deref());
    writeln!(out, "struct {tag} {{");
    writeln!(out, "  static constexpr const char* kName = \"{name}\";");
    writeln!(out, "}};");
    let sig = format!("using {name} = nv::host::Handle<{tag}>");
    writeln!(out, "{sig};");
    writeln!(out);
    api.push(name, GeneratedApiKind::Struct, sig, alias.doc.as_deref());
}

/// Emits the C++20 `std::variant`-backed tagged union declaration (EXT-5).
/// Out-of-line `encode_wire` / `decode_wire` definitions are emitted after all structs & tagged
/// enums via [`emit_cpp_tagged_enum_wire_impl`] so recursive and mutually recursive types compile.
pub(super) fn emit_cpp_tagged_enum_decl(
    out: &mut CodeWriter,
    api: &mut GeneratedApi,
    te: &HybridTaggedEnumSpec,
    has_direct: bool,
) {
    let name = &te.name;
    let sig = format!("struct {name}");
    write_triple_slash_doc(out, "", te.doc.as_deref());
    writeln!(out, "{sig} {{");
    api.push(name, GeneratedApiKind::Enum, sig, te.doc.as_deref());

    let mut variant_types = Vec::with_capacity(te.variants.len());
    for v in &te.variants {
        let vname = cpp_ident(&v.name);
        variant_types.push(vname.clone());
        write_triple_slash_doc(out, "  ", v.doc.as_deref());
        match &v.fields {
            HybridTaggedVariantFields::Unit => {
                writeln!(out, "  struct {vname} {{");
                writeln!(out, "    bool operator==(const {vname}&) const = default;");
                writeln!(out, "  }};");
                api.push_member(
                    name,
                    &vname,
                    GeneratedApiKind::Variant,
                    format!("struct {vname}"),
                    v.doc.as_deref(),
                );
            }
            HybridTaggedVariantFields::Tuple(tys) => {
                writeln!(out, "  struct {vname} {{");
                if tys.len() == 1 {
                    let fty = cpp_owned_type(&tys[0]);
                    writeln!(out, "    {fty} value{{}};");
                } else {
                    for (idx, ty) in tys.iter().enumerate() {
                        let fty = cpp_owned_type(ty);
                        writeln!(out, "    {fty} v{idx}{{}};");
                    }
                }
                writeln!(out, "    bool operator==(const {vname}&) const = default;");
                writeln!(out, "  }};");
                api.push_member(
                    name,
                    &vname,
                    GeneratedApiKind::Variant,
                    format!("struct {vname}"),
                    v.doc.as_deref(),
                );
            }
            HybridTaggedVariantFields::Struct(fields) => {
                writeln!(out, "  struct {vname} {{");
                for f in fields {
                    let fname = cpp_ident(&f.name);
                    let fty = cpp_owned_type(&f.ty);
                    write_triple_slash_doc(out, "    ", f.doc.as_deref());
                    writeln!(out, "    {fty} {fname}{{}};");
                }
                writeln!(out, "    bool operator==(const {vname}&) const = default;");
                writeln!(out, "  }};");
                api.push_member(
                    name,
                    &vname,
                    GeneratedApiKind::Variant,
                    format!("struct {vname}"),
                    v.doc.as_deref(),
                );
            }
        }
    }
    writeln!(out);
    writeln!(out, "  using Variant = std::variant<{}>;", variant_types.join(", "));
    writeln!(out, "  Variant value{{}};");
    writeln!(out);
    writeln!(out, "  {name}() = default;");
    writeln!(out, "  {name}(Variant v) noexcept(std::is_nothrow_move_constructible_v<Variant>) : value(std::move(v)) {{}}");
    for vname in &variant_types {
        writeln!(out, "  {name}({vname} v) : value(std::move(v)) {{}}");
    }
    writeln!(out, "  bool operator==(const {name}&) const = default;");
    if has_direct {
        writeln!(out, "  inline void encode_wire(WireWriter& w) const;");
        writeln!(out, "  [[nodiscard]] static inline {name} decode_wire(WireReader& r);");
    }
    writeln!(out, "}};");
    writeln!(out);
}

/// Emits out-of-line `encode_wire` / `decode_wire` for a tagged union once all referenced types
/// are complete.
pub(super) fn emit_cpp_tagged_enum_wire_impl(
    out: &mut CodeWriter,
    te: &HybridTaggedEnumSpec,
    spec: &HybridFileSpec,
) {
    let name = &te.name;
    writeln!(out, "inline void {name}::encode_wire(WireWriter& w) const {{");
    writeln!(out, "  switch (this->value.index()) {{");
    for (idx, v) in te.variants.iter().enumerate() {
        let vname = cpp_ident(&v.name);
        writeln!(out, "    case {idx}u: {{");
        writeln!(out, "      w.put_u8(static_cast<uint8_t>({}u));", v.tag);
        match &v.fields {
            HybridTaggedVariantFields::Unit => {}
            HybridTaggedVariantFields::Tuple(tys) => {
                writeln!(out, "      const auto& _v = std::get<{vname}>(this->value);");
                if tys.len() == 1 {
                    emit_cpp_wire_write(out, "      ", "w", "_v.value", &tys[0], spec);
                } else {
                    for (fi, ty) in tys.iter().enumerate() {
                        emit_cpp_wire_write(out, "      ", "w", &format!("_v.v{fi}"), ty, spec);
                    }
                }
            }
            HybridTaggedVariantFields::Struct(fields) => {
                writeln!(out, "      const auto& _v = std::get<{vname}>(this->value);");
                for f in fields {
                    let fname = cpp_ident(&f.name);
                    emit_cpp_wire_write(out, "      ", "w", &format!("_v.{fname}"), &f.ty, spec);
                }
            }
        }
        writeln!(out, "      break;");
        writeln!(out, "    }}");
    }
    writeln!(out, "    default:");
    writeln!(out, "      throw DirectError(NV_MOD_CODEC, \"invalid variant index for {name}\");");
    writeln!(out, "  }}");
    writeln!(out, "}}");
    writeln!(out);

    writeln!(out, "inline {name} {name}::decode_wire(WireReader& r) {{");
    writeln!(out, "  {name} out{{}};");
    writeln!(out, "  if (!r.enter_depth()) return out;");
    writeln!(out, "  const uint8_t _tag = r.read_u8();");
    writeln!(out, "  if (r.ok()) {{");
    writeln!(out, "    switch (_tag) {{");
    for v in &te.variants {
        let vname = cpp_ident(&v.name);
        writeln!(out, "      case {}u: {{", v.tag);
        writeln!(out, "        {vname} _v{{}};");
        match &v.fields {
            HybridTaggedVariantFields::Unit => {}
            HybridTaggedVariantFields::Tuple(tys) => {
                if tys.len() == 1 {
                    emit_cpp_wire_read(out, "        ", "r", "_v.value", &tys[0], spec);
                } else {
                    for (fi, ty) in tys.iter().enumerate() {
                        emit_cpp_wire_read(out, "        ", "r", &format!("_v.v{fi}"), ty, spec);
                    }
                }
            }
            HybridTaggedVariantFields::Struct(fields) => {
                for f in fields {
                    let fname = cpp_ident(&f.name);
                    emit_cpp_wire_read(out, "        ", "r", &format!("_v.{fname}"), &f.ty, spec);
                }
            }
        }
        writeln!(out, "        if (r.ok()) out.value = std::move(_v);");
        writeln!(out, "        break;");
        writeln!(out, "      }}");
    }
    writeln!(out, "      default:");
    writeln!(out, "        r.fail(nv::host::WireError::InvalidEnum);");
    writeln!(out, "        break;");
    writeln!(out, "    }}");
    writeln!(out, "  }}");
    writeln!(out, "  r.leave_depth();");
    writeln!(out, "  return out;");
    writeln!(out, "}}");
    writeln!(out);
}
