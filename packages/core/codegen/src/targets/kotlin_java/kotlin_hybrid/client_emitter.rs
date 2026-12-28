use crate::schema::api::{GeneratedApi, GeneratedApiKind, write_block_doc};
use crate::schema::hybrid::{HybridAliasSpec, HybridTaggedEnumSpec, HybridTaggedVariantFields};
use crate::targets::direct_model::spec_has_direct_modules;
use crate::writer::CodeWriter;

use super::direct::kt_emitter::emit_kotlin_direct_module;
use super::direct::codec::{emit_kotlin_wire_read, emit_kotlin_wire_write};
use super::*;
use super::type_helpers::*;

pub(super) fn emit_kotlin_handle(
    out: &mut CodeWriter,
    api: &mut GeneratedApi,
    alias: &HybridAliasSpec,
) {
    let name = &alias.name;
    let sig = format!("class {name}(rawValue: Long, closer: Closer? = null) : NvHandle(\"{name}\", rawValue, closer)");
    write_block_doc(out, "", alias.doc.as_deref());
    writeln!(out, "{sig}");
    writeln!(out);
    api.push(name, GeneratedApiKind::Struct, sig, alias.doc.as_deref());
}

pub(super) fn emit_kotlin_tagged_enum(
    out: &mut CodeWriter,
    api: &mut GeneratedApi,
    te: &HybridTaggedEnumSpec,
    spec: &HybridFileSpec,
) {
    let name = &te.name;
    let has_direct = spec_has_direct_modules(spec);
    let has_list_variant = te.variants.iter().any(|v| v.name == "List");
    let variant_names: std::collections::BTreeSet<&str> =
        te.variants.iter().map(|v| v.name.as_str()).collect();
    let kt_field_ty = |ty: &HybridType| -> String {
        if has_list_variant || !variant_names.is_empty() {
            kotlin_qualified_type(ty)
        } else {
            kotlin_type(ty)
        }
    };
    let sig = format!("sealed interface {name}");
    write_block_doc(out, "", te.doc.as_deref());
    writeln!(out, "{sig} {{");
    api.push(name, GeneratedApiKind::Enum, sig, te.doc.as_deref());
    if has_direct {
        writeln!(out, "    fun encodeWire(w: WireCodec.Writer)");
        writeln!(out);
    }
    for v in &te.variants {
        let vname = &v.name;
        write_block_doc(out, "    ", v.doc.as_deref());
        match &v.fields {
            HybridTaggedVariantFields::Unit => {
                let vsig = format!("data object {vname} : {name}");
                writeln!(out, "    {vsig} {{");
                if has_direct {
                    writeln!(out, "        override fun encodeWire(w: WireCodec.Writer) {{");
                    writeln!(out, "            w.putU8({})", v.tag);
                    writeln!(out, "        }}");
                }
                writeln!(out, "    }}");
                api.push_member(name, vname, GeneratedApiKind::Variant, vsig, v.doc.as_deref());
            }
            HybridTaggedVariantFields::Tuple(tys) => {
                let props: Vec<String> = if tys.len() == 1 {
                    vec![format!("val value: {}", kt_field_ty(&tys[0]))]
                } else {
                    tys.iter()
                        .enumerate()
                        .map(|(i, ty)| format!("val v{i}: {}", kt_field_ty(ty)))
                        .collect()
                };
                let vsig = format!("data class {vname}({}) : {name}", props.join(", "));
                writeln!(out, "    {vsig} {{");
                if has_direct {
                    writeln!(out, "        override fun encodeWire(w: WireCodec.Writer) {{");
                    writeln!(out, "            w.putU8({})", v.tag);
                    if tys.len() == 1 {
                        emit_kotlin_wire_write(out, "            ", "w", "this.value", &tys[0], spec, 0);
                    } else {
                        for (i, ty) in tys.iter().enumerate() {
                            emit_kotlin_wire_write(
                                out,
                                "            ",
                                "w",
                                &format!("this.v{i}"),
                                ty,
                                spec,
                                0,
                            );
                        }
                    }
                    writeln!(out, "        }}");
                }
                writeln!(out, "    }}");
                api.push_member(name, vname, GeneratedApiKind::Variant, vsig, v.doc.as_deref());
            }
            HybridTaggedVariantFields::Struct(fields) => {
                let props: Vec<String> = fields
                    .iter()
                    .map(|f| format!("val {}: {}", kotlin_ident(&f.name), kt_field_ty(&f.ty)))
                    .collect();
                let vsig = format!("data class {vname}({}) : {name}", props.join(", "));
                writeln!(out, "    {vsig} {{");
                if has_direct {
                    writeln!(out, "        override fun encodeWire(w: WireCodec.Writer) {{");
                    writeln!(out, "            w.putU8({})", v.tag);
                    for f in fields {
                        let fname = kotlin_ident(&f.name);
                        emit_kotlin_wire_write(
                            out,
                            "            ",
                            "w",
                            &format!("this.{fname}"),
                            &f.ty,
                            spec,
                            0,
                        );
                    }
                    writeln!(out, "        }}");
                }
                writeln!(out, "    }}");
                api.push_member(name, vname, GeneratedApiKind::Variant, vsig, v.doc.as_deref());
            }
        }
    }
    if has_direct {
        writeln!(out);
        writeln!(out, "    companion object {{");
        writeln!(out, "        fun decodeWire(r: WireCodec.Reader): {name} {{");
        writeln!(out, "            r.enterDepth()");
        writeln!(out, "            try {{");
        writeln!(out, "                return when (val _nvTag = r.readU8()) {{");
        for v in &te.variants {
            let vname = &v.name;
            match &v.fields {
                HybridTaggedVariantFields::Unit => {
                    writeln!(out, "                    {} -> {vname}", v.tag);
                }
                HybridTaggedVariantFields::Tuple(tys) => {
                    writeln!(out, "                    {} -> {{", v.tag);
                    let mut args = Vec::with_capacity(tys.len());
                    for (i, ty) in tys.iter().enumerate() {
                        let var = format!("_nvV{i}");
                        writeln!(out, "                        val {var}: {}", kt_field_ty(ty));
                        emit_kotlin_wire_read(out, "                        ", "r", &var, ty, spec, 0);
                        args.push(var);
                    }
                    writeln!(out, "                        {vname}({})", args.join(", "));
                    writeln!(out, "                    }}");
                }
                HybridTaggedVariantFields::Struct(fields) => {
                    writeln!(out, "                    {} -> {{", v.tag);
                    let mut args = Vec::with_capacity(fields.len());
                    for (i, f) in fields.iter().enumerate() {
                        let var = format!("_nvF{i}");
                        writeln!(out, "                        val {var}: {}", kt_field_ty(&f.ty));
                        emit_kotlin_wire_read(out, "                        ", "r", &var, &f.ty, spec, 0);
                        args.push(format!("{} = {var}", kotlin_ident(&f.name)));
                    }
                    writeln!(out, "                        {vname}({})", args.join(", "));
                    writeln!(out, "                    }}");
                }
            }
        }
        writeln!(
            out,
            "                    else -> throw DirectException(WireCodec.ModStatus.CODEC.code, \"invalid {name} tag: $_nvTag\")"
        );
        writeln!(out, "                }}");
        writeln!(out, "            }} finally {{");
        writeln!(out, "                r.leaveDepth()");
        writeln!(out, "            }}");
        writeln!(out, "        }}");
        writeln!(out, "    }}");
    }
    writeln!(out, "}}");
    writeln!(out);
}

