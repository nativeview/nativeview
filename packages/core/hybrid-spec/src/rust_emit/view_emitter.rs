//! Direct modules and native views (typed `<View>Props` and `<View><Event>Event` emitters).

use crate::naming::{
    escape_c_like_string, rust_ident, sanitize_single_line_comment, to_pascal_case, to_snake_case,
};
use crate::schema::{HybridEventSpec, HybridFileSpec, HybridModuleSpec, HybridViewSpec};
use crate::writer::CodeWriter;

use super::direct::emitter::emit_direct_rust_module;
use super::emit_doc_comments;
use super::type_map::{DEFAULT, RESULT, rust_owned_type, rust_prop_default_expr};
use super::types_emitter::{RecordField, emit_record_with_default, emit_struct_codec};

pub(super) fn emit_rust_module(out: &mut CodeWriter, m: &HybridModuleSpec, spec: &HybridFileSpec) {
    emit_direct_rust_module(out, m, spec);
}

pub(super) fn emit_rust_view(out: &mut CodeWriter, v: &HybridViewSpec, spec: &HybridFileSpec) {
    let pascal = to_pascal_case(&v.name);
    let snake = to_snake_case(&v.name);
    let upper = snake.to_ascii_uppercase();
    let iface_id = v.interface_id();
    let schema_hash = v.schema_hash(spec);
    writeln!(
        out,
        "// ==========================================================================="
    );
    writeln!(out, "// Hybrid View: {pascal}");
    writeln!(
        out,
        "// ==========================================================================="
    );
    writeln!(out);
    writeln!(
        out,
        "pub const NV_HYBRID_{upper}_INTERFACE_ID: u32 = 0x{iface_id:08X};"
    );
    writeln!(
        out,
        "pub const NV_HYBRID_{upper}_SCHEMA_HASH: u64 = 0x{schema_hash:016X};"
    );
    writeln!(out);
    emit_props(out, &pascal, v);
    for ev in &v.events {
        emit_event(out, &pascal, &snake, ev, spec);
    }
}

fn emit_props(out: &mut CodeWriter, pascal: &str, v: &HybridViewSpec) {
    writeln!(out, "#[derive(Debug, Clone, PartialEq)]");
    writeln!(out, "pub struct {pascal}Props {{");
    for p in &v.props {
        emit_doc_comments(out, "    ", p.doc.as_deref());
        writeln!(
            out,
            "    pub {}: {},",
            rust_ident(&p.name),
            rust_owned_type(&p.ty)
        );
    }
    writeln!(out, "}}");
    writeln!(out);

    writeln!(out, "impl {DEFAULT} for {pascal}Props {{");
    writeln!(out, "    fn default() -> Self {{");
    writeln!(out, "        Self {{");
    for p in &v.props {
        let def = rust_prop_default_expr(&p.ty, p.default_value.as_ref());
        writeln!(out, "            {}: {def},", rust_ident(&p.name));
    }
    writeln!(out, "        }}");
    writeln!(out, "    }}");
    writeln!(out, "}}");
    writeln!(out);

    writeln!(out, "impl {pascal}Props {{");
    writeln!(
        out,
        "    /// Decodes direct props by key: unknown keys are ignored, absent props keep their defaults."
    );
    writeln!(
        out,
        "    /// A key that is not valid UTF-8 is an error, never silently skipped."
    );
    writeln!(
        out,
        "    pub fn decode_props(map: nativeview_abi::NvMapRef<'_>) -> {RESULT}<Self, nativeview_abi::DecodeError> {{"
    );
    let binding = if v.props.is_empty() {
        "props"
    } else {
        "mut props"
    };
    writeln!(out, "        let {binding} = Self::default();");
    writeln!(out, "        for entry in map.try_iter() {{");
    if v.props.is_empty() {
        writeln!(out, "            entry?;");
    } else {
        writeln!(out, "            let (key, value) = entry?;");
        writeln!(out, "            match key {{");
        for p in &v.props {
            writeln!(
                out,
                "                \"{}\" => props.{} = nativeview_abi::hybrid::HybridCodec::decode_value_ref(value)?,",
                escape_c_like_string(&p.name),
                rust_ident(&p.name)
            );
        }
        writeln!(out, "                _ => {{}}");
        writeln!(out, "            }}");
    }
    writeln!(out, "        }}");
    writeln!(out, "        Ok(props)");
    writeln!(out, "    }}");
    writeln!(out);
    writeln!(
        out,
        "    /// Zero-copy decodes props directly from a binary `NvBinValue` map view."
    );
    writeln!(
        out,
        "    pub fn decode_props_bin(view: nativeview_abi::BinValueView<'_>) -> {RESULT}<Self, nativeview_abi::DecodeError> {{"
    );
    writeln!(
        out,
        "        let Some(entries) = view.as_map() else {{"
    );
    writeln!(
        out,
        "            return Err(nativeview_abi::DecodeError::UnexpectedTag {{ expected: nativeview_abi::NvValueTag::Map, found: view.tag() as u32 }});"
    );
    writeln!(out, "        }};");
    writeln!(out, "        let {binding} = Self::default();");
    if v.props.is_empty() {
        writeln!(out, "        let _ = entries;");
    } else {
        writeln!(out, "        for (key, value) in entries {{");
        writeln!(out, "            match key {{");
        for p in &v.props {
            writeln!(
                out,
                "                \"{}\" => props.{} = nativeview_abi::hybrid::HybridCodec::decode_bin(value)?,",
                escape_c_like_string(&p.name),
                rust_ident(&p.name)
            );
        }
        writeln!(out, "                _ => {{}}");
        writeln!(out, "            }}");
        writeln!(out, "        }}");
    }
    writeln!(out, "        Ok(props)");
    writeln!(out, "    }}");
    writeln!(out, "}}");
    writeln!(out);
}

