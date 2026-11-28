//! Direct-First Rust target emitter (`binding = "direct"`):
//! - Module constants (`NVE_MOD_<UPPER>_{SERVICE_ID,SCHEMA_HASH,METHOD_*,EVENT_*}`)
//! - `impl = "rust"` `<Name>Hybrid` trait + `export_<snake>_direct!(Impl)` C-ABI exports
//! - Delegates module events to [`super::direct_common`] and `impl = "host"` to [`super::direct_host_emitter`].

use crate::naming::{rust_ident, to_pascal_case, to_snake_case};
use crate::schema::hybrid::{
    HybridFileSpec, HybridImpl, HybridMethodSpec, HybridModuleSpec, HybridType,
};
use crate::targets::direct_model::{
    DirectErrKind, DirectOkKind, DirectReturnSpec, mod_c_fn_name, mod_event_id_const,
    mod_method_id_const, mod_schema_hash_const, mod_service_id_const,
};
use crate::writer::CodeWriter;

use super::direct_common::{
    emit_async_send_result, emit_direct_module_event, emit_rust_direct_param_decode,
    emit_sync_err_delivery, emit_sync_ok_delivery, push_rust_direct_c_params, qualify_raw_encode,
};
use super::direct_host_emitter::emit_direct_host_module;
use super::emit_doc_comments;
use super::type_map::{
    DEFAULT, RESULT, c_zero_value, raw_c_type, raw_encode_expr, rust_owned_type, rust_param_type,
};

