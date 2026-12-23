//! Decoding of `#[link_section = "__wasm_bindgen_unstable"]` sections at link time.
//!
//! `wasm-bindgen` embeds binary-encoded `Program` descriptors (defined by
//! `wasm_bindgen_shared::shared_api!`) in every crate that uses `#[wasm_bindgen]`. At link time
//! we decode those sections and emit `globalThis.__wbg_programs = [...]` so the JS runtime shim
//! (`runtime/wbg.js`) can bind every `__wbg_*` / `__wbindgen_*` import, `inline_js` snippet, and
//! exported wrapper without WebAssembly or `wasm-bindgen-cli`.

use std::collections::HashSet;

use crate::jsast::{self, Expr};

type LitOrExpr<'a> = &'a str;

trait Decode<'a>: Sized {
    fn decode(data: &mut &'a [u8]) -> Option<Self>;
}

impl<'a> Decode<'a> for bool {
    fn decode(data: &mut &'a [u8]) -> Option<Self> {
        let (&b, rest) = data.split_first()?;
        *data = rest;
        Some(b != 0)
    }
}

impl<'a> Decode<'a> for u32 {
    fn decode(data: &mut &'a [u8]) -> Option<Self> {
        let mut out: u32 = 0;
        let mut shift: u32 = 0;
        loop {
            let (&b, rest) = data.split_first()?;
            *data = rest;
            out |= u32::from(b & 0x7f) << shift;
            if b & 0x80 == 0 {
                return Some(out);
            }
            shift += 7;
            if shift >= 35 {
                return None;
            }
        }
    }
}

impl<'a> Decode<'a> for usize {
    fn decode(data: &mut &'a [u8]) -> Option<Self> {
        u32::decode(data).map(|n| n as usize)
    }
}

impl<'a> Decode<'a> for &'a str {
    fn decode(data: &mut &'a [u8]) -> Option<Self> {
        let len = usize::decode(data)?;
        if data.len() < len {
            return None;
        }
        let (head, rest) = data.split_at(len);
        *data = rest;
        std::str::from_utf8(head).ok()
    }
}

impl<'a> Decode<'a> for String {
    fn decode(data: &mut &'a [u8]) -> Option<Self> {
        <&'a str>::decode(data).map(str::to_owned)
    }
}

impl<'a, T: Decode<'a>> Decode<'a> for Vec<T> {
    fn decode(data: &mut &'a [u8]) -> Option<Self> {
        let len = usize::decode(data)?;
        let mut out = Vec::with_capacity(len.min(4096));
        for _ in 0..len {
            out.push(T::decode(data)?);
        }
        Some(out)
    }
}

impl<'a, T: Decode<'a>> Decode<'a> for Option<T> {
    fn decode(data: &mut &'a [u8]) -> Option<Self> {
        let (&tag, rest) = data.split_first()?;
        *data = rest;
        match tag {
            0 => Some(None),
            1 => Some(Some(T::decode(data)?)),
            _ => None,
        }
    }
}

macro_rules! decode_struct {
    ($name:ident ($($lt:tt)*) $($field:ident: $ty:ty,)*) => {
        #[allow(dead_code)]
        struct $name $($lt)* {
            $($field: $ty,)*
        }

        impl<'a> Decode<'a> for $name $($lt)* {
            fn decode(_data: &mut &'a [u8]) -> Option<Self> {
                Some($name {
                    $($field: Decode::decode(_data)?,)*
                })
            }
        }
    }
}

