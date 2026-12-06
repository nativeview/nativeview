//! `export_<snake>_web_host!("/web/js/host.js")` emitter (ADR-018): binds an `impl = "host"`
//! module to a browser JS object implementing the generated TS `Hybrid<Pascal>Host` through
//! `wasm-bindgen` structural externs, and implements the generated `<Pascal>Backend` /
//! `<Pascal>AsyncBackend` on the zero-sized `Web<Pascal>Host`.
//!
//! Rust -> JS: scalars, enums (repr) and `&str` cross as `wasm-bindgen` natives; bytes, options of
//! non-strings, structs and `Vec`s through copying converters (JS never holds a view into wasm
//! memory). JS -> Rust (returns, async results, event arguments): always a `JsValue` validated by
//! `nativeview_hybrid_web::marshal` (no lax `wasm-bindgen` coercion), structs through generated
//! per-struct readers; a mismatch is `NvModStatus::Codec`. Thrown JS errors map through
//! `status_of` / `message_of`; async results settle through the one `nativeview_hybrid_web` token
//! table. A shape the binding cannot carry expands to a `compile_error!` naming it.

use std::collections::BTreeSet;

use crate::naming::{rust_ident, to_camel_case, to_pascal_case, to_snake_case};
use crate::schema::{HybridFileSpec, HybridMethodSpec, HybridModuleSpec, HybridType};
use crate::writer::CodeWriter;

use crate::rust_emit::type_map::rust_owned_type_with_prefix;

mod body;
mod structs;

pub(super) const MARSHAL: &str = "::nativeview_hybrid_web::marshal";
pub(super) const STATUS: &str = "nativeview_abi::NvModStatus";

/// The first type the binding cannot carry, if any.
fn unsupported(ty: &HybridType, spec: &HybridFileSpec) -> Option<String> {
    match ty {
        HybridType::Value | HybridType::ConstPtr(_) | HybridType::MutPtr(_) | HybridType::Handle(_) => {
            Some(format!("{ty:?}"))
        }
        HybridType::Optional(inner) | HybridType::Vec(inner) => unsupported(inner, spec),
        HybridType::FixedArray { elem, .. } => unsupported(elem, spec),
        HybridType::Result { ok, err } => unsupported(ok, spec).or_else(|| match err.as_ref() {
            HybridType::ModStatus | HybridType::String => None,
            other => Some(format!("error type {other:?}")),
        }),
        HybridType::Struct(name) => spec
            .find_struct(name)
            .and_then(|s| s.fields.iter().find_map(|f| unsupported(&f.ty, spec))),
        _ => None,
    }
}

/// Every struct reachable from `ty`, inner structs first.
fn collect_structs(ty: &HybridType, spec: &HybridFileSpec, out: &mut Vec<String>, seen: &mut BTreeSet<String>) {
    match ty {
        HybridType::Optional(inner) | HybridType::Vec(inner) => collect_structs(inner, spec, out, seen),
        HybridType::FixedArray { elem, .. } => collect_structs(elem, spec, out, seen),
        HybridType::Result { ok, .. } => collect_structs(ok, spec, out, seen),
        HybridType::Struct(name) if seen.insert(name.clone()) => {
            if let Some(s) = spec.find_struct(name) {
                for f in &s.fields {
                    collect_structs(&f.ty, spec, out, seen);
                }
            }
            out.push(name.clone());
        }
        _ => {}
    }
}

/// Expression of type `Result<T, NvModStatus>` reading `ty` from the `&JsValue` expression `v`.
pub(super) fn from_js(ty: &HybridType, v: &str, spec: &HybridFileSpec) -> String {
    match ty {
        HybridType::Void => format!("{MARSHAL}::void_from_js({v})"),
        HybridType::Bool => format!("{MARSHAL}::bool_from_js({v})"),
        HybridType::String => format!("{MARSHAL}::string_from_js({v})"),
        HybridType::Bytes => format!("{MARSHAL}::bytes_from_js({v})"),
        HybridType::Enum(name) => {
            let repr = spec.find_enum(name).map_or("u32", |e| e.repr_str());
            format!(
                "{MARSHAL}::number_from_js::<{repr}>({v}).and_then(|n| $($spec)::+::{name}::try_from_{repr}(n).ok_or({STATUS}::Codec))"
            )
        }
        HybridType::ModStatus => format!(
            "{MARSHAL}::number_from_js::<i32>({v}).and_then(|n| {STATUS}::try_from_i32(n).ok_or({STATUS}::Codec))"
        ),
        HybridType::Optional(inner) => {
            format!("{MARSHAL}::option_from_js({v}, |_v| {})", from_js(inner, "_v", spec))
        }
        HybridType::Vec(inner) => format!("{MARSHAL}::vec_from_js({v}, |_v| {})", from_js(inner, "_v", spec)),
        HybridType::FixedArray { elem, .. } => format!(
            "{MARSHAL}::vec_from_js({v}, |_v| {}).and_then(|_a| _a.try_into().map_err(|_| {STATUS}::Codec))",
            from_js(elem, "_v", spec)
        ),
        HybridType::Struct(name) => format!("from_js_{}({v})", to_snake_case(name)),
        _ => format!("{MARSHAL}::number_from_js::<{}>({v})", rust_owned_type_with_prefix(ty, "")),
    }
}

