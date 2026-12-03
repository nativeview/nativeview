//! Binary `nve::host::BinWriter` / `BinReader` helpers for iOS ObjC++ RN Fabric `export_rn`.

use crate::naming::{cpp_ident, escape_c_like_string, to_camel_case, to_snake_case};
use crate::schema::hybrid::{HybridFileSpec, HybridStructSpec, HybridType, HybridViewSpec};
use crate::targets::export_common::view_type_matches;
use crate::writer::CodeWriter;

pub(super) fn emit_objc_codec_helpers(
    out: &mut CodeWriter,
    file: &HybridFileSpec,
    view: &HybridViewSpec,
    structs: &[&HybridStructSpec],
) {
    let uses_dynamic = view_type_matches(file, view, |t| matches!(t, HybridType::Value));

    writeln!(out, "namespace {{");
    if uses_dynamic {
        writeln!(
            out,
            "void nveWriteFollyDynamic(nve::host::BinWriter &w, const folly::dynamic &v) {{"
        );
        writeln!(out, "  if (v.isNull()) {{ w.write_null(); }}");
        writeln!(out, "  else if (v.isBool()) {{ w.write_bool(v.asBool()); }}");
        writeln!(out, "  else if (v.isInt()) {{ w.write_i64(v.asInt()); }}");
        writeln!(
            out,
            "  else if (v.isDouble()) {{ w.write_f64(v.asDouble()); }}"
        );
        writeln!(
            out,
            "  else if (v.isString()) {{ w.write_str(v.getString()); }}"
        );
        writeln!(out, "  else if (v.isArray()) {{");
        writeln!(
            out,
            "    auto m = w.begin_array(static_cast<uint32_t>(v.size()));"
        );
        writeln!(
            out,
            "    for (const auto &el : v) {{ nveWriteFollyDynamic(w, el); }}"
        );
        writeln!(out, "    w.end(m);");
        writeln!(out, "  }} else if (v.isObject()) {{");
        writeln!(
            out,
            "    auto m = w.begin_map(static_cast<uint32_t>(v.size()));"
        );
        writeln!(out, "    for (const auto &kv : v.items()) {{");
        writeln!(out, "      w.write_map_key(kv.first.asString());");
        writeln!(out, "      nveWriteFollyDynamic(w, kv.second);");
        writeln!(out, "    }}");
        writeln!(out, "    w.end(m);");
        writeln!(out, "  }} else {{ w.write_null(); }}");
        writeln!(out, "}}");
        writeln!(out);
        writeln!(
            out,
            "folly::dynamic nveReadFollyDynamic(nve::host::BinReader &r) {{"
        );
        writeln!(out, "  switch (r.peek_tag()) {{");
        writeln!(
            out,
            "    case nve::host::BinTag::Null: r.read_null(); return nullptr;"
        );
        writeln!(
            out,
            "    case nve::host::BinTag::Bool: return r.read_bool();"
        );
        writeln!(out, "    case nve::host::BinTag::I64: return r.read_i64();");
        writeln!(out, "    case nve::host::BinTag::F64: return r.read_f64();");
        writeln!(
            out,
            "    case nve::host::BinTag::Str: return std::string(r.read_str());"
        );
        writeln!(out, "    case nve::host::BinTag::Bytes: {{");
        writeln!(out, "      auto b = r.read_bytes();");
        writeln!(out, "      folly::dynamic arr = folly::dynamic::array;");
        writeln!(out, "      for (uint8_t byte : b) {{ arr.push_back(static_cast<int>(byte)); }}");
        writeln!(out, "      return arr;");
        writeln!(out, "    }}");
        writeln!(out, "    case nve::host::BinTag::Array: {{");
        writeln!(out, "      auto m = r.begin_array();");
        writeln!(out, "      folly::dynamic arr = folly::dynamic::array;");
        writeln!(
            out,
            "      for (uint32_t i = 0; i < m.count && r.ok(); ++i) {{ arr.push_back(nveReadFollyDynamic(r)); }}"
        );
        writeln!(out, "      r.end(m);");
        writeln!(out, "      return arr;");
        writeln!(out, "    }}");
        writeln!(out, "    case nve::host::BinTag::Map: {{");
        writeln!(out, "      auto m = r.begin_map();");
        writeln!(out, "      folly::dynamic obj = folly::dynamic::object;");
        writeln!(out, "      for (uint32_t i = 0; i < m.count && r.ok(); ++i) {{");
        writeln!(out, "        std::string k(r.read_map_key());");
        writeln!(out, "        obj[std::move(k)] = nveReadFollyDynamic(r);");
        writeln!(out, "      }}");
        writeln!(out, "      r.end(m);");
        writeln!(out, "      return obj;");
        writeln!(out, "    }}");
        writeln!(out, "  }}");
        writeln!(out, "  return nullptr;");
        writeln!(out, "}}");
        writeln!(out);
    }

    for s in structs {
        let fn_w = format!("nveWriteStruct{}", s.name);
        writeln!(out, "template <typename T>");
        writeln!(out, "void {fn_w}(nve::host::BinWriter &w, const T &val) {{");
        writeln!(out, "  auto _m = w.begin_map({});", s.fields.len());
        for f in &s.fields {
            let key = escape_c_like_string(&f.name);
            let field = cpp_ident(&to_camel_case(&f.name));
            writeln!(out, "  w.write_map_key(\"{key}\");");
            emit_cpp_write_expr(out, "  ", "w", &format!("val.{field}"), &f.ty, 0);
        }
        writeln!(out, "  w.end(_m);");
        writeln!(out, "}}");
        writeln!(out);

        let fn_r = format!("nveReadStruct{}", s.name);
        writeln!(out, "template <typename T>");
        writeln!(out, "T {fn_r}(nve::host::BinReader &r) {{");
        writeln!(out, "  T out{{}};");
        writeln!(out, "  if (r.peek_tag() != nve::host::BinTag::Map) {{ r.skip_value(); return out; }}");
        writeln!(out, "  auto _m = r.begin_map();");
        writeln!(out, "  for (uint32_t _i = 0; _i < _m.count && r.ok(); ++_i) {{");
        writeln!(out, "    const std::string_view _k = r.read_map_key();");
        for (idx, f) in s.fields.iter().enumerate() {
            let kw = if idx == 0 { "if" } else { "else if" };
            let key = escape_c_like_string(&f.name);
            let field = cpp_ident(&to_camel_case(&f.name));
            writeln!(out, "    {kw} (_k == \"{key}\") {{");
            emit_cpp_read_expr(out, "      ", "r", &format!("out.{field}"), &f.ty, 0);
            writeln!(out, "    }}");
        }
        if !s.fields.is_empty() {
            writeln!(out, "    else {{ r.skip_value(); }}");
        } else {
            writeln!(out, "    (void)_k; r.skip_value();");
        }
        writeln!(out, "  }}");
        writeln!(out, "  r.end(_m);");
        writeln!(out, "  return out;");
        writeln!(out, "}}");
        writeln!(out);
    }
    writeln!(out, "}} // namespace");
}

