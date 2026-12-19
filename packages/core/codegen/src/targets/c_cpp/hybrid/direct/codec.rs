//! Positional `nativeview-codec` (`WireWriter` / `WireReader`) C++20 codegen shared by
//! `client_emitter` (`encode_wire`/`decode_wire` on structs) and `direct_cpp_emitter`.

use crate::naming::cpp_ident;
use crate::schema::hybrid::{HybridFileSpec, HybridType};
use crate::targets::direct_model::{enum_repr, enum_repr_c_type, wire_min_bytes};
use crate::writer::CodeWriter;

use super::super::type_helpers::cpp_ns_owned_type;

pub(crate) fn emit_cpp_wire_write(
    out: &mut CodeWriter,
    indent: &str,
    w: &str,
    expr: &str,
    ty: &HybridType,
    spec: &HybridFileSpec,
) {
    let d = indent.len();
    match ty {
        HybridType::Void => {}
        HybridType::Bool => writeln!(out, "{indent}{w}.put_bool({expr});"),
        HybridType::U8 => writeln!(out, "{indent}{w}.put_u8({expr});"),
        HybridType::U16 => writeln!(out, "{indent}{w}.put_u16({expr});"),
        HybridType::U32 => writeln!(out, "{indent}{w}.put_u32({expr});"),
        HybridType::I32 => writeln!(out, "{indent}{w}.put_i32({expr});"),
        HybridType::U64 => writeln!(out, "{indent}{w}.put_u64({expr});"),
        HybridType::I64 => writeln!(out, "{indent}{w}.put_i64({expr});"),
        HybridType::Usize => writeln!(out, "{indent}{w}.put_u64(static_cast<uint64_t>({expr}));"),
        HybridType::F32 => writeln!(out, "{indent}{w}.put_f32({expr});"),
        HybridType::F64 => writeln!(out, "{indent}{w}.put_f64({expr});"),
        HybridType::ModStatus => writeln!(out, "{indent}{w}.put_i32(static_cast<int32_t>({expr}));"),
        HybridType::Enum(name) => {
            let repr = enum_repr(spec, name);
            let c_ty = enum_repr_c_type(repr);
            let put = match repr {
                "u8" => "put_u8",
                "u16" => "put_u16",
                "i32" => "put_i32",
                _ => "put_u32",
            };
            writeln!(out, "{indent}{w}.{put}(static_cast<{c_ty}>({expr}));");
        }
        HybridType::String => writeln!(out, "{indent}{w}.put_str({expr});"),
        HybridType::Bytes => writeln!(out, "{indent}{w}.put_bytes({expr});"),
        HybridType::Struct(_) | HybridType::TaggedEnum(_) => {
            writeln!(out, "{indent}{expr}.encode_wire({w});")
        }
        HybridType::Value => writeln!(out, "{indent}{w}.put_bytes({expr}.bytes());"),
        HybridType::Handle(name) if spec.is_serializable_handle(name) => {
            writeln!(out, "{indent}{{");
            writeln!(out, "{indent}  const auto _h{d} = ({expr}).require_raw();");
            writeln!(out, "{indent}  if (!_h{d}) throw _h{d}.error();");
            writeln!(out, "{indent}  {w}.put_u64(*_h{d});");
            writeln!(out, "{indent}}}");
        }
        HybridType::Box(inner) => {
            writeln!(out, "{indent}if (!({expr})) {{");
            writeln!(out, "{indent}  throw DirectError(NV_MOD_CODEC, \"cannot wire-encode null Box\");");
            writeln!(out, "{indent}}} else {{");
            emit_cpp_wire_write(out, &format!("{indent}  "), w, &format!("(*({expr}))"), inner, spec);
            writeln!(out, "{indent}}}");
        }
        HybridType::Optional(inner) => {
            writeln!(out, "{indent}if ({expr}.has_value()) {{");
            writeln!(out, "{indent}  {w}.put_bool(true);");
            emit_cpp_wire_write(out, &format!("{indent}  "), w, &format!("(*{expr})"), inner, spec);
            writeln!(out, "{indent}}} else {{");
            writeln!(out, "{indent}  {w}.put_bool(false);");
            writeln!(out, "{indent}}}");
        }
        HybridType::Vec(inner) => {
            writeln!(out, "{indent}{w}.put_len({expr}.size());");
            writeln!(out, "{indent}for (const auto& _elem{d} : {expr}) {{");
            emit_cpp_wire_write(out, &format!("{indent}  "), w, &format!("_elem{d}"), inner, spec);
            writeln!(out, "{indent}}}");
        }
        HybridType::FixedArray { elem, .. } => {
            writeln!(out, "{indent}for (const auto& _elem{d} : {expr}) {{");
            emit_cpp_wire_write(out, &format!("{indent}  "), w, &format!("_elem{d}"), elem, spec);
            writeln!(out, "{indent}}}");
        }
        _ => {}
    }
}

