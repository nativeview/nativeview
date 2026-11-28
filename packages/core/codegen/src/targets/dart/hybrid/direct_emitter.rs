//! Dart (`dart:ffi`) Direct-First emitter for `impl = "rust"` modules:
//! - Positional `WireWriter` / `WireReader` codecs (`encodeWire` / `decodeWire`)
//! - `abstract interface class Hybrid<Pascal>Spec`
//! - `class <Pascal>DirectClient` using `ffi.DynamicLibrary.lookupFunction` + `DirectBytesSink`
//!   (`NativeCallable<NveBytesSinkNative>.isolateLocal`) — zero `NveHybrid*VTable`, zero `free_bytes`.

use crate::naming::{dart_ident, to_pascal_case};
use crate::schema::hybrid::{HybridFileSpec, HybridMethodSpec, HybridModuleSpec, HybridType};
use crate::targets::direct_model::{
    DirectOkKind, DirectParamKind, DirectReturnSpec, classify_direct_param, enum_repr,
    mod_c_fn_name,
};
use crate::writer::CodeWriter;

use super::client_emitter::dart_read_ptr_expr;
use super::type_helpers::{
    dart_ffi_call_param_type, dart_key64_const, dart_method_sig, dart_native_value_type, dart_type,
};

/// Emits Dart statements writing `expr` of type `ty` into `WireWriter` `w`.
pub(super) fn emit_dart_wire_write(
    out: &mut CodeWriter,
    indent: &str,
    w: &str,
    expr: &str,
    ty: &HybridType,
    spec: &HybridFileSpec,
) {
    let d = indent.len();
    match ty {
        HybridType::Bool => writeln!(out, "{indent}{w}.putBool({expr});"),
        HybridType::U8 => writeln!(out, "{indent}{w}.putU8({expr});"),
        HybridType::U16 => writeln!(out, "{indent}{w}.putU16({expr});"),
        HybridType::U32 => writeln!(out, "{indent}{w}.putU32({expr});"),
        HybridType::I32 | HybridType::ModStatus => writeln!(out, "{indent}{w}.putI32({expr});"),
        HybridType::U64 | HybridType::Usize => writeln!(out, "{indent}{w}.putU64({expr});"),
        HybridType::I64 => writeln!(out, "{indent}{w}.putI64({expr});"),
        HybridType::F32 => writeln!(out, "{indent}{w}.putF32({expr});"),
        HybridType::F64 => writeln!(out, "{indent}{w}.putF64({expr});"),
        HybridType::Enum(name) => {
            let method = match enum_repr(spec, name) {
                "u8" => "putU8",
                "u16" => "putU16",
                "i32" => "putI32",
                _ => "putU32",
            };
            writeln!(out, "{indent}{w}.{method}({expr}.rawValue);");
        }
        HybridType::String => writeln!(out, "{indent}{w}.putStr({expr});"),
        HybridType::Bytes => writeln!(out, "{indent}{w}.putBytes({expr});"),
        HybridType::Struct(_) => writeln!(out, "{indent}{expr}.encodeWire({w});"),
        HybridType::Value => {
            writeln!(out, "{indent}{{");
            writeln!(out, "{indent}  final _nveBw{d} = BinWriter();");
            writeln!(out, "{indent}  _nveBw{d}.raw({expr}.bytes);");
            writeln!(out, "{indent}  {w}.putBytes(_nveBw{d}.bytes);");
            writeln!(out, "{indent}}}");
        }
        HybridType::Optional(inner) => {
            writeln!(out, "{indent}{{");
            writeln!(out, "{indent}  final _nveOv{d} = {expr};");
            writeln!(out, "{indent}  if (_nveOv{d} != null) {{");
            writeln!(out, "{indent}    {w}.putBool(true);");
            emit_dart_wire_write(out, &format!("{indent}    "), w, &format!("_nveOv{d}"), inner, spec);
            writeln!(out, "{indent}  }} else {{");
            writeln!(out, "{indent}    {w}.putBool(false);");
            writeln!(out, "{indent}  }}");
            writeln!(out, "{indent}}}");
        }
        HybridType::Vec(inner) => {
            writeln!(out, "{indent}{{");
            writeln!(out, "{indent}  {w}.putU32({expr}.length);");
            writeln!(out, "{indent}  for (final _nveEl{d} in {expr}) {{");
            emit_dart_wire_write(out, &format!("{indent}    "), w, &format!("_nveEl{d}"), inner, spec);
            writeln!(out, "{indent}  }}");
            writeln!(out, "{indent}}}");
        }
        HybridType::FixedArray { elem: inner, len } => {
            writeln!(out, "{indent}{{");
            writeln!(out, "{indent}  if ({expr}.length != {len}) throw RangeError.value({expr}.length, null, 'expected fixed length {len}');");
            writeln!(out, "{indent}  for (final _nveEl{d} in {expr}) {{");
            emit_dart_wire_write(out, &format!("{indent}    "), w, &format!("_nveEl{d}"), inner, spec);
            writeln!(out, "{indent}  }}");
            writeln!(out, "{indent}}}");
        }
        HybridType::Void
        | HybridType::Result { .. }
        | HybridType::ConstPtr(_)
        | HybridType::MutPtr(_)
        | HybridType::Handle(_) => {}
    }
}

