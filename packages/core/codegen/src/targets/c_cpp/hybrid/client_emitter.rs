use crate::writer::CodeWriter;

use super::bin_emitter::{emit_cpp_bin_read, emit_cpp_bin_write, emit_cpp_struct_codec};
use super::direct::cpp::emitter::emit_cpp_direct_module;
use super::direct::codec::emit_cpp_struct_wire_methods;
use super::type_helpers::*;
use super::*;

pub(super) fn emit_cpp_enum(out: &mut CodeWriter, e: &HybridEnumSpec, has_direct: bool) {
    let c_repr = enum_repr_c_type(e.repr_str());
    let suffix = if e.repr_str() == "i32" { "" } else { "u" };
    writeln!(out, "enum class {} : {c_repr} {{", e.name);
    for v in &e.variants {
        writeln!(out, "  {} = {}{suffix},", v.name, v.value);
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

pub(super) fn emit_cpp_struct(out: &mut CodeWriter, s: &HybridStructSpec, spec: &HybridFileSpec) {
    writeln!(out, "struct {} {{", s.name);
    for f in &s.fields {
        let fname = cpp_ident(&f.name);
        writeln!(out, "  {} {fname}{{}};", cpp_owned_type(&f.ty));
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

    if spec_has_direct_modules(spec) {
        emit_cpp_struct_wire_methods(out, s, spec);
    }
    emit_cpp_struct_codec(out, s);
    writeln!(out, "}};");
    writeln!(out);
}

pub(super) fn emit_cpp_module(out: &mut CodeWriter, m: &HybridModuleSpec, spec: &HybridFileSpec) {
    if m.binding == HybridBinding::Direct {
        emit_cpp_direct_module(out, m, spec);
        return;
    }
    let pascal = to_pascal_case(&m.name);
    let upper = to_snake_case(&m.name).to_ascii_uppercase();

    // Nitro-style abstract Spec base class
    writeln!(
        out,
        "/// Nitro-style compile-time-enforced C++20 contract for `{pascal}`."
    );
    writeln!(out, "class Hybrid{pascal}Spec {{");
    writeln!(out, " public:");
    writeln!(out, "  virtual ~Hybrid{pascal}Spec() = default;");
    for method in &m.methods {
        writeln!(out, "  virtual {} = 0;", cpp_method_signature(method));
    }
    writeln!(out, "}};");
    writeln!(out);

    emit_cpp_client(out, &pascal, &upper, &m.methods, None, spec);
}

pub(super) fn emit_cpp_view(out: &mut CodeWriter, v: &HybridViewSpec, spec: &HybridFileSpec) {
    let pascal = to_pascal_case(&v.name);
    let upper = to_snake_case(&v.name).to_ascii_uppercase();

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

    // Nitro-style abstract Spec base class
    writeln!(
        out,
        "/// Nitro-style compile-time-enforced C++20 view contract for `{pascal}`."
    );
    writeln!(out, "class Hybrid{pascal}Spec {{");
    writeln!(out, " public:");
    writeln!(out, "  virtual ~Hybrid{pascal}Spec() = default;");
    writeln!(
        out,
        "  virtual void setProps(const {pascal}Props& props) = 0;"
    );
    for method in &v.methods {
        writeln!(out, "  virtual {} = 0;", cpp_method_signature(method));
    }
    writeln!(out, "}};");
    writeln!(out);

    emit_cpp_client(out, &pascal, &upper, &v.methods, Some(v), spec);
}

pub(super) fn emit_cpp_client(
    out: &mut CodeWriter,
    pascal: &str,
    upper: &str,
    methods: &[HybridMethodSpec],
    view: Option<&HybridViewSpec>,
    spec: &HybridFileSpec,
) {
    writeln!(
        out,
        "/// Zero-overhead RAII C++20 client wrapping `const NvHybrid{pascal}VTable*`."
    );
    writeln!(
        out,
        "class {pascal}Client final : public Hybrid{pascal}Spec {{"
    );
    writeln!(out, " public:");
    writeln!(
        out,
        "  static constexpr uint32_t kInterfaceId = NV_HYBRID_{upper}_INTERFACE_ID;"
    );
    writeln!(
        out,
        "  static constexpr uint64_t kSchemaHash = NV_HYBRID_{upper}_SCHEMA_HASH;"
    );
    writeln!(out);

    writeln!(
        out,
        "  static {pascal}Client resolve(NvGetInterfaceFn get_iface) {{"
    );
    writeln!(out, "    if (!get_iface) {{");
    writeln!(
        out,
        "      throw std::runtime_error(\"nv_get_interface pointer is null\");"
    );
    writeln!(out, "    }}");
    writeln!(
        out,
        "    const auto* vt = static_cast<const NvHybrid{pascal}VTable*>(get_iface(kInterfaceId));"
    );
    writeln!(out, "    return {pascal}Client(vt);");
    writeln!(out, "  }}");
    writeln!(out);

    writeln!(
        out,
        "  explicit {pascal}Client(const NvHybrid{pascal}VTable* vtable) : vtable_(vtable) {{"
    );
    writeln!(out, "    if (!vtable_) {{");
    writeln!(
        out,
        "      throw std::runtime_error(\"hybrid vtable for {pascal} is null\");"
    );
    writeln!(out, "    }}");
    writeln!(
        out,
        "    if (vtable_->abi_version != NV_HYBRID_ABI_VERSION || vtable_->schema_hash != kSchemaHash) {{"
    );
    writeln!(
        out,
        "      throw std::runtime_error(\"hybrid schema hash mismatch for {pascal}\");"
    );
    writeln!(out, "    }}");
    writeln!(out, "    handle_ = vtable_->create();");
    writeln!(out, "    if (!handle_) {{");
    writeln!(
        out,
        "      throw std::runtime_error(\"failed to create {pascal} hybrid instance\");"
    );
    writeln!(out, "    }}");
    writeln!(out, "  }}");
    writeln!(out);

    writeln!(out, "  {pascal}Client(const {pascal}Client&) = delete;");
    writeln!(
        out,
        "  {pascal}Client& operator=(const {pascal}Client&) = delete;"
    );
    writeln!(out);
    writeln!(
        out,
        "  {pascal}Client({pascal}Client&& other) noexcept : vtable_(other.vtable_), handle_(other.handle_) {{"
    );
    writeln!(out, "    other.vtable_ = nullptr;");
    writeln!(out, "    other.handle_ = nullptr;");
    writeln!(out, "  }}");
    writeln!(out);
    writeln!(
        out,
        "  {pascal}Client& operator=({pascal}Client&& other) noexcept {{"
    );
    writeln!(out, "    if (this != &other) {{");
    writeln!(out, "      reset();");
    writeln!(out, "      vtable_ = other.vtable_;");
    writeln!(out, "      handle_ = other.handle_;");
    writeln!(out, "      other.vtable_ = nullptr;");
    writeln!(out, "      other.handle_ = nullptr;");
    writeln!(out, "    }}");
    writeln!(out, "    return *this;");
    writeln!(out, "  }}");
    writeln!(out);
    writeln!(out, "  ~{pascal}Client() override {{ reset(); }}");
    writeln!(out);
    writeln!(out, "  void reset() noexcept {{");
    writeln!(out, "    if (vtable_ && handle_) {{");
    writeln!(out, "      vtable_->destroy(handle_);");
    writeln!(out, "    }}");
    writeln!(out, "    handle_ = nullptr;");
    writeln!(out, "  }}");
    writeln!(out);
    writeln!(
        out,
        "  const NvHybrid{pascal}VTable* vtable() const noexcept {{ return vtable_; }}"
    );
    writeln!(
        out,
        "  NvAppHandle handle() const noexcept {{ return handle_; }}"
    );
    writeln!(out);

    if let Some(v) = view {
        emit_cpp_set_props(out, pascal, v);
    }

    for method in methods {
        emit_cpp_client_method(out, method, spec);
    }

    writeln!(out, " private:");
    writeln!(
        out,
        "  OwnedBytes own(NvHybridOwnedBytes raw) const noexcept {{ return OwnedBytes(raw, vtable_->free_bytes); }}"
    );
    writeln!(out);
    writeln!(
        out,
        "  std::string take_string(NvHybridOwnedBytes raw) const {{"
    );
    writeln!(out, "    const OwnedBytes owned = own(raw);");
    writeln!(
        out,
        "    return std::string(reinterpret_cast<const char*>(owned.span().data()), owned.span().size());"
    );
    writeln!(out, "  }}");
    writeln!(out);
    writeln!(
        out,
        "  std::vector<uint8_t> take_bytes(NvHybridOwnedBytes raw) const {{"
    );
    writeln!(out, "    const OwnedBytes owned = own(raw);");
    writeln!(
        out,
        "    return std::vector<uint8_t>(owned.span().begin(), owned.span().end());"
    );
    writeln!(out, "  }}");
    writeln!(out);
    writeln!(out, "  const NvHybrid{pascal}VTable* vtable_ = nullptr;");
    writeln!(out, "  NvAppHandle handle_ = nullptr;");
    writeln!(out, "}};");
    writeln!(out);
}

pub(super) fn emit_cpp_set_props(out: &mut CodeWriter, pascal: &str, v: &HybridViewSpec) {
    writeln!(
        out,
        "  void setProps(const {pascal}Props& props) override {{"
    );
    if v.props.is_empty() {
        writeln!(out, "    (void)props;");
        writeln!(
            out,
            "    this->vtable_->set_props_direct(this->handle_, nullptr, 0u);"
        );
        writeln!(out, "  }}");
        writeln!(out);
        return;
    }
    writeln!(
        out,
        "    std::array<NvMapEntry, {}u> entries{{}};",
        v.props.len()
    );
    // Keep any scratch `NvValueTree`s / `BinWriter`s alive for the duration of `set_props_direct`.
    for (idx, p) in v.props.iter().enumerate() {
        let pname = cpp_ident(&p.name);
        match &p.ty {
            ty if cpp_prop_is_direct_nv_value(ty) => {}
            HybridType::Value => {
                writeln!(
                    out,
                    "    const ::nv::host::NvValueTree _prop_tree_{idx}(props.{pname});"
                );
            }
            HybridType::Optional(inner) => {
                let wname = format!("_prop_bin_{idx}");
                writeln!(out, "    ::nv::host::BinWriter {wname};");
                writeln!(out, "    if (props.{pname}.has_value()) {{");
                emit_cpp_bin_write(out, "      ", &wname, &format!("(*props.{pname})"), inner);
                writeln!(out, "    }}");
            }
            other => {
                let wname = format!("_prop_bin_{idx}");
                writeln!(out, "    ::nv::host::BinWriter {wname};");
                emit_cpp_bin_write(out, "    ", &wname, &format!("props.{pname}"), other);
            }
        }
    }
    for (idx, p) in v.props.iter().enumerate() {
        let pname = cpp_ident(&p.name);
        let key_lit = escape_c_like_string(&p.name);
        writeln!(out, "    {{");
        writeln!(out, "      NvMapEntry& entry = entries[{idx}u];");
        writeln!(
            out,
            "      entry.key = NvStrSlice{{reinterpret_cast<const uint8_t*>(\"{key_lit}\"), {}u}};",
            p.name.len()
        );
        emit_cpp_fill_nv_value(
            out,
            "      ",
            "entry.value",
            &format!("props.{pname}"),
            &p.ty,
            idx,
        );
        writeln!(out, "    }}");
    }
    writeln!(
        out,
        "    const int32_t status = this->vtable_->set_props_direct(this->handle_, entries.data(), static_cast<uint32_t>(entries.size()));"
    );
    writeln!(out, "    if (status != NV_HYBRID_OK) {{");
    writeln!(
        out,
        "      throw std::runtime_error(\"setProps failed on {pascal}\");"
    );
    writeln!(out, "    }}");
    writeln!(out, "  }}");
    writeln!(out);
}

pub(super) fn emit_cpp_client_method(
    out: &mut CodeWriter,
    method: &HybridMethodSpec,
    spec: &HybridFileSpec,
) {
    let cname = c_field_ident(&method.name);
    writeln!(out, "  {} override {{", cpp_method_signature(method));

    // Prepare arguments (`this->`, `::nv::`, and `_nv_*` avoid shadowing by parameter names).
    let mut call_args = vec!["this->handle_".to_string()];
    for (idx, p) in method.params.iter().enumerate() {
        let pname = cpp_ident(&p.name);
        if let (HybridType::Optional(inner), Some(suffix)) = (&p.ty, p.ty.optional_pod_suffix(spec))
        {
            writeln!(
                out,
                "    NvHybridOpt{suffix} _nv_arg_{idx}{{0u, {{}}}};"
            );
            writeln!(out, "    if ({pname}.has_value()) {{");
            writeln!(out, "      _nv_arg_{idx}.is_some = 1u;");
            match inner.as_ref() {
                HybridType::Bool => {
                    writeln!(
                        out,
                        "      _nv_arg_{idx}.value = static_cast<uint8_t>(*{pname} ? 1u : 0u);"
                    );
                }
                HybridType::Enum(_) => {
                    writeln!(
                        out,
                        "      _nv_arg_{idx}.value = static_cast<uint32_t>(*{pname});"
                    );
                }
                HybridType::Struct(_) => {
                    writeln!(out, "      _nv_arg_{idx}.value = {pname}->to_abi();");
                }
                _ => {
                    writeln!(out, "      _nv_arg_{idx}.value = *{pname};");
                }
            }
            writeln!(out, "    }}");
            call_args.push(format!("_nv_arg_{idx}"));
            continue;
        }
        match &p.ty {
            HybridType::Bool
            | HybridType::U8
            | HybridType::U16
            | HybridType::Usize
            | HybridType::I32
            | HybridType::U32
            | HybridType::I64
            | HybridType::U64
            | HybridType::F32
            | HybridType::F64 => call_args.push(pname),
            HybridType::Enum(_) => call_args.push(format!("static_cast<uint32_t>({pname})")),
            HybridType::Struct(_) if p.ty.is_pod(spec) => {
                call_args.push(format!("{pname}.to_abi()"));
            }
            HybridType::String => {
                writeln!(
                    out,
                    "    const NvStrSlice _nv_arg_{idx}{{reinterpret_cast<const uint8_t*>({pname}.data()), {pname}.size()}};"
                );
                call_args.push(format!("_nv_arg_{idx}"));
            }
            HybridType::Bytes => {
                writeln!(
                    out,
                    "    const NvBufferSlice _nv_arg_{idx}{{{pname}.data(), {pname}.size()}};"
                );
                call_args.push(format!("_nv_arg_{idx}"));
            }
            HybridType::Value => {
                writeln!(
                    out,
                    "    const ::nv::host::NvValueTree _nv_arg_{idx}({pname});"
                );
                call_args.push(format!("_nv_arg_{idx}.root()"));
            }
            other => {
                let wname = format!("_nv_arg_w_{idx}");
                writeln!(out, "    ::nv::host::BinWriter {wname};");
                emit_cpp_bin_write(out, "    ", &wname, &pname, other);
                call_args.push(format!("::nv::hybrid::to_slice({wname})"));
            }
        }
    }

    match &method.return_type {
        HybridType::Void => {
            writeln!(out, "    this->vtable_->{cname}({});", call_args.join(", "));
        }
        HybridType::Result { ok, .. } => {
            if !matches!(ok.as_ref(), HybridType::Void) {
                writeln!(out, "    {} _nv_raw_ok{{}};", c_return_type(ok, spec));
                call_args.push("&_nv_raw_ok".to_string());
            }
            writeln!(out, "    NvHybridOwnedBytes _nv_raw_err{{nullptr, 0, 0}};");
            call_args.push("&_nv_raw_err".to_string());
            writeln!(
                out,
                "    const int32_t _nv_status = this->vtable_->{cname}({});",
                call_args.join(", ")
            );
            writeln!(out, "    if (_nv_status != NV_HYBRID_OK) {{");
            writeln!(
                out,
                "      const std::string _nv_msg = this->take_string(_nv_raw_err);"
            );
            writeln!(
                out,
                "      throw std::runtime_error(_nv_msg.empty() ? \"hybrid call failed\" : _nv_msg);"
            );
            writeln!(out, "    }}");
            if !matches!(ok.as_ref(), HybridType::Void) {
                emit_cpp_return_decode(out, "    ", "_nv_raw_ok", ok, spec);
            }
        }
        other => {
            writeln!(
                out,
                "    const auto _nv_raw_ret = this->vtable_->{cname}({});",
                call_args.join(", ")
            );
            emit_cpp_return_decode(out, "    ", "_nv_raw_ret", other, spec);
        }
    }

    writeln!(out, "  }}");
    writeln!(out);
}

pub(super) fn emit_cpp_return_decode(
    out: &mut CodeWriter,
    indent: &str,
    var: &str,
    ty: &HybridType,
    spec: &HybridFileSpec,
) {
    match ty {
        HybridType::Void => {}
        HybridType::Bool
        | HybridType::U8
        | HybridType::U16
        | HybridType::Usize
        | HybridType::I32
        | HybridType::U32
        | HybridType::I64
        | HybridType::U64
        | HybridType::F32
        | HybridType::F64 => {
            writeln!(out, "{indent}return {var};");
        }
        HybridType::Enum(e) => {
            writeln!(out, "{indent}return static_cast<{e}>({var});");
        }
        HybridType::Struct(s) if ty.is_pod(spec) => {
            writeln!(out, "{indent}return {s}::from_abi({var});");
        }
        HybridType::String => {
            writeln!(out, "{indent}return this->take_string({var});");
        }
        HybridType::Bytes => {
            writeln!(out, "{indent}return this->take_bytes({var});");
        }
        HybridType::Value => {
            writeln!(
                out,
                "{indent}const ::nv::hybrid::OwnedBytes _nv_owned = this->own({var});"
            );
            writeln!(
                out,
                "{indent}auto _nv_dv = ::nv::host::DynamicValue::from_bytes(_nv_owned.span());"
            );
            writeln!(
                out,
                "{indent}if (!_nv_dv) throw std::runtime_error(\"malformed NvBinValue\");"
            );
            writeln!(out, "{indent}return std::move(*_nv_dv);");
        }
        // Exactly the options `c_return_type` returns as `NvHybridOpt*` (never `[T; N]`).
        HybridType::Optional(inner) if ty.optional_pod_suffix(spec).is_some() => {
            writeln!(
                out,
                "{indent}if ({var}.is_some > 1u) {{ throw std::invalid_argument(\"invalid OptPod is_some byte\"); }}"
            );
            writeln!(
                out,
                "{indent}if ({var}.is_some == 0u) {{ return std::nullopt; }}"
            );
            match inner.as_ref() {
                HybridType::Bool => {
                    writeln!(out, "{indent}if ({var}.value > 1u) {{ throw std::invalid_argument(\"invalid OptBool value byte\"); }}");
                    writeln!(out, "{indent}return {var}.value != 0u;");
                }
                HybridType::Enum(e) => {
                    writeln!(out, "{indent}return decode_{e}({var}.value);");
                }
                HybridType::Struct(s) => {
                    writeln!(out, "{indent}return {s}::from_abi({var}.value);");
                }
                _ => {
                    writeln!(out, "{indent}return {var}.value;");
                }
            }
        }
        other => {
            // Decoded straight from the peer's buffer, freed however this scope ends.
            writeln!(
                out,
                "{indent}const ::nv::hybrid::OwnedBytes _nv_owned = this->own({var});"
            );
            writeln!(
                out,
                "{indent}::nv::host::BinReader _nv_r(_nv_owned.span());"
            );
            writeln!(out, "{indent}{} _nv_out{{}};", cpp_owned_type(other));
            emit_cpp_bin_read(out, indent, "_nv_r", "_nv_out", other);
            writeln!(out, "{indent}::nv::hybrid::require_done(_nv_r);");
            writeln!(out, "{indent}return _nv_out;");
        }
    }
}
