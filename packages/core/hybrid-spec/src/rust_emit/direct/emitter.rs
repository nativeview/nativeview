//! Direct-First Rust target emitter (`binding = "direct"`):
//! - Module constants (`NV_MOD_<UPPER>_{SERVICE_ID,SCHEMA_HASH,METHOD_*,EVENT_*}`)
//! - `impl = "rust"` `<Name>Hybrid` trait + `export_<snake>_direct!(Impl)` C-ABI exports
//! - Delegates module events to [`super::common`] and `impl = "host"` to [`super::host::emitter`].

use crate::naming::{rust_ident, to_pascal_case, to_snake_case};
use crate::schema::{
    HybridFileSpec, HybridImpl, HybridMethodSpec, HybridModuleSpec, HybridType,
};
use crate::model::batch::DirectBatchSpec;
use crate::model::direct::{
    DirectErrKind, DirectOkKind, DirectReturnSpec, mod_c_fn_name, mod_event_id_const,
    mod_method_id_const, mod_schema_hash_const, mod_service_id_const,
};
use crate::writer::CodeWriter;

use super::batch::emit_rust_batch_core;
use super::batch::transport::emit_direct_rust_batch_export_fns;
use super::common::{
    emit_async_send_result, emit_direct_module_event, emit_rust_direct_param_decode,
    emit_sync_ok_delivery, push_rust_direct_c_params,
};
use super::host::emitter::emit_direct_host_module;
use super::host::ops::rust_batch_err_type;
use super::wasm_emitter::emit_direct_rust_wasm_export_fn;
use super::super::{GENERATED_ALLOW_ATTR, emit_doc_comments};
use super::super::type_map::{
    DEFAULT, RESULT, c_zero_value, raw_c_type_with_prefix, raw_encode_expr_with_prefix,
    rust_owned_type, rust_owned_type_with_prefix, rust_param_type,
};

pub(crate) fn emit_direct_rust_module(
    out: &mut CodeWriter,
    m: &HybridModuleSpec,
    spec: &HybridFileSpec,
) {
    let pascal = to_pascal_case(&m.name);
    writeln!(
        out,
        "// ==========================================================================="
    );
    writeln!(out, "// Direct Hybrid Module: {pascal}");
    writeln!(
        out,
        "// ==========================================================================="
    );
    writeln!(out);
    emit_module_constants(out, m, spec);
    for ev in &m.events {
        emit_direct_module_event(out, m, ev, spec);
    }
    match m.implementation {
        HybridImpl::Rust => emit_direct_rust_impl(out, m, spec),
        HybridImpl::Host => emit_direct_host_module(out, m, spec),
    }
}

fn emit_module_constants(out: &mut CodeWriter, m: &HybridModuleSpec, spec: &HybridFileSpec) {
    let svc_const = mod_service_id_const(&m.name);
    let hash_const = mod_schema_hash_const(&m.name);
    writeln!(
        out,
        "pub const {svc_const}: nativeview_abi::HostServiceId = nativeview_abi::HostServiceId(0x{:08X});",
        m.interface_id().raw()
    );
    writeln!(
        out,
        "pub const {hash_const}: u64 = 0x{:016X};",
        m.schema_hash(spec)
    );
    for (idx, method) in m.methods.iter().enumerate() {
        let mc = mod_method_id_const(&m.name, &method.name);
        writeln!(out, "pub const {mc}: u32 = {};", idx + 1);
    }
    for (idx, ev) in m.events.iter().enumerate() {
        let ec = mod_event_id_const(&m.name, &ev.name);
        writeln!(out, "pub const {ec}: u32 = {};", idx + 1);
    }
    writeln!(out);
}

