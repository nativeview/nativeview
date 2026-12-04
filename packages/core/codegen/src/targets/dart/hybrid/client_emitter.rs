use crate::writer::CodeWriter;

use super::type_helpers::*;
use super::*;

fn return_type_needs_free_bytes(ty: &HybridType, spec: &HybridFileSpec) -> bool {
    match ty {
        HybridType::Result { .. } => true,
        other => dart_native_value_type(other, spec) == "HybridOwnedBytes",
    }
}

pub(super) fn emit_dart_client(
    out: &mut CodeWriter,
    pascal: &str,
    interface_id: crate::schema::hybrid::InterfaceId,
    schema_hash: u64,
    methods: &[HybridMethodSpec],
    view: Option<&HybridViewSpec>,
    spec: &HybridFileSpec,
) {
    let needs_free_bytes = methods
        .iter()
        .any(|m| return_type_needs_free_bytes(&m.return_type, spec));
    let needs_handle_guard = view.is_some() || !methods.is_empty();

    writeln!(
        out,
        "class {pascal}HybridClient implements Hybrid{pascal}Spec {{"
    );
    writeln!(
        out,
        "  static const int abiVersion = {NV_HYBRID_ABI_VERSION};"
    );
    writeln!(
        out,
        "  static const int interfaceId = 0x{interface_id:08X};"
    );
    writeln!(
        out,
        "  static const Key64 schemaHash = {};",
        dart_key64_const(schema_hash)
    );
    writeln!(out);
    writeln!(out, "  ffi.Pointer<ffi.Void> _handle;");
    writeln!(out, "  late final HybridDestroyDart _destroy;");
    if needs_free_bytes {
        writeln!(out, "  late final HybridFreeBytesDart _freeBytes;");
    }
    if view.is_some() {
        writeln!(out, "  late final HybridSetPropsDirectDart _setPropsDirect;");
    }
    for (idx, m) in methods.iter().enumerate() {
        let mp = to_pascal_case(&m.name);
        writeln!(out, "  late final _{pascal}{mp}Dart _nvFn{idx};");
    }
    writeln!(out);

    writeln!(
        out,
        "  static {pascal}HybridClient resolve(ffi.DynamicLibrary library) {{"
    );
    writeln!(
        out,
        "    final _nvRaw = hybridResolveInterface(library, interfaceId, '{pascal}');"
    );
    writeln!(
        out,
        "    return {pascal}HybridClient.fromVtable(_nvRaw.cast<NvHybrid{pascal}VTable>());"
    );
    writeln!(out, "  }}");
    writeln!(out);

    writeln!(
        out,
        "  {pascal}HybridClient.fromVtable(ffi.Pointer<NvHybrid{pascal}VTable> _nvVtable) : _handle = ffi.nullptr {{"
    );
    writeln!(out, "    if (_nvVtable == ffi.nullptr) {{");
    writeln!(
        out,
        "      throw const HybridException(HybridStatus.nullHandle, 'hybrid vtable for {pascal} is null');"
    );
    writeln!(out, "    }}");
    writeln!(out, "    hybridVerifyVtable(");
    writeln!(out, "      expectedAbiVersion: abiVersion,");
    writeln!(out, "      actualAbiVersion: _nvVtable.ref.abiVersion,");
    writeln!(out, "      rawSchemaHash: _nvVtable.ref.schemaHash,");
    writeln!(out, "      expectedSchemaHash: schemaHash,");
    writeln!(out, "      name: '{pascal}',");
    writeln!(out, "    );");
    writeln!(
        out,
        "    _destroy = _nvVtable.ref.destroy.asFunction<HybridDestroyDart>();"
    );
    if needs_free_bytes {
        writeln!(
            out,
            "    _freeBytes = _nvVtable.ref.freeBytes.asFunction<HybridFreeBytesDart>();"
        );
    }
    if view.is_some() {
        writeln!(
            out,
            "    _setPropsDirect = _nvVtable.ref.setPropsDirect.asFunction<HybridSetPropsDirectDart>();"
        );
    }
    for (idx, m) in methods.iter().enumerate() {
        let mp = to_pascal_case(&m.name);
        let mfield = dart_ident(&m.name);
        writeln!(
            out,
            "    _nvFn{idx} = _nvVtable.ref.{mfield}.asFunction<_{pascal}{mp}Dart>();"
        );
    }
    writeln!(
        out,
        "    final _nvCreate = _nvVtable.ref.create.asFunction<HybridCreateDart>();"
    );
    writeln!(out, "    _handle = _nvCreate();");
    writeln!(out, "    if (_handle == ffi.nullptr) {{");
    writeln!(
        out,
        "      throw const HybridException(HybridStatus.nullHandle, 'failed to create {pascal} hybrid instance');"
    );
    writeln!(out, "    }}");
    writeln!(out, "  }}");
    writeln!(out);

    writeln!(out, "  void dispose() {{");
    writeln!(out, "    if (_handle != ffi.nullptr) {{");
    writeln!(out, "      _destroy(_handle);");
    writeln!(out, "      _handle = ffi.nullptr;");
    writeln!(out, "    }}");
    writeln!(out, "  }}");
    writeln!(out);

    if needs_handle_guard {
        writeln!(out, "  ffi.Pointer<ffi.Void> get _nvHandle {{");
        writeln!(out, "    if (_handle == ffi.nullptr) {{");
        writeln!(
            out,
            "      throw const HybridException(HybridStatus.nullHandle, '{pascal}HybridClient has been disposed');"
        );
        writeln!(out, "    }}");
        writeln!(out, "    return _handle;");
        writeln!(out, "  }}");
        writeln!(out);
    }

    if let Some(v) = view {
        emit_dart_set_props(out, pascal, v);
    }

    for (idx, m) in methods.iter().enumerate() {
        emit_dart_client_method(out, idx, m, spec);
    }

    writeln!(out, "}}");
    writeln!(out);
}

