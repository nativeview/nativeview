//! Direct-First Rust `impl = "host"` traits (`<Name>Backend` / `<Name>AsyncBackend`) and
//! `#[repr(C)] pub struct NvMod<Name>HostOps` with compile-time layout locks (extracted from
//! `direct_host_emitter.rs` to stay well under the 650-line file limit).

use crate::naming::{rust_ident, to_pascal_case, to_snake_case};
use crate::schema::{HybridFileSpec, HybridMethodSpec, HybridModuleSpec};
use crate::model::batch::DirectBatchSpec;
use crate::model::direct::{
    DirectErrKind, DirectReturnSpec, mod_host_ops_name, mod_schema_hash_const,
    mod_service_id_const,
};
use crate::writer::CodeWriter;

use super::super::super::GENERATED_ALLOW_ATTR;
use super::super::common::push_rust_direct_c_params;
use super::super::super::emit_doc_comments;
use super::super::super::type_map::{RESULT, raw_c_type, rust_owned_type, rust_param_type};

pub(crate) fn rust_batch_err_type(err: &DirectErrKind, prefix: &str) -> String {
    match err {
        DirectErrKind::ModStatus | DirectErrKind::None => "nativeview_abi::NvModStatus".to_owned(),
        DirectErrKind::CustomEnum(name) => format!("{prefix}{name}"),
        DirectErrKind::String => "::std::string::String".to_owned(),
    }
}

/// The synchronous method `x` an async `x_async` mirrors (same parameters and result), whose
/// `AsyncBackend` default then completes inline through it.
fn sync_twin<'a>(method: &HybridMethodSpec, sync_methods: &[&'a HybridMethodSpec]) -> Option<&'a HybridMethodSpec> {
    let name = method.name.strip_suffix("_async")?;
    sync_methods
        .iter()
        .find(|s| {
            s.name == name
                && s.params.len() == method.params.len()
                && s.params
                    .iter()
                    .zip(&method.params)
                    .all(|(a, b)| a.name == b.name && a.ty == b.ty)
                && s.return_type == method.return_type
        })
        .copied()
}

