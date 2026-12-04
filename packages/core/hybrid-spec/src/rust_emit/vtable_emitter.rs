//! `#[repr(C)]` vtables, their `build_<name>_vtable` builders, and `extern "C"` trampolines.
//!
//! Every name a trampoline binds itself starts with `_nv_` (reserved by spec validation), and its
//! implementation type parameter is `NvHybridImpl` (the `NvHybrid` prefix is reserved too), so
//! spec parameter names can never shadow or collide with them.

use crate::naming::{escape_c_like_string, rust_ident, to_pascal_case, to_snake_case};
use crate::schema::{HybridFileSpec, HybridMethodSpec, HybridType};
use crate::writer::CodeWriter;

use super::type_map::{
    DEFAULT, c_param_type, c_return_type, c_zero_value, is_by_value, raw_decode_expr,
    raw_encode_expr, returns_owned_bytes,
};
use super::GENERATED_ALLOW_ATTR;

const HANDLE: &str = "nativeview_abi::NvAppHandle";

pub(super) struct VtableOwner {
    pub(super) pascal: String,
    pub(super) snake: String,
    pub(super) upper: String,
    pub(super) is_view: bool,
}

impl VtableOwner {
    pub(super) fn new(name: &str, is_view: bool) -> Self {
        let snake = to_snake_case(name);
        Self {
            pascal: to_pascal_case(name),
            upper: snake.to_ascii_uppercase(),
            snake,
            is_view,
        }
    }
}

pub(super) fn emit_rust_vtable(
    out: &mut CodeWriter,
    owner: &VtableOwner,
    methods: &[HybridMethodSpec],
    spec: &HybridFileSpec,
) {
    emit_vtable_struct(out, owner, methods, spec);
    emit_vtable_builder(out, owner, methods, spec);
}

/// `extern "C"` signature after the handle: parameters, then `Result` out-pointers.
fn c_signature_tail(method: &HybridMethodSpec, spec: &HybridFileSpec) -> String {
    let mut sig = String::new();
    for p in &method.params {
        sig.push_str(&format!(
            ", {}: {}",
            rust_ident(&p.name),
            c_param_type(&p.ty, spec)
        ));
    }
    match &method.return_type {
        HybridType::Result { ok, .. } => {
            if **ok != HybridType::Void {
                sig.push_str(&format!(", _nv_out_ok: *mut {}", c_return_type(ok, spec)));
            }
            sig.push_str(", _nv_out_err: *mut NvHybridOwnedBytes) -> i32");
        }
        HybridType::Void => sig.push(')'),
        ret => sig.push_str(&format!(") -> {}", c_return_type(ret, spec))),
    }
    sig
}

fn emit_vtable_struct(
    out: &mut CodeWriter,
    owner: &VtableOwner,
    methods: &[HybridMethodSpec],
    spec: &HybridFileSpec,
) {
    writeln!(out, "#[repr(C)]");
    writeln!(out, "pub struct NvHybrid{}VTable {{", owner.pascal);
    writeln!(out, "    pub abi_version: u32,");
    writeln!(out, "    pub interface_id: u32,");
    writeln!(out, "    pub schema_hash: u64,");
    writeln!(out, "    pub create: unsafe extern \"C\" fn() -> {HANDLE},");
    writeln!(
        out,
        "    pub destroy: unsafe extern \"C\" fn(_nv_handle: {HANDLE}),"
    );
    writeln!(
        out,
        "    pub alloc_bytes: unsafe extern \"C\" fn(_nv_len: usize) -> NvHybridOwnedBytes,"
    );
    writeln!(
        out,
        "    pub free_bytes: unsafe extern \"C\" fn(_nv_buf: NvHybridOwnedBytes),"
    );
    if owner.is_view {
        writeln!(
            out,
            "    pub set_props_direct: unsafe extern \"C\" fn(_nv_handle: {HANDLE}, _nv_entries: *const nativeview_abi::NvMapEntry, _nv_count: u32) -> i32,"
        );
    }
    for method in methods {
        writeln!(
            out,
            "    pub {}: unsafe extern \"C\" fn(_nv_handle: {HANDLE}{},",
            rust_ident(&method.name),
            c_signature_tail(method, spec)
        );
    }
    writeln!(out, "}}");
    writeln!(out);
}

