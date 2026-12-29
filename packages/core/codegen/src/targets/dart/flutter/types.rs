//! Dart type, enum, struct, event class, default literal, and dynamic value codec helpers
//! for `export_flutter`.

use crate::naming::{dart_ident, escape_dart_single_quoted_string, to_camel_case};
use crate::schema::hybrid::{
    DefaultLiteral, HybridEnumSpec, HybridEventSpec, HybridFileSpec, HybridPropSpec,
    HybridStructSpec, HybridType,
};
use crate::targets::export_common::event_stem_pascal;
use crate::writer::CodeWriter;

pub(super) fn emit_dart_enum(out: &mut CodeWriter, e: &HybridEnumSpec) {
    writeln!(out, "enum {} {{", e.name);
    for (i, v) in e.variants.iter().enumerate() {
        let sep = if i + 1 == e.variants.len() { ";" } else { "," };
        writeln!(out, "  {}({}){sep}", dart_ident(&to_camel_case(&v.name)), v.value);
    }
    writeln!(out);
    writeln!(out, "  final int rawValue;");
    writeln!(out, "  const {}(this.rawValue);", e.name);
    writeln!(
        out,
        "  static {} fromRaw(int raw) => values.firstWhere((e) => e.rawValue == raw, orElse: () => values.first);",
        e.name
    );
    writeln!(out, "}}");
    writeln!(out);
}

pub(super) fn emit_dart_struct(out: &mut CodeWriter, file: &HybridFileSpec, s: &HybridStructSpec) {
    writeln!(out, "class {} {{", s.name);
    for f in &s.fields {
        let fname = dart_ident(&to_camel_case(&f.name));
        writeln!(out, "  final {} {fname};", dart_type(&f.ty));
    }
    writeln!(out);
    writeln!(out, "  const {}({{", s.name);
    for f in &s.fields {
        let fname = dart_ident(&to_camel_case(&f.name));
        if matches!(f.ty, HybridType::Optional(_)) {
            writeln!(out, "    this.{fname},");
        } else {
            writeln!(out, "    required this.{fname},");
        }
    }
    writeln!(out, "  }});");
    writeln!(out);
    writeln!(out, "  Map<String, Object?> toValue() => <String, Object?>{{");
    for f in &s.fields {
        let fname = dart_ident(&to_camel_case(&f.name));
        writeln!(
            out,
            "    '{}': {},",
            escape_dart_single_quoted_string(&f.name),
            dart_encode_expr(&fname, &f.ty)
        );
    }
    writeln!(out, "  }};");
    writeln!(out);
    writeln!(out, "  factory {}.fromValue(Object? value) {{", s.name);
    writeln!(
        out,
        "    final m = value is Map<Object?, Object?> ? value : const <Object?, Object?>{{}};"
    );
    writeln!(out, "    return {}(", s.name);
    for f in &s.fields {
        let fname = dart_ident(&to_camel_case(&f.name));
        let key = escape_dart_single_quoted_string(&f.name);
        writeln!(
            out,
            "      {fname}: {},",
            dart_from_value_expr(file, &key, &f.ty)
        );
    }
    writeln!(out, "    );");
    writeln!(out, "  }}");
    writeln!(out, "}}");
    writeln!(out);
}

pub(super) fn dart_event_class_name(comp_name: &str, ev: &HybridEventSpec) -> String {
    format!("{comp_name}{}Event", event_stem_pascal(&ev.name))
}

pub(super) fn emit_dart_event_class(
    out: &mut CodeWriter,
    file: &HybridFileSpec,
    comp_name: &str,
    ev: &HybridEventSpec,
) {
    if ev.params.is_empty() {
        return;
    }
    let cls = dart_event_class_name(comp_name, ev);
    writeln!(out, "class {cls} {{");
    for p in &ev.params {
        let pname = dart_ident(&to_camel_case(&p.name));
        writeln!(out, "  final {} {pname};", dart_type(&p.ty));
    }
    writeln!(out);
    writeln!(out, "  const {cls}({{");
    for p in &ev.params {
        let pname = dart_ident(&to_camel_case(&p.name));
        if matches!(p.ty, HybridType::Optional(_)) {
            writeln!(out, "    this.{pname},");
        } else {
            writeln!(out, "    required this.{pname},");
        }
    }
    writeln!(out, "  }});");
    writeln!(out);
    writeln!(out, "  factory {cls}.fromValue(Object? value) {{");
    writeln!(
        out,
        "    final m = value is Map<Object?, Object?> ? value : const <Object?, Object?>{{}};"
    );
    writeln!(out, "    return {cls}(");
    for p in &ev.params {
        let pname = dart_ident(&to_camel_case(&p.name));
        let key = escape_dart_single_quoted_string(&p.name);
        writeln!(
            out,
            "      {pname}: {},",
            dart_from_value_expr(file, &key, &p.ty)
        );
    }
    writeln!(out, "    );");
    writeln!(out, "  }}");
    writeln!(out, "}}");
    writeln!(out);
}

fn dart_from_value_expr(file: &HybridFileSpec, key: &str, ty: &HybridType) -> String {
    dart_decode_value(file, &format!("m['{key}']"), ty, 0)
}

