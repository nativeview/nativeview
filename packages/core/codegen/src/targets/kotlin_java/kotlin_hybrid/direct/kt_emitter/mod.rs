//! Android Kotlin Direct-First emitter (`<Stem>HybridSpec.generated.kt` additions):
//! - `<Pascal>DirectConstants` + module `#[event]` data classes (`encodeWire` / `decodeWire`)
//! - `impl = "rust"`: `interface Hybrid<Pascal>Spec` + `class <Pascal>DirectClient` (direct JNI -> `nv_mod_*`, zero vtable)
//! - `impl = "host"`: `interface <Pascal>Provider` + `class <Pascal>HostRegistration` + `object <Pascal>HostBridge`

mod host;

use crate::naming::{kotlin_ident, to_camel_case, to_pascal_case};
use crate::schema::api::{GeneratedApi, GeneratedApiKind};
use crate::schema::hybrid::{HybridFileSpec, HybridImpl, HybridModuleSpec, HybridType};
use crate::targets::batch_model::DirectBatchSpec;
use crate::targets::direct_model::DirectClientModel;
use crate::writer::CodeWriter;

use super::super::type_helpers::{
    kotlin_bytes_overload_masks, kotlin_jni_param_type, kotlin_jni_return_type,
    kotlin_method_sig_with_mask, kotlin_type,
};
use super::batch::{emit_kotlin_batch_builder, emit_kotlin_direct_client_submit_batch};
use super::client::emit_kotlin_unified_client;
use super::codec::{emit_kotlin_param_write, emit_kotlin_wire_read};
use super::events::{emit_kotlin_direct_constants, emit_kotlin_module_event};
use host::emit_kotlin_direct_host;

pub(crate) fn emit_kotlin_direct_module(
    out: &mut CodeWriter,
    api: &mut GeneratedApi,
    m: &HybridModuleSpec,
    spec: &HybridFileSpec,
) {
    let pascal = to_pascal_case(&m.name);
    emit_kotlin_direct_constants(out, &pascal, m, spec);
    for ev in &m.events {
        emit_kotlin_module_event(out, api, &pascal, ev, spec);
    }
    if let Some(ref b) = DirectBatchSpec::from_module(m, spec) {
        emit_kotlin_batch_builder(out, b, spec);
    }
    match m.implementation {
        HybridImpl::Rust => emit_kotlin_direct_rust_client(out, &pascal, m, spec),
        HybridImpl::Host => {
            emit_kotlin_direct_host(out, &pascal, m, spec);
            api.push(
                format!("{pascal}Provider"),
                GeneratedApiKind::HostProtocol,
                format!("interface {pascal}Provider"),
                m.doc.as_deref(),
            );
        }
    }
    if let Some(model) = DirectClientModel::from_module(m, spec) {
        emit_kotlin_unified_client(out, api, &model, spec);
    }
}

