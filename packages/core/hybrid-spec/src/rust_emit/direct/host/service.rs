//! The module's single service boundary (ADR-018): `<Pascal>Contract` (one "around" hook per
//! method: validate, normalize, short-circuit or retry, identity by default), `<Pascal>Provider`
//! (every backend trait the module has), and `<Pascal>Service`, the only value `ServiceSlots` holds
//! and hosts box (`host_ops()`). The spec's `contract = "path"` wraps every call through the service
//! and through `box_<snake>_host_ops` (via `<Pascal>Checked`), so the module's Rust policy covers
//! in-process callers and every platform leaf behind the C ABI exactly once.

use crate::model::direct::mod_host_ops_name;
use crate::naming::{rust_ident, to_pascal_case, to_snake_case};
use crate::schema::{HybridMethodSpec, HybridModuleSpec, HybridType};
use crate::writer::CodeWriter;

use super::super::super::GENERATED_ALLOW_ATTR;
use super::super::super::type_map::{rust_concrete_param_type, rust_owned_type, rust_param_type};

const SURFACE: &str = "nativeview_abi::SurfaceToken";

/// The boxed completion of an async method returning `ret`.
fn done_ty(ret: &str) -> String {
    format!("::std::boxed::Box<dyn ::core::ops::FnOnce({ret}) + ::core::marker::Send>")
}

/// `(name: ty, ..)` parameters, their types and names (the spec's own params, no `surface`).
struct Params {
    decl: Vec<String>,
    tys: Vec<String>,
    names: Vec<String>,
}

fn params(method: &HybridMethodSpec) -> Params {
    let mut p = Params { decl: Vec::new(), tys: Vec::new(), names: Vec::new() };
    for param in &method.params {
        let (name, ty) = (rust_ident(&param.name), rust_param_type(&param.ty));
        p.decl.push(format!("{name}: {ty}"));
        p.tys.push(ty);
        p.names.push(name);
    }
    p
}

/// `a, b, ` (trailing comma per item, empty for none).
fn list(items: &[String]) -> String {
    items.iter().map(|s| format!("{s}, ")).collect()
}

/// The path of the module's contract (`<Pascal>NoContract` when the spec declares none).
fn contract_path(m: &HybridModuleSpec, pascal: &str) -> String {
    m.contract.clone().unwrap_or_else(|| format!("{pascal}NoContract"))
}

/// `<C as <Pascal>Contract>::m(surface, args, [on_done,] |args[, on_done]| <target>::m(recv, surface, args[, on_done]))`.
fn hooked_call(m: &HybridModuleSpec, method: &HybridMethodSpec, pascal: &str, contract: &str, target: &str, recv: &str) -> String {
    let mn = rust_ident(&method.name);
    let p = params(method);
    let surface = if m.surface_scoped { "surface, " } else { "" };
    let (done, done_fwd) = if method.is_async { ("on_done, ", "on_done") } else { ("", "") };
    let mut inner_args = Vec::new();
    if m.surface_scoped {
        inner_args.push("surface".to_owned());
    }
    inner_args.extend(p.names.iter().cloned());
    if method.is_async {
        inner_args.push("on_done".to_owned());
    }
    let mut closure_args = p.names.clone();
    if method.is_async {
        closure_args.push(done_fwd.to_owned());
    }
    format!(
        "<{contract} as {pascal}Contract>::{mn}({surface}{}{done}|{}| <{target}>::{mn}({recv}{}))",
        list(&p.names),
        closure_args.join(", "),
        inner_args.iter().map(|a| format!(", {a}")).collect::<String>()
    )
}

/// The signature tail `(&self, [surface,] params[, on_done]) -> ret` of a concrete service method
/// (`impl AsRef<[u8]>` for `Bytes` params).
fn concrete_method_sig(m: &HybridModuleSpec, method: &HybridMethodSpec) -> String {
    let ret = rust_owned_type(&method.return_type);
    let surface = if m.surface_scoped { format!(", surface: {SURFACE}") } else { String::new() };
    let decl: String = method
        .params
        .iter()
        .map(|param| format!(", {}: {}", rust_ident(&param.name), rust_concrete_param_type(&param.ty)))
        .collect();
    if method.is_async {
        format!("(&self{surface}{decl}, on_done: {}) -> ::core::option::Option<u64>", done_ty(&ret))
    } else {
        format!("(&self{surface}{decl}) -> {ret}")
    }
}