fn dart_decode_value(
    file: &HybridFileSpec,
    expr: &str,
    ty: &HybridType,
    depth: usize,
) -> String {
    let opt = matches!(ty, HybridType::Optional(_));
    let inner = match ty {
        HybridType::Optional(i) => i.as_ref(),
        o => o,
    };
    let v = format!("v{depth}");
    let (pattern, fallback) = match inner {
        HybridType::Bool => (format!("final bool {v} => {v}"), "false".to_owned()),
        HybridType::U8
        | HybridType::U16
        | HybridType::Usize
        | HybridType::I32
        | HybridType::U32
        | HybridType::I64
        | HybridType::U64
        | HybridType::ModStatus => (format!("final num {v} => {v}.toInt()"), "0".to_owned()),
        HybridType::F32 | HybridType::F64 => {
            (format!("final num {v} => {v}.toDouble()"), "0.0".to_owned())
        }
        HybridType::String => (format!("final String {v} => {v}"), "''".to_owned()),
        HybridType::Bytes => (
            format!("final Uint8List {v} => {v}"),
            "Uint8List(0)".to_owned(),
        ),
        HybridType::Enum(e) => {
            let first = file
                .find_enum(e)
                .and_then(|en| en.variants.first())
                .map(|var| dart_ident(&to_camel_case(&var.name)))
                .unwrap_or_else(|| "values.first".to_owned());
            (
                format!("final num {v} => {e}.fromRaw({v}.toInt())"),
                format!("{e}.{first}"),
            )
        }
        HybridType::Struct(s) => (
            format!("final Map<Object?, Object?> {v} => {s}.fromValue({v})"),
            format!("{s}.fromValue(null)"),
        ),
        HybridType::Vec(item) | HybridType::FixedArray { elem: item, .. } => {
            let item_ty = dart_type(item);
            let el = format!("e{depth}");
            let el_dec = dart_decode_value(file, &el, item, depth + 1);
            (
                format!("final List<Object?> {v} => {v}.map(({el}) => {el_dec}).toList()"),
                format!("const <{item_ty}>[]"),
            )
        }
        HybridType::Value => (format!("final Object {v} => {v}"), "null".to_owned()),
        _ => (format!("final String {v} => {v}"), "''".to_owned()),
    };
    let fb = if opt { "null" } else { &fallback };
    format!("switch ({expr}) {{ {pattern}, _ => {fb} }}")
}

pub(super) fn dart_event_callback_type(comp_name: &str, ev: &HybridEventSpec) -> String {
    if ev.params.is_empty() {
        "VoidCallback".to_owned()
    } else {
        format!("ValueChanged<{}>", dart_event_class_name(comp_name, ev))
    }
}

pub(super) fn dart_type(ty: &HybridType) -> String {
    match ty {
        HybridType::Bool => "bool".to_owned(),
        HybridType::U8
        | HybridType::U16
        | HybridType::Usize
        | HybridType::I32
        | HybridType::U32
        | HybridType::I64
        | HybridType::U64
        | HybridType::ModStatus => "int".to_owned(),
        HybridType::F32 | HybridType::F64 => "double".to_owned(),
        HybridType::String => "String".to_owned(),
        HybridType::Bytes => "Uint8List".to_owned(),
        HybridType::Optional(inner) => format!("{}?", dart_type(inner)),
        HybridType::Vec(item) | HybridType::FixedArray { elem: item, .. } => {
            format!("List<{}>", dart_type(item))
        }
        HybridType::Struct(name) | HybridType::Enum(name) | HybridType::TaggedEnum(name) => {
            name.clone()
        }
        HybridType::Box(inner) => dart_type(inner),
        HybridType::Value => "Object?".to_owned(),
        HybridType::Result { ok, .. } => dart_type(ok),
        HybridType::Void => "void".to_owned(),
        HybridType::ConstPtr(_) | HybridType::MutPtr(_) | HybridType::Handle(_) => "int".to_owned(),
    }
}

pub(super) fn dart_default_expr(prop: &HybridPropSpec) -> Option<String> {
    let def = prop.default_value.as_ref()?;
    let inner = match &prop.ty {
        HybridType::Optional(i) => i.as_ref(),
        o => o,
    };
    Some(match def.literal(inner) {
        DefaultLiteral::Scalar(s) => s,
        DefaultLiteral::String(s) => format!("'{}'", escape_dart_single_quoted_string(s)),
        DefaultLiteral::EnumVariant { enum_name, variant } => {
            format!("{enum_name}.{}", dart_ident(&to_camel_case(variant)))
        }
        DefaultLiteral::None => "null".to_owned(),
    })
}

pub(super) fn dart_encode_expr(access: &str, ty: &HybridType) -> String {
    match ty {
        HybridType::Optional(inner) => match inner.as_ref() {
            HybridType::Enum(_) => format!("{access}?.rawValue"),
            HybridType::Struct(_) => format!("{access}?.toValue()"),
            HybridType::Vec(el) | HybridType::FixedArray { elem: el, .. } => {
                format!("{access}?.map((e) => {}).toList()", dart_encode_expr("e", el))
            }
            _ => access.to_owned(),
        },
        HybridType::Enum(_) => format!("{access}.rawValue"),
        HybridType::Struct(_) => format!("{access}.toValue()"),
        HybridType::Vec(el) | HybridType::FixedArray { elem: el, .. } => {
            format!("{access}.map((e) => {}).toList()", dart_encode_expr("e", el))
        }
        _ => access.to_owned(),
    }
}