pub(super) fn emit_dart_direct_prop_write(
    out: &mut CodeWriter,
    key_lit: &str,
    expr: &str,
    ty: &HybridType,
    idx: usize,
) {
    match ty {
        HybridType::Bool => writeln!(out, "    _nvB.writeBool('{key_lit}', {expr});"),
        HybridType::U8
        | HybridType::U16
        | HybridType::Usize
        | HybridType::I32
        | HybridType::U32
        | HybridType::I64
        | HybridType::U64 => writeln!(out, "    _nvB.writeInt64('{key_lit}', {expr});"),
        HybridType::Enum(_) => {
            writeln!(out, "    _nvB.writeInt64('{key_lit}', {expr}.rawValue);")
        }
        HybridType::F32 | HybridType::F64 => {
            writeln!(out, "    _nvB.writeDouble('{key_lit}', {expr});")
        }
        HybridType::String => {
            writeln!(out, "    _nvB.writeString('{key_lit}', {expr});")
        }
        HybridType::Bytes => writeln!(out, "    _nvB.writeBytes('{key_lit}', {expr});"),
        HybridType::Value => {
            writeln!(out, "    _nvB.writeDynamicValue('{key_lit}', {expr});")
        }
        HybridType::Optional(inner) => match inner.as_ref() {
            HybridType::Bool => {
                writeln!(out, "    _nvB.writeBool('{key_lit}', {expr});")
            }
            HybridType::U8
            | HybridType::U16
            | HybridType::Usize
            | HybridType::I32
            | HybridType::U32
            | HybridType::I64
            | HybridType::U64 => {
                writeln!(out, "    _nvB.writeInt64('{key_lit}', {expr});")
            }
            HybridType::Enum(_) => {
                writeln!(
                    out,
                    "    _nvB.writeInt64('{key_lit}', {expr}?.rawValue);"
                )
            }
            HybridType::F32 | HybridType::F64 => {
                writeln!(out, "    _nvB.writeDouble('{key_lit}', {expr});")
            }
            HybridType::String => {
                writeln!(out, "    _nvB.writeString('{key_lit}', {expr});")
            }
            HybridType::Bytes => {
                writeln!(out, "    _nvB.writeBytes('{key_lit}', {expr});")
            }
            // Schema validation rejects `Option<NvValue>` because `None` and `Some(null)` both
            // encode as `NV_VAL_NULL`; this arm remains lossless if reached programmatically.
            HybridType::Value => {
                writeln!(out, "    _nvB.writeDynamicValue('{key_lit}', {expr});")
            }
            other => {
                writeln!(out, "    final _nvOpt{idx} = {expr};");
                writeln!(out, "    if (_nvOpt{idx} == null) {{");
                writeln!(out, "      _nvB.writeNull('{key_lit}');");
                writeln!(out, "    }} else {{");
                writeln!(out, "      final _nvBw{idx} = BinWriter();");
                emit_dart_bin_write(
                    out,
                    "      ",
                    &format!("_nvBw{idx}"),
                    &format!("_nvOpt{idx}"),
                    other,
                );
                writeln!(
                    out,
                    "      _nvB.writeBytes('{key_lit}', _nvBw{idx}.bytes);"
                );
                writeln!(out, "    }}");
            }
        },
        other => {
            writeln!(out, "    {{");
            writeln!(out, "      final _nvBw{idx} = BinWriter();");
            emit_dart_bin_write(out, "      ", &format!("_nvBw{idx}"), expr, other);
            writeln!(
                out,
                "      _nvB.writeBytes('{key_lit}', _nvBw{idx}.bytes);"
            );
            writeln!(out, "    }}");
        }
    }
}

