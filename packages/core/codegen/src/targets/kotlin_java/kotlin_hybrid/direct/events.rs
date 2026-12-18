//! Kotlin Direct-First module constants and `#[event]` data class emitters.

use crate::naming::{kotlin_ident, to_pascal_case, to_snake_case};
use crate::schema::api::{GeneratedApi, GeneratedApiKind, write_block_doc};
use crate::schema::hybrid::{HybridEventSpec, HybridFileSpec, HybridModuleSpec};
use crate::writer::CodeWriter;

use super::super::type_helpers::{kotlin_int_literal, kotlin_long_literal, kotlin_type};
use super::codec::{emit_kotlin_wire_read, emit_kotlin_wire_write};

pub(crate) fn emit_kotlin_direct_constants(
    out: &mut CodeWriter,
    pascal: &str,
    m: &HybridModuleSpec,
    spec: &HybridFileSpec,
) {
    writeln!(out, "object {pascal}DirectConstants {{");
    writeln!(out, "    const val ABI_VERSION: Int = NvAbi.DIRECT_ABI_VERSION");
    writeln!(
        out,
        "    const val SERVICE_ID: Int = {} // 0x{:08X}",
        kotlin_int_literal(m.interface_id().raw()),
        m.interface_id()
    );
    writeln!(
        out,
        "    const val SCHEMA_HASH: Long = {} // 0x{:016X}",
        kotlin_long_literal(m.schema_hash(spec)),
        m.schema_hash(spec)
    );
    for (idx, method) in m.methods.iter().enumerate() {
        let m_upper = to_snake_case(&method.name).to_ascii_uppercase();
        writeln!(out, "    const val METHOD_{m_upper}: Int = {}", idx + 1);
    }
    for (idx, ev) in m.events.iter().enumerate() {
        let e_upper = to_snake_case(&ev.name).to_ascii_uppercase();
        writeln!(out, "    const val EVENT_{e_upper}: Int = {}", idx + 1);
    }
    writeln!(out, "}}");
    writeln!(out);
}

pub(crate) fn emit_kotlin_module_event(
    out: &mut CodeWriter,
    api: &mut GeneratedApi,
    pascal: &str,
    ev: &HybridEventSpec,
    spec: &HybridFileSpec,
) {
    let ev_name = format!("{pascal}{}Event", to_pascal_case(&ev.name));
    write_block_doc(out, "", ev.doc.as_deref());
    if ev.params.is_empty() {
        writeln!(out, "class {ev_name} {{");
        api.push(
            &ev_name,
            GeneratedApiKind::Struct,
            format!("class {ev_name}"),
            ev.doc.as_deref(),
        );
    } else {
        writeln!(out, "data class {ev_name}(");
        api.push(
            &ev_name,
            GeneratedApiKind::Struct,
            format!("data class {ev_name}"),
            ev.doc.as_deref(),
        );
        for (idx, p) in ev.params.iter().enumerate() {
            let comma = if idx + 1 == ev.params.len() { "" } else { "," };
            let pname = kotlin_ident(&p.name);
            let pty = kotlin_type(&p.ty);
            writeln!(out, "    val {pname}: {pty}{comma}");
            api.push_member(
                &ev_name,
                &pname,
                GeneratedApiKind::Field,
                format!("val {pname}: {pty}"),
                None,
            );
        }
        writeln!(out, ") {{");
    }
    writeln!(out, "    fun encodeWire(w: WireCodec.Writer) {{");
    for p in &ev.params {
        let pname = kotlin_ident(&p.name);
        emit_kotlin_wire_write(out, "        ", "w", &format!("this.{pname}"), &p.ty, spec, 0);
    }
    writeln!(out, "    }}");
    writeln!(out, "    companion object {{");
    writeln!(out, "        fun decodeWire(r: WireCodec.Reader): {ev_name} {{");
    for (idx, p) in ev.params.iter().enumerate() {
        writeln!(out, "            val _nvF{idx}: {}", kotlin_type(&p.ty));
        emit_kotlin_wire_read(out, "            ", "r", &format!("_nvF{idx}"), &p.ty, spec, 0);
    }
    write!(out, "            return {ev_name}(");
    for (idx, p) in ev.params.iter().enumerate() {
        if idx > 0 {
            write!(out, ", ");
        }
        write!(out, "{} = _nvF{idx}", kotlin_ident(&p.name));
    }
    writeln!(out, ")");
    writeln!(out, "        }}");
    writeln!(out, "    }}");
    writeln!(out, "}}");
    writeln!(out);
}