fn emit_direct_rust_impl(out: &mut CodeWriter, m: &HybridModuleSpec, spec: &HybridFileSpec) {
    let pascal = to_pascal_case(&m.name);
    let snake = to_snake_case(&m.name);
    emit_doc_comments(out, "", m.doc.as_deref());
    writeln!(out, "pub trait {pascal}Hybrid {{");
    for method in &m.methods {
        emit_doc_comments(out, "    ", method.doc.as_deref());
        let mname = rust_ident(&method.name);
        if method.is_async {
            let ret_ty = rust_owned_type(&method.return_type);
            let self_part = if m.stateless { "" } else { "&mut self, " };
            write!(out, "    fn {mname}({self_part}_nv_request_id: u64");
            for p in &method.params {
                write!(out, ", {}: {}", rust_ident(&p.name), rust_param_type(&p.ty));
            }
            writeln!(
                out,
                ", _nv_on_done: impl ::core::ops::FnOnce({ret_ty}) + ::core::marker::Send + 'static);"
            );
            let cancel_self = if m.stateless { "" } else { "&mut self, " };
            writeln!(
                out,
                "    fn {mname}_cancel({cancel_self}_nv_request_id: u64) {{}}"
            );
        } else {
            let mut parts = Vec::new();
            if !m.stateless {
                parts.push("&mut self".to_owned());
            }
            for p in &method.params {
                parts.push(format!("{}: {}", rust_ident(&p.name), rust_param_type(&p.ty)));
            }
            let sig_ret = match &method.return_type {
                HybridType::Void => String::new(),
                ret => format!(" -> {}", rust_owned_type(ret)),
            };
            writeln!(out, "    fn {mname}({}){sig_ret};", parts.join(", "));
        }
    }
    let batch = DirectBatchSpec::from_module(m, spec);
    if let Some(ref b) = batch {
        let err_ty = rust_batch_err_type(&b.err_kind, "");
        let self_part = if m.stateless { "" } else { "&mut self, " };
        if b.has_replies {
            writeln!(
                out,
                "    fn execute_batch({self_part}cmds: &[u8], on_replies: &mut dyn ::core::ops::FnMut(&[u8])) -> {RESULT}<(), nativeview_abi::BatchError<{err_ty}>> {{"
            );
            if m.stateless {
                writeln!(
                    out,
                    "        default_execute_{snake}_batch::<Self>(cmds, on_replies)"
                );
            } else {
                writeln!(
                    out,
                    "        default_execute_{snake}_batch(self, cmds, on_replies)"
                );
            }
            writeln!(out, "    }}");
        } else {
            writeln!(
                out,
                "    fn execute_batch({self_part}cmds: &[u8]) -> {RESULT}<(), nativeview_abi::BatchError<{err_ty}>> {{"
            );
            if m.stateless {
                writeln!(out, "        default_execute_{snake}_batch::<Self>(cmds)");
            } else {
                writeln!(out, "        default_execute_{snake}_batch(self, cmds)");
            }
            writeln!(out, "    }}");
        }
    }
    writeln!(out, "}}");
    writeln!(out);
    if let Some(ref b) = batch {
        emit_rust_batch_core(out, b, spec);
    }

    let hash_const = mod_schema_hash_const(&m.name);
    writeln!(
        out,
        "/// Exports `#[unsafe(no_mangle)] pub unsafe extern \"C\"` direct C-ABI symbols for `{pascal}`."
    );
    writeln!(out, "#[macro_export]");
    writeln!(out, "macro_rules! export_{snake}_direct {{");
    writeln!(out, "    ($impl_ty:ty) => {{");
    emit_direct_export_body(out, m, batch.as_ref(), spec, &hash_const, "$crate::");
    writeln!(out, "    }};");
    writeln!(out, "    ($impl_ty:ty, $($spec:ident)::+) => {{");
    emit_direct_export_body(out, m, batch.as_ref(), spec, &hash_const, "$($spec)::+::");
    writeln!(out, "    }};");
    writeln!(out, "}}");
    writeln!(out);
}

