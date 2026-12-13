//! Per-module `oxc_semantic` alpha-renaming, local ESM import/export flattening, and
//! namespace object synthesis.

use std::collections::{BTreeMap, HashMap, HashSet};

use oxc::allocator::{Allocator, ArenaVec, TakeIn};
use oxc::ast::ast::{
    ArrayPatternElement, BindingIdentifier, BindingPattern, Declaration,
    ExportDefaultDeclarationKind, ImportDeclarationSpecifier, ModuleExportName, Statement,
    VariableDeclaration, VariableDeclarationKind, VariableDeclarator,
};
use oxc::ast::builder::AstBuilder;
use oxc::codegen::{Codegen, CodegenOptions};
use oxc::parser::Parser;
use oxc::semantic::SemanticBuilder;
use oxc::span::{SPAN, SourceType};
use oxc::str::Ident;
use oxc::syntax::symbol::SymbolId;

use super::graph::{DiscoveredModule, is_relative_specifier};

/// Flattened output for a single module in topological order.
#[derive(Debug, Clone)]
pub(crate) struct FlattenedModule {
    /// Flattened JavaScript statements emitted for this module.
    pub code: String,
    /// Map from exported name (`"default"` or named export) -> unique top-level JS identifier.
    pub exports: BTreeMap<String, String>,
    /// Allocated namespace const identifier (populated on demand if any importer uses `* as ns`).
    pub namespace_ident: Option<String>,
}

