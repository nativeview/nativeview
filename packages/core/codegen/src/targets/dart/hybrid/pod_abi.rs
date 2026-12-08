//! POD struct conversions between a Dart class and its `ffi.Struct` (`NvHybrid<Name>`), including
//! (nested) `[T; N]` fields as `ffi.Array` (`@ffi.Array.multi([N, M])` when nested).

use crate::writer::CodeWriter;

use super::*;

/// The `@ffi.Array` annotation of a (nested) `[T; N]` C array field.
pub(super) fn dart_ffi_array_annotation(ty: &HybridType) -> String {
    match ty.fixed_array_dims().0.as_slice() {
        [len] => format!("@ffi.Array({len})"),
        dims => format!(
            "@ffi.Array.multi([{}])",
            dims.iter().map(usize::to_string).collect::<Vec<_>>().join(", ")
        ),
    }
}

/// Emits `NvHybrid<Name>` (`ffi.Struct`), `NvHybrid<Name>Abi` (`_writeAbi` / `toAbi`), and
/// `NvHybrid<Name>Decode` (`toDart`) in the FFI library so the Dart value class stays web-safe.
pub(super) fn emit_dart_pod_ffi_struct(
    out: &mut CodeWriter,
    s: &HybridStructSpec,
    spec: &HybridFileSpec,
) -> Result<(), CodegenError> {
    writeln!(out, "final class NvHybrid{} extends ffi.Struct {{", s.name);
    for f in &s.fields {
        if let Some(ann) = dart_ffi_field_annotation(&f.ty, spec) {
            writeln!(out, "  {ann}");
        }
        let fname = dart_ident(&f.name);
        let field_ty = dart_ffi_struct_field_type(&f.ty, spec)?;
        writeln!(out, "  external {field_ty} {fname};");
    }
    writeln!(out, "}}");
    writeln!(out);

    let name = &s.name;
    writeln!(out, "extension NvHybrid{name}Abi on {name} {{");
    writeln!(out, "  void _writeAbi(NvHybrid{name} _nvDst) {{");
    for f in &s.fields {
        let fname = dart_ident(&f.name);
        let field = escape_dart_single_quoted_string(&f.name);
        emit_abi_write(out, "    ", &format!("_nvDst.{fname}"), &fname, &field, &f.ty, 0);
    }
    writeln!(out, "  }}");
    writeln!(out);
    writeln!(out, "  NvHybrid{name} toAbi() {{");
    writeln!(out, "    final _nvRaw = ffi.Struct.create<NvHybrid{name}>();");
    writeln!(out, "    _writeAbi(_nvRaw);");
    writeln!(out, "    return _nvRaw;");
    writeln!(out, "  }}");
    writeln!(out, "}}");
    writeln!(out);

    writeln!(out, "extension NvHybrid{name}Decode on NvHybrid{name} {{");
    writeln!(out, "  {name} toDart() {{");
    writeln!(out, "    final _nvRaw = this;");
    writeln!(out, "    return {name}(");
    for f in &s.fields {
        let fname = dart_ident(&f.name);
        writeln!(out, "      {fname}: {},", abi_read(&format!("_nvRaw.{fname}"), &f.ty, 0));
    }
    writeln!(out, "    );");
    writeln!(out, "  }}");
    writeln!(out, "}}");
    writeln!(out);
    Ok(())
}

