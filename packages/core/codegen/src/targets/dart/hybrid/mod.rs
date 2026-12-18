//! Flutter / Dart (`dart:ffi`) target emitter for NV Hybrid FFI codegen.
//!
//! Emits a binary `dart:ffi` binding file (`<stem>_hybrid.generated.dart`) backed by the static
//! zero-dependency `package:nativeview_host` runtime (`packages/core/host-dart`):
//! - Reuses `BinReader`, `BinWriter`, `DynamicValue`, `Key64`, `HybridStatus`, `HybridException`
//!   (`package:nativeview_host/nativeview_host.dart`) and `HybridOwnedBytes`, `HybridArena`, `NvValueTree`,
//!   `HybridPropsEncodable`, `HybridPropsBuilder`, `HybridPropsWriter`, plus core ABI structs and
//!   vtable typedefs (`package:nativeview_host/ffi.dart`)
//! - Emits POD `ffi.Struct`s, private POD `_NvHybridOpt*`, and `NvHybrid<Name>VTable`
//! - Emits `abstract interface class Hybrid<Name>Spec` and `class <Name>HybridClient` verifying
//!   `abiVersion` + `schemaHash`, caching vtable function closures at construction, and using
//!   scoped `HybridArena.using` for leak-free FFI calls.

mod client_emitter;
mod direct;
mod pod_abi;
mod type_helpers;
mod types_emitter;

use std::collections::BTreeSet;

use crate::schema::api::{GeneratedApi, GeneratedApiKind};
use crate::targets::direct_model::DirectClientModel;
use crate::writer::CodeWriter;
use client_emitter::{DartClientTarget, emit_dart_client, emit_dart_direct_prop_write};
use direct::client::emit_dart_unified_client;
use direct::codec::{emit_dart_module_event_class, emit_dart_module_event_emitter};
use direct::emitter::{emit_dart_direct_host_ffi_only, emit_dart_direct_module};
use pod_abi::{
    dart_ffi_array_annotation, emit_dart_pod_ffi_struct, emit_dart_pod_option_structs,
    pod_opt_struct_name, record_optional_pod,
};
use type_helpers::*;
use types_emitter::{
    emit_dart_enum, emit_dart_handle, emit_dart_struct, emit_dart_tagged_enum,
};

use crate::error::CodegenError;
use crate::naming::{
    dart_ident, escape_dart_single_quoted_string, to_camel_case, to_pascal_case,
};
use crate::schema::export::GeneratedFile;
use crate::schema::hybrid::{
    DefaultLiteral, HybridBinding, HybridDefaultValue, HybridFileSpec, HybridImpl,
    HybridMethodSpec, HybridModuleSpec, HybridStructSpec, HybridTarget, HybridType,
    HybridViewSpec, NV_HYBRID_ABI_VERSION, PodOptionScope,
};

/// Emits `<stem>_hybrid.generated.dart` using `dart:ffi` and `package:nativeview_host`.
///
/// For pure Direct `impl = "host"` specs (zero views), also emits a web-safe
/// `<stem>_hybrid_types.generated.dart` (zero `dart:ffi` / `dart:isolate`) containing the pure
/// Dart enums, value structs, event classes, and unified `<Pascal>Client`, while keeping POD
/// `ffi.Struct`s, ABI conversion extensions, and FFI thunks in `<stem>_hybrid.generated.dart`
/// (which re-exports the types file).
pub fn generate_hybrid_dart(spec: &HybridFileSpec) -> Result<Vec<GeneratedFile>, CodegenError> {
    generate_hybrid_dart_with_api(spec).map(|(files, _)| files)
}