pub(crate) fn emit_host_traits(
    out: &mut CodeWriter,
    m: &HybridModuleSpec,
    sync_methods: &[&HybridMethodSpec],
    async_methods: &[&HybridMethodSpec],
    spec: &HybridFileSpec,
) {
    let pascal = to_pascal_case(&m.name);
    let snake = to_snake_case(&m.name);
    let batch = DirectBatchSpec::from_module(m, spec);
    if !sync_methods.is_empty() {
        emit_doc_comments(out, "", m.doc.as_deref());
        writeln!(
            out,
            "pub trait {pascal}Backend: ::core::marker::Send + ::core::marker::Sync {{"
        );
        for method in sync_methods {
            emit_doc_comments(out, "    ", method.doc.as_deref());
            write!(out, "    fn {}(&self", rust_ident(&method.name));
            if m.surface_scoped {
                write!(out, ", surface: nativeview_abi::SurfaceToken");
            }
            for p in &method.params {
                write!(out, ", {}: {}", rust_ident(&p.name), rust_param_type(&p.ty));
            }
            writeln!(out, ") -> {};", rust_owned_type(&method.return_type));
        }
        if m.surface_scoped {
            writeln!(out, "    /// *(Host-side)* Releases surface-scoped state when `_surface` closes.");
            writeln!(out, "    fn on_surface_teardown(&self, _surface: nativeview_abi::SurfaceToken) {{}}");
        }
        if let Some(ref b) = batch {
            let err_ty = rust_batch_err_type(&b.err_kind, "");
            let surf_sig = if m.surface_scoped { ", surface: nativeview_abi::SurfaceToken" } else { "" };
            let surf_arg = if m.surface_scoped { ", surface" } else { "" };
            writeln!(out, "    /// Executes an encoded command batch on this backend.");
            if b.has_replies {
                writeln!(
                    out,
                    "    fn execute_batch(&self{surf_sig}, cmds: &[u8], on_replies: &mut dyn ::core::ops::FnMut(&[u8])) -> {RESULT}<(), nativeview_abi::BatchError<{err_ty}>> {{"
                );
                writeln!(
                    out,
                    "        default_execute_{snake}_batch(self{surf_arg}, cmds, on_replies)"
                );
                writeln!(out, "    }}");
            } else {
                writeln!(
                    out,
                    "    fn execute_batch(&self{surf_sig}, cmds: &[u8]) -> {RESULT}<(), nativeview_abi::BatchError<{err_ty}>> {{"
                );
                writeln!(out, "        default_execute_{snake}_batch(self{surf_arg}, cmds)");
                writeln!(out, "    }}");
            }
        }
        writeln!(out, "}}");
        writeln!(out);
        writeln!(out, "{GENERATED_ALLOW_ATTR}");
        writeln!(
            out,
            "impl<T: {pascal}Backend + ?Sized> {pascal}Backend for ::std::sync::Arc<T> {{"
        );
        for method in sync_methods {
            let mn = rust_ident(&method.name);
            write!(out, "    #[inline] fn {mn}(&self");
            let mut arg_names = Vec::with_capacity(method.params.len() + usize::from(m.surface_scoped));
            if m.surface_scoped {
                write!(out, ", surface: nativeview_abi::SurfaceToken");
                arg_names.push("surface".to_owned());
            }
            for p in &method.params {
                let pn = rust_ident(&p.name);
                write!(out, ", {pn}: {}", rust_param_type(&p.ty));
                arg_names.push(pn);
            }
            let fwd = if arg_names.is_empty() {
                String::new()
            } else {
                format!(", {}", arg_names.join(", "))
            };
            writeln!(
                out,
                ") -> {} {{ <T as {pascal}Backend>::{mn}(&**self{fwd}) }}",
                rust_owned_type(&method.return_type)
            );
        }
        if m.surface_scoped {
            writeln!(
                out,
                "    #[inline] fn on_surface_teardown(&self, surface: nativeview_abi::SurfaceToken) {{ <T as {pascal}Backend>::on_surface_teardown(&**self, surface); }}"
            );
        }
        if let Some(ref b) = batch {
            let err_ty = rust_batch_err_type(&b.err_kind, "");
            let surf_sig = if m.surface_scoped { ", surface: nativeview_abi::SurfaceToken" } else { "" };
            let surf_arg = if m.surface_scoped { ", surface" } else { "" };
            if b.has_replies {
                writeln!(
                    out,
                    "    #[inline] fn execute_batch(&self{surf_sig}, cmds: &[u8], on_replies: &mut dyn ::core::ops::FnMut(&[u8])) -> {RESULT}<(), nativeview_abi::BatchError<{err_ty}>> {{ <T as {pascal}Backend>::execute_batch(&**self{surf_arg}, cmds, on_replies) }}"
                );
            } else {
                writeln!(
                    out,
                    "    #[inline] fn execute_batch(&self{surf_sig}, cmds: &[u8]) -> {RESULT}<(), nativeview_abi::BatchError<{err_ty}>> {{ <T as {pascal}Backend>::execute_batch(&**self{surf_arg}, cmds) }}"
                );
            }
        }
        writeln!(out, "}}");
        writeln!(out);
    }
    if !async_methods.is_empty() {
        emit_doc_comments(out, "", m.doc.as_deref());
        let twins: Vec<Option<&HybridMethodSpec>> = async_methods.iter().map(|mt| sync_twin(mt, sync_methods)).collect();
        let needs_sync = twins.iter().any(Option::is_some);
        writeln!(
            out,
            "pub trait {pascal}AsyncBackend: ::core::marker::Send + ::core::marker::Sync{} {{",
            if needs_sync { format!(" + {pascal}Backend") } else { String::new() }
        );
        for (method, twin) in async_methods.iter().zip(&twins) {
            emit_doc_comments(out, "    ", method.doc.as_deref());
            if twin.is_some() {
                writeln!(out, "    /// Defaults to completing inline with the synchronous twin.");
            }
            write!(out, "    fn {}(&self", rust_ident(&method.name));
            let mut args = Vec::new();
            if m.surface_scoped {
                write!(out, ", surface: nativeview_abi::SurfaceToken");
                args.push("surface".to_owned());
            }
            for p in &method.params {
                write!(out, ", {}: {}", rust_ident(&p.name), rust_param_type(&p.ty));
                args.push(rust_ident(&p.name));
            }
            write!(
                out,
                ", on_done: ::std::boxed::Box<dyn ::core::ops::FnOnce({}) + ::core::marker::Send>) -> ::core::option::Option<u64>",
                rust_owned_type(&method.return_type)
            );
            match twin {
                Some(t) => writeln!(
                    out,
                    " {{ on_done(<Self as {pascal}Backend>::{}(self{})); ::core::option::Option::None }}",
                    rust_ident(&t.name),
                    args.iter().map(|a| format!(", {a}")).collect::<String>()
                ),
                None => writeln!(out, ";"),
            }
        }
        writeln!(out, "    /// Cancels an in-flight async request identified by `_request_id`.");
        writeln!(out, "    fn cancel(&self, _request_id: u64) {{}}");
        if m.surface_scoped && sync_methods.is_empty() {
            writeln!(out, "    /// *(Host-side)* Releases surface-scoped state when `_surface` closes.");
            writeln!(out, "    fn on_surface_teardown(&self, _surface: nativeview_abi::SurfaceToken) {{}}");
        }
        writeln!(out, "}}");
        writeln!(out);
        writeln!(out, "{GENERATED_ALLOW_ATTR}");
        writeln!(
            out,
            "impl<T: {pascal}AsyncBackend + ?Sized> {pascal}AsyncBackend for ::std::sync::Arc<T> {{"
        );
        for method in async_methods {
            let mn = rust_ident(&method.name);
            write!(out, "    #[inline] fn {mn}(&self");
            let mut arg_names = Vec::with_capacity(method.params.len() + usize::from(m.surface_scoped));
            if m.surface_scoped {
                write!(out, ", surface: nativeview_abi::SurfaceToken");
                arg_names.push("surface".to_owned());
            }
            for p in &method.params {
                let pn = rust_ident(&p.name);
                write!(out, ", {pn}: {}", rust_param_type(&p.ty));
                arg_names.push(pn);
            }
            let fwd = if arg_names.is_empty() {
                String::new()
            } else {
                format!(", {}", arg_names.join(", "))
            };
            writeln!(
                out,
                ", on_done: ::std::boxed::Box<dyn ::core::ops::FnOnce({}) + ::core::marker::Send>) -> ::core::option::Option<u64> {{ <T as {pascal}AsyncBackend>::{mn}(&**self{fwd}, on_done) }}",
                rust_owned_type(&method.return_type)
            );
        }
        writeln!(
            out,
            "    #[inline] fn cancel(&self, request_id: u64) {{ <T as {pascal}AsyncBackend>::cancel(&**self, request_id); }}"
        );
        if m.surface_scoped && sync_methods.is_empty() {
            writeln!(
                out,
                "    #[inline] fn on_surface_teardown(&self, surface: nativeview_abi::SurfaceToken) {{ <T as {pascal}AsyncBackend>::on_surface_teardown(&**self, surface); }}"
            );
        }
        writeln!(out, "}}");
        writeln!(out);
    }
}

