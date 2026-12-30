//! JS emission for decoded `wasm-bindgen` descriptors — both whole-program (`globalThis.__wbg_*`)
//! and per-chunk dynamic split registration (`__rt.bindWbgChunk(...)`).

use std::collections::{BTreeSet, HashSet};

use crate::jsast::{self, Expr};
use crate::opts::Modules;

use super::{
    Export, Import, ImportKind, ImportModule, MethodKind, OperationKind, Program, StartKind,
    decode_sections, find_export_sym,
};

/// Cross-unit deduplication state for `wasm-bindgen` descriptor emission across Primary, optional
/// Shared, and independent lazy split chunks.
#[derive(Clone, Default)]
pub(crate) struct WbgEmitState {
    pub(crate) seen_shims: HashSet<String>,
    pub(crate) seen_local_mods: HashSet<String>,
    pub(crate) seen_string_enums: HashSet<String>,
    pub(crate) seen_rt_fields: HashSet<String>,
    pub(crate) seen_exports: HashSet<String>,
    pub(crate) seen_structs: HashSet<String>,
}

/// Emitted JS snippet for one output unit's `wasm-bindgen` descriptors plus the set of Rust/JS
/// top-level item identifiers referenced inside that snippet (so ESM chunk emitters import any
/// descriptor/helper symbol owned by Primary or Shared).
#[derive(Default)]
pub(crate) struct WbgChunkSnippet {
    pub(crate) js: String,
    pub(crate) referenced_items: BTreeSet<String>,
}