macro_rules! decode_enum {
    ($name:ident ($($lt:tt)*) $($fields:tt)*) => {
        #[allow(dead_code)]
        enum $name $($lt)* { $($fields)* }

        impl<'a> Decode<'a> for $name $($lt)* {
            fn decode(data: &mut &'a [u8]) -> Option<Self> {
                let (&tag, rest) = data.split_first()?;
                *data = rest;
                decode_enum!(@arms tag data (0u8) () $($fields)*)
            }
        }
    };

    (@arms $tag:ident $data:ident ($cnt:expr) ($($arms:tt)*)) => {
        match $tag {
            $($arms)*
            _ => None,
        }
    };

    (@arms $tag:ident $data:ident ($cnt:expr) ($($arms:tt)*) $variant:ident, $($rest:tt)*) => {
        decode_enum!(
            @arms $tag $data ($cnt + 1)
            ($($arms)* x if x == $cnt => Some(Self::$variant),)
            $($rest)*
        )
    };

    (@arms $tag:ident $data:ident ($cnt:expr) ($($arms:tt)*) $variant:ident($ty:ty), $($rest:tt)*) => {
        decode_enum!(
            @arms $tag $data ($cnt + 1)
            ($($arms)* x if x == $cnt => Some(Self::$variant(Decode::decode($data)?)),)
            $($rest)*
        )
    };
}