fn emit_direct_export_body(
    out: &mut CodeWriter,
    m: &HybridModuleSpec,
    batch: Option<&DirectBatchSpec<'_>>,
    spec: &HybridFileSpec,
    hash_const: &str,
    prefix: &str,
) {
    writeln!(out, "        #[unsafe(no_mangle)]");
    writeln!(
        out,
        "        pub extern \"C\" fn {}() -> u32 {{ nativeview_abi::NV_DIRECT_ABI_VERSION }}",
        mod_c_fn_name(&m.name, "abi_version")
    );
    writeln!(out, "        #[unsafe(no_mangle)]");
    writeln!(
        out,
        "        pub extern \"C\" fn {}() -> u64 {{ {prefix}{hash_const} }}",
        mod_c_fn_name(&m.name, "schema_hash")
    );
    if !m.stateless {
        writeln!(out, "        {GENERATED_ALLOW_ATTR}");
        writeln!(out, "        #[unsafe(no_mangle)]");
        writeln!(
            out,
            "        pub unsafe extern \"C\" fn {}() -> nativeview_abi::NvAppHandle {{",
            mod_c_fn_name(&m.name, "create")
        );
        writeln!(out, "            match ::std::panic::catch_unwind(::std::panic::AssertUnwindSafe(|| <$impl_ty as {DEFAULT}>::default())) {{");
        writeln!(out, "                {RESULT}::Ok(_nv_v) => nativeview_abi::DirectHandle::into_raw(_nv_v),");
        writeln!(out, "                {RESULT}::Err(_) => ::core::ptr::null_mut(),");
        writeln!(out, "            }}");
        writeln!(out, "        }}");
        writeln!(out, "        {GENERATED_ALLOW_ATTR}");
        writeln!(out, "        #[unsafe(no_mangle)]");
        writeln!(
            out,
            "        pub unsafe extern \"C\" fn {}(_nv_handle: nativeview_abi::NvAppHandle) {{",
            mod_c_fn_name(&m.name, "destroy")
        );
        writeln!(out, "            if !_nv_handle.is_null() {{");
        writeln!(out, "                let _ = ::std::panic::catch_unwind(::std::panic::AssertUnwindSafe(|| {{");
        writeln!(out, "                    unsafe {{ nativeview_abi::DirectHandle::<$impl_ty>::destroy(_nv_handle) }};");
        writeln!(out, "                }}));");
        writeln!(out, "            }}");
        writeln!(out, "        }}");
    }
    for method in &m.methods {
        emit_direct_rust_export_fn(out, m, method, spec, prefix);
        emit_direct_rust_wasm_export_fn(out, m, method, spec, prefix);
    }
    if let Some(b) = batch {
        emit_direct_rust_batch_export_fns(out, b, prefix);
    }
    if m.methods.iter().any(|mt| mt.is_async) {
        let create_fn = mod_c_fn_name(&m.name, "async_copy_create");
        let tramp_fn = mod_c_fn_name(&m.name, "async_copy_trampoline");
        let after_fn = mod_c_fn_name(&m.name, "async_copy_after_start");
        let release_fn = mod_c_fn_name(&m.name, "async_release_buf");
        writeln!(out, "        {GENERATED_ALLOW_ATTR}");
        writeln!(out, "        #[cfg(not(target_arch = \"wasm32\"))]");
        writeln!(out, "        #[unsafe(no_mangle)]");
        writeln!(
            out,
            "        pub unsafe extern \"C\" fn {create_fn}(listener: ::core::option::Option<nativeview_abi::NvHostInvokeCompleteFn>, ctx: *mut ::core::ffi::c_void) -> *mut ::core::ffi::c_void {{"
        );
        writeln!(out, "            unsafe {{ nativeview_abi::direct_async_copy_create(listener, ctx) }}");
        writeln!(out, "        }}");
        writeln!(out, "        {GENERATED_ALLOW_ATTR}");
        writeln!(out, "        #[cfg(not(target_arch = \"wasm32\"))]");
        writeln!(out, "        #[unsafe(no_mangle)]");
        writeln!(
            out,
            "        pub unsafe extern \"C\" fn {tramp_fn}(ctx: *mut ::core::ffi::c_void, req_id: u64, status: i32, ptr: *const u8, len: usize) {{"
        );
        writeln!(out, "            unsafe {{ nativeview_abi::direct_async_copy_trampoline(ctx, req_id, status, ptr, len) }}");
        writeln!(out, "        }}");
        writeln!(out, "        {GENERATED_ALLOW_ATTR}");
        writeln!(out, "        #[cfg(not(target_arch = \"wasm32\"))]");
        writeln!(out, "        #[unsafe(no_mangle)]");
        writeln!(
            out,
            "        pub unsafe extern \"C\" fn {after_fn}(bridge: *mut ::core::ffi::c_void, start_failed: u8) -> u8 {{"
        );
        writeln!(out, "            unsafe {{ nativeview_abi::direct_async_copy_after_start(bridge, start_failed) }}");
        writeln!(out, "        }}");
        writeln!(out, "        {GENERATED_ALLOW_ATTR}");
        writeln!(out, "        #[cfg(not(target_arch = \"wasm32\"))]");
        writeln!(out, "        #[unsafe(no_mangle)]");
        writeln!(
            out,
            "        pub unsafe extern \"C\" fn {release_fn}(buf: nativeview_abi::NvOwnedBuf) {{"
        );
        writeln!(out, "            unsafe {{ nativeview_abi::direct_async_release_buf(buf) }}");
        writeln!(out, "        }}");
    }
}