pub(super) fn emit_kotlin_enum(out: &mut CodeWriter, api: &mut GeneratedApi, e: &HybridEnumSpec) {
    let sig = format!("enum class {}(val rawValue: Int)", e.name);
    write_block_doc(out, "", e.doc.as_deref());
    writeln!(out, "{sig} {{");
    api.push(&e.name, GeneratedApiKind::Enum, sig, e.doc.as_deref());
    for (idx, v) in e.variants.iter().enumerate() {
        let sep = if idx + 1 == e.variants.len() { ";" } else { "," };
        let vsig = format!("{}({})", v.name, kotlin_enum_literal(v.value));
        write_block_doc(out, "    ", v.doc.as_deref());
        writeln!(out, "    {vsig}{sep}");
        api.push_member(&e.name, &v.name, GeneratedApiKind::Variant, vsig, v.doc.as_deref());
    }
    writeln!(out, "    companion object {{");
    writeln!(out, "        fun fromRaw(raw: Int): {} = when (raw) {{", e.name);
    for v in &e.variants {
        writeln!(out, "            {} -> {}", kotlin_enum_literal(v.value), v.name);
    }
    writeln!(
        out,
        "            else -> throw IllegalArgumentException(\"invalid {} discriminant: $raw\")",
        e.name
    );
    writeln!(out, "        }}");
    writeln!(out, "    }}");
    writeln!(out, "}}");
    writeln!(out);
}