macro_rules! decode_api {
    () => ();
    (struct $name:ident<'a> { $($fields:tt)* } $($rest:tt)*) => (
        decode_struct!($name (<'a>) $($fields)*);
        decode_api!($($rest)*);
    );
    (struct $name:ident { $($fields:tt)* } $($rest:tt)*) => (
        decode_struct!($name () $($fields)*);
        decode_api!($($rest)*);
    );
    (enum $name:ident<'a> { $($variants:tt)* } $($rest:tt)*) => (
        decode_enum!($name (<'a>) $($variants)*);
        decode_api!($($rest)*);
    );
    (enum $name:ident { $($variants:tt)* } $($rest:tt)*) => (
        decode_enum!($name () $($variants)*);
        decode_api!($($rest)*);
    );
}

wasm_bindgen_shared::shared_api!(decode_api);

/// Decodes every binary `Program` embedded in `__wasm_bindgen_unstable` sections.
fn decode_sections<'a>(sections: &'a [Vec<u8>]) -> Vec<Program<'a>> {
    let mut programs = Vec::new();
    for raw in sections {
        let mut slice = raw.as_slice();
        while slice.len() >= 4 {
            // Prefix JSON length + bytes (schema version header).
            let prefix_len = u32::from_le_bytes(slice[..4].try_into().expect("4 bytes")) as usize;
            slice = &slice[4..];
            if slice.len() < prefix_len + 4 {
                break;
            }
            slice = &slice[prefix_len..];
            // Payload length + binary-encoded `Program`.
            let payload_len =
                u32::from_le_bytes(slice[..4].try_into().expect("4 bytes")) as usize;
            slice = &slice[4..];
            if slice.len() < payload_len {
                break;
            }
            let mut payload = &slice[..payload_len];
            slice = &slice[payload_len..];
            if let Some(prog) = Program::decode(&mut payload) {
                programs.push(prog);
            }
        }
    }
    programs
}

/// Collects additional link roots required by live `#[wasm_bindgen]` classes and exports
/// (including structs constructed in dependency rlibs whose `#[export_name]` methods had their
/// root linkage demoted).
pub(crate) fn collect_extra_roots(
    sections: &[Vec<u8>],
    table_keys: &HashSet<String>,
    reachable: &HashSet<String>,
    referenced_shims: &HashSet<String>,
) -> Vec<String> {
    if sections.is_empty() {
        return Vec::new();
    }
    let programs = decode_sections(sections);
    let mut live_classes: HashSet<&str> = HashSet::new();
    for prog in &programs {
        for st in &prog.structs {
            let new_base = wasm_bindgen_shared::new_function(st.name);
            let free_base = wasm_bindgen_shared::free_function(st.name);
            if find_export_sym(referenced_shims, &new_base).is_some()
                || find_export_sym(reachable, &free_base).is_some()
            {
                live_classes.insert(st.name);
            }
        }
        for exp in &prog.exports {
            if let Some(c) = exp.class {
                let base = wasm_bindgen_shared::struct_function_export_name(c, exp.function.name);
                if find_export_sym(reachable, &base).is_some() {
                    live_classes.insert(c);
                }
            }
        }
    }
    let mut roots = Vec::new();
    for &c in &live_classes {
        let free_base = wasm_bindgen_shared::free_function(c);
        if let Some(sym) = find_export_sym(table_keys, &free_base) {
            roots.push(sym.to_owned());
        }
    }
    for prog in &programs {
        for exp in &prog.exports {
            let base_sym = if let Some(c) = exp.class {
                if !live_classes.contains(c) {
                    continue;
                }
                wasm_bindgen_shared::struct_function_export_name(c, exp.function.name)
            } else {
                let base = wasm_bindgen_shared::free_function_export_name(exp.function.name);
                if find_export_sym(reachable, &base).is_none() {
                    continue;
                }
                base
            };
            if let Some(sym) = find_export_sym(table_keys, &base_sym) {
                roots.push(sym.to_owned());
            }
            let desc_base = format!("__wbindgen_describe_{base_sym}");
            if let Some(sym) = find_export_sym(table_keys, &desc_base) {
                roots.push(sym.to_owned());
            }
        }
    }
    roots
}

/// Decodes all collected `__wasm_bindgen_unstable` sections and emits a JS snippet assigning
/// `globalThis.__wbg_programs = [...]` (or an empty string when there are no programs).
pub(crate) fn emit_wbg_programs(
    sections: &[Vec<u8>],
    reachable: &HashSet<String>,
    referenced_shims: &HashSet<String>,
) -> String {
    if sections.is_empty() {
        return String::new();
    }
    let mut prog_exprs = Vec::new();
    let mut local_mod_entries: Vec<(String, Expr)> = Vec::new();
    let mut seen_local_mods: HashSet<String> = HashSet::new();
    let mut string_enum_entries: Vec<(String, Expr)> = Vec::new();
    let mut seen_string_enums: HashSet<String> = HashSet::new();
    let mut seen_shims: HashSet<String> = HashSet::new();

    for prog in decode_sections(sections) {
        for lm in &prog.local_modules {
            if seen_local_mods.insert(lm.identifier.to_owned()) {
                local_mod_entries.push((lm.identifier.to_owned(), jsast::string(lm.contents)));
            }
        }
        for imp in &prog.imports {
            if let ImportKind::Enum(se) = &imp.kind
                && seen_string_enums.insert(se.name.to_owned())
            {
                let vals = se.variant_values.iter().map(|v| jsast::string(*v)).collect();
                string_enum_entries.push((se.name.to_owned(), jsast::array(vals)));
            }
        }
        if let Some(expr) = program_to_js(&prog, &mut seen_shims, reachable, referenced_shims) {
            prog_exprs.push(expr);
        }
    }

    let mut stmts = Vec::new();
    let rt_fields: Vec<(&str, Expr)> = [
        ("malloc", "__wbindgen_malloc"),
        ("realloc", "__wbindgen_realloc"),
        ("free", "__wbindgen_free"),
        ("exn_store", "__wbindgen_exn_store"),
        ("destroy_closure", "__wbindgen_destroy_closure"),
    ]
    .into_iter()
    .filter(|(_, sym)| reachable.contains(*sym))
    .map(|(k, sym)| (k, jsast::id(sym)))
    .collect();
    if !rt_fields.is_empty() {
        stmts.push(jsast::expr_stmt(jsast::assign(
            jsast::member(jsast::id("globalThis"), "__wbg_rt"),
            jsast::object_of(rt_fields),
        )));
    }
    if !local_mod_entries.is_empty() {
        stmts.push(jsast::expr_stmt(jsast::assign(
            jsast::member(jsast::id("globalThis"), "__wbg_local_modules"),
            jsast::object(local_mod_entries),
        )));
    }
    if !string_enum_entries.is_empty() {
        stmts.push(jsast::expr_stmt(jsast::assign(
            jsast::member(jsast::id("globalThis"), "__wbg_string_enums"),
            jsast::object(string_enum_entries),
        )));
    }
    if !prog_exprs.is_empty() {
        stmts.push(jsast::expr_stmt(jsast::assign(
            jsast::member(jsast::id("globalThis"), "__wbg_programs"),
            jsast::array(prog_exprs),
        )));
    }
    if stmts.is_empty() {
        return String::new();
    }
    format!("\n{}\n", jsast::program_to_string_styled(&stmts, jsast::Style::Compact))
}

fn program_to_js(
    prog: &Program<'_>,
    seen_shims: &mut HashSet<String>,
    reachable: &HashSet<String>,
    referenced_shims: &HashSet<String>,
) -> Option<Expr> {
    let mut imports = Vec::new();
    for imp in &prog.imports {
        if let Some(e) = import_to_js(imp, seen_shims, reachable, referenced_shims) {
            imports.push(e);
        }
    }
    let mut exports = Vec::new();
    let mut start_sym: Option<&str> = None;
    for exp in &prog.exports {
        if !matches!(exp.start, StartKind::None) && exp.class.is_none() {
            let base_sym = wasm_bindgen_shared::free_function_export_name(exp.function.name);
            if let Some(sym) = find_export_sym(reachable, &base_sym) {
                start_sym = Some(sym);
            }
        }
        if !matches!(exp.start, StartKind::Private)
            && let Some(e) = export_to_js(exp, reachable)
        {
            exports.push(e);
        }
    }
    let mut structs = Vec::new();
    for st in &prog.structs {
        let new_base = wasm_bindgen_shared::new_function(st.name);
        let new_shim = find_export_sym(referenced_shims, &new_base);
        let free_base = wasm_bindgen_shared::free_function(st.name);
        let free_sym = find_export_sym(reachable, &free_base);
        if new_shim.is_some() || free_sym.is_some() {
            let mut fields: Vec<(&str, Expr)> = vec![("name", jsast::string(st.name))];
            if let Some(shim) = new_shim {
                fields.push(("new_shim", jsast::string(shim)));
            }
            if let Some(free) = free_sym {
                fields.push(("free", jsast::id(free)));
            }
            structs.push(jsast::object_of(fields));
        }
    }
    if imports.is_empty() && exports.is_empty() && structs.is_empty() && start_sym.is_none() {
        return None;
    }
    let inline_js = jsast::array(prog.inline_js.iter().map(|s| jsast::string(*s)).collect());
    let mut obj_fields = vec![
        ("inline_js", inline_js),
        ("imports", jsast::array(imports)),
        ("exports", jsast::array(exports)),
    ];
    if !structs.is_empty() {
        obj_fields.push(("structs", jsast::array(structs)));
    }
    if let Some(sym) = start_sym {
        obj_fields.push(("start", jsast::id(sym)));
    }
    Some(jsast::object_of(obj_fields))
}

fn import_to_js(
    imp: &Import<'_>,
    seen_shims: &mut HashSet<String>,
    reachable: &HashSet<String>,
    referenced_shims: &HashSet<String>,
) -> Option<Expr> {
    let mut fields: Vec<(&str, Expr)> = Vec::new();
    if let Some(m) = &imp.module {
        let mod_expr = match m {
            ImportModule::Named(s) => jsast::object_of(vec![("named", jsast::string(*s))]),
            ImportModule::RawNamed(s) => jsast::object_of(vec![("raw", jsast::string(*s))]),
            ImportModule::Inline(idx) => jsast::object_of(vec![("inline", jsast::num(f64::from(*idx)))]),
        };
        fields.push(("module", mod_expr));
    }
    if let Some(ns) = &imp.js_namespace {
        fields.push(("ns", jsast::array(ns.iter().map(|s| jsast::string(s.as_str())).collect())));
    }
    let attach_desc = |shim: &str, fields: &mut Vec<(&str, Expr)>| {
        let desc_name = format!("__wbindgen_describe_{shim}");
        if reachable.contains(&desc_name) {
            fields.push(("desc", jsast::id(desc_name)));
        }
    };
    match &imp.kind {
        ImportKind::Function(f) => {
            if !referenced_shims.contains(f.shim) || !seen_shims.insert(f.shim.to_owned()) {
                return None;
            }
            fields.push(("kind", jsast::string("fn")));
            fields.push(("shim", jsast::string(f.shim)));
            fields.push(("name", jsast::string(f.function.name)));
            attach_desc(f.shim, &mut fields);
            if f.catch {
                fields.push(("catch", jsast::boolean(true)));
            }
            if f.structural {
                fields.push(("structural", jsast::boolean(true)));
            }
            if f.variadic {
                fields.push(("variadic", jsast::boolean(true)));
            }
            if let Some(m) = &f.method {
                fields.push(("class", jsast::string(m.class)));
                match &m.kind {
                    MethodKind::Constructor => {
                        fields.push(("op", jsast::string("constructor")));
                    }
                    MethodKind::Operation(op) => {
                        if op.is_static {
                            fields.push(("is_static", jsast::boolean(true)));
                        }
                        match &op.kind {
                            OperationKind::Regular => fields.push(("op", jsast::string("method"))),
                            OperationKind::RegularThis => {
                                fields.push(("op", jsast::string("method_this")));
                            }
                            OperationKind::Getter(p) => {
                                fields.push(("op", jsast::string("getter")));
                                fields.push(("prop", jsast::string(*p)));
                            }
                            OperationKind::Setter(p) => {
                                fields.push(("op", jsast::string("setter")));
                                fields.push(("prop", jsast::string(*p)));
                            }
                            OperationKind::IndexingGetter => {
                                fields.push(("op", jsast::string("idx_get")));
                            }
                            OperationKind::IndexingSetter => {
                                fields.push(("op", jsast::string("idx_set")));
                            }
                            OperationKind::IndexingDeleter => {
                                fields.push(("op", jsast::string("idx_del")));
                            }
                        }
                    }
                }
            }
            Some(jsast::object_of(fields))
        }
        ImportKind::Static(s) => {
            if !referenced_shims.contains(s.shim) || !seen_shims.insert(s.shim.to_owned()) {
                return None;
            }
            fields.push(("kind", jsast::string("static")));
            fields.push(("shim", jsast::string(s.shim)));
            fields.push(("name", jsast::string(s.name)));
            attach_desc(s.shim, &mut fields);
            Some(jsast::object_of(fields))
        }
        ImportKind::String(s) => {
            if !referenced_shims.contains(s.shim) || !seen_shims.insert(s.shim.to_owned()) {
                return None;
            }
            fields.push(("kind", jsast::string("string")));
            fields.push(("shim", jsast::string(s.shim)));
            fields.push(("value", jsast::string(s.string)));
            Some(jsast::object_of(fields))
        }
        ImportKind::Type(t) => {
            if !referenced_shims.contains(t.instanceof_shim)
                || !seen_shims.insert(t.instanceof_shim.to_owned())
            {
                return None;
            }
            fields.push(("kind", jsast::string("type")));
            fields.push(("shim", jsast::string(t.instanceof_shim)));
            fields.push(("name", jsast::string(t.name)));
            Some(jsast::object_of(fields))
        }
        ImportKind::Enum(_) | ImportKind::DynamicUnion(_) => None,
    }
}

/// Finds an exported JS function whose symbol is either `base` or `<base>_<16hex>`
/// (the per-crate hash suffix `wasm-bindgen` 0.2.130 appends to export names).
fn find_export_sym<'a>(reachable: &'a HashSet<String>, base: &str) -> Option<&'a str> {
    if let Some(exact) = reachable.get(base) {
        return Some(exact.as_str());
    }
    let prefix = format!("{base}_");
    reachable
        .iter()
        .find(|name| {
            name.strip_prefix(&prefix)
                .is_some_and(|rest| rest.len() == 16 && rest.bytes().all(|b| b.is_ascii_hexdigit()))
        })
        .map(String::as_str)
}