/// Emits Dart statements reading a `ty` from `WireReader` `r` into `dst`.
pub(super) fn emit_dart_wire_read(
    out: &mut CodeWriter,
    indent: &str,
    r: &str,
    dst: &str,
    ty: &HybridType,
    spec: &HybridFileSpec,
) {
    let d = indent.len();
    match ty {
        HybridType::Bool => writeln!(out, "{indent}{dst} = {r}.readBool();"),
        HybridType::U8 => writeln!(out, "{indent}{dst} = {r}.readU8();"),
        HybridType::U16 => writeln!(out, "{indent}{dst} = {r}.readU16();"),
        HybridType::U32 => writeln!(out, "{indent}{dst} = {r}.readU32();"),
        HybridType::I32 | HybridType::ModStatus => writeln!(out, "{indent}{dst} = {r}.readI32();"),
        HybridType::U64 | HybridType::Usize => writeln!(out, "{indent}{dst} = {r}.readU64();"),
        HybridType::I64 => writeln!(out, "{indent}{dst} = {r}.readI64();"),
        HybridType::F32 => writeln!(out, "{indent}{dst} = {r}.readF32();"),
        HybridType::F64 => writeln!(out, "{indent}{dst} = {r}.readF64();"),
        HybridType::Enum(name) => {
            let method = match enum_repr(spec, name) {
                "u8" => "readU8",
                "u16" => "readU16",
                "i32" => "readI32",
                _ => "readU32",
            };
            writeln!(out, "{indent}{dst} = {name}.fromRaw({r}.{method}());");
        }
        HybridType::String => writeln!(out, "{indent}{dst} = {r}.readStr();"),
        HybridType::Bytes => writeln!(out, "{indent}{dst} = {r}.readBytes();"),
        HybridType::Struct(name) => writeln!(out, "{indent}{dst} = {name}.decodeWire({r});"),
        HybridType::Value => writeln!(out, "{indent}{dst} = DynamicValue({r}.readBytes());"),
        HybridType::Optional(inner) => {
            writeln!(out, "{indent}if (!{r}.readBool()) {{");
            writeln!(out, "{indent}  {dst} = null;");
            writeln!(out, "{indent}}} else {{");
            writeln!(out, "{indent}  late final {} _nveOv{d};", dart_type(inner));
            emit_dart_wire_read(out, &format!("{indent}  "), r, &format!("_nveOv{d}"), inner, spec);
            writeln!(out, "{indent}  {dst} = _nveOv{d};");
            writeln!(out, "{indent}}}");
        }
        HybridType::Vec(inner) => {
            let elem_ty = dart_type(inner);
            writeln!(out, "{indent}{{");
            writeln!(out, "{indent}  final _nveN{d} = {r}.readU32();");
            writeln!(out, "{indent}  final _nveList{d} = <{elem_ty}>[];");
            writeln!(out, "{indent}  for (var _nveI{d} = 0; _nveI{d} < _nveN{d}; _nveI{d}++) {{");
            writeln!(out, "{indent}    late final {elem_ty} _nveEl{d};");
            emit_dart_wire_read(out, &format!("{indent}    "), r, &format!("_nveEl{d}"), inner, spec);
            writeln!(out, "{indent}    _nveList{d}.add(_nveEl{d});");
            writeln!(out, "{indent}  }}");
            writeln!(out, "{indent}  {dst} = _nveList{d};");
            writeln!(out, "{indent}}}");
        }
        HybridType::FixedArray { elem: inner, len } => {
            let elem_ty = dart_type(inner);
            writeln!(out, "{indent}{{");
            writeln!(out, "{indent}  final _nveList{d} = <{elem_ty}>[];");
            writeln!(out, "{indent}  for (var _nveI{d} = 0; _nveI{d} < {len}; _nveI{d}++) {{");
            writeln!(out, "{indent}    late final {elem_ty} _nveEl{d};");
            emit_dart_wire_read(out, &format!("{indent}    "), r, &format!("_nveEl{d}"), inner, spec);
            writeln!(out, "{indent}    _nveList{d}.add(_nveEl{d});");
            writeln!(out, "{indent}  }}");
            writeln!(out, "{indent}  {dst} = _nveList{d};");
            writeln!(out, "{indent}}}");
        }
        HybridType::Void
        | HybridType::Result { .. }
        | HybridType::ConstPtr(_)
        | HybridType::MutPtr(_)
        | HybridType::Handle(_) => {}
    }
}