pub(super) fn emit_dart_set_props(out: &mut CodeWriter, pascal: &str, _v: &HybridViewSpec) {
    writeln!(out, "  @override");
    writeln!(out, "  void setProps({pascal}Props props) {{");
    writeln!(
        out,
        "    final _nvSt = HybridPropsWriter.withEncodedProps<int>("
    );
    writeln!(out, "      props,");
    writeln!(
        out,
        "      (_nvEntries, _nvCount) => _setPropsDirect(_nvHandle, _nvEntries, _nvCount),"
    );
    writeln!(out, "    );");
    writeln!(out, "    if (_nvSt != HybridStatus.ok.code) {{");
    writeln!(
        out,
        "      throw HybridException(HybridStatus.fromCode(_nvSt) ?? HybridStatus.err, 'setProps failed on {pascal} (status $_nvSt)');"
    );
    writeln!(out, "    }}");
    writeln!(out, "  }}");
    writeln!(out);
}

fn method_needs_arena(m: &HybridMethodSpec, spec: &HybridFileSpec) -> bool {
    if matches!(m.return_type, HybridType::Result { .. }) {
        return true;
    }
    m.params.iter().any(|p| match &p.ty {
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
        | HybridType::Enum(_) => false,
        HybridType::Struct(_) if p.ty.is_pod(spec) => false,
        ty if ty.optional_pod_suffix(spec).is_some() => false,
        _ => true,
    })
}