/// Like [`generate_hybrid_dart`], also returning the structured [`GeneratedApi`] inventory for
/// documentation indexing.
pub fn generate_hybrid_dart_with_api(
    spec: &HybridFileSpec,
) -> Result<(Vec<GeneratedFile>, GeneratedApi), CodegenError> {
    spec.validate()?;
    let stem = spec.stem_snake();
    let mut api = GeneratedApi::new(HybridTarget::Dart, &stem);
    let split_web_types = !spec.modules.is_empty()
        && spec.views.is_empty()
        && spec
            .modules
            .iter()
            .all(|m| m.binding == HybridBinding::Direct && m.implementation == HybridImpl::Host);

    if split_web_types {
        let mut types_body = CodeWriter::with_capacity(8 * 1024);
        emit_dart_common(&mut types_body, spec);
        for alias in spec.serializable_handles() {
            emit_dart_handle(&mut types_body, &mut api, alias);
        }
        for e in &spec.enums {
            emit_dart_enum(&mut types_body, &mut api, e);
        }
        for te in &spec.tagged_enums {
            emit_dart_tagged_enum(&mut types_body, &mut api, te, spec);
        }
        for s in spec.structs_topological() {
            emit_dart_struct(&mut types_body, &mut api, s, spec);
        }
        for m in &spec.modules {
            let pascal = to_pascal_case(&m.name);
            for (idx, ev) in m.events.iter().enumerate() {
                emit_dart_module_event_class(&mut types_body, &pascal, idx + 1, ev, spec);
            }
            api.push(
                format!("{pascal}Provider"),
                GeneratedApiKind::HostProtocol,
                format!("abstract class {pascal}Provider"),
                m.doc.as_deref(),
            );
            if let Some(model) = DirectClientModel::from_module(m, spec) {
                emit_dart_unified_client(&mut types_body, &mut api, &model, spec);
            }
        }
        let types_str = types_body.into_string();
        let types_needs_typed_data = types_str.contains("Uint8List")
            || types_str.contains("Int8List")
            || types_str.contains("Float32List")
            || types_str.contains("Float64List")
            || types_str.contains("ByteData");
        let mut types_out = CodeWriter::with_capacity(types_str.len() + 256);
        writeln!(
            types_out,
            "// @generated by nativeview-codegen (hybrid Dart web-safe types) — DO NOT EDIT."
        );
        writeln!(
            types_out,
            "// Pure Dart data types, wire/binary codecs, and unified caller clients (zero `dart:ffi`)."
        );
        writeln!(
            types_out,
            "// ignore_for_file: no_leading_underscores_for_local_identifiers"
        );
        writeln!(types_out);
        if types_needs_typed_data {
            writeln!(types_out, "import 'dart:typed_data';");
            writeln!(types_out);
        }
        writeln!(types_out, "import 'package:nativeview_host/nativeview_host.dart';");
        writeln!(types_out);
        types_out.push_str(&types_str);

        let mut ffi_body = CodeWriter::with_capacity(12 * 1024);
        for s in spec.structs_topological() {
            if s.is_pod(spec) {
                emit_dart_pod_ffi_struct(&mut ffi_body, s, spec)?;
            }
        }
        let mut ffi_modules = CodeWriter::with_capacity(8 * 1024);
        let mut used_opt_pods = BTreeSet::new();
        for m in &spec.modules {
            let pascal = to_pascal_case(&m.name);
            for ev in &m.events {
                emit_dart_module_event_emitter(&mut ffi_modules, m, &pascal, ev);
            }
            emit_dart_direct_host_ffi_only(&mut ffi_modules, m, spec, &mut used_opt_pods);
        }
        let ffi_modules_str = ffi_modules.into_string();
        emit_dart_pod_option_structs(&mut ffi_body, spec, &used_opt_pods)?;
        ffi_body.push_str(&ffi_modules_str);
        let ffi_str = ffi_body.into_string();
        let import_ffi = spec_needs_dart_ffi(spec);
        let import_isolate = spec_needs_dart_isolate(spec);
        let import_typed_data = ffi_str.contains("Uint8List")
            || ffi_str.contains("Int8List")
            || ffi_str.contains("Float32List")
            || ffi_str.contains("Float64List")
            || ffi_str.contains("ByteData");
        let import_host_ffi = spec_needs_nv_host_ffi(spec);
        let types_file = format!("{stem}_hybrid_types.generated.dart");

        let mut out = CodeWriter::with_capacity(ffi_str.len() + 512);
        writeln!(
            out,
            "// @generated by nativeview-codegen (hybrid Flutter/Dart dart:ffi target) — DO NOT EDIT."
        );
        writeln!(
            out,
            "// Binary direct dart:ffi vtable bindings sharing `package:nativeview_host`."
        );
        writeln!(
            out,
            "// ignore_for_file: no_leading_underscores_for_local_identifiers"
        );
        writeln!(out);
        if import_ffi {
            writeln!(out, "import 'dart:ffi' as ffi;");
        }
        if import_isolate {
            writeln!(out, "import 'dart:isolate' show Isolate;");
        }
        if import_typed_data {
            writeln!(out, "import 'dart:typed_data';");
        }
        if import_ffi || import_isolate || import_typed_data {
            writeln!(out);
        }
        writeln!(out, "import 'package:nativeview_host/nativeview_host.dart';");
        if import_host_ffi {
            writeln!(out, "import 'package:nativeview_host/ffi.dart';");
        }
        writeln!(out);
        writeln!(out, "import '{types_file}';");
        writeln!(out, "export '{types_file}';");
        writeln!(out);
        out.push_str(&ffi_str);

        return Ok((
            vec![
                GeneratedFile {
                    relative_path: format!("{stem}_hybrid.generated.dart"),
                    content: out.into_string(),
                },
                GeneratedFile {
                    relative_path: types_file,
                    content: types_out.into_string(),
                },
            ],
            api,
        ));
    }

    let mut body = CodeWriter::with_capacity(16 * 1024);

    emit_dart_common(&mut body, spec);

    for alias in spec.serializable_handles() {
        emit_dart_handle(&mut body, &mut api, alias);
    }

    for e in &spec.enums {
        emit_dart_enum(&mut body, &mut api, e);
    }

    for te in &spec.tagged_enums {
        emit_dart_tagged_enum(&mut body, &mut api, te, spec);
    }

    for s in spec.structs_topological() {
        emit_dart_struct(&mut body, &mut api, s, spec);
        if s.is_pod(spec) {
            emit_dart_pod_ffi_struct(&mut body, s, spec)?;
        }
    }

    let mut iface_body = CodeWriter::with_capacity(12 * 1024);
    let mut used_opt_pods = BTreeSet::new();
    for m in &spec.modules {
        emit_dart_module(&mut iface_body, &mut api, m, spec, &mut used_opt_pods);
    }

    for v in &spec.views {
        emit_dart_view(&mut iface_body, v, spec, &mut used_opt_pods);
    }
    let iface_str = iface_body.into_string();

    emit_dart_pod_option_structs(&mut body, spec, &used_opt_pods)?;
    body.push_str(&iface_str);

    let body_str = body.into_string();
    let import_ffi = spec_needs_dart_ffi(spec);
    let import_isolate = spec_needs_dart_isolate(spec);
    let import_typed_data = spec_needs_typed_data(spec)
        || contains_dart_ident(&body_str, "Uint8List")
        || contains_dart_ident(&body_str, "ByteData");
    let import_host_ffi = spec_needs_nv_host_ffi(spec);

    let mut out = CodeWriter::with_capacity(body_str.len() + 512);
    writeln!(
        out,
        "// @generated by nativeview-codegen (hybrid Flutter/Dart dart:ffi target) — DO NOT EDIT."
    );
    writeln!(
        out,
        "// Binary direct dart:ffi vtable bindings sharing `package:nativeview_host`."
    );
    writeln!(
        out,
        "// ignore_for_file: no_leading_underscores_for_local_identifiers"
    );
    writeln!(out);
    if import_ffi {
        writeln!(out, "import 'dart:ffi' as ffi;");
    }
    if import_isolate {
        writeln!(out, "import 'dart:isolate' show Isolate;");
    }
    if import_typed_data {
        writeln!(out, "import 'dart:typed_data';");
    }
    if import_ffi || import_isolate || import_typed_data {
        writeln!(out);
    }
    writeln!(out, "import 'package:nativeview_host/nativeview_host.dart';");
    if import_host_ffi {
        writeln!(out, "import 'package:nativeview_host/ffi.dart';");
    }
    writeln!(out);
    out.push_str(&body_str);

    Ok((
        vec![GeneratedFile {
            relative_path: format!("{stem}_hybrid.generated.dart"),
            content: out.into_string(),
        }],
        api,
    ))
}