fn emit_direct_rust_export_fn(
    out: &mut CodeWriter,
    m: &HybridModuleSpec,
    method: &HybridMethodSpec,
    spec: &HybridFileSpec,
    prefix: &str,
) {
    let pascal = to_pascal_case(&m.name);
    let c_name = mod_c_fn_name(&m.name, &method.name);
    let ret = DirectReturnSpec::classify(method, spec);
    let mut c_params = Vec::new();
    if !m.stateless {
        c_params.push("_nv_handle: nativeview_abi::NvAppHandle".to_owned());
    }
    if method.is_async {
        c_params.push("_nv_request_id: u64".to_owned());
    }
    for p in &method.params {
        push_rust_direct_c_params(&mut c_params, &p.name, &p.ty, spec, prefix);
    }
    if method.is_async {
        c_params.push("_nv_on_done: ::core::option::Option<nativeview_abi::NvAsyncBytesDone>".to_owned());
        c_params.push("_nv_done_ctx: *mut ::core::ffi::c_void".to_owned());
    } else {
        if let Some(pod) = ret.sync_out_pod() {
            c_params.push(format!("_nv_out_ok: *mut {}", raw_c_type_with_prefix(pod, spec, prefix)));
        }
        if ret.uses_sync_ok_sink() {
            c_params.push("_nv_on_ok: ::core::option::Option<nativeview_abi::NvBytesSink>".to_owned());
            c_params.push("_nv_ok_ctx: *mut ::core::ffi::c_void".to_owned());
        }
        if ret.uses_sync_err_sink() {
            c_params.push("_nv_on_err: ::core::option::Option<nativeview_abi::NvBytesSink>".to_owned());
            c_params.push("_nv_err_ctx: *mut ::core::ffi::c_void".to_owned());
        }
    }
    let c_ret = if ret.returns_status_i32() {
        " -> i32".to_owned()
    } else {
        match &ret.ok {
            DirectOkKind::Void => String::new(),
            DirectOkKind::Scalar(ty) => format!(" -> {}", raw_c_type_with_prefix(ty, spec, prefix)),
            DirectOkKind::OptPod { suffix, .. } => format!(" -> {prefix}NvHybridOpt{suffix}"),
            _ => " -> i32".to_owned(),
        }
    };
    let err_ret = |code: &str| -> String {
        if ret.returns_status_i32() {
            format!("return {code};")
        } else if matches!(ret.ok, DirectOkKind::Void) {
            "return;".to_owned()
        } else {
            format!("return {};", qualify_crate_zero(&method.return_type, spec, prefix))
        }
    };

    writeln!(out, "        {GENERATED_ALLOW_ATTR}");
    writeln!(out, "        #[cfg(not(target_arch = \"wasm32\"))]");
    writeln!(out, "        #[unsafe(no_mangle)]");
    writeln!(
        out,
        "        pub unsafe extern \"C\" fn {c_name}({}){c_ret} {{",
        c_params.join(", ")
    );
    writeln!(out, "            let _nv_caught = ::std::panic::catch_unwind(::std::panic::AssertUnwindSafe(|| {{");
    if !m.stateless {
        writeln!(out, "                if _nv_handle.is_null() {{ {} }}", err_ret("nativeview_abi::NvModStatus::NullHandle.as_i32()"));
        writeln!(out, "                let ::core::result::Result::Ok(mut _nv_guard) = (unsafe {{ nativeview_abi::DirectHandle::<$impl_ty>::enter(_nv_handle) }}) else {{ {} }};", err_ret("nativeview_abi::NvModStatus::InvalidArg.as_i32()"));
    }
    if method.is_async {
        writeln!(out, "                let ::core::option::Option::Some(_nv_done_fn) = _nv_on_done else {{ return nativeview_abi::NvModStatus::InvalidArg.as_i32(); }};");
    }
    let mut call_args = Vec::new();
    if !m.stateless {
        call_args.push("&mut *_nv_guard".to_owned());
    }
    if method.is_async {
        call_args.push("_nv_request_id".to_owned());
    }
    for (idx, p) in method.params.iter().enumerate() {
        let arg = emit_rust_direct_param_decode(
            out,
            "                ",
            idx,
            p,
            spec,
            &err_ret("nativeview_abi::NvModStatus::InvalidArg.as_i32()"),
            prefix,
        );
        call_args.push(arg);
    }

    let trait_fn = format!("<$impl_ty as {prefix}{pascal}Hybrid>::{}", rust_ident(&method.name));
    if method.is_async {
        let cb_ty = rust_owned_type_with_prefix(&method.return_type, prefix);
        writeln!(out, "                let (mut _nv_sender, _nv_scope) = nativeview_abi::DirectAsyncSender::new(_nv_done_fn, _nv_done_ctx, _nv_request_id);");
        call_args.push("_nv_cb".to_owned());
        writeln!(out, "                let _nv_cb = move |_nv_res: {cb_ty}| {{");
        emit_async_send_result(out, "                    ", "&mut _nv_sender", "_nv_res", &ret);
        writeln!(out, "                }};");
        writeln!(out, "                let _nv_call = ::std::panic::catch_unwind(::std::panic::AssertUnwindSafe(|| {{");
        writeln!(out, "                    {trait_fn}({});", call_args.join(", "));
        writeln!(out, "                    nativeview_abi::NvModStatus::Ok.as_i32()");
        writeln!(out, "                }}));");
        writeln!(out, "                _nv_scope.finish(_nv_call)");
    } else {
        emit_sync_rust_export_call(out, &trait_fn, &call_args, &ret, spec, prefix);
    }

    writeln!(out, "            }}));");
    writeln!(out, "            match _nv_caught {{");
    writeln!(out, "                {RESULT}::Ok(_nv_v) => _nv_v,");
    writeln!(out, "                {RESULT}::Err(_) => {},", if ret.returns_status_i32() {
        "nativeview_abi::NvModStatus::InternalError.as_i32()".to_owned()
    } else if matches!(ret.ok, DirectOkKind::Void) {
        "()".to_owned()
    } else {
        qualify_crate_zero(&method.return_type, spec, prefix)
    });
    writeln!(out, "            }}");
    writeln!(out, "        }}");

    if method.is_async {
        let cancel_name = format!("{c_name}_cancel");
        let cancel_params = if m.stateless {
            "_nv_request_id: u64".to_owned()
        } else {
            "_nv_handle: nativeview_abi::NvAppHandle, _nv_request_id: u64".to_owned()
        };
        writeln!(out, "        {GENERATED_ALLOW_ATTR}");
        writeln!(out, "        #[unsafe(no_mangle)]");
        writeln!(out, "        pub unsafe extern \"C\" fn {cancel_name}({cancel_params}) {{");
        writeln!(out, "            let _ = ::std::panic::catch_unwind(::std::panic::AssertUnwindSafe(|| {{");
        if !m.stateless {
            writeln!(out, "                if _nv_handle.is_null() {{ return; }}");
            writeln!(out, "                // A cancel from inside a call on this handle runs when that call ends.");
            writeln!(out, "                unsafe {{ nativeview_abi::DirectHandle::<$impl_ty>::cancel_or_defer(_nv_handle, _nv_request_id, |_nv_i, _nv_id| <$impl_ty as {prefix}{pascal}Hybrid>::{}_cancel(_nv_i, _nv_id)) }};", rust_ident(&method.name));
        } else {
            writeln!(out, "                <$impl_ty as {prefix}{pascal}Hybrid>::{}_cancel(_nv_request_id);", rust_ident(&method.name));
        }
        writeln!(out, "            }}));");
        writeln!(out, "        }}");
    }
}