struct CollectedWbg {
    rt_fields: Vec<(&'static str, Expr)>,
    local_mod_entries: Vec<(String, Expr)>,
    string_enum_entries: Vec<(String, Expr)>,
    prog_exprs: Vec<Expr>,
    referenced_items: BTreeSet<String>,
}

const CORE_RT_FIELDS: [(&str, &str); 5] = [
    ("malloc", "__wbindgen_malloc"),
    ("realloc", "__wbindgen_realloc"),
    ("free", "__wbindgen_free"),
    ("exn_store", "__wbindgen_exn_store"),
    ("destroy_closure", "__wbindgen_destroy_closure"),
];

/// Decodes all collected `__wasm_bindgen_unstable` sections and emits a JS snippet assigning
/// `globalThis.__wbg_programs = [...]` (or an empty string when there are no programs).
pub(crate) fn emit_wbg_programs(
    sections: &[Vec<u8>],
    reachable: &HashSet<String>,
    referenced_shims: &HashSet<String>,
) -> String {
    let mut state = WbgEmitState::default();
    emit_wbg_primary(sections, reachable, referenced_shims, &mut state).js
}

/// Emits Primary's `globalThis.__wbg_{rt,local_modules,string_enums,programs}` assignments and
/// records everything emitted into `state` so downstream Shared/lazy chunks omit duplicates.
pub(crate) fn emit_wbg_primary(
    sections: &[Vec<u8>],
    reachable: &HashSet<String>,
    referenced_shims: &HashSet<String>,
    state: &mut WbgEmitState,
) -> WbgChunkSnippet {
    let collected = collect_wbg_unit(sections, reachable, referenced_shims, state, true);
    let mut stmts = Vec::new();
    if !collected.rt_fields.is_empty() {
        stmts.push(jsast::expr_stmt(jsast::assign(
            jsast::member(jsast::id("globalThis"), "__wbg_rt"),
            jsast::object_of(collected.rt_fields),
        )));
    }
    if !collected.local_mod_entries.is_empty() {
        stmts.push(jsast::expr_stmt(jsast::assign(
            jsast::member(jsast::id("globalThis"), "__wbg_local_modules"),
            jsast::object(collected.local_mod_entries),
        )));
    }
    if !collected.string_enum_entries.is_empty() {
        stmts.push(jsast::expr_stmt(jsast::assign(
            jsast::member(jsast::id("globalThis"), "__wbg_string_enums"),
            jsast::object(collected.string_enum_entries),
        )));
    }
    if !collected.prog_exprs.is_empty() {
        stmts.push(jsast::expr_stmt(jsast::assign(
            jsast::member(jsast::id("globalThis"), "__wbg_programs"),
            jsast::array(collected.prog_exprs),
        )));
    }
    let js = if stmts.is_empty() {
        String::new()
    } else {
        format!("\n{}\n", jsast::program_to_string_styled(&stmts, jsast::Style::Compact))
    };
    WbgChunkSnippet { js, referenced_items: collected.referenced_items }
}

/// Emits a lazy or shared chunk's incremental `__rt.bindWbgChunk(programs, localMods, stringEnums)`
/// call strictly for `wbg` descriptors not already emitted in `state`.
pub(crate) fn emit_wbg_chunk(
    sections: &[Vec<u8>],
    reachable: &HashSet<String>,
    referenced_shims: &HashSet<String>,
    state: &mut WbgEmitState,
) -> WbgChunkSnippet {
    let collected = collect_wbg_unit(sections, reachable, referenced_shims, state, false);
    let mut stmts = Vec::new();
    if !collected.rt_fields.is_empty() {
        // Merge any chunk-only `__wbindgen_*` helper into `globalThis.__wbg_rt` without overwriting
        // helpers Primary already installed.
        let target = Expr::Binary(
            jsast::BinOp::Or,
            Box::new(jsast::member(jsast::id("globalThis"), "__wbg_rt")),
            Box::new(jsast::assign(
                jsast::member(jsast::id("globalThis"), "__wbg_rt"),
                jsast::object(Vec::new()),
            )),
        );
        stmts.push(jsast::expr_stmt(jsast::call(
            jsast::member(jsast::id("Object"), "assign"),
            vec![target, jsast::object_of(collected.rt_fields)],
        )));
    }
    if !collected.prog_exprs.is_empty()
        || !collected.local_mod_entries.is_empty()
        || !collected.string_enum_entries.is_empty()
    {
        let mut args = vec![jsast::array(collected.prog_exprs)];
        let has_enums = !collected.string_enum_entries.is_empty();
        if !collected.local_mod_entries.is_empty() || has_enums {
            args.push(if collected.local_mod_entries.is_empty() {
                jsast::null()
            } else {
                jsast::object(collected.local_mod_entries)
            });
        }
        if has_enums {
            args.push(jsast::object(collected.string_enum_entries));
        }
        stmts.push(jsast::expr_stmt(jsast::rt_call("bindWbgChunk", args)));
    }
    let js = if stmts.is_empty() {
        String::new()
    } else {
        format!("\n{}\n", jsast::program_to_string_styled(&stmts, jsast::Style::Compact))
    };
    WbgChunkSnippet { js, referenced_items: collected.referenced_items }
}

fn collect_wbg_unit(
    sections: &[Vec<u8>],
    reachable: &HashSet<String>,
    referenced_shims: &HashSet<String>,
    state: &mut WbgEmitState,
    emit_all_local_mods_and_enums: bool,
) -> CollectedWbg {
    let mut out = CollectedWbg {
        rt_fields: Vec::new(),
        local_mod_entries: Vec::new(),
        string_enum_entries: Vec::new(),
        prog_exprs: Vec::new(),
        referenced_items: BTreeSet::new(),
    };
    if sections.is_empty() {
        return out;
    }

    for prog in decode_sections(sections) {
        let emitted_prog =
            program_to_js(&prog, state, reachable, referenced_shims, &mut out.referenced_items);
        let need_mods = emit_all_local_mods_and_enums || emitted_prog.is_some();
        if need_mods {
            for lm in &prog.local_modules {
                if state.seen_local_mods.insert(lm.identifier.to_owned()) {
                    out.local_mod_entries
                        .push((lm.identifier.to_owned(), jsast::string(lm.contents)));
                }
            }
            for imp in &prog.imports {
                if let ImportKind::Enum(se) = &imp.kind
                    && state.seen_string_enums.insert(se.name.to_owned())
                {
                    let vals = se.variant_values.iter().map(|v| jsast::string(*v)).collect();
                    out.string_enum_entries.push((se.name.to_owned(), jsast::array(vals)));
                }
            }
        }
        if let Some(expr) = emitted_prog {
            out.prog_exprs.push(expr);
        }
    }

    for (k, sym) in CORE_RT_FIELDS {
        if reachable.contains(sym) && state.seen_rt_fields.insert(k.to_owned()) {
            out.referenced_items.insert(sym.to_owned());
            out.rt_fields.push((k, jsast::id(sym)));
        }
    }

    out
}

/// What the snippets of `prog` see as `import.meta`, if one of them asks: that of the module the
/// program is printed into. A script has none, and the runtime finds a substitute.
fn import_meta(prog: &Program<'_>, modules: Modules) -> Option<Expr> {
    let files = prog.local_modules.iter().map(|module| module.contents);
    let asks = prog.inline_js.iter().copied().chain(files).any(|js| js.contains("import.meta"));
    (asks && modules == Modules::Esm).then(|| jsast::member(jsast::id("import"), "meta"))
}

fn program_to_js(
    prog: &Program<'_>,
    state: &mut WbgEmitState,
    reachable: &HashSet<String>,
    referenced_shims: &HashSet<String>,
    referenced_items: &mut BTreeSet<String>,
) -> Option<Expr> {
    let mut imports = Vec::new();
    for imp in &prog.imports {
        if let Some(e) =
            import_to_js(imp, &mut state.seen_shims, reachable, referenced_shims, referenced_items)
        {
            imports.push(e);
        }
    }
    let mut exports = Vec::new();
    let mut start_sym: Option<&str> = None;
    for exp in &prog.exports {
        if !matches!(exp.start, StartKind::None) && exp.class.is_none() {
            let base_sym = wasm_bindgen_shared::free_function_export_name(exp.function.name);
            if let Some(sym) = find_export_sym(reachable, &base_sym)
                && state.seen_exports.insert(format!("start:{sym}"))
            {
                referenced_items.insert(sym.to_owned());
                start_sym = Some(sym);
            }
        }
        if !matches!(exp.start, StartKind::Private)
            && let Some(e) = export_to_js(exp, &mut state.seen_exports, reachable, referenced_items)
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
        if (new_shim.is_some() || free_sym.is_some())
            && state.seen_structs.insert(st.name.to_owned())
        {
            let mut fields: Vec<(&str, Expr)> = vec![("name", jsast::string(st.name))];
            if let Some(shim) = new_shim {
                fields.push(("new_shim", jsast::string(shim)));
            }
            if let Some(free) = free_sym {
                referenced_items.insert(free.to_owned());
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
    obj_fields.extend(import_meta(prog, crate::opts::get().modules).map(|meta| ("meta", meta)));
    Some(jsast::object_of(obj_fields))
}

fn import_to_js(
    imp: &Import<'_>,
    seen_shims: &mut HashSet<String>,
    reachable: &HashSet<String>,
    referenced_shims: &HashSet<String>,
    referenced_items: &mut BTreeSet<String>,
) -> Option<Expr> {
    let mut fields: Vec<(&str, Expr)> = Vec::new();
    if let Some(m) = &imp.module {
        let mod_expr = match m {
            ImportModule::Named(s) => jsast::object_of(vec![("named", jsast::string(*s))]),
            ImportModule::RawNamed(s) => jsast::object_of(vec![("raw", jsast::string(*s))]),
            ImportModule::Inline(idx) => {
                jsast::object_of(vec![("inline", jsast::num(f64::from(*idx)))])
            }
        };
        fields.push(("module", mod_expr));
    }
    if let Some(ns) = &imp.js_namespace {
        fields.push((
            "ns",
            jsast::array(ns.iter().map(|s| jsast::string(s.as_str())).collect()),
        ));
    }
    let mut attach_desc = |shim: &str, fields: &mut Vec<(&str, Expr)>| {
        let desc_name = format!("__wbindgen_describe_{shim}");
        if reachable.contains(&desc_name) {
            referenced_items.insert(desc_name.clone());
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

fn export_to_js(
    exp: &Export<'_>,
    seen_exports: &mut HashSet<String>,
    reachable: &HashSet<String>,
    referenced_items: &mut BTreeSet<String>,
) -> Option<Expr> {
    let mut fields: Vec<(&str, Expr)> = vec![("name", jsast::string(exp.function.name))];
    let base_sym = if let Some(c) = exp.class {
        fields.push(("class", jsast::string(c)));
        let free_base = wasm_bindgen_shared::free_function(c);
        if let Some(free_sym) = find_export_sym(reachable, &free_base) {
            referenced_items.insert(free_sym.to_owned());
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
    if !seen_exports.insert(fn_sym.to_owned()) {
        return None;
    }
    referenced_items.insert(fn_sym.to_owned());
    fields.push(("fn", jsast::id(fn_sym)));
    let desc_base = format!("__wbindgen_describe_{base_sym}");
    if let Some(desc_sym) = find_export_sym(reachable, &desc_base) {
        referenced_items.insert(desc_sym.to_owned());
        fields.push(("desc", jsast::id(desc_sym)));
    }
    Some(jsast::object_of(fields))
}

#[cfg(test)]
mod tests {
    use super::super::{Function, LocalModule, Operation};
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
                args: Vec::new(),
                asyncness: false,
                jspi: false,
                name,
                generate_typescript: false,
                generate_jsdoc: false,
                variadic: false,
                ret_ty_override: None,
                ret_desc: None,
            },
            js_namespace: None,
            method_kind: MethodKind::Operation(Operation {
                is_static: false,
                kind: OperationKind::Regular,
            }),
            start,
        }
    }

    #[test]
    fn a_module_hands_its_import_meta_to_the_snippets_that_ask() {
        let printed = |inline: &'static str, local: &'static str, modules| {
            let mut prog = empty_program();
            prog.inline_js.push(inline);
            prog.local_modules.push(LocalModule {
                identifier: "k/a.js",
                contents: local,
                linked_module: false,
            });
            import_meta(&prog, modules).map(|meta| jsast::expr_to_string(&meta))
        };
        let asks = "export const url = () => import.meta.url;";
        assert_eq!(printed(asks, "", Modules::Esm).as_deref(), Some("import.meta"));
        assert_eq!(printed("", asks, Modules::Esm).as_deref(), Some("import.meta"));
        assert_eq!(printed("export const one = 1;", "", Modules::Esm), None);
        assert_eq!(printed(asks, asks, Modules::Script), None);
    }

    #[test]
    fn program_to_js_emits_start_for_public_and_private_start_exports() {
        let mut prog = empty_program();
        prog.exports.push(export_fn("boot_app", StartKind::Private));
        let reachable = HashSet::from(["boot_app_0123456789abcdef".to_owned()]);
        let shims = HashSet::new();
        let mut state = WbgEmitState::default();
        let mut refs = BTreeSet::new();

        let expr = program_to_js(&prog, &mut state, &reachable, &shims, &mut refs)
            .expect("emitted program");
        let js = jsast::program_to_string_styled(
            &[jsast::expr_stmt(expr)],
            jsast::Style::Compact,
        );
        assert!(js.contains("start:boot_app_0123456789abcdef"), "js={js}");
        assert!(js.contains("exports:[]"), "private start stays out of exports: {js}");
        assert!(refs.contains("boot_app_0123456789abcdef"));

        let mut pub_prog = empty_program();
        pub_prog.exports.push(export_fn("boot_pub", StartKind::Public));
        let reachable_pub = HashSet::from(["boot_pub".to_owned()]);
        let expr_pub = program_to_js(&pub_prog, &mut state, &reachable_pub, &shims, &mut refs)
            .expect("emitted public");
        let js_pub = jsast::program_to_string_styled(
            &[jsast::expr_stmt(expr_pub)],
            jsast::Style::Compact,
        );
        assert!(js_pub.contains("start:boot_pub"), "js={js_pub}");
        assert!(js_pub.contains("name:\"boot_pub\""), "public start stays exported: {js_pub}");
    }
}
