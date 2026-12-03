//! Binary `nve::host::BinWriter` / `BinReader` helpers for iOS ObjC++ RN Fabric `export_rn`.

use crate::naming::{cpp_ident, escape_c_like_string, to_camel_case};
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
    let has_methods = !view.methods.is_empty();

    writeln!(out, "namespace {{");
    writeln!(out, "template <typename T>");
    writeln!(out, "struct NveIsStdOptional : std::false_type {{}};");
    writeln!(out, "template <typename T>");
    writeln!(out, "struct NveIsStdOptional<std::optional<T>> : std::true_type {{}};");
    writeln!(out);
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

    if has_methods && uses_dynamic {
        emit_objc_dynamic_writer(out);
    }

    for s in structs {
        let fn_w = format!("nveWriteStruct{}", s.name);
        writeln!(out, "template <typename T>");
        writeln!(out, "[[maybe_unused]] void {fn_w}(nve::host::BinWriter &w, const T &val) {{");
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
        writeln!(out, "[[maybe_unused]] T {fn_r}(nve::host::BinReader &r) {{");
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

        if has_methods {
            writeln!(
                out,
                "[[maybe_unused]] void nveWriteObjcStruct{}(nve::host::BinWriter &w, id obj) {{",
                s.name
            );
            writeln!(out, "  NSDictionary *dict = [obj isKindOfClass:[NSDictionary class]] ? (NSDictionary *)obj : nil;");
            writeln!(out, "  if (dict == nil) {{ w.write_null(); return; }}");
            writeln!(out, "  auto _m = w.begin_map({});", s.fields.len());
            for f in &s.fields {
                let wire_key = escape_c_like_string(&f.name);
                let js_key = escape_c_like_string(&to_camel_case(&f.name));
                writeln!(out, "  w.write_map_key(\"{wire_key}\");");
                writeln!(out, "  {{");
                writeln!(out, "    id _fv = dict[@\"{js_key}\"] ?: dict[@\"{wire_key}\"];");
                writeln!(out, "    if (_fv != nil && ![_fv isKindOfClass:[NSNull class]]) {{");
                emit_objc_ns_arg_write(out, "      ", "w", "_fv", &f.ty, 0);
                writeln!(out, "    }} else {{ w.write_null(); }}");
                writeln!(out, "  }}");
            }
            writeln!(out, "  w.end(_m);");
            writeln!(out, "}}");
            writeln!(out);
        }
    }
    writeln!(out, "}} // namespace");
}

fn emit_objc_dynamic_writer(out: &mut CodeWriter) {
    writeln!(out, "[[maybe_unused]] void nveWriteObjcValue(nve::host::BinWriter &w, id obj) {{");
    writeln!(out, "  if (obj == nil || [obj isKindOfClass:[NSNull class]]) {{ w.write_null(); }}");
    writeln!(out, "  else if ([obj isKindOfClass:[NSNumber class]]) {{");
    writeln!(out, "    NSNumber *n = (NSNumber *)obj;");
    writeln!(out, "    if (CFGetTypeID((__bridge CFTypeRef)n) == CFBooleanGetTypeID()) {{ w.write_bool(n.boolValue); }}");
    writeln!(out, "    else {{");
    writeln!(out, "      const double d = n.doubleValue;");
    writeln!(out, "      const int64_t i = n.longLongValue;");
    writeln!(out, "      if (static_cast<double>(i) == d) {{ w.write_i64(i); }} else {{ w.write_f64(d); }}");
    writeln!(out, "    }}");
    writeln!(out, "  }} else if ([obj isKindOfClass:[NSString class]]) {{");
    writeln!(out, "    w.write_str([(NSString *)obj UTF8String] ?: \"\");");
    writeln!(out, "  }} else if ([obj isKindOfClass:[NSData class]]) {{");
    writeln!(out, "    NSData *d = (NSData *)obj;");
    writeln!(out, "    w.write_bytes(std::span<const uint8_t>(static_cast<const uint8_t *>(d.bytes), d.length));");
    writeln!(out, "  }} else if ([obj isKindOfClass:[NSArray class]]) {{");
    writeln!(out, "    NSArray *arr = (NSArray *)obj;");
    writeln!(out, "    auto _m = w.begin_array(static_cast<uint32_t>(arr.count));");
    writeln!(out, "    for (id el in arr) {{ nveWriteObjcValue(w, el); }}");
    writeln!(out, "    w.end(_m);");
    writeln!(out, "  }} else if ([obj isKindOfClass:[NSDictionary class]]) {{");
    writeln!(out, "    NSDictionary *dict = (NSDictionary *)obj;");
    writeln!(out, "    auto _m = w.begin_map(static_cast<uint32_t>(dict.count));");
    writeln!(out, "    for (id k in dict) {{");
    writeln!(out, "      w.write_map_key([[k description] UTF8String] ?: \"\");");
    writeln!(out, "      nveWriteObjcValue(w, dict[k]);");
    writeln!(out, "    }}");
    writeln!(out, "    w.end(_m);");
    writeln!(out, "  }} else {{ w.write_null(); }}");
    writeln!(out, "}}");
    writeln!(out);
}

