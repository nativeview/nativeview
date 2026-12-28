//! TypeScript serializable handle (`NvHandle`, EXT-4) and discriminated-union tagged enum
//! (`#[nv_hybrid_tagged_enum]`, EXT-5) emitters with [`GeneratedApi`] recording.

use crate::naming::to_camel_case;
use crate::schema::api::{GeneratedApi, GeneratedApiKind, write_block_doc};
use crate::schema::hybrid::{
    HybridAliasSpec, HybridFileSpec, HybridTaggedEnumSpec, HybridTaggedVariantFields,
};
use crate::writer::CodeWriter;

use super::TsImports;
use super::bin_emitter::ts_type;
use super::defaults::{
    emit_ts_struct_field_wire_write, ts_input_type, ts_materialize_field_expr, ts_normalize_expr,
    ts_type_has_default,
};
use super::direct::codec::{emit_ts_wire_read, emit_ts_wire_write};

/// Emits a TypeScript `NvHandle` subclass with `close()` and `[Symbol.dispose]()` (EXT-4).
pub(super) fn emit_ts_handle(
    out: &mut CodeWriter,
    imports: &mut TsImports,
    api: &mut GeneratedApi,
    alias: &HybridAliasSpec,
) {
    imports.ty("HandleCloser");
    let name = &alias.name;
    let sig = format!("export class {name} extends _nv.NvHandle");
    write_block_doc(out, "", alias.doc.as_deref());
    writeln!(out, "{sig} {{");
    writeln!(
        out,
        "  constructor(rawValue: bigint, closer: HandleCloser | null = null) {{"
    );
    writeln!(out, "    super('{name}', rawValue, closer);");
    writeln!(out, "  }}");
    writeln!(out, "}}");
    writeln!(out);
    api.push(name, GeneratedApiKind::Struct, sig, alias.doc.as_deref());
}