fn contains_dart_ident(haystack: &str, needle: &str) -> bool {
    let bytes = haystack.as_bytes();
    let is_id = |b: u8| b.is_ascii_alphanumeric() || b == b'_' || b == b'$';
    let mut pos = 0;
    while let Some(rel) = haystack[pos..].find(needle) {
        let start = pos + rel;
        let end = start + needle.len();
        let left_ok = start == 0 || !is_id(bytes[start - 1]);
        let right_ok = end == bytes.len() || !is_id(bytes[end]);
        if left_ok && right_ok {
            return true;
        }
        pos = end;
    }
    false
}

fn emit_dart_common(out: &mut CodeWriter, spec: &HybridFileSpec) {
    let stem_camel = to_camel_case(&spec.stem_snake());
    writeln!(
        out,
        "const Key64 {stem_camel}HybridFileSchemaHash = {};",
        dart_key64_const(spec.file_schema_hash())
    );
    writeln!(out);
}

/// The brackets of a constructor's named parameters: none when it has no parameter (`X()`; Dart
/// rejects an empty `X({})`).
pub(super) fn named_params(empty: bool) -> (&'static str, &'static str) {
    if empty { ("", "") } else { ("{", "}") }
}

fn emit_dart_module(
    out: &mut CodeWriter,
    api: &mut GeneratedApi,
    m: &HybridModuleSpec,
    spec: &HybridFileSpec,
    used_opt_pods: &mut BTreeSet<String>,
) {
    if m.binding == HybridBinding::Direct {
        emit_dart_direct_module(out, api, m, spec, used_opt_pods);
        return;
    }
    let pascal = to_pascal_case(&m.name);
    emit_dart_vtable_struct(out, &pascal, &m.methods, false, spec, used_opt_pods);

    writeln!(out, "abstract interface class Hybrid{pascal}Spec {{");
    for method in &m.methods {
        writeln!(out, "  {};", dart_method_sig(method));
    }
    writeln!(out, "}}");
    writeln!(out);

    emit_dart_client(
        out,
        &DartClientTarget {
            pascal: &pascal,
            interface_id: m.interface_id(),
            schema_hash: m.schema_hash(spec),
            methods: &m.methods,
            view: None,
        },
        spec,
        used_opt_pods,
    );
}