fn qualify_crate_zero(ty: &HybridType, spec: &HybridFileSpec, prefix: &str) -> String {
    let z = c_zero_value(ty, spec);
    z.replace("NvHybridOpt", &format!("{prefix}NvHybridOpt"))
}

fn emit_sync_rust_export_call(
    out: &mut CodeWriter,
    trait_fn: &str,
    call_args: &[String],
    ret: &DirectReturnSpec,
    spec: &HybridFileSpec,
    prefix: &str,
) {
    let call = format!("{trait_fn}({})", call_args.join(", "));
    if ret.err == DirectErrKind::None {
        match &ret.ok {
            DirectOkKind::Void => writeln!(out, "                {call};"),
            DirectOkKind::Scalar(ty) => {
                let enc = raw_encode_expr_with_prefix("_nv_ok", ty, spec, prefix);
                writeln!(out, "                let _nv_ok = {call};");
                writeln!(out, "                {enc}");
            }
            DirectOkKind::OptPod { suffix, inner } => {
                let enc = raw_encode_expr_with_prefix("_nv_v", inner, spec, prefix);
                writeln!(out, "                match {call} {{");
                writeln!(out, "                    ::core::option::Option::Some(_nv_v) => {prefix}NvHybridOpt{suffix} {{ is_some: 1, value: {enc} }},");
                writeln!(out, "                    ::core::option::Option::None => <{prefix}NvHybridOpt{suffix} as {DEFAULT}>::default(),");
                writeln!(out, "                }}");
            }
            _ => {
                writeln!(out, "                let _nv_ok = {call};");
                emit_sync_ok_delivery(out, "                ", "_nv_ok", &ret.ok, spec, prefix);
            }
        }
        return;
    }
    writeln!(
        out,
        "                nativeview_abi::deliver_sync_result({call}, |_nv_ok| {}, |_nv_err| {})",
        super::common::sync_ok_delivery_expr("_nv_ok", &ret.ok, spec, prefix),
        super::common::sync_err_delivery_expr("_nv_err", &ret.err),
    );
}