fn emit_kotlin_direct_rust_client(
    out: &mut CodeWriter,
    pascal: &str,
    m: &HybridModuleSpec,
    spec: &HybridFileSpec,
) {
    writeln!(out, "interface Hybrid{pascal}Spec {{");
    for method in &m.methods {
        let mname = kotlin_ident(&to_camel_case(&method.name));
        for (mask_idx, mask) in kotlin_bytes_overload_masks(&method.params).iter().enumerate() {
            let sig = kotlin_method_sig_with_mask(method, mask);
            if mask_idx == 0 {
                writeln!(out, "    {sig}");
            } else {
                let fwd: Vec<String> = method
                    .params
                    .iter()
                    .enumerate()
                    .map(|(idx, p)| {
                        let pn = kotlin_ident(&p.name);
                        if mask[idx] { format!("WireCodec.rawBytes({pn})") } else { pn }
                    })
                    .collect();
                writeln!(out, "    {sig} = {mname}({})", fwd.join(", "));
            }
        }
    }
    writeln!(out, "}}");
    writeln!(out);

    writeln!(
        out,
        "class {pascal}DirectClient private constructor(private var handle: Long) : Hybrid{pascal}Spec, AutoCloseable {{"
    );
    writeln!(out, "    companion object {{");
    writeln!(out, "        const val SERVICE_ID: Int = {pascal}DirectConstants.SERVICE_ID");
    writeln!(out, "        const val SCHEMA_HASH: Long = {pascal}DirectConstants.SCHEMA_HASH");
    writeln!(out);
    writeln!(out, "        fun create(): {pascal}DirectClient = {pascal}DirectClient(nativeCreate())");
    writeln!(out, "        @JvmStatic private external fun nativeCreate(): Long");
    writeln!(out, "        @JvmStatic private external fun nativeDestroy(_nvHandle: Long)");
    for method in &m.methods {
        let jni_name = format!("native{}", to_pascal_case(&method.name));
        let mut params = vec!["_nvHandle: Long".to_owned()];
        for (idx, p) in method.params.iter().enumerate() {
            let jty = kotlin_jni_param_type(&p.ty);
            params.push(format!("{}: {jty}", kotlin_ident(&p.name)));
            if jty == "ByteBuffer" {
                params.push(format!("_nvLen{idx}: Int"));
            }
        }
        let ret = kotlin_jni_return_type(&method.return_type);
        let ret_suffix = if ret == "Unit" { String::new() } else { format!(": {ret}") };
        writeln!(
            out,
            "        @JvmStatic private external fun {jni_name}({}){ret_suffix}",
            params.join(", ")
        );
    }
    let batch = DirectBatchSpec::from_module(m, spec);
    if batch.is_some() {
        writeln!(
            out,
            "        @JvmStatic private external fun nativeSubmitBatch(_nvHandle: Long, _nvCmds: ByteArray, _nvCmdsLen: Int): ByteArray"
        );
    }
    writeln!(out, "    }}");
    writeln!(out);
    writeln!(out, "    override fun close() {{");
    writeln!(out, "        val _nvH = this.handle");
    writeln!(out, "        this.handle = 0L");
    writeln!(out, "        if (_nvH != 0L) nativeDestroy(_nvH)");
    writeln!(out, "    }}");
    writeln!(out);

    for method in &m.methods {
        let jni_name = format!("native{}", to_pascal_case(&method.name));
        for mask in kotlin_bytes_overload_masks(&method.params) {
            writeln!(out, "    override {} {{", kotlin_method_sig_with_mask(method, &mask));
            let mut args = vec!["this.handle".to_owned()];
            // Buffer arguments are staged on the thread's argument stack, released when the call returns.
            let staged = method.params.iter().any(|p| kotlin_jni_param_type(&p.ty) == "ByteBuffer");
            let ind = if staged {
                writeln!(out, "        val _nvArgs = DirectArgs.current()");
                writeln!(out, "        val _nvMark = _nvArgs.mark()");
                writeln!(out, "        try {{");
                "            "
            } else {
                "        "
            };
            for (idx, p) in method.params.iter().enumerate() {
                let pname = kotlin_ident(&p.name);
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
                    | HybridType::F64
                    | HybridType::ModStatus
                    | HybridType::String => args.push(pname),
                    HybridType::Enum(_) => args.push(format!("{pname}.rawValue")),
                    HybridType::Handle(_) => args.push(format!("{pname}.requireRawValue()")),
                    HybridType::Bytes => {
                        writeln!(out, "{ind}val _nvB{idx} = _nvArgs.stage({pname})");
                        args.push(format!("_nvB{idx}"));
                        args.push(format!("_nvB{idx}.limit()"));
                    }
                    other => {
                        writeln!(out, "{ind}val _nvBuf{idx} = WireCodec.Writer()");
                        emit_kotlin_param_write(out, ind, &format!("_nvBuf{idx}"), &pname, other, mask[idx], spec);
                        writeln!(out, "{ind}val _nvB{idx} = _nvArgs.stage(_nvBuf{idx})");
                        args.push(format!("_nvB{idx}"));
                        args.push(format!("_nvB{idx}.limit()"));
                    }
                }
            }
            let call = format!("{jni_name}({})", args.join(", "));
            let effective_ret = match &method.return_type {
                HybridType::Result { ok, .. } => ok.as_ref(),
                other => other,
            };
            match effective_ret {
                HybridType::Void => writeln!(out, "{ind}{call}"),
                HybridType::Bool
                | HybridType::U8
                | HybridType::U16
                | HybridType::Usize
                | HybridType::I32
                | HybridType::U32
                | HybridType::I64
                | HybridType::U64
                | HybridType::F32
                | HybridType::F64
                | HybridType::ModStatus
                | HybridType::String
                | HybridType::Bytes => writeln!(out, "{ind}return {call}"),
                HybridType::Enum(e) => writeln!(out, "{ind}return {e}.fromRaw({call})"),
                HybridType::Handle(h) => {
                    writeln!(out, "{ind}val _nvH = {call}");
                    writeln!(out, "{ind}if (_nvH == 0L) throw DirectException(WireCodec.ModStatus.CODEC.code, \"zero {h} returned from JNI\")");
                    writeln!(out, "{ind}return {h}(_nvH)");
                }
                other => {
                    writeln!(out, "{ind}val _nvR = WireCodec.Reader({call})");
                    writeln!(out, "{ind}val _nvOut: {}", kotlin_type(other));
                    emit_kotlin_wire_read(out, ind, "_nvR", "_nvOut", other, spec, 0);
                    writeln!(out, "{ind}_nvR.requireEnd()");
                    writeln!(out, "{ind}return _nvOut");
                }
            }
            if staged {
                writeln!(out, "        }} finally {{");
                writeln!(out, "            _nvArgs.release(_nvMark)");
                writeln!(out, "        }}");
            }
            writeln!(out, "    }}");
            writeln!(out);
        }
    }
    if let Some(ref b) = batch {
        emit_kotlin_direct_client_submit_batch(out, b);
    }
    writeln!(out, "}}");
    writeln!(out);
}