/// Bindings converting `impl AsRef<[u8]>` params to `&[u8]` before calling the contract/backend.
fn bytes_as_ref_prelude(method: &HybridMethodSpec) -> String {
    let mut out = String::new();
    for param in &method.params {
        if matches!(param.ty, HybridType::Bytes) {
            let pn = rust_ident(&param.name);
            out.push_str(&format!("let {pn}: &[u8] = {pn}.as_ref(); "));
        }
    }
    out
}
/// The signature tail `(&self, [surface,] params[, on_done]) -> ret` of a backend method.
fn method_sig(m: &HybridModuleSpec, method: &HybridMethodSpec) -> String {
    let p = params(method);
    let ret = rust_owned_type(&method.return_type);
    let surface = if m.surface_scoped { format!(", surface: {SURFACE}") } else { String::new() };
    let decl: String = p.decl.iter().map(|d| format!(", {d}")).collect();
    if method.is_async {
        format!("(&self{surface}{decl}, on_done: {}) -> ::core::option::Option<u64>", done_ty(&ret))
    } else {
        format!("(&self{surface}{decl}) -> {ret}")
    }
}

pub(crate) fn emit_service(out: &mut CodeWriter, m: &HybridModuleSpec, sync_methods: &[&HybridMethodSpec], async_methods: &[&HybridMethodSpec]) {
    if m.methods.is_empty() {
        return;
    }
    let pascal = to_pascal_case(&m.name);
    let snake = to_snake_case(&m.name);
    let contract = contract_path(m, &pascal);
    emit_contract_trait(out, m, &pascal);
    emit_provider(out, &pascal, sync_methods, async_methods);
    if m.contract.is_some() {
        emit_checked(out, m, &pascal, &contract, sync_methods, async_methods);
    }

    let ops = mod_host_ops_name(&m.name);
    writeln!(out, "/// `{pascal}`'s service: the only value `ServiceSlots` holds and hosts box, so the module's");
    writeln!(out, "/// contract (`{contract}`) wraps every in-process call and every C-ABI call exactly once.");
    writeln!(out, "#[derive(Clone)]");
    writeln!(out, "pub struct {pascal}Service(::std::sync::Arc<dyn {pascal}Provider>);");
    writeln!(out);
    writeln!(out, "impl ::core::fmt::Debug for {pascal}Service {{");
    writeln!(out, "    fn fmt(&self, f: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {{ f.write_str(\"{pascal}Service\") }}");
    writeln!(out, "}}");
    writeln!(out);
    writeln!(out, "{GENERATED_ALLOW_ATTR}");
    writeln!(out, "impl {pascal}Service {{");
    writeln!(out, "    /// Wraps a backend (a platform leaf, a browser host, an in-memory stand-in).");
    writeln!(out, "    pub fn new<B: {pascal}Provider + 'static>(backend: ::std::sync::Arc<B>) -> Self {{ Self(backend) }}");
    writeln!(out, "    /// This service as a Direct-First C-ABI `{ops}` table (the contract applied once).");
    writeln!(out, "    pub fn host_ops(&self) -> nativeview_abi::OwnedHostOps<{ops}> {{ box_{snake}_host_ops(::std::sync::Arc::clone(&self.0)) }}");
    for method in sync_methods.iter().chain(async_methods) {
        let trait_name = if method.is_async { "AsyncBackend" } else { "Backend" };
        crate::rust_emit::emit_doc_comments(out, "    ", method.doc.as_deref());
        writeln!(
            out,
            "    #[inline] pub fn {}{} {{ {}{} }}",
            rust_ident(&method.name),
            concrete_method_sig(m, method),
            bytes_as_ref_prelude(method),
            hooked_call(m, method, &pascal, &contract, &format!("dyn {pascal}Provider as {pascal}{trait_name}"), "&*self.0")
        );
    }
    if !async_methods.is_empty() {
        writeln!(out, "    /// Cancels a pending async request.");
        writeln!(out, "    #[inline] pub fn cancel(&self, request_id: u64) {{ <dyn {pascal}Provider as {pascal}AsyncBackend>::cancel(&*self.0, request_id) }}");
    }
    if m.surface_scoped {
        let td = if sync_methods.is_empty() { "AsyncBackend" } else { "Backend" };
        writeln!(out, "    /// Releases everything `surface` holds.");
        writeln!(out, "    #[inline] pub fn on_surface_teardown(&self, surface: {SURFACE}) {{ <dyn {pascal}Provider as {pascal}{td}>::on_surface_teardown(&*self.0, surface) }}");
    }
    writeln!(out, "}}");
    writeln!(out);
}