fn emit_dart_view(
    out: &mut CodeWriter,
    v: &HybridViewSpec,
    spec: &HybridFileSpec,
    used_opt_pods: &mut BTreeSet<String>,
) {
    let pascal = to_pascal_case(&v.name);

    writeln!(out, "class {pascal}Props implements HybridPropsEncodable {{");
    for p in &v.props {
        let pname = dart_ident(&p.name);
        writeln!(out, "  final {} {pname};", dart_type(&p.ty));
    }
    writeln!(out);
    let (open, close) = named_params(v.props.is_empty());
    write!(out, "  {pascal}Props({open}");
    for p in &v.props {
        let pname = dart_ident(&p.name);
        let def = dart_default_value(&p.ty, p.default_value.as_ref(), spec);
        if dart_is_const_expr(&p.ty, p.default_value.as_ref(), spec) {
            if def == "null" {
                write!(out, "this.{pname}, ");
            } else {
                write!(out, "this.{pname} = {def}, ");
            }
        } else {
            write!(out, "{}? {pname}, ", dart_type_non_nullable(&p.ty));
        }
    }
    writeln!(out, "{close})");
    let non_const_inits: Vec<String> = v
        .props
        .iter()
        .filter(|p| !dart_is_const_expr(&p.ty, p.default_value.as_ref(), spec))
        .map(|p| {
            let pname = dart_ident(&p.name);
            let def = dart_default_value(&p.ty, p.default_value.as_ref(), spec);
            format!("{pname} = {pname} ?? {def}")
        })
        .collect();
    if !non_const_inits.is_empty() {
        writeln!(out, "      : {};", non_const_inits.join(",\n        "));
    } else {
        writeln!(out, "      ;");
    }
    writeln!(out);
    writeln!(out, "  @override");
    writeln!(out, "  int get directPropCount => {};", v.props.len());
    writeln!(out);
    writeln!(out, "  @override");
    writeln!(out, "  void encodeDirect(HybridPropsBuilder _nvB) {{");
    for (idx, p) in v.props.iter().enumerate() {
        let pname = dart_ident(&p.name);
        let key_lit = escape_dart_single_quoted_string(&p.name);
        emit_dart_direct_prop_write(out, &key_lit, &pname, &p.ty, idx);
    }
    writeln!(out, "  }}");
    writeln!(out, "}}");
    writeln!(out);

    for ev in &v.events {
        let ev_pascal = to_pascal_case(&ev.name);
        writeln!(out, "class {pascal}{ev_pascal}Event {{");
        for param in &ev.params {
            let pname = dart_ident(&param.name);
            writeln!(out, "  final {} {pname};", dart_type(&param.ty));
        }
        writeln!(out);
        let (open, close) = named_params(ev.params.is_empty());
        write!(out, "  const {pascal}{ev_pascal}Event({open}");
        for param in &ev.params {
            let pname = dart_ident(&param.name);
            write!(out, "required this.{pname}, ");
        }
        writeln!(out, "{close});");
        writeln!(out, "}}");
        writeln!(out);
    }

    emit_dart_vtable_struct(out, &pascal, &v.methods, true, spec, used_opt_pods);

    writeln!(out, "abstract interface class Hybrid{pascal}Spec {{");
    writeln!(out, "  void setProps({pascal}Props props);");
    for method in &v.methods {
        writeln!(out, "  {};", dart_method_sig(method));
    }
    writeln!(out, "}}");
    writeln!(out);

    emit_dart_client(
        out,
        &DartClientTarget {
            pascal: &pascal,
            interface_id: v.interface_id(),
            schema_hash: v.schema_hash(spec),
            methods: &v.methods,
            view: Some(v),
        },
        spec,
        used_opt_pods,
    );
}