fn dart_direct_c_scalar_native(ty: &HybridType, spec: &HybridFileSpec) -> String {
    match ty {
        HybridType::Bool => "ffi.Uint8".to_owned(),
        other => dart_native_value_type(other, spec),
    }
}

fn dart_direct_c_scalar_dart(ty: &HybridType, spec: &HybridFileSpec) -> String {
    match ty {
        HybridType::Bool => "int".to_owned(),
        other => dart_ffi_call_param_type(other, spec),
    }
}

pub(super) fn emit_dart_direct_module(
    out: &mut CodeWriter,
    m: &HybridModuleSpec,
    spec: &HybridFileSpec,
) {
    let pascal = to_pascal_case(&m.name);

    // Typedefs for direct C exports (`nve_mod_<snake>_*`).
    writeln!(out, "typedef _{pascal}AbiVerNative = ffi.Uint32 Function();");
    writeln!(out, "typedef _{pascal}AbiVerDart = int Function();");
    writeln!(out, "typedef _{pascal}HashNative = ffi.Uint64 Function();");
    writeln!(out, "typedef _{pascal}HashDart = int Function();");
    for method in &m.methods {
        let mp = to_pascal_case(&method.name);
        let ret = DirectReturnSpec::classify(method, spec);
        let mut native_params = Vec::new();
        let mut dart_params = Vec::new();
        if !m.stateless {
            native_params.push("ffi.Pointer<ffi.Void>".to_owned());
            dart_params.push("ffi.Pointer<ffi.Void>".to_owned());
        }
        for p in &method.params {
            match classify_direct_param(&p.ty, spec) {
                DirectParamKind::Scalar => {
                    native_params.push(dart_direct_c_scalar_native(&p.ty, spec));
                    dart_params.push(dart_direct_c_scalar_dart(&p.ty, spec));
                }
                DirectParamKind::OptPod { suffix, .. } => {
                    let s = format!("_NveHybridOpt{suffix}");
                    native_params.push(s.clone());
                    dart_params.push(s);
                }
                DirectParamKind::Str | DirectParamKind::Bytes | DirectParamKind::WireEncoded => {
                    native_params.push("ffi.Pointer<ffi.Uint8>".to_owned());
                    native_params.push("ffi.Size".to_owned());
                    dart_params.push("ffi.Pointer<ffi.Uint8>".to_owned());
                    dart_params.push("int".to_owned());
                }
                DirectParamKind::OptStr | DirectParamKind::OptBytes => {
                    native_params.push("ffi.Uint8".to_owned());
                    native_params.push("ffi.Pointer<ffi.Uint8>".to_owned());
                    native_params.push("ffi.Size".to_owned());
                    dart_params.push("int".to_owned());
                    dart_params.push("ffi.Pointer<ffi.Uint8>".to_owned());
                    dart_params.push("int".to_owned());
                }
            }
        }
        if let Some(pod) = ret.sync_out_pod() {
            let ptr = format!("ffi.Pointer<{}>", dart_direct_c_scalar_native(pod, spec));
            native_params.push(ptr.clone());
            dart_params.push(ptr);
        }
        if ret.uses_sync_ok_sink() {
            native_params.push("ffi.Pointer<ffi.NativeFunction<NveBytesSinkNative>>".to_owned());
            native_params.push("ffi.Pointer<ffi.Void>".to_owned());
            dart_params.push("ffi.Pointer<ffi.NativeFunction<NveBytesSinkNative>>".to_owned());
            dart_params.push("ffi.Pointer<ffi.Void>".to_owned());
        }
        if ret.uses_sync_err_sink() {
            native_params.push("ffi.Pointer<ffi.NativeFunction<NveBytesSinkNative>>".to_owned());
            native_params.push("ffi.Pointer<ffi.Void>".to_owned());
            dart_params.push("ffi.Pointer<ffi.NativeFunction<NveBytesSinkNative>>".to_owned());
            dart_params.push("ffi.Pointer<ffi.Void>".to_owned());
        }
        let (nret, dret) = if ret.returns_status_i32() {
            ("ffi.Int32".to_owned(), "int".to_owned())
        } else {
            match &ret.ok {
                DirectOkKind::Void => ("ffi.Void".to_owned(), "void".to_owned()),
                DirectOkKind::Scalar(ty) => (
                    dart_direct_c_scalar_native(ty, spec),
                    dart_direct_c_scalar_dart(ty, spec),
                ),
                DirectOkKind::OptPod { suffix, .. } => {
                    let s = format!("_NveHybridOpt{suffix}");
                    (s.clone(), s)
                }
                _ => ("ffi.Int32".to_owned(), "int".to_owned()),
            }
        };
        writeln!(out, "typedef _{pascal}{mp}DirectNative = {nret} Function({});", native_params.join(", "));
        writeln!(out, "typedef _{pascal}{mp}DirectDart = {dret} Function({});", dart_params.join(", "));
    }
    writeln!(out);

    writeln!(out, "abstract interface class Hybrid{pascal}Spec {{");
    for method in &m.methods {
        writeln!(out, "  {};", dart_method_sig(method));
    }
    writeln!(out, "}}");
    writeln!(out);

    writeln!(out, "class {pascal}DirectClient implements Hybrid{pascal}Spec {{");
    writeln!(out, "  static const int abiVersion = nveDirectAbiVersion;");
    writeln!(out, "  static const int serviceId = 0x{:08X};", m.interface_id());
    writeln!(out, "  static const Key64 schemaHash = {};", dart_key64_const(m.schema_hash(spec)));
    writeln!(out);
    if !m.stateless {
        writeln!(out, "  ffi.Pointer<ffi.Void> _handle;");
        writeln!(out, "  final HybridDestroyDart _destroy;");
    }
    for (idx, method) in m.methods.iter().enumerate() {
        let mp = to_pascal_case(&method.name);
        writeln!(out, "  final _{pascal}{mp}DirectDart _nveFn{idx};");
    }
    writeln!(out);

    if m.stateless {
        let params: Vec<String> = (0..m.methods.len()).map(|i| format!("this._nveFn{i}")).collect();
        writeln!(out, "  {pascal}DirectClient._({});", params.join(", "));
    } else {
        let mut params = vec!["this._handle".to_owned(), "this._destroy".to_owned()];
        for i in 0..m.methods.len() {
            params.push(format!("this._nveFn{i}"));
        }
        writeln!(out, "  {pascal}DirectClient._({});", params.join(", "));
    }
    writeln!(out);

    writeln!(out, "  factory {pascal}DirectClient.resolve(ffi.DynamicLibrary library) {{");
    writeln!(
        out,
        "    final _ver = library.lookupFunction<_{pascal}AbiVerNative, _{pascal}AbiVerDart>('{0}')();",
        mod_c_fn_name(&m.name, "abi_version")
    );
    writeln!(out, "    if (_ver != abiVersion) {{");
    writeln!(out, "      throw DirectException(ModStatus.schemaMismatch.code, 'ABI version mismatch for {pascal}: $_ver');");
    writeln!(out, "    }}");
    writeln!(
        out,
        "    final _rawHash = library.lookupFunction<_{pascal}HashNative, _{pascal}HashDart>('{0}')();",
        mod_c_fn_name(&m.name, "schema_hash")
    );
    writeln!(out, "    if (Key64.fromInt(_rawHash) != schemaHash) {{");
    writeln!(out, "      throw DirectException(ModStatus.schemaMismatch.code, 'schema hash mismatch for {pascal}');");
    writeln!(out, "    }}");
    if !m.stateless {
        writeln!(
            out,
            "    final _create = library.lookupFunction<HybridCreateNative, HybridCreateDart>('{0}');",
            mod_c_fn_name(&m.name, "create")
        );
        writeln!(
            out,
            "    final _destroy = library.lookupFunction<HybridDestroyNative, HybridDestroyDart>('{0}');",
            mod_c_fn_name(&m.name, "destroy")
        );
        writeln!(out, "    final _handle = _create();");
        writeln!(out, "    if (_handle == ffi.nullptr) {{");
        writeln!(out, "      throw const DirectException(-10, 'failed to create {pascal}');");
        writeln!(out, "    }}");
    }
    let mut ctor_args = Vec::new();
    if !m.stateless {
        ctor_args.push("_handle".to_owned());
        ctor_args.push("_destroy".to_owned());
    }
    for (idx, method) in m.methods.iter().enumerate() {
        let mp = to_pascal_case(&method.name);
        let sym = mod_c_fn_name(&m.name, &method.name);
        writeln!(
            out,
            "    final _fn{idx} = library.lookupFunction<_{pascal}{mp}DirectNative, _{pascal}{mp}DirectDart>('{sym}');"
        );
        ctor_args.push(format!("_fn{idx}"));
    }
    writeln!(out, "    return {pascal}DirectClient._({});", ctor_args.join(", "));
    writeln!(out, "  }}");
    writeln!(out);

    writeln!(out, "  void dispose() {{");
    if !m.stateless {
        writeln!(out, "    if (_handle != ffi.nullptr) {{");
        writeln!(out, "      _destroy(_handle);");
        writeln!(out, "      _handle = ffi.nullptr;");
        writeln!(out, "    }}");
    }
    writeln!(out, "  }}");
    writeln!(out);

    for (idx, method) in m.methods.iter().enumerate() {
        emit_dart_direct_method(out, m, idx, method, spec);
    }
    writeln!(out, "}}");
    writeln!(out);
}