pub(crate) fn emit_cpp_wire_read(
    out: &mut CodeWriter,
    indent: &str,
    r: &str,
    dst: &str,
    ty: &HybridType,
    spec: &HybridFileSpec,
) {
    let d = indent.len();
    match ty {
        HybridType::Void => {}
        HybridType::Bool => writeln!(out, "{indent}{dst} = {r}.read_bool();"),
        HybridType::U8 => writeln!(out, "{indent}{dst} = {r}.read_u8();"),
        HybridType::U16 => writeln!(out, "{indent}{dst} = {r}.read_u16();"),
        HybridType::U32 => writeln!(out, "{indent}{dst} = {r}.read_u32();"),
        HybridType::I32 => writeln!(out, "{indent}{dst} = {r}.read_i32();"),
        HybridType::U64 => writeln!(out, "{indent}{dst} = {r}.read_u64();"),
        HybridType::I64 => writeln!(out, "{indent}{dst} = {r}.read_i64();"),
        HybridType::Usize => {
            writeln!(out, "{indent}{{");
            writeln!(out, "{indent}  const uint64_t _sz{d} = {r}.read_u64();");
            writeln!(
                out,
                "{indent}  if ({r}.ok() && _sz{d} > static_cast<uint64_t>(std::numeric_limits<size_t>::max())) {{ {r}.fail(nv::host::WireError::LenOverflow); }} else {{ {dst} = static_cast<size_t>(_sz{d}); }}"
            );
            writeln!(out, "{indent}}}");
        }
        HybridType::F32 => writeln!(out, "{indent}{dst} = {r}.read_f32();"),
        HybridType::F64 => writeln!(out, "{indent}{dst} = {r}.read_f64();"),
        HybridType::ModStatus => {
            writeln!(out, "{indent}{{");
            writeln!(out, "{indent}  const int32_t _ms{d} = {r}.read_i32();");
            writeln!(
                out,
                "{indent}  if ({r}.ok() && !nv::host::is_valid_mod_status(_ms{d})) {{ {r}.fail(nv::host::WireError::InvalidEnum); }} else {{ {dst} = static_cast<NvModStatus>(_ms{d}); }}"
            );
            writeln!(out, "{indent}}}");
        }
        HybridType::Enum(name) => {
            let repr = enum_repr(spec, name);
            let read = match repr {
                "u8" => "read_u8",
                "u16" => "read_u16",
                "i32" => "read_i32",
                _ => "read_u32",
            };
            writeln!(out, "{indent}{{");
            writeln!(out, "{indent}  const auto _raw{d} = {r}.{read}();");
            if let Some(en) = spec.find_enum(name) {
                let conds: Vec<String> = en
                    .variants
                    .iter()
                    .map(|v| {
                        let lit = if repr == "i32" {
                            format!("{}", v.value)
                        } else {
                            format!("{}u", v.value)
                        };
                        format!("_raw{d} == {lit}")
                    })
                    .collect();
                writeln!(out, "{indent}  if ({r}.ok() && !({})) {{", conds.join(" || "));
                writeln!(out, "{indent}    {r}.fail(nv::host::WireError::InvalidEnum);");
                writeln!(out, "{indent}  }} else {{");
                writeln!(out, "{indent}    {dst} = static_cast<nv::hybrid::{name}>(_raw{d});");
                writeln!(out, "{indent}  }}");
            } else {
                writeln!(out, "{indent}  {dst} = static_cast<nv::hybrid::{name}>(_raw{d});");
            }
            writeln!(out, "{indent}}}");
        }
        HybridType::String => writeln!(out, "{indent}{dst} = std::string({r}.read_str());"),
        HybridType::Bytes => {
            writeln!(out, "{indent}{{");
            writeln!(out, "{indent}  const auto _sp{d} = {r}.read_bytes();");
            writeln!(out, "{indent}  {dst}.assign(_sp{d}.begin(), _sp{d}.end());");
            writeln!(out, "{indent}}}");
        }
        HybridType::Struct(s) | HybridType::TaggedEnum(s) => {
            writeln!(out, "{indent}{dst} = nv::hybrid::{s}::decode_wire({r});")
        }
        HybridType::Handle(name) if spec.is_serializable_handle(name) => {
            writeln!(out, "{indent}{{");
            writeln!(out, "{indent}  const uint64_t _h{d} = {r}.read_u64();");
            writeln!(
                out,
                "{indent}  if ({r}.ok() && _h{d} == 0u) {{ {r}.fail(nv::host::WireError::InvalidHandle); }} else if ({r}.ok()) {{ {dst} = nv::hybrid::{name}(_h{d}); }}"
            );
            writeln!(out, "{indent}}}");
        }
        HybridType::Box(inner) => {
            writeln!(out, "{indent}if ({r}.enter_depth()) {{");
            writeln!(out, "{indent}  auto _box{d} = nv::host::Box<{}>::make();", cpp_ns_owned_type(inner));
            emit_cpp_wire_read(out, &format!("{indent}  "), r, &format!("(*_box{d})"), inner, spec);
            writeln!(out, "{indent}  if ({r}.ok()) {dst} = std::move(_box{d});");
            writeln!(out, "{indent}  {r}.leave_depth();");
            writeln!(out, "{indent}}}");
        }
        HybridType::Optional(inner) => {
            writeln!(out, "{indent}if ({r}.enter_depth()) {{");
            writeln!(out, "{indent}  if ({r}.read_bool()) {{");
            writeln!(out, "{indent}    {} _opt{d}{{}};", cpp_ns_owned_type(inner));
            emit_cpp_wire_read(out, &format!("{indent}    "), r, &format!("_opt{d}"), inner, spec);
            writeln!(out, "{indent}    {dst} = std::move(_opt{d});");
            writeln!(out, "{indent}  }} else {{");
            writeln!(out, "{indent}    {dst} = std::nullopt;");
            writeln!(out, "{indent}  }}");
            writeln!(out, "{indent}  {r}.leave_depth();");
            writeln!(out, "{indent}}}");
        }
        HybridType::Vec(inner) => {
            let min_elem = wire_min_bytes(inner, spec);
            writeln!(out, "{indent}if ({r}.enter_depth()) {{");
            writeln!(out, "{indent}  const uint32_t _cnt{d} = {r}.read_u32();");
            writeln!(out, "{indent}  if (_cnt{d} > nv::host::kWireDefaultMaxItems) {{ {r}.fail(nv::host::WireError::LenOverflow); }}");
            if min_elem > 0 {
                writeln!(
                    out,
                    "{indent}  else if ({r}.ok() && static_cast<size_t>(_cnt{d}) > {r}.remaining() / {min_elem}u) {{ {r}.fail(nv::host::WireError::Truncated); }}"
                );
            }
            writeln!(out, "{indent}  {dst}.clear();");
            writeln!(out, "{indent}  if ({r}.ok()) {{");
            if min_elem > 0 {
                writeln!(
                    out,
                    "{indent}    {dst}.reserve(std::min<size_t>(static_cast<size_t>(_cnt{d}), {r}.remaining() / {min_elem}u));"
                );
            }
            writeln!(out, "{indent}    for (uint32_t _i{d} = 0; _i{d} < _cnt{d} && {r}.ok(); ++_i{d}) {{");
            writeln!(out, "{indent}      {} _item{d}{{}};", cpp_ns_owned_type(inner));
            emit_cpp_wire_read(out, &format!("{indent}      "), r, &format!("_item{d}"), inner, spec);
            writeln!(out, "{indent}      if ({r}.ok()) {dst}.push_back(std::move(_item{d}));");
            writeln!(out, "{indent}    }}");
            writeln!(out, "{indent}  }}");
            writeln!(out, "{indent}  {r}.leave_depth();");
            writeln!(out, "{indent}}}");
        }
        HybridType::FixedArray { elem, len } => {
            writeln!(out, "{indent}for (size_t _i{d} = 0; _i{d} < {len}u && {r}.ok(); ++_i{d}) {{");
            emit_cpp_wire_read(out, &format!("{indent}  "), r, &format!("{dst}[_i{d}]"), elem, spec);
            writeln!(out, "{indent}}}");
        }
        HybridType::Value => {
            writeln!(out, "{indent}{{");
            writeln!(out, "{indent}  const auto _dv{d} = {r}.read_bytes();");
            writeln!(out, "{indent}  if ({r}.ok()) {{");
            writeln!(out, "{indent}    if (auto _val{d} = nv::host::DynamicValue::from_bytes(_dv{d})) {{");
            writeln!(out, "{indent}      {dst} = std::move(*_val{d});");
            writeln!(out, "{indent}    }} else {{");
            writeln!(out, "{indent}      {r}.fail(nv::host::WireError::InvalidUtf8);");
            writeln!(out, "{indent}    }}");
            writeln!(out, "{indent}  }}");
            writeln!(out, "{indent}}}");
        }
        _ => {}
    }
}

