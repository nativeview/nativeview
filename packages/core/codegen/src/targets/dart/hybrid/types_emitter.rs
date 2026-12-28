//! Dart hybrid enum & struct emitters (pure Dart, web-safe) with [`GeneratedApi`] recording.

use crate::naming::{dart_ident, escape_dart_single_quoted_string, to_pascal_case};
use crate::schema::api::{GeneratedApi, GeneratedApiKind, write_triple_slash_doc};
use crate::schema::hybrid::{
    HybridAliasSpec, HybridEnumSpec, HybridFileSpec, HybridStructSpec, HybridTaggedEnumSpec,
    HybridTaggedVariantFields, HybridType,
};
use crate::targets::direct_model::spec_has_direct_modules;
use crate::writer::CodeWriter;

use super::defaults::{
    dart_default_value, dart_is_const_expr, dart_struct_is_const, dart_type_has_default,
};
use super::direct::codec::{emit_dart_wire_read, emit_dart_wire_write};
use super::type_helpers::{dart_type, dart_type_non_nullable};
use super::{emit_dart_bin_read, emit_dart_bin_write, named_params};

pub(super) fn emit_dart_handle(
    out: &mut CodeWriter,
    api: &mut GeneratedApi,
    alias: &HybridAliasSpec,
) {
    let name = &alias.name;
    let sig = format!("final class {name} extends NvHandle");
    write_triple_slash_doc(out, "", alias.doc.as_deref());
    writeln!(out, "{sig} {{");
    writeln!(
        out,
        "  {name}(int rawValue, {{NvHandleCloser? closer}}) : super('{name}', rawValue, closer: closer);"
    );
    writeln!(out, "}}");
    writeln!(out);
    api.push(name, GeneratedApiKind::Struct, sig, alias.doc.as_deref());
}