fn emit_contract_trait(out: &mut CodeWriter, m: &HybridModuleSpec, pascal: &str) {
    writeln!(out, "/// `{pascal}`'s Rust contract (spec `contract = \"path\"`): one hook per method wrapping the backend");
    writeln!(out, "/// call `next`. A hook may validate or normalize the arguments, transform the result, answer");
    writeln!(out, "/// without calling `next`, or call it again; the defaults forward at zero cost.");
    writeln!(out, "{GENERATED_ALLOW_ATTR}");
    writeln!(out, "pub trait {pascal}Contract {{");
    for method in &m.methods {
        let mn = rust_ident(&method.name);
        let p = params(method);
        let ret = rust_owned_type(&method.return_type);
        let surface = if m.surface_scoped { format!("_surface: {SURFACE}, ") } else { String::new() };
        let decl = list(&p.decl);
        if method.is_async {
            let done = done_ty(&ret);
            writeln!(
                out,
                "    #[inline(always)] fn {mn}({surface}{decl}on_done: {done}, next: impl ::core::ops::FnOnce({}{done}) -> ::core::option::Option<u64>) -> ::core::option::Option<u64> {{ next({}on_done) }}",
                list(&p.tys),
                list(&p.names)
            );
        } else {
            writeln!(
                out,
                "    #[inline(always)] fn {mn}({surface}{decl}mut next: impl ::core::ops::FnMut({}) -> {ret}) -> {ret} {{ next({}) }}",
                p.tys.join(", "),
                p.names.join(", ")
            );
        }
    }
    writeln!(out, "}}");
    writeln!(out);
    writeln!(out, "/// The identity `{pascal}Contract`.");
    writeln!(out, "#[derive(Debug, Clone, Copy, Default)]");
    writeln!(out, "pub struct {pascal}NoContract;");
    writeln!(out, "impl {pascal}Contract for {pascal}NoContract {{}}");
    writeln!(out);
}

fn emit_provider(out: &mut CodeWriter, pascal: &str, sync_methods: &[&HybridMethodSpec], async_methods: &[&HybridMethodSpec]) {
    let mut supers = Vec::new();
    if !sync_methods.is_empty() {
        supers.push(format!("{pascal}Backend"));
    }
    if !async_methods.is_empty() {
        supers.push(format!("{pascal}AsyncBackend"));
    }
    let supers = supers.join(" + ");
    writeln!(out, "/// Everything that implements `{pascal}`: {supers}.");
    writeln!(out, "pub trait {pascal}Provider: {supers} {{}}");
    writeln!(out, "impl<T: {supers} + ?Sized> {pascal}Provider for T {{}}");
    writeln!(out);
}

/// `<Pascal>Checked<T>`: `T`'s backend traits with every call wrapped by the contract (what
/// `box_<snake>_host_ops` boxes; batches run the per-op default so each op is checked too).
fn emit_checked(out: &mut CodeWriter, m: &HybridModuleSpec, pascal: &str, contract: &str, sync_methods: &[&HybridMethodSpec], async_methods: &[&HybridMethodSpec]) {
    writeln!(out, "#[doc(hidden)]");
    writeln!(out, "pub struct {pascal}Checked<T>(pub T);");
    writeln!(out);
    for (methods, trait_name) in [(sync_methods, "Backend"), (async_methods, "AsyncBackend")] {
        if methods.is_empty() {
            continue;
        }
        writeln!(out, "{GENERATED_ALLOW_ATTR}");
        writeln!(out, "impl<T: {pascal}{trait_name}> {pascal}{trait_name} for {pascal}Checked<T> {{");
        for method in methods.iter() {
            writeln!(
                out,
                "    #[inline] fn {}{} {{ {} }}",
                rust_ident(&method.name),
                method_sig(m, method),
                hooked_call(m, method, pascal, contract, &format!("T as {pascal}{trait_name}"), "&self.0")
            );
        }
        let owns_teardown = m.surface_scoped && (trait_name == "Backend" || sync_methods.is_empty());
        if owns_teardown {
            writeln!(out, "    #[inline] fn on_surface_teardown(&self, surface: {SURFACE}) {{ <T as {pascal}{trait_name}>::on_surface_teardown(&self.0, surface) }}");
        }
        if trait_name == "AsyncBackend" {
            writeln!(out, "    #[inline] fn cancel(&self, request_id: u64) {{ <T as {pascal}AsyncBackend>::cancel(&self.0, request_id) }}");
        }
        writeln!(out, "}}");
        writeln!(out);
    }
}