fn emit_vtable_builder(
    out: &mut CodeWriter,
    owner: &VtableOwner,
    methods: &[HybridMethodSpec],
    spec: &HybridFileSpec,
) {
    let VtableOwner {
        pascal,
        snake,
        upper,
        is_view,
    } = owner;
    let bound = format!("NvHybridImpl: {pascal}Hybrid + {DEFAULT} + 'static");
    writeln!(
        out,
        "/// The C-ABI vtable of `NvHybridImpl`; every instance it creates is a boxed `NvHybridImpl`."
    );
    writeln!(out, "{GENERATED_ALLOW_ATTR}");
    writeln!(
        out,
        "pub const fn build_{snake}_vtable<{bound}>() -> NvHybrid{pascal}VTable {{"
    );
    writeln!(
        out,
        "    unsafe extern \"C\" fn _nv_create<{bound}>() -> {HANDLE} {{"
    );
    // Qualified: a spec method named `default` must not make this call ambiguous.
    writeln!(
        out,
        "        ::std::boxed::Box::into_raw(::std::boxed::Box::new(<NvHybridImpl as {DEFAULT}>::default())).cast()"
    );
    writeln!(out, "    }}");
    writeln!(
        out,
        "    unsafe extern \"C\" fn _nv_destroy<{bound}>(_nv_handle: {HANDLE}) {{"
    );
    writeln!(out, "        if !_nv_handle.is_null() {{");
    writeln!(
        out,
        "            // SAFETY: `_nv_handle` came from `_nv_create` and is destroyed once."
    );
    writeln!(
        out,
        "            ::core::mem::drop(unsafe {{ ::std::boxed::Box::from_raw(_nv_handle.cast::<NvHybridImpl>()) }});"
    );
    writeln!(out, "        }}");
    writeln!(out, "    }}");
    if *is_view {
        writeln!(
            out,
            "    unsafe extern \"C\" fn _nv_set_props_direct<{bound}>(_nv_handle: {HANDLE}, _nv_entries: *const nativeview_abi::NvMapEntry, _nv_count: u32) -> i32 {{"
        );
        writeln!(out, "        if _nv_handle.is_null() {{");
        writeln!(
            out,
            "            return NvHybridStatus::NullHandle as i32;"
        );
        writeln!(out, "        }}");
        writeln!(
            out,
            "        // SAFETY: The caller passes `_nv_count` valid entries, or null and 0."
        );
        writeln!(
            out,
            "        let Some(_nv_map) = (unsafe {{ nativeview_abi::NvMapRef::try_from_raw_parts(_nv_entries, _nv_count) }}) else {{"
        );
        writeln!(
            out,
            "            return NvHybridStatus::InvalidArg as i32;"
        );
        writeln!(out, "        }};");
        writeln!(
            out,
            "        match {pascal}Props::decode_props(_nv_map) {{"
        );
        writeln!(out, "            Ok(_nv_props) => {{");
        writeln!(
            out,
            "                // SAFETY: A non-null handle came from `_nv_create`."
        );
        writeln!(
            out,
            "                <NvHybridImpl as {pascal}Hybrid>::apply_props(unsafe {{ &mut *_nv_handle.cast::<NvHybridImpl>() }}, _nv_props);"
        );
        writeln!(out, "                NvHybridStatus::Ok as i32");
        writeln!(out, "            }}");
        writeln!(
            out,
            "            Err(_) => NvHybridStatus::InvalidArg as i32,"
        );
        writeln!(out, "        }}");
        writeln!(out, "    }}");
    }
    for method in methods {
        emit_trampoline(out, &bound, pascal, method, spec);
    }

    writeln!(out, "    NvHybrid{pascal}VTable {{");
    writeln!(out, "        abi_version: NV_HYBRID_ABI_VERSION,");
    writeln!(
        out,
        "        interface_id: NV_HYBRID_{upper}_INTERFACE_ID,"
    );
    writeln!(out, "        schema_hash: NV_HYBRID_{upper}_SCHEMA_HASH,");
    writeln!(out, "        create: _nv_create::<NvHybridImpl>,");
    writeln!(out, "        destroy: _nv_destroy::<NvHybridImpl>,");
    writeln!(
        out,
        "        alloc_bytes: nativeview_abi::hybrid::nv_hybrid_alloc_bytes,"
    );
    writeln!(
        out,
        "        free_bytes: nativeview_abi::hybrid::nv_hybrid_free_bytes,"
    );
    if *is_view {
        writeln!(
            out,
            "        set_props_direct: _nv_set_props_direct::<NvHybridImpl>,"
        );
    }
    for method in methods {
        writeln!(
            out,
            "        {}: _nv_call_{}::<NvHybridImpl>,",
            rust_ident(&method.name),
            to_snake_case(&method.name)
        );
    }
    writeln!(out, "    }}");
    writeln!(out, "}}");
    writeln!(out);
}