/// Typed payload struct (an `NvBinValue` map codec), its `EventBatchBuf` emitter, and a free
/// `emit_<view>_<event>`. The event crosses as one `nv.custom` `NvEvent` named `ev.name` whose
/// byte-arena payload is the encoded map.
fn emit_event(
    out: &mut CodeWriter,
    pascal: &str,
    snake: &str,
    ev: &HybridEventSpec,
    spec: &HybridFileSpec,
) {
    let ev_struct = format!("{pascal}{}Event", to_pascal_case(&ev.name));
    emit_doc_comments(out, "", ev.doc.as_deref());
    let fields: Vec<_> = ev
        .params
        .iter()
        .map(|p| RecordField {
            ident: rust_ident(&p.name),
            ty: rust_owned_type(&p.ty),
            hybrid: &p.ty,
            doc: p.doc.as_deref(),
        })
        .collect();
    let emit_default = ev.params.iter().all(|p| p.ty.supports_default(spec));
    emit_record_with_default(
        out,
        &[],
        "Debug, Clone, PartialEq",
        &ev_struct,
        &fields,
        emit_default,
    );
    let keys: Vec<&str> = ev.params.iter().map(|p| p.name.as_str()).collect();
    emit_struct_codec(out, &ev_struct, &keys);

    writeln!(out, "impl {ev_struct} {{");
    writeln!(
        out,
        "    /// Appends this event to `out` as one `nv.custom` event carrying its `NvBinValue` map."
    );
    writeln!(
        out,
        "    pub fn push_to(&self, surface: nativeview_abi::SurfaceId, node: nativeview_abi::NodeId, timestamp: nativeview_abi::TimestampUs, out: &mut nativeview_abi::EventBatchBuf) -> {RESULT}<(), nativeview_abi::DecodeError> {{"
    );
    writeln!(
        out,
        "        let data = nativeview_abi::hybrid::encode_to_vec(self)?;"
    );
    writeln!(
        out,
        "        out.try_push_custom(surface, node, timestamp, \"{}\", &data).map_err(nativeview_abi::DecodeError::InvalidEvent)",
        escape_c_like_string(&ev.name)
    );
    writeln!(out, "    }}");
    writeln!(out, "}}");
    writeln!(out);

    writeln!(
        out,
        "/// Emits `{pascal}::{}` without building a `{ev_struct}` first.",
        sanitize_single_line_comment(&ev.name)
    );
    write!(
        out,
        "pub fn emit_{snake}_{}(_nv_surface: nativeview_abi::SurfaceId, _nv_node: nativeview_abi::NodeId, _nv_timestamp: nativeview_abi::TimestampUs",
        to_snake_case(&ev.name)
    );
    for p in &ev.params {
        write!(out, ", {}: {}", rust_ident(&p.name), rust_owned_type(&p.ty));
    }
    writeln!(
        out,
        ", _nv_out: &mut nativeview_abi::EventBatchBuf) -> {RESULT}<(), nativeview_abi::DecodeError> {{"
    );
    write!(out, "    {ev_struct} {{");
    for p in &ev.params {
        write!(out, " {},", rust_ident(&p.name));
    }
    writeln!(
        out,
        " }}.push_to(_nv_surface, _nv_node, _nv_timestamp, _nv_out)"
    );
    writeln!(out, "}}");
    writeln!(out);
}
