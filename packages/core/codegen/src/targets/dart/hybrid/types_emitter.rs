//! Dart hybrid enum & struct emitters (pure Dart, web-safe) with [`GeneratedApi`] recording.

use crate::naming::{dart_ident, escape_dart_single_quoted_string};
use crate::schema::api::{GeneratedApi, GeneratedApiKind, write_triple_slash_doc};
use crate::schema::hybrid::{HybridEnumSpec, HybridFileSpec, HybridStructSpec};
use crate::targets::direct_model::spec_has_direct_modules;
use crate::writer::CodeWriter;

use super::direct::codec::{emit_dart_wire_read, emit_dart_wire_write};
use super::type_helpers::{dart_default_value, dart_type};
use super::{emit_dart_bin_read, emit_dart_bin_write, named_params};

pub(super) fn emit_dart_enum(out: &mut CodeWriter, api: &mut GeneratedApi, e: &HybridEnumSpec) {
    write_triple_slash_doc(out, "", e.doc.as_deref());
    writeln!(out, "enum {} {{", e.name);
    api.push(
        &e.name,
        GeneratedApiKind::Enum,
        format!("enum {}", e.name),
        e.doc.as_deref(),
    );
    for (idx, v) in e.variants.iter().enumerate() {
        let vname = dart_ident(&v.name);
        let sep = if idx + 1 == e.variants.len() { ";" } else { "," };
        write_triple_slash_doc(out, "  ", v.doc.as_deref());
        writeln!(out, "  {vname}({}){sep}", v.value);
        api.push_member(
            &e.name,
            &vname,
            GeneratedApiKind::Variant,
            format!("{vname}({})", v.value),
            v.doc.as_deref(),
        );
    }
    writeln!(out, "  final int rawValue;");
    writeln!(out, "  const {}(this.rawValue);", e.name);
    writeln!(
        out,
        "  static {} fromRaw(int raw) => switch (raw) {{",
        e.name
    );
    for v in &e.variants {
        writeln!(out, "    {} => {}.{},", v.value, e.name, dart_ident(&v.name));
    }
    writeln!(
        out,
        "    _ => throw ArgumentError('invalid {} discriminant: $raw'),",
        e.name
    );
    writeln!(out, "  }};");
    writeln!(out, "}}");
    writeln!(out);
}

pub(super) fn emit_dart_struct(
    out: &mut CodeWriter,
    api: &mut GeneratedApi,
    s: &HybridStructSpec,
    spec: &HybridFileSpec,
) {
    write_triple_slash_doc(out, "", s.doc.as_deref());
    writeln!(out, "class {} {{", s.name);
    api.push(
        &s.name,
        GeneratedApiKind::Struct,
        format!("class {}", s.name),
        s.doc.as_deref(),
    );
    for f in &s.fields {
        let fname = dart_ident(&f.name);
        let fty = dart_type(&f.ty);
        write_triple_slash_doc(out, "  ", f.doc.as_deref());
        writeln!(out, "  final {fty} {fname};");
        api.push_member(
            &s.name,
            &fname,
            GeneratedApiKind::Field,
            format!("final {fty} {fname}"),
            f.doc.as_deref(),
        );
    }
    writeln!(out);
    let (open, close) = named_params(s.fields.is_empty());
    write!(out, "  const {}({open}", s.name);
    for f in &s.fields {
        let fname = dart_ident(&f.name);
        if matches!(f.ty, crate::schema::hybrid::HybridType::Optional(_)) {
            write!(out, "this.{fname}, ");
        } else {
            write!(out, "required this.{fname}, ");
        }
    }
    writeln!(out, "{close});");

    writeln!(out);
    writeln!(out, "  void encodeBin(BinWriter _nvW) {{");
    writeln!(out, "    final _nvMark = _nvW.beginMap({});", s.fields.len());
    for f in &s.fields {
        let fname = dart_ident(&f.name);
        let key_lit = escape_dart_single_quoted_string(&f.name);
        writeln!(out, "    _nvW.writeMapKey('{key_lit}');");
        emit_dart_bin_write(out, "    ", "_nvW", &fname, &f.ty);
    }
    writeln!(out, "    _nvW.end(_nvMark);");
    writeln!(out, "  }}");
    writeln!(out);

    writeln!(out, "  factory {}.decodeBin(BinReader _nvR) {{", s.name);
    let defaults: Vec<String> = s
        .fields
        .iter()
        .map(|f| dart_default_value(&f.ty, None, spec))
        .collect();
    for (idx, (f, def)) in s.fields.iter().zip(&defaults).enumerate() {
        let nullable = if def == "null" { "" } else { "?" };
        writeln!(out, "    {}{nullable} _nvF{idx};", dart_type(&f.ty));
    }
    writeln!(out, "    _nvR.readMapScope<void>((_nvCount) {{");
    writeln!(out, "      for (var _nvI = 0; _nvI < _nvCount; _nvI++) {{");
    writeln!(out, "        switch (_nvR.readMapKey()) {{");
    for (idx, f) in s.fields.iter().enumerate() {
        let key_lit = escape_dart_single_quoted_string(&f.name);
        writeln!(out, "          case '{key_lit}':");
        emit_dart_bin_read(out, "            ", "_nvR", &format!("_nvF{idx}"), &f.ty);
    }
    writeln!(out, "          default:");
    writeln!(out, "            _nvR.skipValue();");
    writeln!(out, "        }}");
    writeln!(out, "      }}");
    writeln!(out, "    }});");
    writeln!(out, "    return {}(", s.name);
    for (idx, (f, def)) in s.fields.iter().zip(&defaults).enumerate() {
        let fname = dart_ident(&f.name);
        let fallback = if def == "null" {
            String::new()
        } else {
            format!(" ?? {def}")
        };
        writeln!(out, "      {fname}: _nvF{idx}{fallback},");
    }
    writeln!(out, "    );");
    writeln!(out, "  }}");
    if spec_has_direct_modules(spec) {
        writeln!(out);
        writeln!(out, "  void encodeWire(WireWriter _nvW) {{");
        for f in &s.fields {
            let fname = dart_ident(&f.name);
            emit_dart_wire_write(out, "    ", "_nvW", &fname, &f.ty, spec);
        }
        writeln!(out, "  }}");
        writeln!(out);
        writeln!(out, "  factory {}.decodeWire(WireReader _nvR) {{", s.name);
        for (idx, f) in s.fields.iter().enumerate() {
            writeln!(out, "    late final {} _nvF{idx};", dart_type(&f.ty));
            emit_dart_wire_read(out, "    ", "_nvR", &format!("_nvF{idx}"), &f.ty, spec);
        }
        writeln!(out, "    return {}(", s.name);
        for (idx, f) in s.fields.iter().enumerate() {
            let fname = dart_ident(&f.name);
            writeln!(out, "      {fname}: _nvF{idx},");
        }
        writeln!(out, "    );");
        writeln!(out, "  }}");
    }
    writeln!(out, "}}");
    writeln!(out);
}