fn export_to_js(exp: &Export<'_>, reachable: &HashSet<String>) -> Option<Expr> {
    let mut fields: Vec<(&str, Expr)> = vec![("name", jsast::string(exp.function.name))];
    let base_sym = if let Some(c) = exp.class {
        fields.push(("class", jsast::string(c)));
        let free_base = wasm_bindgen_shared::free_function(c);
        if let Some(free_sym) = find_export_sym(reachable, &free_base) {
            fields.push(("free", jsast::id(free_sym)));
        }
        match &exp.method_kind {
            MethodKind::Constructor => {
                fields.push(("op", jsast::string("constructor")));
            }
            MethodKind::Operation(op) => {
                if op.is_static {
                    fields.push(("is_static", jsast::boolean(true)));
                }
                match &op.kind {
                    OperationKind::Getter(prop) => {
                        fields.push(("op", jsast::string("getter")));
                        fields.push(("prop", jsast::string(*prop)));
                    }
                    OperationKind::Setter(prop) => {
                        fields.push(("op", jsast::string("setter")));
                        fields.push(("prop", jsast::string(*prop)));
                    }
                    _ => {}
                }
            }
        }
        wasm_bindgen_shared::struct_function_export_name(c, exp.function.name)
    } else {
        wasm_bindgen_shared::free_function_export_name(exp.function.name)
    };
    let fn_sym = find_export_sym(reachable, &base_sym)?;
    fields.push(("fn", jsast::id(fn_sym)));
    let desc_base = format!("__wbindgen_describe_{base_sym}");
    if let Some(desc_sym) = find_export_sym(reachable, &desc_base) {
        fields.push(("desc", jsast::id(desc_sym)));
    }
    Some(jsast::object_of(fields))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn empty_program<'a>() -> Program<'a> {
        Program {
            exports: Vec::new(),
            enums: Vec::new(),
            imports: Vec::new(),
            structs: Vec::new(),
            typescript_custom_sections: Vec::new(),
            local_modules: Vec::new(),
            inline_js: Vec::new(),
            unique_crate_identifier: "test",
            module_path: "test",
            package_json: None,
            linked_modules: Vec::new(),
        }
    }

    fn export_fn<'a>(name: &'a str, start: StartKind) -> Export<'a> {
        Export {
            class: None,
            comments: Vec::new(),
            consumed: false,
            function: Function {
                args: Vec::new(), asyncness: false, jspi: false, name,
                generate_typescript: false, generate_jsdoc: false, variadic: false,
                ret_ty_override: None, ret_desc: None,
            },
            js_namespace: None,
            method_kind: MethodKind::Operation(Operation { is_static: false, kind: OperationKind::Regular }),
            start,
        }
    }

    #[test]
    fn program_to_js_emits_start_for_public_and_private_start_exports() {
        let mut prog = empty_program();
        prog.exports.push(export_fn("boot_app", StartKind::Private));
        let reachable = HashSet::from(["boot_app_0123456789abcdef".to_owned()]);
        let shims = HashSet::new();
        let mut seen = HashSet::new();

        let expr = program_to_js(&prog, &mut seen, &reachable, &shims).expect("emitted program");
        let js = jsast::program_to_string_styled(
            &[jsast::expr_stmt(expr)],
            jsast::Style::Compact,
        );
        assert!(js.contains("start:boot_app_0123456789abcdef"), "js={js}");
        assert!(js.contains("exports:[]"), "private start stays out of exports: {js}");

        let mut pub_prog = empty_program();
        pub_prog.exports.push(export_fn("boot_pub", StartKind::Public));
        let reachable_pub = HashSet::from(["boot_pub".to_owned()]);
        let expr_pub =
            program_to_js(&pub_prog, &mut seen, &reachable_pub, &shims).expect("emitted public");
        let js_pub = jsast::program_to_string_styled(
            &[jsast::expr_stmt(expr_pub)],
            jsast::Style::Compact,
        );
        assert!(js_pub.contains("start:boot_pub"), "js={js_pub}");
        assert!(js_pub.contains("name:\"boot_pub\""), "public start stays exported: {js_pub}");
    }
}