pub(crate) fn emit_cpp_struct_wire_decls(
    out: &mut CodeWriter,
    s: &crate::schema::hybrid::HybridStructSpec,
) {
    writeln!(out, "  inline void encode_wire(WireWriter& w) const;");
    writeln!(out, "  [[nodiscard]] static inline {} decode_wire(WireReader& r);", s.name);
}

pub(crate) fn emit_cpp_struct_wire_impl(
    out: &mut CodeWriter,
    s: &crate::schema::hybrid::HybridStructSpec,
    spec: &HybridFileSpec,
) {
    let w_arg = if s.fields.is_empty() { "/*w*/" } else { "w" };
    let r_arg = if s.fields.is_empty() { "/*r*/" } else { "r" };
    writeln!(out, "inline void {}::encode_wire(WireWriter& {w_arg}) const {{", s.name);
    for f in &s.fields {
        let fname = cpp_ident(&f.name);
        emit_cpp_wire_write(out, "  ", "w", &format!("this->{fname}"), &f.ty, spec);
    }
    writeln!(out, "}}");
    writeln!(out);
    writeln!(out, "inline {} {}::decode_wire(WireReader& {r_arg}) {{", s.name, s.name);
    writeln!(out, "  {} out{{}};", s.name);
    for f in &s.fields {
        let fname = cpp_ident(&f.name);
        emit_cpp_wire_read(out, "  ", "r", &format!("out.{fname}"), &f.ty, spec);
    }
    writeln!(out, "  return out;");
    writeln!(out, "}}");
    writeln!(out);
}

pub(crate) fn emit_cpp_struct_wire_methods(
    out: &mut CodeWriter,
    s: &crate::schema::hybrid::HybridStructSpec,
    spec: &HybridFileSpec,
) {
    let w_arg = if s.fields.is_empty() { "/*w*/" } else { "w" };
    let r_arg = if s.fields.is_empty() { "/*r*/" } else { "r" };
    writeln!(out, "  void encode_wire(WireWriter& {w_arg}) const {{");
    for f in &s.fields {
        let fname = cpp_ident(&f.name);
        emit_cpp_wire_write(out, "    ", "w", &format!("this->{fname}"), &f.ty, spec);
    }
    writeln!(out, "  }}");
    writeln!(out);
    writeln!(out, "  static {} decode_wire(WireReader& {r_arg}) {{", s.name);
    writeln!(out, "    {} out{{}};", s.name);
    for f in &s.fields {
        let fname = cpp_ident(&f.name);
        emit_cpp_wire_read(out, "    ", "r", &format!("out.{fname}"), &f.ty, spec);
    }
    writeln!(out, "    return out;");
    writeln!(out, "  }}");
    writeln!(out);
}