pub(crate) fn emit_host_ops_struct(
    out: &mut CodeWriter,
    m: &HybridModuleSpec,
    has_async: bool,
    spec: &HybridFileSpec,
) {
    let ops = mod_host_ops_name(&m.name);
    let batch = DirectBatchSpec::from_module(m, spec);
    writeln!(out, "#[repr(C)]");
    writeln!(out, "#[derive(Clone, Copy)]");
    writeln!(out, "pub struct {ops} {{");
    writeln!(out, "    pub abi_version: u32,");
    writeln!(out, "    pub struct_size: u32,");
    writeln!(out, "    pub interface_id: nativeview_abi::InterfaceId,");
    writeln!(out, "    pub reserved: u32,");
    writeln!(out, "    pub schema_hash: u64,");
    writeln!(out, "    pub host_ctx: *mut ::core::ffi::c_void,");
    if m.surface_scoped {
        writeln!(
            out,
            "    pub on_surface_teardown: ::core::option::Option<nativeview_abi::NvDirectSurfaceTeardownFn>,"
        );
    }
    for method in &m.methods {
        let mut params = vec![
            "host_ctx: *mut ::core::ffi::c_void".to_owned(),
            "surface: nativeview_abi::SurfaceToken".to_owned(),
        ];
        if method.is_async {
            params.push("request_id: u64".to_owned());
        }
        for p in &method.params {
            push_rust_direct_c_params(&mut params, &p.name, &p.ty, spec, "");
        }
        let ret = DirectReturnSpec::classify(method, spec);
        if method.is_async {
            params.push("on_done: ::core::option::Option<nativeview_abi::NvAsyncBytesDone>".to_owned());
            params.push("done_ctx: *mut ::core::ffi::c_void".to_owned());
        } else {
            if let Some(pod) = ret.sync_out_pod() {
                params.push(format!("out_ok: *mut {}", raw_c_type(pod, spec)));
            }
            if ret.uses_sync_ok_sink() {
                params.push("on_ok: ::core::option::Option<nativeview_abi::NvBytesSink>".to_owned());
                params.push("ok_ctx: *mut ::core::ffi::c_void".to_owned());
            }
            if ret.uses_sync_err_sink() {
                params.push("on_err: ::core::option::Option<nativeview_abi::NvBytesSink>".to_owned());
                params.push("err_ctx: *mut ::core::ffi::c_void".to_owned());
            }
        }
        writeln!(
            out,
            "    pub {}: ::core::option::Option<unsafe extern \"C\" fn({}) -> i32>,",
            rust_ident(&method.name),
            params.join(", ")
        );
    }
    if has_async {
        writeln!(
            out,
            "    pub cancel: ::core::option::Option<nativeview_abi::NvDirectCancelFn>,"
        );
    }
    if let Some(ref b) = batch {
        let mut bparams = vec![
            "host_ctx: *mut ::core::ffi::c_void".to_owned(),
            "surface: nativeview_abi::SurfaceToken".to_owned(),
            "cmds_ptr: *const u8".to_owned(),
            "cmds_len: usize".to_owned(),
            "out_failed_op: *mut u32".to_owned(),
        ];
        if b.has_replies {
            bparams.push("on_ok: ::core::option::Option<nativeview_abi::NvBytesSink>".to_owned());
            bparams.push("ok_ctx: *mut ::core::ffi::c_void".to_owned());
        }
        if b.uses_err_sink() {
            bparams.push("on_err: ::core::option::Option<nativeview_abi::NvBytesSink>".to_owned());
            bparams.push("err_ctx: *mut ::core::ffi::c_void".to_owned());
        }
        writeln!(
            out,
            "    pub submit_batch: ::core::option::Option<unsafe extern \"C\" fn({}) -> i32>,",
            bparams.join(", ")
        );
    }
    writeln!(out, "}}");
    writeln!(out);
    writeln!(
        out,
        "// SAFETY: Generated host-ops C ABI table carries thread-safe host context and static extern \"C\" function pointers."
    );
    writeln!(out, "unsafe impl ::core::marker::Send for {ops} {{}}");
    writeln!(
        out,
        "// SAFETY: Generated host-ops C ABI table is immutable after construction and safe to invoke concurrently."
    );
    writeln!(out, "unsafe impl ::core::marker::Sync for {ops} {{}}");
    writeln!(out, "const _: () = {{");
    writeln!(
        out,
        "    ::core::assert!(::core::mem::offset_of!({ops}, abi_version) == 0);"
    );
    writeln!(
        out,
        "    ::core::assert!(::core::mem::offset_of!({ops}, struct_size) == 4);"
    );
    writeln!(
        out,
        "    ::core::assert!(::core::mem::offset_of!({ops}, interface_id) == 8);"
    );
    writeln!(
        out,
        "    ::core::assert!(::core::mem::offset_of!({ops}, reserved) == 12);"
    );
    writeln!(
        out,
        "    ::core::assert!(::core::mem::offset_of!({ops}, schema_hash) == 16);"
    );
    writeln!(
        out,
        "    ::core::assert!(::core::mem::offset_of!({ops}, host_ctx) == 24);"
    );
    let td_slots = usize::from(m.surface_scoped);
    if m.surface_scoped {
        writeln!(
            out,
            "    ::core::assert!(::core::mem::offset_of!({ops}, on_surface_teardown) == 24 + ::core::mem::size_of::<*const ::core::ffi::c_void>());"
        );
    }
    let ptr_fields = 1usize + td_slots + m.methods.len() + usize::from(has_async) + usize::from(batch.is_some());
    if batch.is_some() {
        let sb_idx = 1usize + td_slots + m.methods.len() + usize::from(has_async);
        writeln!(
            out,
            "    ::core::assert!(::core::mem::offset_of!({ops}, submit_batch) == 24 + {sb_idx} * ::core::mem::size_of::<*const ::core::ffi::c_void>());"
        );
    }
    writeln!(
        out,
        "    ::core::assert!(::core::mem::size_of::<{ops}>() == ((24 + {ptr_fields} * ::core::mem::size_of::<*const ::core::ffi::c_void>() + ::core::mem::align_of::<{ops}>() - 1) & !(::core::mem::align_of::<{ops}>() - 1)));"
    );
    writeln!(out, "}};");
    let svc_const = mod_service_id_const(&m.name);
    let hash_const = mod_schema_hash_const(&m.name);
    writeln!(out, "// SAFETY: `{ops}` is `#[repr(C)]` with a compile-time locked 24-byte `DirectOpsHeader` prefix.");
    writeln!(out, "unsafe impl nativeview_abi::DirectHostOps for {ops} {{");
    writeln!(out, "    const SERVICE_ID: nativeview_abi::HostServiceId = {svc_const};");
    writeln!(out, "    const SCHEMA_HASH: u64 = {hash_const};");
    if m.surface_scoped {
        writeln!(out, "    const EXPECTED_RESERVED: u32 = nativeview_abi::NV_DIRECT_OPS_FLAG_SURFACE_SCOPED;");
    }
    writeln!(out, "    #[inline(always)] fn host_ctx(&self) -> *mut ::core::ffi::c_void {{ self.host_ctx }}");
    if has_async {
        writeln!(out, "    #[inline(always)] fn cancel_fn(&self) -> ::core::option::Option<nativeview_abi::NvDirectCancelFn> {{ self.cancel }}");
    }
    if m.surface_scoped {
        writeln!(out, "    #[inline(always)] fn on_surface_teardown_fn(&self) -> ::core::option::Option<nativeview_abi::NvDirectSurfaceTeardownFn> {{ self.on_surface_teardown }}");
    }
    writeln!(out, "}}");
    writeln!(out);
}