/// Flattens one module using already-flattened dependency export tables.
///
/// - For non-entry dependency modules (`is_entry == false`):
///   - Every locally declared root binding is alpha-renamed to a globally unique `__nv_m{idx}_*`
///     identifier via `oxc_semantic::Scoping`.
///   - Relative `import` declarations are stripped and their local `SymbolId`s are rebound directly
///     to the dependency's exported identifier (preserving ESM live-binding semantics!).
///   - `export` wrappers are unwrapped (`export function/class/const` -> `function/class/const`),
///     `export default` is normalized into a named declaration, and `export { ... }` / `export *`
///     are folded into `FlattenedModule::exports`.
/// - For the entry module (`is_entry == true`):
///   - Entry local declarations keep their names; relative `import`s are stripped and rebound to
///     dependency exports; relative re-exports (`export { ... } from './...'`, `export * from`)
///     are rewritten into local `export { ... };` statements.
pub(crate) fn flatten_module(
    mod_idx: usize,
    module: &DiscoveredModule,
    is_entry: bool,
    prior: &mut [FlattenedModule],
    reserved: &mut HashSet<String>,
) -> Result<FlattenedModule, String> {
    let allocator = Allocator::default();
    let alloc = &allocator;
    let parsed = Parser::new(alloc, &module.source, SourceType::mjs()).parse();
    if !parsed.diagnostics.is_empty() {
        let details = parsed
            .diagnostics
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("; ");
        return Err(format!(
            "oxc parse error in {}: {details}",
            module.path.display()
        ));
    }
    let mut program = parsed.program;
    let semantic_ret = SemanticBuilder::new().build(&program);
    let mut scoping = semantic_ret.semantic.into_scoping();

    // 1. Resolve all relative imports -> rebind imported local symbols directly to target names.
    let mut local_import_syms: HashSet<SymbolId> = HashSet::new();
    let mut imported_name_map: HashMap<SymbolId, String> = HashMap::new();

    for stmt in &program.body {
        let Statement::ImportDeclaration(decl) = stmt else {
            continue;
        };
        let Some(spec) = decl.source.value.as_str() else {
            continue;
        };
        if !is_relative_specifier(spec) {
            continue;
        }
        let &dep_idx = module.local_deps.get(spec).ok_or_else(|| {
            format!(
                "internal error: missing discovered dep '{spec}' for {}",
                module.path.display()
            )
        })?;
        let Some(specifiers) = &decl.specifiers else {
            continue;
        };
        for item in specifiers {
            match item {
                ImportDeclarationSpecifier::ImportSpecifier(s) => {
                    let imported = module_export_name_str(&s.imported).ok_or_else(|| {
                        format!(
                            "non-UTF-8 import specifier in {}",
                            module.path.display()
                        )
                    })?;
                    let target = prior[dep_idx].exports.get(imported).cloned().ok_or_else(|| {
                        format!(
                            "module {} imports '{imported}' from '{spec}', which does not export it",
                            module.path.display()
                        )
                    })?;
                    if let Some(sym_id) = s.local.symbol_id.get() {
                        local_import_syms.insert(sym_id);
                        imported_name_map.insert(sym_id, target.clone());
                        scoping.set_symbol_name(sym_id, target.as_str().into());
                    }
                }
                ImportDeclarationSpecifier::ImportDefaultSpecifier(s) => {
                    let target = prior[dep_idx].exports.get("default").cloned().ok_or_else(|| {
                        format!(
                            "module {} imports default from '{spec}', which has no default export",
                            module.path.display()
                        )
                    })?;
                    if let Some(sym_id) = s.local.symbol_id.get() {
                        local_import_syms.insert(sym_id);
                        imported_name_map.insert(sym_id, target.clone());
                        scoping.set_symbol_name(sym_id, target.as_str().into());
                    }
                }
                ImportDeclarationSpecifier::ImportNamespaceSpecifier(s) => {
                    let ns_ident = ensure_namespace_ident(dep_idx, &mut prior[dep_idx], reserved);
                    if let Some(sym_id) = s.local.symbol_id.get() {
                        local_import_syms.insert(sym_id);
                        imported_name_map.insert(sym_id, ns_ident.clone());
                        scoping.set_symbol_name(sym_id, ns_ident.as_str().into());
                    }
                }
            }
        }
    }

    // 2. For dependency modules, alpha-rename every non-local-import root binding so two
    //    snippets can never collide on top-level `function`/`class`/`const`/`let`/`var` names.
    if !is_entry {
        let root_scope = scoping.root_scope_id();
        let root_bindings: Vec<(String, SymbolId)> = scoping
            .get_bindings(root_scope)
            .iter()
            .map(|(name, &sym_id)| (name.as_str().to_owned(), sym_id))
            .collect();
        for (orig_name, sym_id) in root_bindings {
            if local_import_syms.contains(&sym_id) {
                continue;
            }
            let fresh = alloc_unique_ident(mod_idx, &orig_name, reserved);
            scoping.set_symbol_name(sym_id, fresh.as_str().into());
        }
    }

    // 3. Collect exports and rewrite module statements in place.
    let ast = AstBuilder::new(alloc);
    let mut exports: BTreeMap<String, String> = BTreeMap::new();
    let mut extra_tail = String::new();
    let mut new_body = ArenaVec::with_capacity_in(program.body.len(), &alloc);

    let orig_stmts = program.body.take_in(&alloc);
    for stmt in orig_stmts {
        match stmt {
            Statement::ImportDeclaration(decl)
                if decl
                    .source
                    .value
                    .as_str()
                    .is_some_and(is_relative_specifier) =>
            {
                // Stripped: dependencies were emitted earlier and symbols rebound in `scoping`.
            }
            Statement::ExportDeclaration(decl) => {
                if is_entry {
                    new_body.push(Statement::ExportDeclaration(decl));
                } else {
                    let inner_decl = decl.unbox().declaration;
                    collect_declaration_exports(&inner_decl, &scoping, &mut exports);
                    new_body.push(Statement::from(inner_decl));
                }
            }
            Statement::ExportNamedDeclaration(decl) => {
                if is_entry {
                    new_body.push(Statement::ExportNamedDeclaration(decl));
                } else {
                    for sp in &decl.specifiers {
                        let exported = module_export_name_str(&sp.exported).ok_or_else(|| {
                            format!("non-UTF-8 export name in {}", module.path.display())
                        })?;
                        let resolved = resolve_export_local(&sp.local, &scoping, &imported_name_map)
                            .ok_or_else(|| {
                                format!(
                                    "module {} exports unresolved local '{:?}'",
                                    module.path.display(),
                                    module_export_name_str(&sp.local)
                                )
                            })?;
                        exports.insert(exported.to_owned(), resolved);
                    }
                }
            }
            Statement::ExportFromDeclaration(decl)
                if decl
                    .source
                    .value
                    .as_str()
                    .is_some_and(is_relative_specifier) =>
            {
                let spec = decl.source.value.as_str().unwrap_or_default();
                let &dep_idx = module.local_deps.get(spec).ok_or_else(|| {
                    format!(
                        "internal error: missing re-export dep '{spec}' for {}",
                        module.path.display()
                    )
                })?;
                let mut entry_pairs = Vec::new();
                for sp in &decl.specifiers {
                    let imported = module_export_name_str(&sp.local).ok_or_else(|| {
                        format!("non-UTF-8 re-export local in {}", module.path.display())
                    })?;
                    let exported = module_export_name_str(&sp.exported).ok_or_else(|| {
                        format!("non-UTF-8 re-export name in {}", module.path.display())
                    })?;
                    let target = prior[dep_idx].exports.get(imported).cloned().ok_or_else(|| {
                        format!(
                            "module {} re-exports '{imported}' from '{spec}', which does not export it",
                            module.path.display()
                        )
                    })?;
                    exports.insert(exported.to_owned(), target.clone());
                    entry_pairs.push((target, exported.to_owned()));
                }
                if is_entry && !entry_pairs.is_empty() {
                    append_export_clause(&mut extra_tail, &entry_pairs);
                }
            }
            Statement::ExportDefaultDeclaration(mut decl) => {
                if is_entry {
                    new_body.push(Statement::ExportDefaultDeclaration(decl));
                } else {
                    let default_ident = alloc_unique_ident(mod_idx, "default", reserved);
                    let replacement = match decl.declaration.take_in(&alloc) {
                        ExportDefaultDeclarationKind::FunctionDeclaration(mut f) => {
                            let target = if let Some(ref id) = f.id
                                && let Some(sym_id) = id.symbol_id.get()
                            {
                                scoping.symbol_name(sym_id).to_owned()
                            } else {
                                f.id = Some(BindingIdentifier::new(
                                    SPAN,
                                    Ident::from_str_in(&default_ident, &ast),
                                    &ast,
                                ));
                                default_ident
                            };
                            exports.insert("default".to_owned(), target);
                            Statement::FunctionDeclaration(f)
                        }
                        ExportDefaultDeclarationKind::ClassDeclaration(mut c) => {
                            let target = if let Some(ref id) = c.id
                                && let Some(sym_id) = id.symbol_id.get()
                            {
                                scoping.symbol_name(sym_id).to_owned()
                            } else {
                                c.id = Some(BindingIdentifier::new(
                                    SPAN,
                                    Ident::from_str_in(&default_ident, &ast),
                                    &ast,
                                ));
                                default_ident
                            };
                            exports.insert("default".to_owned(), target);
                            Statement::ClassDeclaration(c)
                        }
                        other => {
                            let expr = other.into_expression();
                            exports.insert("default".to_owned(), default_ident.clone());
                            let id = BindingPattern::BindingIdentifier(BindingIdentifier::boxed(
                                SPAN,
                                Ident::from_str_in(&default_ident, &ast),
                                &ast,
                            ));
                            let declarator =
                                VariableDeclarator::new(SPAN, id, None, Some(expr), false, &ast);
                            let mut decls = ArenaVec::with_capacity_in(1, &alloc);
                            decls.push(declarator);
                            let var_decl = VariableDeclaration::boxed(
                                SPAN,
                                VariableDeclarationKind::Const,
                                decls,
                                false,
                                &ast,
                            );
                            Statement::VariableDeclaration(var_decl)
                        }
                    };
                    new_body.push(replacement);
                }
            }
            Statement::ExportAllDeclaration(decl)
                if decl
                    .source
                    .value
                    .as_str()
                    .is_some_and(is_relative_specifier) =>
            {
                let spec = decl.source.value.as_str().unwrap_or_default();
                let &dep_idx = module.local_deps.get(spec).ok_or_else(|| {
                    format!(
                        "internal error: missing export* dep '{spec}' for {}",
                        module.path.display()
                    )
                })?;
                if let Some(ref exported_ns) = decl.exported {
                    let ns_name = module_export_name_str(exported_ns).ok_or_else(|| {
                        format!("non-UTF-8 namespace export in {}", module.path.display())
                    })?;
                    let ns_ident = ensure_namespace_ident(dep_idx, &mut prior[dep_idx], reserved);
                    exports.insert(ns_name.to_owned(), ns_ident.clone());
                    if is_entry {
                        append_export_clause(&mut extra_tail, &[(ns_ident, ns_name.to_owned())]);
                    }
                } else {
                    let mut entry_pairs = Vec::new();
                    for (k, v) in &prior[dep_idx].exports {
                        if k == "default" {
                            continue;
                        }
                        exports.insert(k.clone(), v.clone());
                        entry_pairs.push((v.clone(), k.clone()));
                    }
                    if is_entry && !entry_pairs.is_empty() {
                        append_export_clause(&mut extra_tail, &entry_pairs);
                    }
                }
            }
            other => new_body.push(other),
        }
    }

    program.body = new_body;
    let mut code = Codegen::new()
        .with_options(CodegenOptions::default())
        .with_scoping(Some(scoping))
        .build(&program)
        .code;
    if !extra_tail.is_empty() {
        code.push_str(&extra_tail);
    }

    Ok(FlattenedModule {
        code,
        exports,
        namespace_ident: None,
    })
}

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