pub(super) fn emit_dart_client_method(
    out: &mut CodeWriter,
    method_idx: usize,
    m: &HybridMethodSpec,
    spec: &HybridFileSpec,
) {
    let needs_arena = method_needs_arena(m, spec);
    let ret_dart_ty = match &m.return_type {
        HybridType::Result { ok, .. } => dart_type(ok),
        other => dart_type(other),
    };
    let is_void_ret = ret_dart_ty == "void";

    writeln!(out, "  @override");
    writeln!(out, "  {} {{", dart_method_sig(m));
    let indent = if needs_arena {
        if is_void_ret {
            writeln!(out, "    HybridArena.using<void>((_nvArena) {{");
        } else {
            writeln!(
                out,
                "    return HybridArena.using<{ret_dart_ty}>((_nvArena) {{"
            );
        }
        "      "
    } else {
        "    "
    };

    let mut args = vec!["_nvHandle".to_string()];
    for (idx, p) in m.params.iter().enumerate() {
        let pname = dart_ident(&p.name);
        if let (HybridType::Optional(inner), Some(suffix)) = (&p.ty, p.ty.optional_pod_suffix(spec))
        {
            writeln!(
                out,
                "{indent}final _nvArg{idx} = ffi.Struct.create<_NvHybridOpt{suffix}>();"
            );
            writeln!(out, "{indent}if ({pname} != null) {{");
            writeln!(out, "{indent}  _nvArg{idx}.isSome = 1;");
            match inner.as_ref() {
                HybridType::Bool => {
                    writeln!(out, "{indent}  _nvArg{idx}.value = {pname} ? 1 : 0;")
                }
                HybridType::Enum(_) => {
                    writeln!(out, "{indent}  _nvArg{idx}.value = {pname}.rawValue;")
                }
                HybridType::Struct(_) => {
                    writeln!(out, "{indent}  {pname}._writeAbi(_nvArg{idx}.value);")
                }
                _ => writeln!(out, "{indent}  _nvArg{idx}.value = {pname};"),
            }
            writeln!(out, "{indent}}}");
            args.push(format!("_nvArg{idx}"));
            continue;
        }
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
            | HybridType::F64 => args.push(pname),
            HybridType::Enum(_) => args.push(format!("{pname}.rawValue")),
            HybridType::Struct(_) if p.ty.is_pod(spec) => args.push(format!("{pname}.toAbi()")),
            HybridType::String => {
                writeln!(
                    out,
                    "{indent}final _nvArg{idx} = _nvArena.strSlice({pname});"
                );
                args.push(format!("_nvArg{idx}"));
            }
            HybridType::Bytes => {
                writeln!(
                    out,
                    "{indent}final _nvArg{idx} = _nvArena.bufferSlice({pname});"
                );
                args.push(format!("_nvArg{idx}"));
            }
            HybridType::Value => {
                writeln!(
                    out,
                    "{indent}final _nvArg{idx} = NvValueTree.fromDynamic(_nvArena, {pname}).root;"
                );
                args.push(format!("_nvArg{idx}"));
            }
            other => {
                writeln!(out, "{indent}final _nvW{idx} = BinWriter();");
                emit_dart_bin_write(out, indent, &format!("_nvW{idx}"), &pname, other);
                writeln!(
                    out,
                    "{indent}final _nvArg{idx} = _nvArena.bufferSlice(_nvW{idx}.bytes);"
                );
                args.push(format!("_nvArg{idx}"));
            }
        }
    }

    match &m.return_type {
        HybridType::Void => {
            writeln!(out, "{indent}_nvFn{method_idx}({});", args.join(", "));
        }
        HybridType::Result { ok, .. } => {
            let has_ok = !matches!(ok.as_ref(), HybridType::Void);
            if has_ok {
                let ok_native = dart_native_value_type(ok, spec);
                writeln!(
                    out,
                    "{indent}final _nvOkPtr = _nvArena.allocBytes(ffi.sizeOf<{ok_native}>()).cast<{ok_native}>();"
                );
                args.push("_nvOkPtr".to_string());
            }
            writeln!(
                out,
                "{indent}final _nvErrPtr = _nvArena.allocStruct<HybridOwnedBytes>(ffi.sizeOf<HybridOwnedBytes>());"
            );
            args.push("_nvErrPtr".to_string());

            writeln!(
                out,
                "{indent}final _nvStatus = _nvFn{method_idx}({});",
                args.join(", ")
            );
            writeln!(out, "{indent}if (_nvStatus != HybridStatus.ok.code) {{");
            writeln!(
                out,
                "{indent}  final _nvMsg = hybridTakeString(_nvErrPtr.ref, _freeBytes);"
            );
            writeln!(
                out,
                "{indent}  throw HybridException(HybridStatus.fromCode(_nvStatus) ?? HybridStatus.err, _nvMsg.isEmpty ? 'hybrid call failed' : _nvMsg);"
            );
            writeln!(out, "{indent}}}");
            writeln!(out, "{indent}if (_nvErrPtr.ref.ptr != ffi.nullptr) {{");
            writeln!(out, "{indent}  _freeBytes(_nvErrPtr.ref);");
            writeln!(out, "{indent}}}");
            if has_ok {
                let read_expr = dart_read_ptr_expr("_nvOkPtr", ok);
                writeln!(out, "{indent}final _nvRawOk = {read_expr};");
                emit_dart_return_decode(out, indent, "_nvRawOk", ok, spec);
            }
        }
        other => {
            writeln!(
                out,
                "{indent}final _nvRawRet = _nvFn{method_idx}({});",
                args.join(", ")
            );
            emit_dart_return_decode(out, indent, "_nvRawRet", other, spec);
        }
    }

    if needs_arena {
        writeln!(out, "    }});");
    }
    writeln!(out, "  }}");
    writeln!(out);
}