/// `JsValue` expression for `ty` from the reference expression `v` (`&T`).
pub(super) fn to_js(ty: &HybridType, v: &str, spec: &HybridFileSpec) -> String {
    match ty {
        HybridType::Void => "wasm_bindgen::JsValue::UNDEFINED".to_owned(),
        HybridType::Bool => format!("wasm_bindgen::JsValue::from_bool(*{v})"),
        HybridType::String => format!("wasm_bindgen::JsValue::from_str({v})"),
        HybridType::Bytes => format!("{MARSHAL}::bytes_to_js({v})"),
        HybridType::Enum(name) => {
            let repr = spec.find_enum(name).map_or("u32", |e| e.repr_str());
            format!("{MARSHAL}::number_to_js(({v}).as_{repr}())")
        }
        HybridType::ModStatus => format!("{MARSHAL}::number_to_js(({v}).as_i32())"),
        HybridType::Optional(inner) => {
            format!("{MARSHAL}::option_to_js(({v}).as_ref(), |_v| {})", to_js(inner, "_v", spec))
        }
        HybridType::Vec(inner) | HybridType::FixedArray { elem: inner, .. } => {
            format!("{MARSHAL}::vec_to_js(&({v})[..], |_v| {})", to_js(inner, "_v", spec))
        }
        HybridType::Struct(name) => format!("to_js_{}({v})", to_snake_case(name)),
        _ => format!("{MARSHAL}::number_to_js(*{v})"),
    }
}

/// `(extern parameter type, argument expression)` for a Rust -> JS backend parameter `name: ty`.
fn extern_param(name: &str, ty: &HybridType, spec: &HybridFileSpec) -> (String, String) {
    match ty {
        HybridType::Bool | HybridType::U8 | HybridType::U16 | HybridType::U32 | HybridType::I32
        | HybridType::Usize | HybridType::F32 | HybridType::F64 | HybridType::U64 | HybridType::I64 => {
            (rust_owned_type_with_prefix(ty, ""), name.to_owned())
        }
        HybridType::String => ("&str".to_owned(), name.to_owned()),
        // Copied into a fresh `Uint8Array` by the extern block's `slice = copy`: a host may keep it.
        HybridType::Bytes => ("&[u8]".to_owned(), name.to_owned()),
        HybridType::Enum(e) => {
            let repr = spec.find_enum(e).map_or("u32", |e| e.repr_str()).to_owned();
            (repr.clone(), format!("{name}.as_{repr}()"))
        }
        HybridType::ModStatus => ("i32".to_owned(), format!("{name}.as_i32()")),
        other => ("wasm_bindgen::JsValue".to_owned(), to_js(other, &format!("&{name}"), spec)),
    }
}

fn split_result(ret: &HybridType) -> (&HybridType, Option<&HybridType>) {
    match ret {
        HybridType::Result { ok, err } => (ok, Some(err)),
        other => (other, None),
    }
}

fn err_map(err: Option<&HybridType>) -> &'static str {
    match err {
        Some(HybridType::String) => "::nativeview_hybrid_web::message_of(&_e)",
        _ => "::nativeview_hybrid_web::status_of(&_e)",
    }
}

/// Why the module cannot bind, if it cannot.
fn module_unsupported(m: &HybridModuleSpec, spec: &HybridFileSpec) -> Option<String> {
    if let Some(cfg) = &m.web_config {
        if spec.find_struct(cfg).is_none() {
            return Some(format!("`web_config = \"{cfg}\"` names no spec struct"));
        }
    }
    for method in &m.methods {
        if !method.is_async && !matches!(method.return_type, HybridType::Result { .. }) {
            return Some(format!("`{}` has no error channel (return a `Result`)", method.name));
        }
        let tys = method.params.iter().map(|p| &p.ty).chain(std::iter::once(&method.return_type));
        for ty in tys {
            if let Some(what) = unsupported(ty, spec) {
                return Some(format!("`{}` uses {what}", method.name));
            }
        }
    }
    m.events.iter().find_map(|ev| {
        ev.params.iter().find_map(|p| unsupported(&p.ty, spec)).map(|w| format!("event `{}` uses {w}", ev.name))
    })
}