pub(super) fn emit_cpp_write_expr(
    out: &mut CodeWriter,
    indent: &str,
    w: &str,
    expr: &str,
    ty: &HybridType,
    depth: usize,
) {
    match ty {
        HybridType::Bool => writeln!(out, "{indent}{w}.write_bool({expr});"),
        HybridType::U8
        | HybridType::U16
        | HybridType::Usize
        | HybridType::I32
        | HybridType::U32
        | HybridType::I64
        | HybridType::U64
        | HybridType::Enum(_)
        | HybridType::ModStatus => {
            writeln!(out, "{indent}{w}.write_i64(static_cast<int64_t>({expr}));");
        }
        HybridType::F32 | HybridType::F64 => {
            writeln!(out, "{indent}{w}.write_f64(static_cast<double>({expr}));");
        }
        HybridType::String => writeln!(out, "{indent}{w}.write_str({expr});"),
        HybridType::Bytes => {
            let buf = format!("_bytes{depth}");
            writeln!(out, "{indent}{{");
            writeln!(out, "{indent}  std::vector<uint8_t> {buf};");
            writeln!(out, "{indent}  {buf}.reserve({expr}.size());");
            writeln!(
                out,
                "{indent}  for (auto _b : {expr}) {{ {buf}.push_back(static_cast<uint8_t>(_b)); }}"
            );
            writeln!(out, "{indent}  {w}.write_bytes({buf});");
            writeln!(out, "{indent}}}");
        }
        HybridType::Optional(inner) => {
            emit_cpp_write_expr(out, indent, w, expr, inner, depth + 1);
        }
        HybridType::Vec(inner) | HybridType::FixedArray { elem: inner, .. } => {
            let m = format!("_am{depth}");
            let el = format!("_el{depth}");
            writeln!(out, "{indent}{{");
            writeln!(
                out,
                "{indent}  auto {m} = {w}.begin_array(static_cast<uint32_t>({expr}.size()));"
            );
            writeln!(out, "{indent}  for (const auto &{el} : {expr}) {{");
            emit_cpp_write_expr(out, &format!("{indent}    "), w, &el, inner, depth + 1);
            writeln!(out, "{indent}  }}");
            writeln!(out, "{indent}  {w}.end({m});");
            writeln!(out, "{indent}}}");
        }
        HybridType::Struct(s) => {
            let _ = to_snake_case(s);
            writeln!(out, "{indent}nveWriteStruct{s}({w}, {expr});");
        }
        HybridType::Value => writeln!(out, "{indent}nveWriteFollyDynamic({w}, {expr});"),
        _ => writeln!(out, "{indent}{w}.write_null();"),
    }
}