pub(super) fn dart_read_ptr_expr(ptr: &str, ty: &HybridType) -> String {
    match ty {
        HybridType::Bool
        | HybridType::U8
        | HybridType::U16
        | HybridType::Usize
        | HybridType::I32
        | HybridType::ModStatus
        | HybridType::U32
        | HybridType::I64
        | HybridType::U64
        | HybridType::F32
        | HybridType::F64
        | HybridType::Enum(_) => format!("{ptr}.value"),
        _ => format!("{ptr}.ref"),
    }
}

pub(super) fn emit_dart_return_decode(
    out: &mut CodeWriter,
    indent: &str,
    var: &str,
    ty: &HybridType,
    spec: &HybridFileSpec,
) {
    match ty {
        HybridType::Void => {}
        HybridType::Bool
        | HybridType::U8
        | HybridType::U16
        | HybridType::Usize
        | HybridType::I32
        | HybridType::U32
        | HybridType::I64
        | HybridType::U64
        | HybridType::F32
        | HybridType::F64 => writeln!(out, "{indent}return {var};"),
        HybridType::Enum(e) => writeln!(out, "{indent}return {e}.fromRaw({var});"),
        HybridType::Struct(s) if ty.is_pod(spec) => {
            writeln!(out, "{indent}return {s}.fromAbi({var});")
        }
        HybridType::String => writeln!(out, "{indent}return hybridTakeString({var}, _freeBytes);"),
        HybridType::Bytes => writeln!(out, "{indent}return hybridTakeBytes({var}, _freeBytes);"),
        HybridType::Value => {
            writeln!(
                out,
                "{indent}return hybridTakeDynamicValue({var}, _freeBytes);"
            )
        }
        HybridType::Optional(inner) if ty.optional_pod_suffix(spec).is_some() => {
            writeln!(out, "{indent}if ({var}.isSome == 0) {{");
            writeln!(out, "{indent}  return null;");
            writeln!(out, "{indent}}}");
            writeln!(out, "{indent}if ({var}.isSome != 1) {{");
            writeln!(out, "{indent}  throw HybridException(HybridStatus.invalidArg, 'invalid option tag: ${{{var}.isSome}}');");
            writeln!(out, "{indent}}}");
            match inner.as_ref() {
                HybridType::Bool => {
                    writeln!(out, "{indent}if ({var}.value != 0 && {var}.value != 1) {{");
                    writeln!(out, "{indent}  throw HybridException(HybridStatus.invalidArg, 'invalid bool byte: ${{{var}.value}}');");
                    writeln!(out, "{indent}}}");
                    writeln!(out, "{indent}return {var}.value == 1;");
                }
                HybridType::Enum(e) => {
                    writeln!(out, "{indent}return {e}.fromRaw({var}.value);")
                }
                HybridType::Struct(s) => {
                    writeln!(out, "{indent}return {s}.fromAbi({var}.value);")
                }
                _ => writeln!(out, "{indent}return {var}.value;"),
            }
        }
        other => {
            let ret_ty = dart_type(other);
            writeln!(
                out,
                "{indent}return hybridDecodeOwned<{ret_ty}>({var}, _freeBytes, (_nvR) {{"
            );
            writeln!(out, "{indent}  late final {ret_ty} _nvOut;");
            emit_dart_bin_read(out, &format!("{indent}  "), "_nvR", "_nvOut", other);
            writeln!(out, "{indent}  return _nvOut;");
            writeln!(out, "{indent}}});");
        }
    }
}