/// How a trampoline turns one C argument into the trait method's argument.
enum ArgDecode {
    /// Passed through unchanged (scalars and POD structs by value).
    Direct,
    /// An expression of type `Result<_, DecodeError>`.
    Fallible(String),
}

/// Every C argument is validated before it becomes a Rust value: by-value carriers through their
/// raw decode, slices through `buffer_arg` / `as_str` (null pointers, `isize::MAX` lengths).
fn arg_decode(p: &str, ty: &HybridType, spec: &HybridFileSpec) -> ArgDecode {
    if let (HybridType::Optional(inner), Some(_)) = (ty, ty.optional_pod_suffix(spec)) {
        let value =
            raw_decode_expr("_nv_v", inner, spec).unwrap_or_else(|| "Ok(_nv_v)".to_owned());
        return ArgDecode::Fallible(format!(
            "nativeview_abi::hybrid::decode_opt({p}.is_some, {p}.value, |_nv_v| {value})"
        ));
    }
    let buffer = format!("unsafe {{ nativeview_abi::hybrid::buffer_arg({p}) }}");
    match ty {
        _ if is_by_value(ty, spec) => match raw_decode_expr(p, ty, spec) {
            Some(expr) => ArgDecode::Fallible(expr),
            None => ArgDecode::Direct,
        },
        HybridType::String => ArgDecode::Fallible(format!("unsafe {{ {p}.as_str() }}")),
        HybridType::Bytes => ArgDecode::Fallible(buffer),
        HybridType::Value => ArgDecode::Fallible(format!(
            "NvHybridValue::from_ffi_ref(unsafe {{ {p}.as_ref() }})"
        )),
        _ => ArgDecode::Fallible(format!(
            "{buffer}.and_then(nativeview_abi::hybrid::decode_bin_arg)"
        )),
    }
}

/// How a trampoline returns a trait method's value across the C ABI.
enum RetEncode {
    /// An infallible expression of the C return type.
    Value(String),
    /// An expression of type `Result<NvHybridOwnedBytes, DecodeError>`.
    Encoded(String),
}

fn ret_encode(v: &str, ty: &HybridType, spec: &HybridFileSpec) -> RetEncode {
    if let (HybridType::Optional(inner), Some(suffix)) = (ty, ty.optional_pod_suffix(spec)) {
        let value = raw_encode_expr("_nv_v", inner, spec);
        return RetEncode::Value(format!(
            "match {v} {{ Some(_nv_v) => NvHybridOpt{suffix} {{ is_some: 1, value: {value} }}, None => <NvHybridOpt{suffix} as {DEFAULT}>::default() }}"
        ));
    }
    RetEncode::Value(match ty {
        _ if is_by_value(ty, spec) => raw_encode_expr(v, ty, spec),
        HybridType::String => format!("NvHybridOwnedBytes::from_string({v})"),
        HybridType::Bytes => format!("NvHybridOwnedBytes::from_vec({v})"),
        HybridType::Value => format!("NvHybridOwnedBytes::from_vec({v}.into_bytes())"),
        _ => return RetEncode::Encoded(format!("NvHybridOwnedBytes::encode(&{v})")),
    })
}