fn emit_dart_vtable_struct(
    out: &mut CodeWriter,
    pascal: &str,
    methods: &[HybridMethodSpec],
    is_view: bool,
    spec: &HybridFileSpec,
    used_opt_pods: &mut BTreeSet<String>,
) {
    for m in methods {
        let mp = to_pascal_case(&m.name);
        record_optional_pod(&m.return_type, spec, used_opt_pods);
        let native_ret = dart_native_return_type(&m.return_type, spec);
        let dart_ret = dart_ffi_call_return_type(&m.return_type, spec);
        let mut native_params = vec!["ffi.Pointer<ffi.Void>".to_string()];
        let mut dart_params = vec!["ffi.Pointer<ffi.Void>".to_string()];
        for p in &m.params {
            record_optional_pod(&p.ty, spec, used_opt_pods);
            native_params.push(dart_native_param_type(&p.ty, spec));
            dart_params.push(dart_ffi_call_param_type(&p.ty, spec));
        }
        if let HybridType::Result { ok, .. } = &m.return_type {
            if !matches!(ok.as_ref(), HybridType::Void) {
                record_optional_pod(ok, spec, used_opt_pods);
                let ptr_ty = format!("ffi.Pointer<{}>", dart_native_value_type(ok, spec));
                native_params.push(ptr_ty.clone());
                dart_params.push(ptr_ty);
            }
            native_params.push("ffi.Pointer<HybridOwnedBytes>".to_string());
            dart_params.push("ffi.Pointer<HybridOwnedBytes>".to_string());
        }
        writeln!(
            out,
            "typedef _{pascal}{mp}Native = {native_ret} Function({});",
            native_params.join(", ")
        );
        writeln!(
            out,
            "typedef _{pascal}{mp}Dart = {dart_ret} Function({});",
            dart_params.join(", ")
        );
    }
    if !methods.is_empty() {
        writeln!(out);
    }

    writeln!(
        out,
        "final class NvHybrid{pascal}VTable extends ffi.Struct {{"
    );
    writeln!(out, "  @ffi.Uint32()");
    writeln!(out, "  external int abiVersion;");
    writeln!(out, "  @ffi.Uint32()");
    writeln!(out, "  external int interfaceId;");
    writeln!(out, "  @ffi.Uint64()");
    writeln!(out, "  external int schemaHash;");
    writeln!(
        out,
        "  external ffi.Pointer<ffi.NativeFunction<HybridCreateNative>> create;"
    );
    writeln!(
        out,
        "  external ffi.Pointer<ffi.NativeFunction<HybridDestroyNative>> destroy;"
    );
    writeln!(
        out,
        "  external ffi.Pointer<ffi.NativeFunction<HybridAllocBytesNative>> allocBytes;"
    );
    writeln!(
        out,
        "  external ffi.Pointer<ffi.NativeFunction<HybridFreeBytesNative>> freeBytes;"
    );
    if is_view {
        writeln!(
            out,
            "  external ffi.Pointer<ffi.NativeFunction<HybridSetPropsDirectNative>> setPropsDirect;"
        );
    }
    for m in methods {
        let mp = to_pascal_case(&m.name);
        let mfield = dart_ident(&m.name);
        writeln!(
            out,
            "  external ffi.Pointer<ffi.NativeFunction<_{pascal}{mp}Native>> {mfield};"
        );
    }
    writeln!(out, "}}");
    writeln!(out);
}