pub(super) fn emit_kotlin_struct(
    out: &mut CodeWriter,
    api: &mut GeneratedApi,
    s: &HybridStructSpec,
    spec: &HybridFileSpec,
) {
    write_block_doc(out, "", s.doc.as_deref());
    writeln!(out, "data class {} (", s.name);
    api.push(
        &s.name,
        GeneratedApiKind::Struct,
        format!("data class {}", s.name),
        s.doc.as_deref(),
    );
    let all_have_default = s.fields.iter().all(|f| crate::targets::hybrid_type_has_default(&f.ty, spec));
    let emit_bin = all_have_default && crate::targets::struct_supports_bin_codec(s, spec);
    for (idx, f) in s.fields.iter().enumerate() {
        let fname = kotlin_ident(&f.name);
        let fty = kotlin_type(&f.ty);
        let comma = if idx + 1 == s.fields.len() { "" } else { "," };
        let fsig = format!("val {fname}: {fty}");
        write_block_doc(out, "    ", f.doc.as_deref());
        if crate::targets::hybrid_type_has_default(&f.ty, spec) {
            let def = kotlin_default_value(&f.ty, None, spec);
            writeln!(out, "    {fsig} = {def}{comma}");
        } else {
            writeln!(out, "    {fsig}{comma}");
        }
        api.push_member(&s.name, &fname, GeneratedApiKind::Field, fsig, f.doc.as_deref());
    }
    writeln!(out, ") {{");
    if emit_bin {
        // Fields are read through `this.`, so a field named like the writer (`w`) never resolves to it.
        writeln!(out, "    fun encodeBin(w: BinWriter) {{");
        writeln!(out, "        val _nvM = w.beginMap({})", s.fields.len());
        for f in &s.fields {
            let fname = kotlin_ident(&f.name);
            let key_lit = escape_kotlin_string(&f.name);
            writeln!(out, "        w.writeMapKey(\"{key_lit}\")");
            emit_kotlin_bin_write(out, "        ", "w", &format!("this.{fname}"), &f.ty, 0);
        }
        writeln!(out, "        w.end(_nvM)");
        writeln!(out, "    }}");
    }
    if spec_has_direct_modules(spec) {
        writeln!(out);
        writeln!(out, "    fun encodeWire(w: WireCodec.Writer) {{");
        for f in &s.fields {
            let fname = kotlin_ident(&f.name);
            emit_kotlin_wire_write(out, "        ", "w", &format!("this.{fname}"), &f.ty, spec, 0);
        }
        writeln!(out, "    }}");
    }
    writeln!(out);
    writeln!(out, "    companion object {{");
    if emit_bin {
        writeln!(out, "        fun decodeBin(r: BinReader): {} {{", s.name);
        // `_f_<field>` never collides with the codec's `_nv*` locals; it uses the unescaped name
        // (`_f_object`, never `` _f_`object` ``).
        for f in &s.fields {
            let def = kotlin_default_value(&f.ty, None, spec);
            writeln!(out, "            var {}: {} = {def}", field_local(&f.name), kotlin_type(&f.ty));
        }
        writeln!(out, "            val _nvM = r.beginMap()");
        writeln!(out, "            repeat(_nvM.count) {{");
        writeln!(out, "                when (r.readMapKey()) {{");
        for f in &s.fields {
            let key_lit = escape_kotlin_string(&f.name);
            writeln!(out, "                    \"{key_lit}\" -> {{");
            emit_kotlin_bin_read(out, "                        ", "r", &field_local(&f.name), &f.ty, 0);
            writeln!(out, "                    }}");
        }
        writeln!(out, "                    else -> r.skipValue()");
        writeln!(out, "                }}");
        writeln!(out, "            }}");
        writeln!(out, "            r.end(_nvM)");
        write!(out, "            return {}(", s.name);
        for (idx, f) in s.fields.iter().enumerate() {
            if idx > 0 {
                write!(out, ", ");
            }
            write!(out, "{} = {}", kotlin_ident(&f.name), field_local(&f.name));
        }
        writeln!(out, ")");
        writeln!(out, "        }}");
    }
    if spec_has_direct_modules(spec) {
        writeln!(out);
        writeln!(out, "        fun decodeWire(r: WireCodec.Reader): {} {{", s.name);
        for f in &s.fields {
            writeln!(out, "            val {}: {}", field_local(&f.name), kotlin_type(&f.ty));
            emit_kotlin_wire_read(out, "            ", "r", &field_local(&f.name), &f.ty, spec, 0);
        }
        write!(out, "            return {}(", s.name);
        for (idx, f) in s.fields.iter().enumerate() {
            if idx > 0 {
                write!(out, ", ");
            }
            write!(out, "{} = {}", kotlin_ident(&f.name), field_local(&f.name));
        }
        writeln!(out, ")");
        writeln!(out, "        }}");
    }
    writeln!(out, "    }}");
    writeln!(out, "}}");
    writeln!(out);
}

pub(super) fn emit_kotlin_module(
    out: &mut CodeWriter,
    api: &mut GeneratedApi,
    m: &HybridModuleSpec,
    spec: &HybridFileSpec,
) {
    emit_kotlin_direct_module(out, api, m, spec);
}

pub(super) fn emit_kotlin_view(out: &mut CodeWriter, v: &HybridViewSpec, spec: &HybridFileSpec) {
    let pascal = to_pascal_case(&v.name);

    writeln!(out, "data class {pascal}Props(");
    for (idx, p) in v.props.iter().enumerate() {
        let pname = kotlin_ident(&p.name);
        let comma = if idx + 1 == v.props.len() { "" } else { "," };
        let def = kotlin_default_value(&p.ty, p.default_value.as_ref(), spec);
        writeln!(out, "    val {pname}: {} = {def}{comma}", kotlin_type(&p.ty));
    }
    writeln!(out, ")");
    writeln!(out);

    for ev in &v.events {
        let ev_pascal = to_pascal_case(&ev.name);
        writeln!(out, "data class {pascal}{ev_pascal}Event(");
        for (idx, param) in ev.params.iter().enumerate() {
            let pname = kotlin_ident(&param.name);
            let comma = if idx + 1 == ev.params.len() { "" } else { "," };
            writeln!(out, "    val {pname}: {}{comma}", kotlin_type(&param.ty));
        }
        writeln!(out, ")");
        writeln!(out);
    }
}