pub(super) fn emit_direct_rust_module(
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
        "pub const {svc_const}: nve_abi::HostServiceId = nve_abi::HostServiceId(0x{:08X});",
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
            write!(out, "    fn {mname}({self_part}_nve_request_id: u64");
            for p in &method.params {
                write!(out, ", {}: {}", rust_ident(&p.name), rust_param_type(&p.ty));
            }
            writeln!(
                out,
                ", _nve_on_done: impl ::core::ops::FnOnce({ret_ty}) + ::core::marker::Send + 'static);"
            );
            let cancel_self = if m.stateless { "" } else { "&mut self, " };
            writeln!(
                out,
                "    fn {mname}_cancel({cancel_self}_nve_request_id: u64) {{}}"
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
    writeln!(out, "}}");
    writeln!(out);

    let hash_const = mod_schema_hash_const(&m.name);
    writeln!(
        out,
        "/// Exports `#[unsafe(no_mangle)] pub unsafe extern \"C\"` direct C-ABI symbols for `{pascal}`."
    );
    writeln!(out, "#[macro_export]");
    writeln!(out, "macro_rules! export_{snake}_direct {{");
    writeln!(out, "    ($impl_ty:ty) => {{");
    writeln!(out, "        #[unsafe(no_mangle)]");
    writeln!(
        out,
        "        pub extern \"C\" fn {}() -> u32 {{ nve_abi::NVE_DIRECT_ABI_VERSION }}",
        mod_c_fn_name(&m.name, "abi_version")
    );
    writeln!(out, "        #[unsafe(no_mangle)]");
    writeln!(
        out,
        "        pub extern \"C\" fn {}() -> u64 {{ $crate::{hash_const} }}",
        mod_c_fn_name(&m.name, "schema_hash")
    );
    if !m.stateless {
        writeln!(out, "        #[unsafe(no_mangle)]");
        writeln!(
            out,
            "        pub unsafe extern \"C\" fn {}() -> nve_abi::NveAppHandle {{",
            mod_c_fn_name(&m.name, "create")
        );
        writeln!(out, "            match ::std::panic::catch_unwind(::std::panic::AssertUnwindSafe(|| <$impl_ty as {DEFAULT}>::default())) {{");
        writeln!(out, "                {RESULT}::Ok(_nve_v) => ::std::boxed::Box::into_raw(::std::boxed::Box::new(_nve_v)).cast(),");
        writeln!(out, "                {RESULT}::Err(_) => ::core::ptr::null_mut(),");
        writeln!(out, "            }}");
        writeln!(out, "        }}");
        writeln!(out, "        #[unsafe(no_mangle)]");
        writeln!(
            out,
            "        pub unsafe extern \"C\" fn {}(_nve_handle: nve_abi::NveAppHandle) {{",
            mod_c_fn_name(&m.name, "destroy")
        );
        writeln!(out, "            if !_nve_handle.is_null() {{");
        writeln!(out, "                let _ = ::std::panic::catch_unwind(::std::panic::AssertUnwindSafe(|| {{");
        writeln!(out, "                    ::core::mem::drop(unsafe {{ ::std::boxed::Box::from_raw(_nve_handle.cast::<$impl_ty>()) }});");
        writeln!(out, "                }}));");
        writeln!(out, "            }}");
        writeln!(out, "        }}");
    }
    for method in &m.methods {
        emit_direct_rust_export_fn(out, m, method, spec);
    }
    writeln!(out, "    }};");
    writeln!(out, "}}");
    writeln!(out);
}

fn qualify_crate_raw_ty(ty: &HybridType, spec: &HybridFileSpec) -> String {
    let raw = raw_c_type(ty, spec);
    if raw.starts_with("NveHybridRaw") {
        format!("$crate::{raw}")
    } else {
        raw
    }
}

fn emit_direct_rust_export_fn(
    out: &mut CodeWriter,
    m: &HybridModuleSpec,
    method: &HybridMethodSpec,
    spec: &HybridFileSpec,
) {
    let pascal = to_pascal_case(&m.name);
    let c_name = mod_c_fn_name(&m.name, &method.name);
    let ret = DirectReturnSpec::classify(method, spec);
    let mut c_params = Vec::new();
    if !m.stateless {
        c_params.push("_nve_handle: nve_abi::NveAppHandle".to_owned());
    }
    if method.is_async {
        c_params.push("_nve_request_id: u64".to_owned());
    }
    for p in &method.params {
        push_rust_direct_c_params(&mut c_params, &p.name, &p.ty, spec, "$crate::");
    }
    if method.is_async {
        c_params.push("_nve_on_done: ::core::option::Option<nve_abi::NveAsyncBytesDone>".to_owned());
        c_params.push("_nve_done_ctx: *mut ::core::ffi::c_void".to_owned());
    } else {
        if let Some(pod) = ret.sync_out_pod() {
            c_params.push(format!("_nve_out_ok: *mut {}", qualify_crate_raw_ty(pod, spec)));
        }
        if ret.uses_sync_ok_sink() {
            c_params.push("_nve_on_ok: ::core::option::Option<nve_abi::NveBytesSink>".to_owned());
            c_params.push("_nve_ok_ctx: *mut ::core::ffi::c_void".to_owned());
        }
        if ret.uses_sync_err_sink() {
            c_params.push("_nve_on_err: ::core::option::Option<nve_abi::NveBytesSink>".to_owned());
            c_params.push("_nve_err_ctx: *mut ::core::ffi::c_void".to_owned());
        }
    }
    let c_ret = if ret.returns_status_i32() {
        " -> i32".to_owned()
    } else {
        match &ret.ok {
            DirectOkKind::Void => String::new(),
            DirectOkKind::Scalar(ty) => format!(" -> {}", qualify_crate_raw_ty(ty, spec)),
            DirectOkKind::OptPod { suffix, .. } => format!(" -> $crate::NveHybridOpt{suffix}"),
            _ => " -> i32".to_owned(),
        }
    };
    let err_ret = |code: &str| -> String {
        if ret.returns_status_i32() {
            format!("return {code};")
        } else if matches!(ret.ok, DirectOkKind::Void) {
            "return;".to_owned()
        } else {
            format!("return {};", qualify_crate_zero(&method.return_type, spec))
        }
    };

    writeln!(out, "        #[unsafe(no_mangle)]");
    writeln!(
        out,
        "        pub unsafe extern \"C\" fn {c_name}({}){c_ret} {{",
        c_params.join(", ")
    );
    writeln!(out, "            let _nve_caught = ::std::panic::catch_unwind(::std::panic::AssertUnwindSafe(|| {{");
    if !m.stateless {
        writeln!(out, "                if _nve_handle.is_null() {{ {} }}", err_ret("nve_abi::NveModStatus::NullHandle.as_i32()"));
    }
    if method.is_async {
        writeln!(out, "                let ::core::option::Option::Some(_nve_done_fn) = _nve_on_done else {{ return nve_abi::NveModStatus::InvalidArg.as_i32(); }};");
    }
    let mut call_args = Vec::new();
    if !m.stateless {
        call_args.push("unsafe { &mut *_nve_handle.cast::<$impl_ty>() }".to_owned());
    }
    if method.is_async {
        call_args.push("_nve_request_id".to_owned());
    }
    for (idx, p) in method.params.iter().enumerate() {
        let arg = emit_rust_direct_param_decode(
            out,
            "                ",
            idx,
            &p.name,
            &p.ty,
            spec,
            &err_ret("nve_abi::NveModStatus::InvalidArg.as_i32()"),
            "$crate::",
        );
        call_args.push(arg);
    }

    let trait_fn = format!("<$impl_ty as $crate::{pascal}Hybrid>::{}", rust_ident(&method.name));
    if method.is_async {
        let cb_ty = qualify_crate_owned_ty(&method.return_type);
        writeln!(out, "                struct _NveAsyncSender {{ done: nve_abi::NveAsyncBytesDone, ctx: usize, req: u64, sent: bool }}");
        writeln!(out, "                impl _NveAsyncSender {{ fn send(&mut self, status: i32, bytes: &[u8]) {{ if !self.sent {{ self.sent = true; let _ = unsafe {{ nve_abi::invoke_async_bytes_done(::core::option::Option::Some(self.done), self.ctx as *mut ::core::ffi::c_void, self.req, status, bytes) }}; }} }} }}");
        writeln!(out, "                impl ::core::ops::Drop for _NveAsyncSender {{ fn drop(&mut self) {{ if !self.sent {{ self.send(nve_abi::NveModStatus::Cancelled.as_i32(), &[]); }} }} }}");
        writeln!(out, "                let mut _nve_sender = _NveAsyncSender {{ done: _nve_done_fn, ctx: _nve_done_ctx as usize, req: _nve_request_id, sent: false }};");
        call_args.push("_nve_cb".to_owned());
        writeln!(out, "                let _nve_cb = move |_nve_res: {cb_ty}| {{");
        emit_async_send_result(out, "                    ", "_nve_sender", "_nve_res", &ret);
        writeln!(out, "                }};");
        writeln!(out, "                {trait_fn}({});", call_args.join(", "));
        writeln!(out, "                nve_abi::NveModStatus::Ok.as_i32()");
    } else {
        emit_sync_rust_export_call(out, &trait_fn, &call_args, &ret, spec);
    }

    writeln!(out, "            }}));");
    writeln!(out, "            match _nve_caught {{");
    writeln!(out, "                {RESULT}::Ok(_nve_v) => _nve_v,");
    writeln!(out, "                {RESULT}::Err(_) => {},", if ret.returns_status_i32() {
        "nve_abi::NveModStatus::InternalError.as_i32()".to_owned()
    } else if matches!(ret.ok, DirectOkKind::Void) {
        "()".to_owned()
    } else {
        qualify_crate_zero(&method.return_type, spec)
    });
    writeln!(out, "            }}");
    writeln!(out, "        }}");

    if method.is_async {
        let cancel_name = format!("{c_name}_cancel");
        let cancel_params = if m.stateless {
            "_nve_request_id: u64".to_owned()
        } else {
            "_nve_handle: nve_abi::NveAppHandle, _nve_request_id: u64".to_owned()
        };
        writeln!(out, "        #[unsafe(no_mangle)]");
        writeln!(out, "        pub unsafe extern \"C\" fn {cancel_name}({cancel_params}) {{");
        writeln!(out, "            let _ = ::std::panic::catch_unwind(::std::panic::AssertUnwindSafe(|| {{");
        if !m.stateless {
            writeln!(out, "                if _nve_handle.is_null() {{ return; }}");
            writeln!(out, "                let _nve_inst = unsafe {{ &mut *_nve_handle.cast::<$impl_ty>() }};");
            writeln!(out, "                <$impl_ty as $crate::{pascal}Hybrid>::{}_cancel(_nve_inst, _nve_request_id);", rust_ident(&method.name));
        } else {
            writeln!(out, "                <$impl_ty as $crate::{pascal}Hybrid>::{}_cancel(_nve_request_id);", rust_ident(&method.name));
        }
        writeln!(out, "            }}));");
        writeln!(out, "        }}");
    }
}

fn qualify_crate_owned_ty(ty: &HybridType) -> String {
    match ty {
        HybridType::Struct(n) | HybridType::Enum(n) | HybridType::Handle(n) => {
            format!("$crate::{n}")
        }
        HybridType::Optional(i) => {
            format!("::core::option::Option<{}>", qualify_crate_owned_ty(i))
        }
        HybridType::Vec(i) => format!("::std::vec::Vec<{}>", qualify_crate_owned_ty(i)),
        HybridType::FixedArray { elem, len } => {
            format!("[{}; {len}]", qualify_crate_owned_ty(elem))
        }
        HybridType::Result { ok, err } => {
            format!(
                "{RESULT}<{}, {}>",
                qualify_crate_owned_ty(ok),
                qualify_crate_owned_ty(err)
            )
        }
        other => rust_owned_type(other),
    }
}

fn qualify_crate_zero(ty: &HybridType, spec: &HybridFileSpec) -> String {
    let z = c_zero_value(ty, spec);
    z.replace("NveHybridOpt", "$crate::NveHybridOpt")
}

fn emit_sync_rust_export_call(
    out: &mut CodeWriter,
    trait_fn: &str,
    call_args: &[String],
    ret: &DirectReturnSpec,
    spec: &HybridFileSpec,
) {
    let call = format!("{trait_fn}({})", call_args.join(", "));
    if ret.err == DirectErrKind::None {
        match &ret.ok {
            DirectOkKind::Void => writeln!(out, "                {call};"),
            DirectOkKind::Scalar(ty) => {
                let enc = qualify_raw_encode(raw_encode_expr("_nve_ok", ty, spec), spec, "$crate::");
                writeln!(out, "                let _nve_ok = {call};");
                writeln!(out, "                {enc}");
            }
            DirectOkKind::OptPod { suffix, inner } => {
                let enc = qualify_raw_encode(raw_encode_expr("_nve_v", inner, spec), spec, "$crate::");
                writeln!(out, "                match {call} {{");
                writeln!(out, "                    ::core::option::Option::Some(_nve_v) => $crate::NveHybridOpt{suffix} {{ is_some: 1, value: {enc} }},");
                writeln!(out, "                    ::core::option::Option::None => <$crate::NveHybridOpt{suffix} as {DEFAULT}>::default(),");
                writeln!(out, "                }}");
            }
            _ => {
                writeln!(out, "                let _nve_ok = {call};");
                emit_sync_ok_delivery(out, "                ", "_nve_ok", &ret.ok, spec, "$crate::");
            }
        }
        return;
    }
    writeln!(out, "                match {call} {{");
    writeln!(out, "                    {RESULT}::Ok(_nve_ok) => {{");
    emit_sync_ok_delivery(out, "                        ", "_nve_ok", &ret.ok, spec, "$crate::");
    writeln!(out, "                    }}");
    writeln!(out, "                    {RESULT}::Err(_nve_err) => {{");
    emit_sync_err_delivery(out, "                        ", "_nve_err", &ret.err);
    writeln!(out, "                    }}");
    writeln!(out, "                }}");
}