pub(super) fn emit_dart_tagged_enum(
    out: &mut CodeWriter,
    api: &mut GeneratedApi,
    te: &HybridTaggedEnumSpec,
    spec: &HybridFileSpec,
) {
    let name = &te.name;
    let has_direct = spec_has_direct_modules(spec);
    let sig = format!("sealed class {name}");
    write_triple_slash_doc(out, "", te.doc.as_deref());
    writeln!(out, "{sig} {{");
    writeln!(out, "  const {name}();");
    api.push(name, GeneratedApiKind::Enum, sig, te.doc.as_deref());
    if has_direct {
        writeln!(out, "  void encodeWire(WireWriter _nvW);");
        writeln!(out);
        writeln!(out, "  factory {name}.decodeWire(WireReader _nvR) {{");
        writeln!(out, "    _nvR.enterDepth();");
        writeln!(out, "    try {{");
        writeln!(out, "      final _nvTag = _nvR.readU8();");
        writeln!(out, "      switch (_nvTag) {{");
        for v in &te.variants {
            let sub = format!("{name}{}", to_pascal_case(&v.name));
            writeln!(out, "        case {}:", v.tag);
            match &v.fields {
                HybridTaggedVariantFields::Unit => {
                    writeln!(out, "          return const {sub}();");
                }
                HybridTaggedVariantFields::Tuple(tys) => {
                    let mut args = Vec::with_capacity(tys.len());
                    for (i, ty) in tys.iter().enumerate() {
                        let var = format!("_nvV{i}");
                        writeln!(out, "          late final {} {var};", dart_type(ty));
                        emit_dart_wire_read(out, "          ", "_nvR", &var, ty, spec);
                        args.push(var);
                    }
                    writeln!(out, "          return {sub}({});", args.join(", "));
                }
                HybridTaggedVariantFields::Struct(fields) => {
                    let mut args = Vec::with_capacity(fields.len());
                    for (i, f) in fields.iter().enumerate() {
                        let var = format!("_nvF{i}");
                        writeln!(out, "          late final {} {var};", dart_type(&f.ty));
                        emit_dart_wire_read(out, "          ", "_nvR", &var, &f.ty, spec);
                        args.push(format!("{}: {var}", dart_ident(&f.name)));
                    }
                    writeln!(out, "          return {sub}({});", args.join(", "));
                }
            }
        }
        writeln!(out, "        default:");
        writeln!(
            out,
            "          throw WireCodecException('invalid {name} tag: $_nvTag', WireCodecErrorKind.invalidEnum);"
        );
        writeln!(out, "      }}");
        writeln!(out, "    }} finally {{");
        writeln!(out, "      _nvR.leaveDepth();");
        writeln!(out, "    }}");
        writeln!(out, "  }}");
    }
    writeln!(out, "}}");
    writeln!(out);

    for v in &te.variants {
        let sub = format!("{name}{}", to_pascal_case(&v.name));
        let vsig = format!("final class {sub} extends {name}");
        write_triple_slash_doc(out, "", v.doc.as_deref());
        writeln!(out, "{vsig} {{");
        match &v.fields {
            HybridTaggedVariantFields::Unit => {
                writeln!(out, "  const {sub}();");
                if has_direct {
                    writeln!(out, "  @override");
                    writeln!(out, "  void encodeWire(WireWriter _nvW) {{");
                    writeln!(out, "    _nvW.putU8({});", v.tag);
                    writeln!(out, "  }}");
                }
                writeln!(out, "  @override");
                writeln!(out, "  bool operator ==(Object other) => other is {sub};");
                writeln!(out, "  @override");
                writeln!(out, "  int get hashCode => runtimeType.hashCode;");
            }
            HybridTaggedVariantFields::Tuple(tys) => {
                if tys.len() == 1 {
                    writeln!(out, "  final {} value;", dart_type(&tys[0]));
                    writeln!(out, "  const {sub}(this.value);");
                } else {
                    for (i, ty) in tys.iter().enumerate() {
                        writeln!(out, "  final {} v{i};", dart_type(ty));
                    }
                    let params: Vec<String> =
                        (0..tys.len()).map(|i| format!("this.v{i}")).collect();
                    writeln!(out, "  const {sub}({});", params.join(", "));
                }
                if has_direct {
                    writeln!(out, "  @override");
                    writeln!(out, "  void encodeWire(WireWriter _nvW) {{");
                    writeln!(out, "    _nvW.putU8({});", v.tag);
                    if tys.len() == 1 {
                        emit_dart_wire_write(out, "    ", "_nvW", "value", &tys[0], spec);
                    } else {
                        for (i, ty) in tys.iter().enumerate() {
                            emit_dart_wire_write(out, "    ", "_nvW", &format!("v{i}"), ty, spec);
                        }
                    }
                    writeln!(out, "  }}");
                }
                let fspecs: Vec<(String, &HybridType)> = if tys.len() == 1 {
                    vec![("value".to_owned(), &tys[0])]
                } else {
                    tys.iter()
                        .enumerate()
                        .map(|(i, t)| (format!("v{i}"), t))
                        .collect()
                };
                emit_dart_variant_equality(out, &sub, &fspecs);
            }
            HybridTaggedVariantFields::Struct(fields) => {
                for f in fields {
                    writeln!(out, "  final {} {};", dart_type(&f.ty), dart_ident(&f.name));
                }
                let params: Vec<String> = fields
                    .iter()
                    .map(|f| {
                        let fname = dart_ident(&f.name);
                        if matches!(f.ty, HybridType::Optional(_)) {
                            format!("this.{fname}")
                        } else if dart_type_has_default(&f.ty, spec)
                            && dart_is_const_expr(&f.ty, None, spec)
                        {
                            let def = dart_default_value(&f.ty, None, spec);
                            if def == "null" {
                                format!("this.{fname}")
                            } else {
                                format!("this.{fname} = {def}")
                            }
                        } else {
                            format!("required this.{fname}")
                        }
                    })
                    .collect();
                if params.is_empty() {
                    writeln!(out, "  const {sub}();");
                } else {
                    writeln!(out, "  const {sub}({{{}}});", params.join(", "));
                }
                if has_direct {
                    writeln!(out, "  @override");
                    writeln!(out, "  void encodeWire(WireWriter _nvW) {{");
                    writeln!(out, "    _nvW.putU8({});", v.tag);
                    for f in fields {
                        let fname = dart_ident(&f.name);
                        emit_dart_wire_write(out, "    ", "_nvW", &fname, &f.ty, spec);
                    }
                    writeln!(out, "  }}");
                }
                let fspecs: Vec<(String, &HybridType)> = fields
                    .iter()
                    .map(|f| (dart_ident(&f.name), &f.ty))
                    .collect();
                emit_dart_variant_equality(out, &sub, &fspecs);
            }
        }
        writeln!(out, "}}");
        writeln!(out);
        api.push_member(
            name,
            &sub,
            GeneratedApiKind::Variant,
            vsig,
            v.doc.as_deref(),
        );
    }
}