fn emit_dart_direct_method(
    out: &mut CodeWriter,
    m: &HybridModuleSpec,
    idx: usize,
    method: &HybridMethodSpec,
    spec: &HybridFileSpec,
) {
    let ret = DirectReturnSpec::classify(method, spec);
    let ret_dart_ty = match &method.return_type {
        HybridType::Result { ok, .. } => dart_type(ok),
        other => dart_type(other),
    };
    let is_void = ret_dart_ty == "void";
    let needs_arena = ret.sync_out_pod().is_some()
        || method
            .params
            .iter()
            .any(|p| !matches!(classify_direct_param(&p.ty, spec), DirectParamKind::Scalar | DirectParamKind::OptPod { .. }));

    writeln!(out, "  @override");
    writeln!(out, "  {} {{", dart_method_sig(method));
    let indent = if needs_arena {
        if is_void {
            writeln!(out, "    HybridArena.using<void>((_nveArena) {{");
        } else {
            writeln!(out, "    return HybridArena.using<{ret_dart_ty}>((_nveArena) {{");
        }
        "      "
    } else {
        "    "
    };

    let mut args = Vec::new();
    if !m.stateless {
        writeln!(out, "{indent}if (_handle == ffi.nullptr) throw const DirectException(-10, 'client disposed');");
        args.push("_handle".to_owned());
    }
    for (pidx, p) in method.params.iter().enumerate() {
        let pn = dart_ident(&p.name);
        match classify_direct_param(&p.ty, spec) {
            DirectParamKind::Scalar => match &p.ty {
                HybridType::Bool => args.push(format!("{pn} ? 1 : 0")),
                HybridType::Enum(_) => args.push(format!("{pn}.rawValue")),
                HybridType::Struct(_) => args.push(format!("{pn}.toAbi()")),
                _ => args.push(pn),
            },
            DirectParamKind::OptPod { suffix, inner } => {
                writeln!(out, "{indent}final _nveOpt{pidx} = ffi.Struct.create<_NveHybridOpt{suffix}>();");
                writeln!(out, "{indent}if ({pn} != null) {{");
                writeln!(out, "{indent}  _nveOpt{pidx}.isSome = true;");
                match inner {
                    HybridType::Enum(_) => writeln!(out, "{indent}  _nveOpt{pidx}.value = {pn}.rawValue;"),
                    HybridType::Struct(_) => writeln!(out, "{indent}  {pn}._writeAbi(_nveOpt{pidx}.value);"),
                    _ => writeln!(out, "{indent}  _nveOpt{pidx}.value = {pn};"),
                }
                writeln!(out, "{indent}}}");
                args.push(format!("_nveOpt{pidx}"));
            }
            DirectParamKind::Str => {
                writeln!(out, "{indent}final _nveS{pidx} = _nveArena.strSlice({pn});");
                args.push(format!("_nveS{pidx}.ptr"));
                args.push(format!("_nveS{pidx}.len"));
            }
            DirectParamKind::Bytes => {
                writeln!(out, "{indent}final _nveB{pidx} = _nveArena.bufferSlice({pn});");
                args.push(format!("_nveB{pidx}.ptr"));
                args.push(format!("_nveB{pidx}.len"));
            }
            DirectParamKind::OptStr => {
                writeln!(out, "{indent}final _nveS{pidx} = {pn} == null ? ffi.Struct.create<NveStrSlice>() : _nveArena.strSlice({pn});");
                args.push(format!("{pn} != null ? 1 : 0"));
                args.push(format!("_nveS{pidx}.ptr"));
                args.push(format!("_nveS{pidx}.len"));
            }
            DirectParamKind::OptBytes => {
                writeln!(out, "{indent}final _nveB{pidx} = {pn} == null ? ffi.Struct.create<NveBufferSlice>() : _nveArena.bufferSlice({pn});");
                args.push(format!("{pn} != null ? 1 : 0"));
                args.push(format!("_nveB{pidx}.ptr"));
                args.push(format!("_nveB{pidx}.len"));
            }
            DirectParamKind::WireEncoded => {
                writeln!(out, "{indent}final _nveW{pidx} = WireWriter();");
                emit_dart_wire_write(out, indent, &format!("_nveW{pidx}"), &pn, &p.ty, spec);
                writeln!(out, "{indent}final _nveB{pidx} = _nveArena.bufferSlice(_nveW{pidx}.toBytes());");
                args.push(format!("_nveB{pidx}.ptr"));
                args.push(format!("_nveB{pidx}.len"));
            }
        }
    }

    if !ret.returns_status_i32() {
        match &ret.ok {
            DirectOkKind::Void => writeln!(out, "{indent}_nveFn{idx}({});", args.join(", ")),
            DirectOkKind::Scalar(ty) => {
                writeln!(out, "{indent}final _raw = _nveFn{idx}({});", args.join(", "));
                emit_dart_scalar_return(out, indent, "_raw", ty);
            }
            DirectOkKind::OptPod { inner, .. } => {
                writeln!(out, "{indent}final _raw = _nveFn{idx}({});", args.join(", "));
                writeln!(out, "{indent}if (!_raw.isSome) return null;");
                emit_dart_scalar_return(out, indent, "_raw.value", inner);
            }
            _ => {}
        }
    } else {
        if let Some(pod) = ret.sync_out_pod() {
            let native_ty = dart_direct_c_scalar_native(pod, spec);
            writeln!(out, "{indent}final _nveOutPtr = _nveArena.allocBytes(ffi.sizeOf<{native_ty}>()).cast<{native_ty}>();");
            args.push("_nveOutPtr".to_owned());
        }
        let has_sinks = ret.uses_sync_ok_sink() || ret.uses_sync_err_sink();
        if ret.uses_sync_ok_sink() {
            writeln!(out, "{indent}final _nveOkSink = DirectBytesSink();");
            args.push("_nveOkSink.nativeFunction".to_owned());
            args.push("ffi.nullptr".to_owned());
        }
        if ret.uses_sync_err_sink() {
            writeln!(out, "{indent}final _nveErrSink = DirectBytesSink();");
            args.push("_nveErrSink.nativeFunction".to_owned());
            args.push("ffi.nullptr".to_owned());
        }
        let inner_indent = if has_sinks {
            writeln!(out, "{indent}try {{");
            format!("{indent}  ")
        } else {
            indent.to_owned()
        };
        writeln!(out, "{inner_indent}final _nveSt = _nveFn{idx}({});", args.join(", "));
        if ret.uses_sync_ok_sink() {
            writeln!(out, "{inner_indent}if (_nveOkSink.violated) throw DirectException(ModStatus.codec.code, 'direct FFI sink protocol violation');");
        }
        if ret.uses_sync_err_sink() {
            writeln!(out, "{inner_indent}if (_nveErrSink.violated) throw DirectException(ModStatus.codec.code, 'direct FFI err sink protocol violation');");
            writeln!(out, "{inner_indent}if (_nveSt < 0) throw DirectException(_nveSt, _nveErrSink.called ? _nveErrSink.takeString() : 'direct FFI error');");
        } else {
            writeln!(out, "{inner_indent}if (_nveSt < 0) throw DirectException(_nveSt, 'direct FFI error ($_nveSt)');");
        }
        if ret.is_option_ok() {
            writeln!(out, "{inner_indent}if (_nveSt == ModStatus.okNone.code) {{");
            if ret.uses_sync_ok_sink() {
                writeln!(out, "{inner_indent}  if (_nveOkSink.called) throw DirectException(ModStatus.codec.code, 'OkNone with sink call');");
            }
            writeln!(out, "{inner_indent}  return null;");
            writeln!(out, "{inner_indent}}}");
        }
        writeln!(out, "{inner_indent}if (_nveSt != ModStatus.ok.code) throw DirectException(ModStatus.codec.code, 'unexpected direct FFI status ($_nveSt)');");
        if ret.uses_sync_ok_sink() {
            writeln!(out, "{inner_indent}if (!_nveOkSink.called) throw DirectException(ModStatus.codec.code, 'Ok without sink call');");
        }
        match &ret.ok {
            DirectOkKind::Void => {}
            DirectOkKind::Scalar(ty) | DirectOkKind::OptPod { inner: ty, .. } => {
                let read = dart_read_ptr_expr("_nveOutPtr", ty);
                writeln!(out, "{inner_indent}final _raw = {read};");
                emit_dart_scalar_return(out, &inner_indent, "_raw", ty);
            }
            DirectOkKind::Str | DirectOkKind::OptStr => {
                writeln!(out, "{inner_indent}return _nveOkSink.takeString();");
            }
            DirectOkKind::Bytes | DirectOkKind::OptBytes => {
                writeln!(out, "{inner_indent}return _nveOkSink.bytes;");
            }
            DirectOkKind::WireEncoded(ty) | DirectOkKind::OptWireEncoded(ty) => {
                writeln!(out, "{inner_indent}final _nveR = WireReader(_nveOkSink.bytes);");
                writeln!(out, "{inner_indent}late final {} _nveVal;", dart_type(ty));
                emit_dart_wire_read(out, &inner_indent, "_nveR", "_nveVal", ty, spec);
                writeln!(out, "{inner_indent}_nveR.requireEnd();");
                writeln!(out, "{inner_indent}return _nveVal;");
            }
        }
        if has_sinks {
            writeln!(out, "{indent}}} finally {{");
            if ret.uses_sync_ok_sink() {
                writeln!(out, "{indent}  _nveOkSink.close();");
            }
            if ret.uses_sync_err_sink() {
                writeln!(out, "{indent}  _nveErrSink.close();");
            }
            writeln!(out, "{indent}}}");
        }
    }

    if needs_arena {
        writeln!(out, "    }});");
    }
    writeln!(out, "  }}");
    writeln!(out);
}

fn emit_dart_scalar_return(out: &mut CodeWriter, indent: &str, var: &str, ty: &HybridType) {
    match ty {
        HybridType::Bool => writeln!(out, "{indent}return {var} != 0;"),
        HybridType::Enum(e) => writeln!(out, "{indent}return {e}.fromRaw({var});"),
        HybridType::Struct(s) => writeln!(out, "{indent}return {s}.fromAbi({var});"),
        _ => writeln!(out, "{indent}return {var};"),
    }
}
