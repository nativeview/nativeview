use crate::schema::api::{GeneratedApi, GeneratedApiKind, write_block_doc};
use crate::writer::CodeWriter;

use super::bin_emitter::{emit_ts_bin_read, ts_type};
use super::defaults::{
    emit_ts_struct_field_bin_write, emit_ts_struct_field_wire_write,
    emit_ts_struct_input_and_factory, ts_default_value, ts_type_has_default,
};
use super::direct::codec::emit_ts_wire_read;
use super::direct::emitter::emit_ts_direct_module;
use super::*;

pub(super) fn emit_ts_enum(
    out: &mut CodeWriter,
    imports: &mut TsImports,
    api: &mut GeneratedApi,
    e: &HybridEnumSpec,
    emit_wire: bool,
) {
    imports.ty("BinReader");

    write_block_doc(out, "", e.doc.as_deref());
    writeln!(out, "export const {} = {{", e.name);
    api.push(
        &e.name,
        GeneratedApiKind::Enum,
        format!(
            "export type {} = (typeof {})[keyof typeof {}]",
            e.name, e.name, e.name
        ),
        e.doc.as_deref(),
    );
    for v in &e.variants {
        write_block_doc(out, "  ", v.doc.as_deref());
        writeln!(out, "  {}: {},", v.name, v.value);
        api.push_member(
            &e.name,
            &v.name,
            GeneratedApiKind::Variant,
            format!("{}: {}", v.name, v.value),
            v.doc.as_deref(),
        );
    }
    writeln!(out, "}} as const;");
    writeln!(
        out,
        "export type {} = (typeof {})[keyof typeof {}];",
        e.name, e.name, e.name
    );
    writeln!(out);

    let (lo, hi) = if e.repr_str() == "i32" {
        ("-2147483648", "2147483647")
    } else {
        ("0", "0xffff_ffff")
    };
    writeln!(
        out,
        "export function decode{}(r: BinReader): {} {{",
        e.name, e.name
    );
    writeln!(out, "  const raw = _nv.readIntInRange(r, {lo}, {hi});");
    writeln!(out, "  switch (raw) {{");
    for v in &e.variants {
        writeln!(out, "    case {}:", v.value);
    }
    writeln!(out, "      return raw;");
    writeln!(out, "    default:");
    writeln!(
        out,
        "      throw new _nv.HybridError(_nv.HybridStatus.InvalidArg, `invalid {} discriminant ${{raw}}`);",
        e.name
    );
    writeln!(out, "  }}");
    writeln!(out, "}}");
    writeln!(out);

    if emit_wire {
        imports.ty("WireReader");
        let read_fn = match e.repr_str() {
            "u8" => "readU8",
            "u16" => "readU16",
            "i32" => "readI32",
            _ => "readU32",
        };
        writeln!(
            out,
            "export function decode{}Raw(raw: number): {} {{",
            e.name, e.name
        );
        writeln!(out, "  switch (raw) {{");
        for v in &e.variants {
            writeln!(out, "    case {}:", v.value);
        }
        writeln!(out, "      return raw;");
        writeln!(out, "    default:");
        writeln!(
            out,
            "      throw new _nv.WireCodecError('invalidEnum', `invalid {} discriminant ${{raw}}`);",
            e.name
        );
        writeln!(out, "  }}");
        writeln!(out, "}}");
        writeln!(out);
        writeln!(
            out,
            "export function decode{}Wire(r: WireReader): {} {{",
            e.name, e.name
        );
        writeln!(out, "  return decode{}Raw(r.{read_fn}());", e.name);
        writeln!(out, "}}");
        writeln!(out);
    }
}