pub(super) fn emit_cpp_read_expr(
    out: &mut CodeWriter,
    indent: &str,
    r: &str,
    dst: &str,
    ty: &HybridType,
    depth: usize,
) {
    match ty {
        HybridType::Optional(inner) => {
            writeln!(out, "{indent}if ({r}.peek_tag() == nve::host::BinTag::Null) {{ {r}.read_null(); }} else {{");
            emit_cpp_read_expr(out, &format!("{indent}  "), r, dst, inner, depth + 1);
            writeln!(out, "{indent}}}");
        }
        HybridType::Bool => writeln!(out, "{indent}{dst} = {r}.read_bool();"),
        HybridType::U8
        | HybridType::U16
        | HybridType::Usize
        | HybridType::I32
        | HybridType::U32
        | HybridType::Enum(_)
        | HybridType::ModStatus => {
            writeln!(out, "{indent}{dst} = static_cast<decltype({dst})>({r}.read_i64());");
        }
        HybridType::I64 | HybridType::U64 => {
            writeln!(out, "{indent}{dst} = static_cast<double>({r}.read_i64());");
        }
        HybridType::F32 => writeln!(out, "{indent}{dst} = static_cast<float>({r}.read_f64());"),
        HybridType::F64 => writeln!(out, "{indent}{dst} = {r}.read_f64();"),
        HybridType::String => writeln!(out, "{indent}{dst} = std::string({r}.read_str());"),
        HybridType::Bytes => {
            let sp = format!("_sp{depth}");
            writeln!(out, "{indent}{{");
            writeln!(out, "{indent}  auto {sp} = {r}.read_bytes();");
            writeln!(out, "{indent}  {dst}.clear(); {dst}.reserve({sp}.size());");
            writeln!(out, "{indent}  for (uint8_t _b : {sp}) {{ {dst}.push_back(static_cast<int>(_b)); }}");
            writeln!(out, "{indent}}}");
        }
        HybridType::Vec(inner) | HybridType::FixedArray { elem: inner, .. } => {
            let m = format!("_am{depth}");
            let idx = format!("_j{depth}");
            let el = format!("_el{depth}");
            writeln!(out, "{indent}if ({r}.peek_tag() == nve::host::BinTag::Array) {{");
            writeln!(out, "{indent}  auto {m} = {r}.begin_array();");
            writeln!(out, "{indent}  {dst}.clear(); {dst}.reserve({m}.count);");
            writeln!(out, "{indent}  for (uint32_t {idx} = 0; {idx} < {m}.count && {r}.ok(); ++{idx}) {{");
            writeln!(out, "{indent}    typename decltype({dst})::value_type {el}{{}};");
            emit_cpp_read_expr(out, &format!("{indent}    "), r, &el, inner, depth + 1);
            writeln!(out, "{indent}    {dst}.push_back(std::move({el}));");
            writeln!(out, "{indent}  }}");
            writeln!(out, "{indent}  {r}.end({m});");
            writeln!(out, "{indent}}} else {{ {r}.skip_value(); }}");
        }
        HybridType::Struct(s) => {
            writeln!(out, "{indent}{dst} = nveReadStruct{s}<decltype({dst})>({r});");
        }
        HybridType::Value => writeln!(out, "{indent}{dst} = nveReadFollyDynamic({r});"),
        _ => writeln!(out, "{indent}{r}.skip_value();"),
    }
}
