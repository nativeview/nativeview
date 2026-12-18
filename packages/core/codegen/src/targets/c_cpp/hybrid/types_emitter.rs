//! C++20 hybrid enum emitter with [`GeneratedApi`] recording.

use crate::schema::api::{GeneratedApi, GeneratedApiKind, write_triple_slash_doc};
use crate::schema::hybrid::HybridEnumSpec;
use crate::targets::direct_model::enum_repr_c_type;
use crate::writer::CodeWriter;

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