pub(super) fn emit_ts_struct(
    out: &mut CodeWriter,
    imports: &mut TsImports,
    api: &mut GeneratedApi,
    s: &HybridStructSpec,
    spec: &HybridFileSpec,
    emit_wire: bool,
) {
    imports.ty("BinWriter");
    imports.ty("BinReader");

    write_block_doc(out, "", s.doc.as_deref());
    writeln!(out, "export interface {} {{", s.name);
    api.push(
        &s.name,
        GeneratedApiKind::Struct,
        format!("export interface {}", s.name),
        s.doc.as_deref(),
    );
    for f in &s.fields {
        let fname = to_camel_case(&f.name);
        let fty = ts_type(&f.ty, imports);
        write_block_doc(out, "  ", f.doc.as_deref());
        writeln!(out, "  {fname}: {fty};");
        api.push_member(
            &s.name,
            &fname,
            GeneratedApiKind::Field,
            format!("{fname}: {fty}"),
            f.doc.as_deref(),
        );
    }
    writeln!(out, "}}");
    writeln!(out);

    emit_ts_struct_input_and_factory(out, imports, api, s, spec);

    let bin_v_arg = if s.fields.is_empty() {
        "_value"
    } else {
        "value"
    };
    writeln!(
        out,
        "export function encode{}(w: BinWriter, {bin_v_arg}: {}Input): void {{",
        s.name, s.name
    );
    writeln!(out, "  const _mark = w.beginMap({});", s.fields.len());
    for f in &s.fields {
        let fname = to_camel_case(&f.name);
        let key_lit = escape_ts_single_quoted(&f.name);
        writeln!(out, "  w.writeMapKey('{key_lit}');");
        emit_ts_struct_field_bin_write(out, "  ", "w", &format!("value.{fname}"), &f.ty, spec);
    }
    writeln!(out, "  w.end(_mark);");
    writeln!(out, "}}");
    writeln!(out);

    writeln!(
        out,
        "export function decode{}(r: BinReader): {} {{",
        s.name, s.name
    );
    for f in &s.fields {
        let fname = to_camel_case(&f.name);
        let ty = ts_type(&f.ty, imports);
        if matches!(f.ty, HybridType::Optional(_)) {
            writeln!(out, "  let _f_{fname}: {ty} = null;");
        } else {
            writeln!(out, "  let _f_{fname}: {ty} | undefined;");
        }
    }
    writeln!(out, "  r.readMap((_count) => {{");
    writeln!(out, "    for (let _i = 0; _i < _count; _i += 1) {{");
    writeln!(out, "      switch (r.readMapKey()) {{");
    for f in &s.fields {
        let fname = to_camel_case(&f.name);
        let key_lit = escape_ts_single_quoted(&f.name);
        writeln!(out, "        case '{key_lit}':");
        emit_ts_bin_read(
            out,
            imports,
            "          ",
            "r",
            &format!("_f_{fname}"),
            &f.ty,
        );
        writeln!(out, "          break;");
    }
    writeln!(out, "        default:");
    writeln!(out, "          r.skipValue();");
    writeln!(out, "      }}");
    writeln!(out, "    }}");
    writeln!(out, "  }});");
    for f in &s.fields {
        if !matches!(f.ty, HybridType::Optional(_)) && !ts_type_has_default(&f.ty, spec) {
            let fname = to_camel_case(&f.name);
            let key_lit = escape_ts_single_quoted(&f.name);
            writeln!(
                out,
                "  if (_f_{fname} === undefined) throw new _nv.BinCodecError('truncated', 'missing {}.{key_lit}');",
                s.name
            );
        }
    }
    writeln!(out, "  return {{");
    for f in &s.fields {
        let fname = to_camel_case(&f.name);
        if !matches!(f.ty, HybridType::Optional(_)) && ts_type_has_default(&f.ty, spec) {
            let def = ts_default_value(&f.ty, spec, false);
            writeln!(out, "    {fname}: _f_{fname} ?? {def},");
        } else {
            writeln!(out, "    {fname}: _f_{fname},");
        }
    }
    writeln!(out, "  }};");
    writeln!(out, "}}");
    writeln!(out);

    if emit_wire {
        imports.ty("WireWriter");
        imports.ty("WireReader");
        let v_arg = if s.fields.is_empty() {
            "_value"
        } else {
            "value"
        };
        let w_arg = if s.fields.is_empty() { "_w" } else { "w" };
        let r_arg = if s.fields.is_empty() { "_r" } else { "r" };
        writeln!(
            out,
            "export function encode{}Wire({w_arg}: WireWriter, {v_arg}: {}Input): void {{",
            s.name, s.name
        );
        for f in &s.fields {
            let fname = to_camel_case(&f.name);
            emit_ts_struct_field_wire_write(out, "  ", "w", &format!("value.{fname}"), &f.ty, spec);
        }
        writeln!(out, "}}");
        writeln!(out);

        writeln!(
            out,
            "export function decode{}Wire({r_arg}: WireReader): {} {{",
            s.name, s.name
        );
        for f in &s.fields {
            let fname = to_camel_case(&f.name);
            writeln!(out, "  let _wf_{fname}!: {};", ts_type(&f.ty, imports));
            emit_ts_wire_read(
                out,
                imports,
                "  ",
                "r",
                &format!("_wf_{fname}"),
                &f.ty,
                spec,
            );
        }
        writeln!(out, "  return {{");
        for f in &s.fields {
            let fname = to_camel_case(&f.name);
            writeln!(out, "    {fname}: _wf_{fname},");
        }
        writeln!(out, "  }};");
        writeln!(out, "}}");
        writeln!(out);
    }
}

pub(super) fn emit_ts_module(
    out: &mut CodeWriter,
    imports: &mut TsImports,
    api: &mut GeneratedApi,
    m: &HybridModuleSpec,
    spec: &HybridFileSpec,
) {
    emit_ts_direct_module(out, imports, api, m, spec);
}

pub(super) fn emit_ts_view(
    out: &mut CodeWriter,
    imports: &mut TsImports,
    v: &HybridViewSpec,
    spec: &HybridFileSpec,
) {
    let pascal = to_pascal_case(&v.name);
    let upper = to_snake_case(&v.name).to_ascii_uppercase();

    writeln!(
        out,
        "export const NV_HYBRID_{upper}_INTERFACE_ID = 0x{:08X} as const;",
        v.interface_id()
    );
    writeln!(
        out,
        "export const NV_HYBRID_{upper}_SCHEMA_HASH = {};",
        format_key64(v.schema_hash(spec))
    );
    writeln!(out);

    writeln!(out, "export interface {pascal}Props {{");
    for p in &v.props {
        let pname = to_camel_case(&p.name);
        let opt = if p.default_value.is_some() || matches!(p.ty, HybridType::Optional(_)) {
            "?"
        } else {
            ""
        };
        writeln!(out, "  {pname}{opt}: {};", ts_type(&p.ty, imports));
    }
    writeln!(out, "}}");
    writeln!(out);

    for ev in &v.events {
        let ev_pascal = to_pascal_case(&ev.name);
        writeln!(out, "export interface {pascal}{ev_pascal}Event {{");
        for param in &ev.params {
            let pname = to_camel_case(&param.name);
            writeln!(out, "  {pname}: {};", ts_type(&param.ty, imports));
        }
        writeln!(out, "}}");
        writeln!(out);
    }
}