fn emit_trampoline(
    out: &mut CodeWriter,
    bound: &str,
    pascal: &str,
    method: &HybridMethodSpec,
    spec: &HybridFileSpec,
) {
    let is_result = method.return_type.is_result();
    // What a trampoline returns when it cannot call the implementation.
    let bail = |status: &str, message: &str| -> String {
        if is_result {
            format!(
                "return unsafe {{ nativeview_abi::hybrid::fail(_nv_out_err, NvHybridStatus::{status}, {message}) }};"
            )
        } else if method.return_type == HybridType::Void {
            "return;".to_owned()
        } else {
            format!("return {};", c_zero_value(&method.return_type, spec))
        }
    };

    writeln!(
        out,
        "    unsafe extern \"C\" fn _nv_call_{}<{bound}>(_nv_handle: {HANDLE}{} {{",
        to_snake_case(&method.name),
        c_signature_tail(method, spec)
    );
    writeln!(out, "        if _nv_handle.is_null() {{");
    writeln!(
        out,
        "            {}",
        bail(
            "NullHandle",
            "<::std::string::String as ::core::convert::From<&str>>::from(\"null hybrid handle\")",
        )
    );
    writeln!(out, "        }}");

    let mut args = Vec::with_capacity(method.params.len());
    for (idx, p) in method.params.iter().enumerate() {
        let pname = rust_ident(&p.name);
        match arg_decode(&pname, &p.ty, spec) {
            ArgDecode::Direct => {
                args.push(pname);
                continue;
            }
            ArgDecode::Fallible(expr) => {
                let message = format!(
                    "format!(\"invalid hybrid argument '{}': {{_nv_error}}\")",
                    escape_c_like_string(&p.name)
                );
                let on_error = if is_result {
                    "Err(_nv_error)"
                } else {
                    "Err(_)"
                };
                writeln!(out, "        let _nv_arg_{idx} = match {expr} {{");
                writeln!(out, "            Ok(_nv_v) => _nv_v,");
                writeln!(
                    out,
                    "            {on_error} => {{ {} }}",
                    bail("InvalidArg", &message)
                );
                writeln!(out, "        }};");
            }
        }
        args.push(format!("_nv_arg_{idx}"));
    }

    writeln!(
        out,
        "        // SAFETY: A non-null handle came from `_nv_create`."
    );
    writeln!(
        out,
        "        let _nv_instance = unsafe {{ &mut *_nv_handle.cast::<NvHybridImpl>() }};"
    );
    // Fully qualified, so no other trait's method of the same name can be picked.
    args.insert(0, "_nv_instance".to_owned());
    let call = format!(
        "<NvHybridImpl as {pascal}Hybrid>::{}({})",
        rust_ident(&method.name),
        args.join(", ")
    );
    match &method.return_type {
        HybridType::Void => writeln!(out, "        {call};"),
        HybridType::Result { ok, .. } if **ok == HybridType::Void => {
            writeln!(out, "        match {call} {{");
            writeln!(
                out,
                "            Ok(()) => unsafe {{ nativeview_abi::hybrid::succeed(_nv_out_err) }},"
            );
            emit_err_arm(out);
        }
        HybridType::Result { ok, .. } => {
            writeln!(out, "        match {call} {{");
            let store = if returns_owned_bytes(ok, spec) {
                "store_bytes"
            } else {
                "store"
            };
            match ret_encode("_nv_ok", ok, spec) {
                RetEncode::Value(expr) => {
                    writeln!(out, "            Ok(_nv_ok) => unsafe {{");
                    writeln!(
                        out,
                        "                nativeview_abi::hybrid::{store}(_nv_out_ok, {expr});"
                    );
                    writeln!(
                        out,
                        "                nativeview_abi::hybrid::succeed(_nv_out_err)"
                    );
                    writeln!(out, "            }},");
                }
                RetEncode::Encoded(expr) => {
                    writeln!(out, "            Ok(_nv_ok) => match {expr} {{");
                    writeln!(out, "                Ok(_nv_bytes) => unsafe {{");
                    writeln!(
                        out,
                        "                    nativeview_abi::hybrid::store_bytes(_nv_out_ok, _nv_bytes);"
                    );
                    writeln!(
                        out,
                        "                    nativeview_abi::hybrid::succeed(_nv_out_err)"
                    );
                    writeln!(out, "                }},");
                    writeln!(
                        out,
                        "                Err(_nv_error) => unsafe {{ nativeview_abi::hybrid::fail(_nv_out_err, NvHybridStatus::Err, format!(\"failed to encode hybrid result: {{_nv_error}}\")) }},"
                    );
                    writeln!(out, "            }},");
                }
            }
            emit_err_arm(out);
        }
        ret => {
            writeln!(out, "        let _nv_ret = {call};");
            match ret_encode("_nv_ret", ret, spec) {
                RetEncode::Value(expr) => writeln!(out, "        {expr}"),
                // Encoding fails only past the wire format's limits; the empty buffer then fails
                // the caller's decode instead of crossing a partial value.
                RetEncode::Encoded(expr) => {
                    writeln!(out, "        {expr}.unwrap_or(NvHybridOwnedBytes::EMPTY)")
                }
            }
        }
    }
    writeln!(out, "    }}");
}

/// The `Err` arm of a `Result` trampoline's match, closing the match.
fn emit_err_arm(out: &mut CodeWriter) {
    writeln!(
        out,
        "            Err(_nv_message) => unsafe {{ nativeview_abi::hybrid::fail(_nv_out_err, NvHybridStatus::Err, _nv_message) }},"
    );
    writeln!(out, "        }}");
}