/// Emits a TypeScript discriminated union (`{ readonly tag: '<Variant>'; ... }`) and its
/// positional `encode<Name>Wire` / `decode<Name>Wire` functions (EXT-5).
pub(super) fn emit_ts_tagged_enum(
    out: &mut CodeWriter,
    imports: &mut TsImports,
    api: &mut GeneratedApi,
    te: &HybridTaggedEnumSpec,
    spec: &HybridFileSpec,
    emit_wire: bool,
) {
    let name = &te.name;
    write_block_doc(out, "", te.doc.as_deref());
    writeln!(out, "export type {name} =");
    api.push(
        name,
        GeneratedApiKind::Enum,
        format!("export type {name}"),
        te.doc.as_deref(),
    );
    for (idx, v) in te.variants.iter().enumerate() {
        let semi = if idx + 1 == te.variants.len() { ";" } else { "" };
        let vdef = match &v.fields {
            HybridTaggedVariantFields::Unit => format!("{{ readonly tag: '{}' }}", v.name),
            HybridTaggedVariantFields::Tuple(tys) => {
                if tys.len() == 1 {
                    format!(
                        "{{ readonly tag: '{}'; readonly value: {} }}",
                        v.name,
                        ts_type(&tys[0], imports)
                    )
                } else {
                    let parts: Vec<String> = tys
                        .iter()
                        .enumerate()
                        .map(|(i, ty)| format!("readonly v{i}: {}", ts_type(ty, imports)))
                        .collect();
                    format!("{{ readonly tag: '{}'; {} }}", v.name, parts.join("; "))
                }
            }
            HybridTaggedVariantFields::Struct(fields) => {
                let parts: Vec<String> = fields
                    .iter()
                    .map(|f| {
                        format!(
                            "readonly {}: {}",
                            to_camel_case(&f.name),
                            ts_type(&f.ty, imports)
                        )
                    })
                    .collect();
                format!("{{ readonly tag: '{}'; {} }}", v.name, parts.join("; "))
            }
        };
        writeln!(out, "  | {vdef}{semi}");
        api.push_member(name, &v.name, GeneratedApiKind::Variant, vdef, v.doc.as_deref());
    }
    writeln!(out);

    writeln!(out, "export type {name}Input =");
    for (idx, v) in te.variants.iter().enumerate() {
        let semi = if idx + 1 == te.variants.len() { ";" } else { "" };
        let vdef = match &v.fields {
            HybridTaggedVariantFields::Unit => format!("{{ readonly tag: '{}' }}", v.name),
            HybridTaggedVariantFields::Tuple(tys) => {
                if tys.len() == 1 {
                    format!(
                        "{{ readonly tag: '{}'; readonly value: {} }}",
                        v.name,
                        ts_input_type(&tys[0], imports)
                    )
                } else {
                    let parts: Vec<String> = tys
                        .iter()
                        .enumerate()
                        .map(|(i, ty)| format!("readonly v{i}: {}", ts_input_type(ty, imports)))
                        .collect();
                    format!("{{ readonly tag: '{}'; {} }}", v.name, parts.join("; "))
                }
            }
            HybridTaggedVariantFields::Struct(fields) => {
                let parts: Vec<String> = fields
                    .iter()
                    .map(|f| {
                        let fname = to_camel_case(&f.name);
                        let fty = ts_input_type(&f.ty, imports);
                        if ts_type_has_default(&f.ty, spec) {
                            format!("readonly {fname}?: {fty} | undefined")
                        } else {
                            format!("readonly {fname}: {fty}")
                        }
                    })
                    .collect();
                format!("{{ readonly tag: '{}'; {} }}", v.name, parts.join("; "))
            }
        };
        writeln!(out, "  | {vdef}{semi}");
    }
    writeln!(out);

    writeln!(out, "export function create{name}(value: {name}Input): {name} {{");
    writeln!(out, "  switch (value.tag) {{");
    for v in &te.variants {
        writeln!(out, "    case '{}':", v.name);
        match &v.fields {
            HybridTaggedVariantFields::Unit => {
                writeln!(out, "      return {{ tag: '{}' }};", v.name);
            }
            HybridTaggedVariantFields::Tuple(tys) => {
                if tys.len() == 1 {
                    let rhs = ts_normalize_expr("value.value", &tys[0], 0);
                    writeln!(out, "      return {{ tag: '{}', value: {rhs} }};", v.name);
                } else {
                    let parts: Vec<String> = tys
                        .iter()
                        .enumerate()
                        .map(|(i, ty)| {
                            let rhs = ts_normalize_expr(&format!("value.v{i}"), ty, 0);
                            format!("v{i}: {rhs}")
                        })
                        .collect();
                    writeln!(
                        out,
                        "      return {{ tag: '{}', {} }};",
                        v.name,
                        parts.join(", ")
                    );
                }
            }
            HybridTaggedVariantFields::Struct(fields) => {
                let parts: Vec<String> = fields
                    .iter()
                    .map(|f| {
                        let fname = to_camel_case(&f.name);
                        let rhs = ts_materialize_field_expr(&format!("value.{fname}"), &f.ty, spec);
                        format!("{fname}: {rhs}")
                    })
                    .collect();
                writeln!(
                    out,
                    "      return {{ tag: '{}', {} }};",
                    v.name,
                    parts.join(", ")
                );
            }
        }
    }
    writeln!(out, "    default: {{");
    writeln!(out, "      const _exhaustive: never = value;");
    writeln!(
        out,
        "      throw new _nv.WireCodecError('invalidEnum', `invalid {name} variant: ${{String(_exhaustive)}}`);"
    );
    writeln!(out, "    }}");
    writeln!(out, "  }}");
    writeln!(out, "}}");
    writeln!(out);

    if !emit_wire {
        return;
    }

    imports.ty("WireWriter");
    imports.ty("WireReader");

    writeln!(out, "export function encode{name}Wire(w: WireWriter, value: {name}Input): void {{");
    writeln!(out, "  switch (value.tag) {{");
    for v in &te.variants {
        writeln!(out, "    case '{}': {{", v.name);
        writeln!(out, "      w.putU8({});", v.tag);
        match &v.fields {
            HybridTaggedVariantFields::Unit => {}
            HybridTaggedVariantFields::Tuple(tys) => {
                if tys.len() == 1 {
                    emit_ts_wire_write(out, "      ", "w", "value.value", &tys[0], spec);
                } else {
                    for (i, ty) in tys.iter().enumerate() {
                        emit_ts_wire_write(out, "      ", "w", &format!("value.v{i}"), ty, spec);
                    }
                }
            }
            HybridTaggedVariantFields::Struct(fields) => {
                for f in fields {
                    let fname = to_camel_case(&f.name);
                    emit_ts_struct_field_wire_write(
                        out,
                        "      ",
                        "w",
                        &format!("value.{fname}"),
                        &f.ty,
                        spec,
                    );
                }
            }
        }
        writeln!(out, "      return;");
        writeln!(out, "    }}");
    }
    writeln!(out, "    default: {{");
    writeln!(out, "      const _exhaustive: never = value;");
    writeln!(
        out,
        "      throw new _nv.WireCodecError('invalidEnum', `invalid {name} variant: ${{String(_exhaustive)}}`);"
    );
    writeln!(out, "    }}");
    writeln!(out, "  }}");
    writeln!(out, "}}");
    writeln!(out);

    writeln!(out, "export function decode{name}Wire(r: WireReader): {name} {{");
    writeln!(out, "  r.enterDepth();");
    writeln!(out, "  try {{");
    writeln!(out, "    const _tag = r.readU8();");
    writeln!(out, "    switch (_tag) {{");
    for v in &te.variants {
        writeln!(out, "      case {}: {{", v.tag);
        match &v.fields {
            HybridTaggedVariantFields::Unit => {
                writeln!(out, "        return {{ tag: '{}' }};", v.name);
            }
            HybridTaggedVariantFields::Tuple(tys) => {
                if tys.len() == 1 {
                    let ty = ts_type(&tys[0], imports);
                    writeln!(out, "        let _v0!: {ty};");
                    emit_ts_wire_read(out, imports, "        ", "r", "_v0", &tys[0], spec);
                    writeln!(out, "        return {{ tag: '{}', value: _v0 }};", v.name);
                } else {
                    let mut fields = Vec::with_capacity(tys.len());
                    for (i, ty) in tys.iter().enumerate() {
                        let tstr = ts_type(ty, imports);
                        writeln!(out, "        let _v{i}!: {tstr};");
                        emit_ts_wire_read(out, imports, "        ", "r", &format!("_v{i}"), ty, spec);
                        fields.push(format!("v{i}: _v{i}"));
                    }
                    writeln!(
                        out,
                        "        return {{ tag: '{}', {} }};",
                        v.name,
                        fields.join(", ")
                    );
                }
            }
            HybridTaggedVariantFields::Struct(fields) => {
                let mut parts = Vec::with_capacity(fields.len());
                for (i, f) in fields.iter().enumerate() {
                    let tstr = ts_type(&f.ty, imports);
                    writeln!(out, "        let _f{i}!: {tstr};");
                    emit_ts_wire_read(out, imports, "        ", "r", &format!("_f{i}"), &f.ty, spec);
                    parts.push(format!("{}: _f{i}", to_camel_case(&f.name)));
                }
                writeln!(
                    out,
                    "        return {{ tag: '{}', {} }};",
                    v.name,
                    parts.join(", ")
                );
            }
        }
        writeln!(out, "      }}");
    }
    writeln!(out, "      default:");
    writeln!(
        out,
        "        throw new _nv.WireCodecError('invalidEnum', `invalid {name} tag ${{_tag}}`);"
    );
    writeln!(out, "    }}");
    writeln!(out, "  }} finally {{");
    writeln!(out, "    r.leaveDepth();");
    writeln!(out, "  }}");
    writeln!(out, "}}");
    writeln!(out);
}