pub(super) fn emit_objc_ns_arg_write(
    out: &mut CodeWriter,
    indent: &str,
    w: &str,
    expr: &str,
    ty: &HybridType,
    depth: usize,
) {
    match ty {
        HybridType::Optional(inner) => emit_objc_ns_arg_write(out, indent, w, expr, inner, depth + 1),
        HybridType::Bool => writeln!(out, "{indent}{w}.write_bool([(NSNumber *){expr} boolValue]);"),
        HybridType::U8 => writeln!(out, "{indent}{w}.write_i64(static_cast<int64_t>(static_cast<uint8_t>([(NSNumber *){expr} unsignedIntValue])));"),
        HybridType::U16 => writeln!(out, "{indent}{w}.write_i64(static_cast<int64_t>(static_cast<uint16_t>([(NSNumber *){expr} unsignedIntValue])));"),
        HybridType::U32 => writeln!(out, "{indent}{w}.write_i64(static_cast<int64_t>(static_cast<uint32_t>([(NSNumber *){expr} unsignedLongLongValue])));"),
        HybridType::Usize
        | HybridType::I32
        | HybridType::I64
        | HybridType::U64
        | HybridType::Enum(_)
        | HybridType::ModStatus => {
            writeln!(out, "{indent}{w}.write_i64([(NSNumber *){expr} longLongValue]);");
        }
        HybridType::F32 | HybridType::F64 => {
            writeln!(out, "{indent}{w}.write_f64([(NSNumber *){expr} doubleValue]);");
        }
        HybridType::String => {
            writeln!(out, "{indent}{w}.write_str([(NSString *){expr} UTF8String] ?: \"\");");
        }
        HybridType::Bytes => {
            let b = format!("_bytes{depth}");
            writeln!(out, "{indent}if ([(id){expr} isKindOfClass:[NSData class]]) {{");
            writeln!(out, "{indent}  NSData *_d{depth} = (NSData *){expr};");
            writeln!(out, "{indent}  {w}.write_bytes(std::span<const uint8_t>(static_cast<const uint8_t *>(_d{depth}.bytes), _d{depth}.length));");
            writeln!(out, "{indent}}} else if ([(id){expr} isKindOfClass:[NSArray class]]) {{");
            writeln!(out, "{indent}  NSArray *_a{depth} = (NSArray *){expr};");
            writeln!(out, "{indent}  std::vector<uint8_t> {b}; {b}.reserve(_a{depth}.count);");
            writeln!(out, "{indent}  for (id _e{depth} in _a{depth}) {{ {b}.push_back(static_cast<uint8_t>([(NSNumber *)_e{depth} unsignedIntValue])); }}");
            writeln!(out, "{indent}  {w}.write_bytes({b});");
            writeln!(out, "{indent}}} else {{ {w}.write_bytes({{}}); }}");
        }
        HybridType::Vec(inner) | HybridType::FixedArray { elem: inner, .. } => {
            let arr = format!("_nsArr{depth}");
            let m = format!("_am{depth}");
            let el = format!("_el{depth}");
            writeln!(out, "{indent}if ([(id){expr} isKindOfClass:[NSArray class]]) {{");
            writeln!(out, "{indent}  NSArray *{arr} = (NSArray *){expr};");
            writeln!(out, "{indent}  auto {m} = {w}.begin_array(static_cast<uint32_t>({arr}.count));");
            writeln!(out, "{indent}  for (id {el} in {arr}) {{");
            writeln!(out, "{indent}    if ([{el} isKindOfClass:[NSNull class]]) {{ {w}.write_null(); }} else {{");
            emit_objc_ns_arg_write(out, &format!("{indent}      "), w, &el, inner, depth + 1);
            writeln!(out, "{indent}    }}");
            writeln!(out, "{indent}  }}");
            writeln!(out, "{indent}  {w}.end({m});");
            writeln!(out, "{indent}}} else {{ auto {m} = {w}.begin_array(0u); {w}.end({m}); }}");
        }
        HybridType::Struct(s) => writeln!(out, "{indent}nveWriteObjcStruct{s}({w}, {expr});"),
        HybridType::Value => writeln!(out, "{indent}nveWriteObjcValue({w}, {expr});"),
        _ => writeln!(out, "{indent}{w}.write_null();"),
    }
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
        HybridType::U8 => writeln!(out, "{indent}{w}.write_i64(static_cast<int64_t>(static_cast<uint8_t>({expr})));"),
        HybridType::U16 => writeln!(out, "{indent}{w}.write_i64(static_cast<int64_t>(static_cast<uint16_t>({expr})));"),
        HybridType::U32 => writeln!(out, "{indent}{w}.write_i64(static_cast<int64_t>(static_cast<uint32_t>({expr})));"),
        HybridType::Usize
        | HybridType::I32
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
            let v = format!("_optv{depth}");
            writeln!(out, "{indent}[&](const auto &{v}) {{");
            writeln!(
                out,
                "{indent}  if constexpr (NveIsStdOptional<std::decay_t<decltype({v})>>::value) {{"
            );
            writeln!(out, "{indent}    if ({v}.has_value()) {{");
            emit_cpp_write_expr(
                out,
                &format!("{indent}      "),
                w,
                &format!("(*{v})"),
                inner,
                depth + 1,
            );
            writeln!(out, "{indent}    }} else {{ {w}.write_null(); }}");
            writeln!(out, "{indent}  }} else {{");
            emit_cpp_write_expr(out, &format!("{indent}    "), w, &v, inner, depth + 1);
            writeln!(out, "{indent}  }}");
            writeln!(out, "{indent}}}({expr});");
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
        HybridType::Struct(s) => writeln!(out, "{indent}nveWriteStruct{s}({w}, {expr});"),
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
            let d = format!("_optd{depth}");
            let ov = format!("_ov{depth}");
            writeln!(out, "{indent}[&](auto &{d}) {{");
            writeln!(out, "{indent}  if ({r}.peek_tag() == nve::host::BinTag::Null) {{");
            writeln!(out, "{indent}    {r}.read_null();");
            writeln!(out, "{indent}    if constexpr (NveIsStdOptional<std::decay_t<decltype({d})>>::value) {{ {d}.reset(); }}");
            writeln!(out, "{indent}  }} else {{");
            writeln!(out, "{indent}    if constexpr (NveIsStdOptional<std::decay_t<decltype({d})>>::value) {{");
            writeln!(out, "{indent}      typename std::decay_t<decltype({d})>::value_type {ov}{{}};");
            emit_cpp_read_expr(out, &format!("{indent}      "), r, &ov, inner, depth + 1);
            writeln!(out, "{indent}      {d} = std::move({ov});");
            writeln!(out, "{indent}    }} else {{");
            emit_cpp_read_expr(out, &format!("{indent}      "), r, &d, inner, depth + 1);
            writeln!(out, "{indent}    }}");
            writeln!(out, "{indent}  }}");
            writeln!(out, "{indent}}}({dst});");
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
            writeln!(out, "{indent}  {dst}.clear(); {dst}.reserve(std::min<size_t>({m}.count, 4096u));");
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