fn ensure_namespace_ident(
    dep_idx: usize,
    dep: &mut FlattenedModule,
    reserved: &mut HashSet<String>,
) -> String {
    if let Some(ref existing) = dep.namespace_ident {
        return existing.clone();
    }
    let ident = alloc_unique_ident(dep_idx, "ns", reserved);
    dep.namespace_ident = Some(ident.clone());
    ident
}

fn alloc_unique_ident(mod_idx: usize, base: &str, reserved: &mut HashSet<String>) -> String {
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
    let candidate = format!("__nv_m{mod_idx}_{sanitized}");
    if reserved.insert(candidate.clone()) {
        return candidate;
    }
    let mut suffix = 1usize;
    loop {
        let next = format!("__nv_m{mod_idx}_{sanitized}_{suffix}");
        if reserved.insert(next.clone()) {
            return next;
        }
        suffix += 1;
    }
}

fn module_export_name_str<'a>(name: &'a ModuleExportName<'a>) -> Option<&'a str> {
    match name {
        ModuleExportName::IdentifierName(id) => Some(id.name.as_str()),
        ModuleExportName::IdentifierReference(id) => Some(id.name.as_str()),
        ModuleExportName::StringLiteral(lit) => lit.value.as_str(),
    }
}

fn resolve_export_local(
    local: &ModuleExportName<'_>,
    scoping: &oxc::semantic::Scoping,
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
            if let Some(sym_id) = scoping.get_binding(root, id.name) {
                return Some(scoping.symbol_name(sym_id).to_owned());
            }
            Some(id.name.as_str().to_owned())
        }
        ModuleExportName::IdentifierName(id) => Some(id.name.as_str().to_owned()),
        ModuleExportName::StringLiteral(lit) => lit.value.as_str().map(str::to_owned),
    }
}

fn collect_declaration_exports(
    decl: &Declaration<'_>,
    scoping: &oxc::semantic::Scoping,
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
    scoping: &oxc::semantic::Scoping,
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

fn append_export_clause(out: &mut String, pairs: &[(String, String)]) {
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