pub(crate) fn emit_web_host_macro(out: &mut CodeWriter, m: &HybridModuleSpec, spec: &HybridFileSpec) {
    let pascal = to_pascal_case(&m.name);
    let snake = to_snake_case(&m.name);
    emit_contract_trait(out, m, &pascal);
    let config = if m.web_config.is_some() { ", config = $config:expr" } else { "" };
    let config_fwd = if m.web_config.is_some() { "[$config]" } else { "[]" };
    writeln!(out, "/// Binds `{pascal}` to a browser JS host module exporting `create{pascal}Host(events, rt{})`", if m.web_config.is_some() { ", config" } else { "" });
    writeln!(out, "/// (ADR-018) and defines `Web{pascal}Host` implementing the backend traits on `wasm32`:");
    writeln!(out, "/// `export_{snake}_web_host!(<spec module path>, \"/js/host.js\" [, files = [\"/js/x.js\", ..]] [, contract = <impl of {pascal}WebContract>]{})`.", if m.web_config.is_some() { ", config = <expr>" } else { "" });
    writeln!(out, "/// `files` ships extra host modules `host.js` imports; `contract` runs the module's shared Rust");
    writeln!(out, "/// validation / normalization before each JS call.");
    writeln!(out, "#[macro_export]");
    writeln!(out, "macro_rules! export_{snake}_web_host {{");
    writeln!(out, "    ($($spec:ident)::+, $module:tt $(, files = [$($file:tt),* $(,)?])? $(, contract = $contract:ty)?{config} $(,)?) => {{");
    writeln!(out, "        $crate::export_{snake}_web_host!(@go [$($spec)::+] $module [$($($file),*)?] [$($contract)?] {config_fwd});");
    writeln!(out, "    }};");
    writeln!(out, "    (@go [$($spec:ident)::+] $module:tt [$($file:tt),*] [] [$($config:expr)?]) => {{");
    writeln!(out, "        $crate::export_{snake}_web_host!(@body [$($spec)::+] $module [$($file),*] [$($spec)::+::{pascal}NoContract] [$($config)?]);");
    writeln!(out, "    }};");
    writeln!(out, "    (@go [$($spec:ident)::+] $module:tt [$($file:tt),*] [$contract:ty] [$($config:expr)?]) => {{");
    writeln!(out, "        $crate::export_{snake}_web_host!(@body [$($spec)::+] $module [$($file),*] [$contract] [$($config)?]);");
    writeln!(out, "    }};");
    writeln!(out, "    (@body [$($spec:ident)::+] $module:tt [$($file:tt),*] [$contract:ty] [$($config:expr)?]) => {{");
    if let Some(reason) = module_unsupported(m, spec) {
        writeln!(out, "        ::core::compile_error!(\"export_{snake}_web_host!: {reason}\");");
    } else {
        body::emit_body(out, m, spec, &pascal, &snake);
    }
    writeln!(out, "    }};");
    writeln!(out, "}}");
    writeln!(out);
}

/// `<Pascal>WebContract`: per method an identity-default `pre_<method>` the web binding runs before
/// the JS call, so the module's shared Rust validation / normalization also covers its browser
/// leaf; `<Pascal>NoContract` is the zero-cost default.
fn emit_contract_trait(out: &mut CodeWriter, m: &HybridModuleSpec, pascal: &str) {
    writeln!(out, "/// Rust pre-call hooks of `{pascal}`'s browser binding (`export_*_web_host!(.., contract = T)`):");
    writeln!(out, "/// each may validate or transform its arguments; the defaults pass them through at zero cost.");
    writeln!(out, "pub trait {pascal}WebContract {{");
    for method in m.methods.iter().filter(|mt| !mt.params.is_empty()) {
        let (params, tys, names) = contract_parts(m, method);
        writeln!(
            out,
            "    #[inline(always)] fn pre_{}<'a>({}) -> ::core::result::Result<({}), nativeview_abi::NvModStatus> {{ ::core::result::Result::Ok(({})) }}",
            rust_ident(&method.name),
            params.join(", "),
            tys.iter().map(|t| format!("{t},")).collect::<String>(),
            names.iter().map(|n| format!("{n},")).collect::<String>()
        );
    }
    writeln!(out, "}}");
    writeln!(out, "/// The identity `{pascal}WebContract`.");
    writeln!(out, "#[derive(Debug, Clone, Copy, Default)]");
    writeln!(out, "pub struct {pascal}NoContract;");
    writeln!(out, "impl {pascal}WebContract for {pascal}NoContract {{}}");
    writeln!(out);
}