fn emit_dart_variant_equality(out: &mut CodeWriter, cls: &str, fields: &[(String, &HybridType)]) {
    let mut eq_parts = Vec::with_capacity(fields.len());
    let mut hash_parts = Vec::with_capacity(fields.len());
    for (fname, ty) in fields {
        match ty {
            HybridType::Vec(_) | HybridType::FixedArray { .. } | HybridType::Bytes => {
                eq_parts.push(format!(
                    "({fname}.length == other.{fname}.length && Iterable<int>.generate({fname}.length).every((i) => {fname}[i] == other.{fname}[i]))"
                ));
                hash_parts.push(format!("Object.hashAll({fname})"));
            }
            _ => {
                eq_parts.push(format!("{fname} == other.{fname}"));
                hash_parts.push(fname.clone());
            }
        }
    }
    writeln!(out, "  @override");
    if eq_parts.is_empty() {
        writeln!(out, "  bool operator ==(Object other) => other is {cls};");
    } else {
        writeln!(
            out,
            "  bool operator ==(Object other) => identical(this, other) || (other is {cls} && {});",
            eq_parts.join(" && ")
        );
    }
    writeln!(out, "  @override");
    match hash_parts.len() {
        0 => writeln!(out, "  int get hashCode => runtimeType.hashCode;"),
        1 => writeln!(
            out,
            "  int get hashCode => Object.hash(runtimeType, {});",
            hash_parts[0]
        ),
        _ => writeln!(
            out,
            "  int get hashCode => Object.hashAll(<Object?>[runtimeType, {}]);",
            hash_parts.join(", ")
        ),
    }
}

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
        let sep = if idx + 1 == e.variants.len() {
            ";"
        } else {
            ","
        };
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
        writeln!(
            out,
            "    {} => {}.{},",
            v.value,
            e.name,
            dart_ident(&v.name)
        );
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
    let is_const = dart_struct_is_const(s, spec);
    let const_kw = if is_const { "const " } else { "" };
    let (open, close) = named_params(s.fields.is_empty());
    write!(out, "  {const_kw}{}({open}", s.name);
    let mut non_const_inits: Vec<String> = Vec::new();
    for f in &s.fields {
        let fname = dart_ident(&f.name);
        if matches!(f.ty, HybridType::Optional(_)) {
            write!(out, "this.{fname}, ");
        } else if !dart_type_has_default(&f.ty, spec) {
            write!(out, "required this.{fname}, ");
        } else if dart_is_const_expr(&f.ty, None, spec) {
            let def = dart_default_value(&f.ty, None, spec);
            if def == "null" {
                write!(out, "this.{fname}, ");
            } else {
                write!(out, "this.{fname} = {def}, ");
            }
        } else {
            write!(out, "{}? {fname}, ", dart_type_non_nullable(&f.ty));
            let def = dart_default_value(&f.ty, None, spec);
            non_const_inits.push(format!("{fname} = {fname} ?? {def}"));
        }
    }
    if non_const_inits.is_empty() {
        writeln!(out, "{close});");
    } else {
        writeln!(out, "{close}) : {};", non_const_inits.join(", "));
    }

    let supports_bin = crate::targets::struct_supports_bin_codec(s, spec);
    if supports_bin {
        writeln!(out);
        writeln!(out, "  void encodeBin(BinWriter _nvW) {{");
        writeln!(
            out,
            "    final _nvMark = _nvW.beginMap({});",
            s.fields.len()
        );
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
        if s.fields.is_empty() && is_const {
            writeln!(out, "    return const {}();", s.name);
        } else {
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
        }
        writeln!(out, "  }}");
    }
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
        if s.fields.is_empty() && is_const {
            writeln!(out, "    return const {}();", s.name);
        } else {
            writeln!(out, "    return {}(", s.name);
            for (idx, f) in s.fields.iter().enumerate() {
                let fname = dart_ident(&f.name);
                writeln!(out, "      {fname}: _nvF{idx},");
            }
            writeln!(out, "    );");
        }
        writeln!(out, "  }}");
    }
    writeln!(out, "}}");
    writeln!(out);
}
