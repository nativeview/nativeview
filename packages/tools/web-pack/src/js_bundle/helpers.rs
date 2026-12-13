//! Export collection, local binding resolution, identifier allocation, and namespace object
//! synthesis helpers for `js_bundle::rewrite`.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

use oxc::ast::ast::{ArrayPatternElement, BindingPattern, Declaration, ModuleExportName};
use oxc::semantic::Scoping;
use oxc::syntax::symbol::SymbolId;

use super::rewrite::FlattenedModule;

/// Builds the frozen live-binding namespace object declaration for a dependency module if
/// any importer referenced it via `import * as ns` or `export * as ns`.
pub(crate) fn render_namespace_binding(module: &FlattenedModule) -> Option<String> {
    let ns_ident = module.namespace_ident.as_deref()?;
    let mut entries = Vec::with_capacity(module.exports.len());
    for (export_name, target_ident) in &module.exports {
        if is_simple_js_ident(export_name) {
            entries.push(format!("get {export_name}(){{return {target_ident};}}"));
        } else {
            let quoted = serde_json::to_string(export_name)
                .unwrap_or_else(|_| format!("\"{export_name}\""));
            entries.push(format!("get {quoted}(){{return {target_ident};}}"));
        }
    }
    Some(format!(
        "const {ns_ident} = Object.freeze({{__proto__:null,{}}});\n",
        entries.join(",")
    ))
}

pub(crate) fn resolve_dep_export(
    dep: &FlattenedModule,
    imported: &str,
    spec: &str,
    importer_path: &Path,
    verb: &str,
) -> Result<String, String> {
    if dep.ambiguous_exports.contains(imported) {
        return Err(format!(
            "module {} {verb} ambiguous star-re-exported binding '{imported}' from '{spec}'",
            importer_path.display()
        ));
    }
    dep.exports.get(imported).cloned().ok_or_else(|| {
        format!(
            "module {} {verb} '{imported}' from '{spec}', which does not export it",
            importer_path.display()
        )
    })
}

pub(crate) fn ensure_namespace_ident(
    dep_idx: usize,
    dep: &mut FlattenedModule,
    reserved: &mut HashSet<String>,
) -> String {
    if let Some(ref existing) = dep.namespace_ident {
        return existing.clone();
    }
    let prefix = format!("__nv_m{dep_idx}");
    let ident = alloc_unique_ident(&prefix, "ns", reserved);
    dep.namespace_ident = Some(ident.clone());
    ident
}

pub(crate) fn alloc_unique_ident(
    prefix: &str,
    base: &str,
    reserved: &mut HashSet<String>,
) -> String {
    let sanitized: String = base
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '$' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let candidate = format!("{prefix}_{sanitized}");
    if reserved.insert(candidate.clone()) {
        return candidate;
    }
    let mut suffix = 1usize;
    loop {
        let next = format!("{prefix}_{sanitized}_{suffix}");
        if reserved.insert(next.clone()) {
            return next;
        }
        suffix += 1;
    }
}

pub(crate) fn module_export_name_str<'a>(name: &'a ModuleExportName<'a>) -> Option<&'a str> {
    match name {
        ModuleExportName::IdentifierName(id) => Some(id.name.as_str()),
        ModuleExportName::IdentifierReference(id) => Some(id.name.as_str()),
        ModuleExportName::StringLiteral(lit) => lit.value.as_str(),
    }
}

pub(crate) fn resolve_export_local(
    local: &ModuleExportName<'_>,
    scoping: &Scoping,
    imported_name_map: &HashMap<SymbolId, String>,
) -> Option<String> {
    match local {
        ModuleExportName::IdentifierReference(id) => {
            if let Some(ref_id) = id.reference_id.get()
                && let Some(sym_id) = scoping.get_reference(ref_id).symbol_id()
            {
                if let Some(mapped) = imported_name_map.get(&sym_id) {
                    return Some(mapped.clone());
                }
                return Some(scoping.symbol_name(sym_id).to_owned());
            }
            let root = scoping.root_scope_id();
            let sym_id = scoping.get_binding(root, id.name)?;
            if let Some(mapped) = imported_name_map.get(&sym_id) {
                return Some(mapped.clone());
            }
            Some(scoping.symbol_name(sym_id).to_owned())
        }
        ModuleExportName::IdentifierName(id) => {
            let root = scoping.root_scope_id();
            let sym_id = scoping.get_binding(root, id.name)?;
            if let Some(mapped) = imported_name_map.get(&sym_id) {
                return Some(mapped.clone());
            }
            Some(scoping.symbol_name(sym_id).to_owned())
        }
        ModuleExportName::StringLiteral(_) => None,
    }
}

pub(crate) fn collect_declaration_exports(
    decl: &Declaration<'_>,
    scoping: &Scoping,
    exports: &mut BTreeMap<String, String>,
) {
    match decl {
        Declaration::FunctionDeclaration(f) => {
            if let Some(ref id) = f.id
                && let Some(sym_id) = id.symbol_id.get()
            {
                exports.insert(
                    id.name.as_str().to_owned(),
                    scoping.symbol_name(sym_id).to_owned(),
                );
            }
        }
        Declaration::ClassDeclaration(c) => {
            if let Some(ref id) = c.id
                && let Some(sym_id) = id.symbol_id.get()
            {
                exports.insert(
                    id.name.as_str().to_owned(),
                    scoping.symbol_name(sym_id).to_owned(),
                );
            }
        }
        Declaration::VariableDeclaration(v) => {
            for declarator in &v.declarations {
                collect_pattern_exports(&declarator.id, scoping, exports);
            }
        }
        _ => {}
    }
}

fn collect_pattern_exports(
    pat: &BindingPattern<'_>,
    scoping: &Scoping,
    exports: &mut BTreeMap<String, String>,
) {
    match pat {
        BindingPattern::BindingIdentifier(id) => {
            if let Some(sym_id) = id.symbol_id.get() {
                exports.insert(
                    id.name.as_str().to_owned(),
                    scoping.symbol_name(sym_id).to_owned(),
                );
            }
        }
        BindingPattern::ObjectPattern(obj) => {
            for prop in &obj.properties {
                collect_pattern_exports(&prop.value, scoping, exports);
            }
            if let Some(ref rest) = obj.rest {
                collect_pattern_exports(&rest.argument, scoping, exports);
            }
        }
        BindingPattern::ArrayPattern(arr) => {
            for elem in &arr.elements {
                if !matches!(elem, ArrayPatternElement::Elision(_))
                    && let Some(binding) = elem.as_binding_pattern()
                {
                    collect_pattern_exports(binding, scoping, exports);
                }
            }
            if let Some(ref rest) = arr.rest {
                collect_pattern_exports(&rest.argument, scoping, exports);
            }
        }
        BindingPattern::AssignmentPattern(assign) => {
            collect_pattern_exports(&assign.left, scoping, exports);
        }
    }
}

pub(crate) fn append_export_clause(out: &mut String, pairs: &[(String, String)]) {
    let items: Vec<String> = pairs
        .iter()
        .map(|(local, exported)| {
            if local == exported {
                local.clone()
            } else if is_simple_js_ident(exported) {
                format!("{local} as {exported}")
            } else {
                let quoted = serde_json::to_string(exported)
                    .unwrap_or_else(|_| format!("\"{exported}\""));
                format!("{local} as {quoted}")
            }
        })
        .collect();
    out.push_str(&format!("export {{ {} }};\n", items.join(", ")));
}

fn is_simple_js_ident(s: &str) -> bool {
    let mut chars = s.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !(first.is_ascii_alphabetic() || first == '_' || first == '$') {
        return false;
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$')
}