/// Returns true if `ident` appears as a standalone Dart identifier in `haystack`.
fn ident_appears_in(haystack: &str, ident: &str) -> bool {
    let bytes = haystack.as_bytes();
    let mut start = 0;
    while let Some(rel) = haystack[start..].find(ident) {
        let pos = start + rel;
        let end = pos + ident.len();
        let before_ok = pos == 0 || !is_ident_byte(bytes[pos - 1]);
        let after_ok = end == bytes.len() || !is_ident_byte(bytes[end]);
        if before_ok && after_ok {
            return true;
        }
        start = pos + 1;
    }
    false
}

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// Emits library-private POD Option `ffi.Struct`s (`_NvHybridOpt*`) that are actually
/// referenced by `used_in` so generated files stay free of `unused_element` warnings.
pub(super) fn emit_dart_pod_option_structs(
    out: &mut CodeWriter,
    spec: &HybridFileSpec,
    used_in: &str,
) -> Result<(), CodegenError> {
    for (suffix, inner) in spec.collect_pod_option_types(PodOptionScope::Interfaces) {
        let struct_name = format!("_NvHybridOpt{suffix}");
        if !ident_appears_in(used_in, &struct_name) {
            continue;
        }
        let (ann, field_ty) = if matches!(inner, HybridType::Bool) {
            (Some("@ffi.Uint8()".to_string()), "int".to_string())
        } else {
            (
                dart_ffi_field_annotation(&inner, spec),
                dart_ffi_struct_field_type(&inner, spec)?,
            )
        };
        writeln!(out, "final class {struct_name} extends ffi.Struct {{");
        writeln!(out, "  @ffi.Uint8()");
        writeln!(out, "  external int isSome;");
        if let Some(ann) = ann {
            writeln!(out, "  {ann}");
        }
        writeln!(out, "  external {field_ty} value;");
        writeln!(out, "}}");
        writeln!(out);
    }
    Ok(())
}

/// Writes `src` (a Dart value of `ty`) into the C memory `dst`. Every array level checks its length
/// before writing its elements; a wrong inner row throws after the rows before it were written, so
/// `dst` must be scratch memory the caller drops on a throw (`toAbi`, a call's arena).
fn emit_abi_write(
    out: &mut CodeWriter,
    indent: &str,
    dst: &str,
    src: &str,
    field: &str,
    ty: &HybridType,
    depth: usize,
) {
    match ty {
        HybridType::Enum(_) => writeln!(out, "{indent}{dst} = {src}.rawValue;"),
        HybridType::Struct(_) => writeln!(out, "{indent}{src}._writeAbi({dst});"),
        HybridType::FixedArray { elem, len } => {
            writeln!(out, "{indent}if ({src}.length != {len}) {{");
            writeln!(
                out,
                "{indent}  throw RangeError.value({src}.length, '{field}', 'expected fixed length {len}');"
            );
            writeln!(out, "{indent}}}");
            let i = format!("_nvI{depth}");
            writeln!(out, "{indent}for (var {i} = 0; {i} < {len}; {i}++) {{");
            let (dst, src) = (format!("{dst}[{i}]"), format!("{src}[{i}]"));
            emit_abi_write(out, &format!("{indent}  "), &dst, &src, field, elem, depth + 1);
            writeln!(out, "{indent}}}");
        }
        _ => writeln!(out, "{indent}{dst} = {src};"),
    }
}

/// The Dart value of `ty` read from the C memory `src`.
fn abi_read(src: &str, ty: &HybridType, depth: usize) -> String {
    match ty {
        HybridType::Enum(e) => format!("{e}.fromRaw({src})"),
        HybridType::ModStatus => format!("ModStatus.decodeCode({src}).code"),
        HybridType::Struct(_) => format!("{src}.toDart()"),
        HybridType::FixedArray { elem, len } => {
            let i = format!("_nvI{depth}");
            let elem_expr = abi_read(&format!("{src}[{i}]"), elem, depth + 1);
            format!("List<{}>.generate({len}, ({i}) => {elem_expr})", dart_type(elem))
        }
        _ => src.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::ident_appears_in;

    #[test]
    fn ident_appears_in_respects_identifier_boundaries() {
        assert!(ident_appears_in("(_NvHybridOptU32 _p0)", "_NvHybridOptU32"));
        assert!(ident_appears_in("_NvHybridOptU32", "_NvHybridOptU32"));
        assert!(!ident_appears_in("_NvHybridOptU32Extra _p0", "_NvHybridOptU32"));
        assert!(!ident_appears_in("my_NvHybridOptU32 _p0", "_NvHybridOptU32"));
        assert!(!ident_appears_in("ffi.Pointer<ffi.Uint32>", "_NvHybridOptU32"));
    }
}
