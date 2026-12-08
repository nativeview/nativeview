//! POD struct conversions between a Dart class and its `ffi.Struct` (`NvHybrid<Name>`), including
//! (nested) `[T; N]` fields as `ffi.Array` (`@ffi.Array.multi([N, M])` when nested).

use std::collections::BTreeSet;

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

/// Records `suffix` as emitted and returns its library-private POD Option `ffi.Struct` name.
pub(super) fn pod_opt_struct_name(suffix: &str, used: &mut BTreeSet<String>) -> String {
    used.insert(suffix.to_owned());
    format!("_NvHybridOpt{suffix}")
}

/// Records the POD Option suffix of `ty`, if `ty` lowers to a library-private `_NvHybridOpt*`
/// `ffi.Struct`.
pub(super) fn record_optional_pod(
    ty: &HybridType,
    spec: &HybridFileSpec,
    used: &mut BTreeSet<String>,
) {
    if let Some(suffix) = ty.optional_pod_suffix(spec) {
        used.insert(suffix.into_owned());
    }
}

/// Emits library-private POD Option `ffi.Struct`s (`_NvHybridOpt*`) whose suffixes were actually
/// emitted into `used`, so generated files stay free of `unused_element` warnings without scanning
/// raw Dart text.
pub(super) fn emit_dart_pod_option_structs(
    out: &mut CodeWriter,
    spec: &HybridFileSpec,
    used: &BTreeSet<String>,
) -> Result<(), CodegenError> {
    for (suffix, inner) in spec.collect_pod_option_types(PodOptionScope::Interfaces) {
        if !used.contains(suffix.as_ref()) {
            continue;
        }
        let struct_name = format!("_NvHybridOpt{suffix}");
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
    use super::super::generate_hybrid_dart;
    use crate::parse_hybrid_rust_spec;

    #[test]
    fn pod_option_structs_track_emitted_suffixes_and_ignore_comments_and_strings() {
        // `fetch_async` returns `Option<u32>` asynchronously (wire-encoded, never emits
        // `_NvHybridOptU32`), while `set_signed` takes `Option<i32>`, which DOES emit
        // `_NvHybridOptI32`.
        let src = r#"
            #[nativeview_hybrid_spec(namespace = "pod_opt_probe")]
            pub mod ffi {
                #[nv_hybrid_module(
                    name = "PodOptProbe",
                    binding = "direct",
                    impl = "host",
                    interface_id = 0x00F1
                )]
                pub trait PodOptProbeSpec {
                    async fn fetch_async(&self) -> Result<Option<u32>, NvModStatus>;
                    fn set_signed(&self, value: Option<i32>) -> Result<(), NvModStatus>;
                }
            }
        "#;
        let spec = parse_hybrid_rust_spec(src).expect("parse hybrid spec");
        let files = generate_hybrid_dart(&spec).expect("generate dart");
        let ffi_file = files
            .iter()
            .find(|f| f.relative_path == "pod_opt_probe_hybrid.generated.dart")
            .expect("ffi generated file");

        assert!(
            ffi_file
                .content
                .contains("final class _NvHybridOptI32 extends ffi.Struct"),
            "used Option<i32> param must emit _NvHybridOptI32:\n{}",
            ffi_file.content
        );
        assert!(
            !ffi_file
                .content
                .contains("final class _NvHybridOptU32 extends ffi.Struct"),
            "unused async Option<u32> return must not emit _NvHybridOptU32:\n{}",
            ffi_file.content
        );

        // Also test a spec with a view whose default string literal literally contains
        // `// _NvHybridOptU32` and `_NvHybridOptU32`: neither may trigger struct emission.
        let view_src = r#"
            #[nativeview_hybrid_spec(namespace = "pod_opt_string_probe")]
            pub mod ffi {
                #[nv_hybrid_module(
                    name = "PodOptHost",
                    binding = "direct",
                    impl = "host",
                    interface_id = 0x00F2
                )]
                pub trait PodOptHostSpec {
                    async fn read_opt(&self) -> Result<Option<u32>, NvModStatus>;
                    fn write_opt(&self, v: Option<i32>) -> Result<(), NvModStatus>;
                }

                #[nv_hybrid_view(name = "ProbeView", binding = "vtable")]
                pub trait ProbeViewSpec {
                    #[prop(default = "// _NvHybridOptU32 _NvHybridOptU32")]
                    fn hint(&self) -> String;
                }
            }
        "#;
        let view_spec = parse_hybrid_rust_spec(view_src).expect("parse view spec");
        let view_files = generate_hybrid_dart(&view_spec).expect("generate view dart");
        let generated = &view_files[0].content;
        assert!(
            generated.contains("// _NvHybridOptU32"),
            "sanity check: string default should appear in generated Dart:\n{generated}"
        );
        assert!(
            generated.contains("final class _NvHybridOptI32 extends ffi.Struct"),
            "used Option<i32> param must emit _NvHybridOptI32:\n{generated}"
        );
        assert!(
            !generated.contains("final class _NvHybridOptU32 extends ffi.Struct"),
            "string/comment mention of _NvHybridOptU32 must never cause struct emission:\n{generated}"
        );
    }
}