/// `(hook parameters, returned types, argument names)` of a method's `pre_` hook (borrowed strings
/// and bytes keep lifetime `'a`; `surface` is passed for context, not returned).
pub(super) fn contract_parts(m: &HybridModuleSpec, method: &HybridMethodSpec) -> (Vec<String>, Vec<String>, Vec<String>) {
    let mut params = Vec::new();
    if m.surface_scoped {
        params.push("_surface: nativeview_abi::SurfaceToken".to_owned());
    }
    let mut tys = Vec::new();
    let mut names = Vec::new();
    for p in &method.params {
        let ty = match &p.ty {
            HybridType::String => "&'a str".to_owned(),
            HybridType::Bytes => "&'a [u8]".to_owned(),
            other => rust_owned_type_with_prefix(other, ""),
        };
        let name = rust_ident(&p.name);
        params.push(format!("{name}: {ty}"));
        tys.push(ty);
        names.push(name);
    }
    (params, tys, names)
}

pub(super) struct Sig {
    pub(super) js_name: String,
    pub(super) rust_name: String,
    pub(super) extern_params: Vec<String>,
    pub(super) call_args: Vec<String>,
    pub(super) trait_params: Vec<String>,
}

/// The extern / trait signature pieces of `method` (`surface` first on surface-scoped modules).
pub(super) fn method_sig(m: &HybridModuleSpec, method: &HybridMethodSpec, spec: &HybridFileSpec) -> Sig {
    let mut sig = Sig {
        js_name: to_camel_case(&method.name),
        rust_name: rust_ident(&method.name),
        extern_params: Vec::new(),
        call_args: Vec::new(),
        trait_params: Vec::new(),
    };
    if m.surface_scoped {
        sig.extern_params.push("surface: u64".to_owned());
        sig.call_args.push("surface.to_u64()".to_owned());
        sig.trait_params.push("surface: nativeview_abi::SurfaceToken".to_owned());
    }
    for p in &method.params {
        let name = rust_ident(&p.name);
        let (ty, arg) = extern_param(&name, &p.ty, spec);
        sig.extern_params.push(format!("{name}: {ty}"));
        sig.call_args.push(arg);
        let trait_ty = match &p.ty {
            HybridType::String => "&str".to_owned(),
            HybridType::Bytes => "&[u8]".to_owned(),
            other => rust_owned_type_with_prefix(other, "$($spec)::+::"),
        };
        sig.trait_params.push(format!("{name}: {trait_ty}"));
    }
    sig
}

/// `(conversion of the `JsValue` `_v` into `Result<Ok, NvModStatus>`, error mapping of `_e`)` of a
/// sync or async method's result.
pub(super) fn result_conv(method: &HybridMethodSpec, spec: &HybridFileSpec) -> (String, &'static str) {
    let (ok, err) = split_result(&method.return_type);
    (from_js(ok, "&_v", spec), err_map(err))
}

/// One event's `wasm_bindgen` emitter: JS / Rust names, `JsValue` params, their conversions to the
/// Rust event arguments, and the generated `emit_*` path.
pub(super) struct EventParts {
    pub(super) js_name: String,
    pub(super) rust_name: String,
    pub(super) params: Vec<String>,
    pub(super) convs: Vec<String>,
    pub(super) emit: String,
}

pub(super) fn event_parts(m: &HybridModuleSpec, spec: &HybridFileSpec) -> Vec<EventParts> {
    let mod_snake = to_snake_case(&m.name);
    m.events
        .iter()
        .map(|ev| {
            let mut params = Vec::new();
            let mut convs = Vec::new();
            for p in &ev.params {
                let name = rust_ident(&p.name);
                params.push(format!("{name}: wasm_bindgen::JsValue"));
                let value = format!("match {} {{ ::core::result::Result::Ok(_x) => _x, ::core::result::Result::Err(_s) => return _s.as_i32() }}", from_js(&p.ty, &format!("&{name}"), spec));
                let by_ref = matches!(p.ty, HybridType::String | HybridType::Bytes);
                convs.push(if by_ref { format!("&{value}") } else { value });
            }
            let emit = format!("$($spec)::+::emit_{mod_snake}_{}", to_snake_case(&ev.name));
            EventParts { js_name: to_camel_case(&ev.name), rust_name: rust_ident(&ev.name), params, convs, emit }
        })
        .collect()
}

/// Every struct the module's methods and events carry, inner structs first.
pub(super) fn module_structs(m: &HybridModuleSpec, spec: &HybridFileSpec) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    for method in &m.methods {
        for p in &method.params {
            collect_structs(&p.ty, spec, &mut out, &mut seen);
        }
        collect_structs(&method.return_type, spec, &mut out, &mut seen);
    }
    for ev in &m.events {
        for p in &ev.params {
            collect_structs(&p.ty, spec, &mut out, &mut seen);
        }
    }
    if let Some(cfg) = &m.web_config {
        collect_structs(&HybridType::Struct(cfg.clone()), spec, &mut out, &mut seen);
    }
    out
}
