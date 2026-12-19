use crate::schema::api::{GeneratedApi, GeneratedApiKind, write_triple_slash_doc};
use crate::writer::CodeWriter;

use super::bin_emitter::emit_cpp_struct_codec;
use super::direct::cpp::emitter::emit_cpp_direct_module;
use super::direct::codec::{emit_cpp_struct_wire_decls, emit_cpp_struct_wire_methods};
use super::type_helpers::*;
use super::*;

pub(super) fn emit_cpp_struct(
    out: &mut CodeWriter,
    api: &mut GeneratedApi,
    s: &HybridStructSpec,
    spec: &HybridFileSpec,
) {
    write_triple_slash_doc(out, "", s.doc.as_deref());
    writeln!(out, "struct {} {{", s.name);
    api.push(&s.name, GeneratedApiKind::Struct, format!("struct {}", s.name), s.doc.as_deref());
    for f in &s.fields {
        let fname = cpp_ident(&f.name);
        let fty = cpp_owned_type(&f.ty);
        write_triple_slash_doc(out, "  ", f.doc.as_deref());
        writeln!(out, "  {fty} {fname}{{}};");
        api.push_member(
            &s.name,
            &fname,
            GeneratedApiKind::Field,
            format!("{fty} {fname}"),
            f.doc.as_deref(),
        );
    }
    writeln!(out);

    if s.is_pod(spec) {
        writeln!(out, "  NvHybrid{} to_abi() const noexcept {{", s.name);
        writeln!(out, "    NvHybrid{} raw{{}};", s.name);
        for f in &s.fields {
            let (dst, src) = (
                format!("raw.{}", c_field_ident(&f.name)),
                format!("this->{}", cpp_ident(&f.name)),
            );
            emit_cpp_abi_copy(out, "    ", &dst, &src, &f.ty, AbiDirection::ToAbi, 0);
        }
        writeln!(out, "    return raw;");
        writeln!(out, "  }}");
        writeln!(out);

        writeln!(
            out,
            "  static {} from_abi(const NvHybrid{}& raw) {{",
            s.name, s.name
        );
        writeln!(out, "    {} out{{}};", s.name);
        for f in &s.fields {
            let (dst, src) = (
                format!("out.{}", cpp_ident(&f.name)),
                format!("raw.{}", c_field_ident(&f.name)),
            );
            emit_cpp_abi_copy(out, "    ", &dst, &src, &f.ty, AbiDirection::FromAbi, 0);
        }
        writeln!(out, "    return out;");
        writeln!(out, "  }}");
        writeln!(out);
    }

    if !s.is_union {
        if spec.tagged_enums.is_empty() {
            writeln!(out, "  bool operator==(const {}&) const = default;", s.name);
        } else {
            writeln!(out, "  inline bool operator==(const {}&) const;", s.name);
        }
    }
    if spec_has_direct_modules(spec) {
        if spec.tagged_enums.is_empty() {
            emit_cpp_struct_wire_methods(out, s, spec);
        } else {
            emit_cpp_struct_wire_decls(out, s);
        }
    }
    if crate::targets::struct_supports_bin_codec(s, spec) {
        emit_cpp_struct_codec(out, s);
    }
    writeln!(out, "}};");
    writeln!(out);
}

pub(super) fn emit_cpp_module(
    out: &mut CodeWriter,
    api: &mut GeneratedApi,
    m: &HybridModuleSpec,
    spec: &HybridFileSpec,
) {
    emit_cpp_direct_module(out, api, m, spec);
}

pub(super) fn emit_cpp_view(out: &mut CodeWriter, v: &HybridViewSpec) {
    let pascal = to_pascal_case(&v.name);

    // Props struct
    writeln!(out, "struct {pascal}Props {{");
    for p in &v.props {
        let pname = cpp_ident(&p.name);
        let def = cpp_prop_default_initializer(&p.ty, p.default_value.as_ref());
        writeln!(out, "  {} {pname} = {def};", cpp_owned_type(&p.ty));
    }
    writeln!(out, "}};");
    writeln!(out);

    // Event structs
    for ev in &v.events {
        let ev_pascal = to_pascal_case(&ev.name);
        writeln!(out, "struct {pascal}{ev_pascal}Event {{");
        for param in &ev.params {
            let pname = cpp_ident(&param.name);
            writeln!(out, "  {} {pname}{{}};", cpp_owned_type(&param.ty));
        }
        writeln!(out, "}};");
        writeln!(out);
    }
}
