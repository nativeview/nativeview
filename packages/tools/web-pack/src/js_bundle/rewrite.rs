//! Per-module `oxc_semantic` alpha-renaming, local ESM import/export flattening, and
//! namespace object synthesis.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use oxc::allocator::{Allocator, ArenaVec, TakeIn};
use oxc::ast::ast::{
    BindingIdentifier, BindingPattern, ExportDefaultDeclarationKind, ImportDeclarationSpecifier,
    Statement, VariableDeclaration, VariableDeclarationKind, VariableDeclarator,
};
use oxc::ast::builder::AstBuilder;
use oxc::codegen::{Codegen, CodegenOptions};
use oxc::parser::Parser;
use oxc::semantic::SemanticBuilder;
use oxc::span::{SPAN, SourceType};
use oxc::str::Ident;
use oxc::syntax::symbol::SymbolId;

use super::graph::{DiscoveredModule, is_relative_specifier};
use super::helpers::{
    alloc_unique_ident, append_export_clause, collect_declaration_exports, ensure_namespace_ident,
    module_export_name_str, resolve_dep_export, resolve_export_local,
};
use super::validate::validate_snippet_runtime_refs;

/// Flattened output for a single module in topological order.
#[derive(Debug, Clone)]
pub(crate) struct FlattenedModule {
    /// Flattened JavaScript statements emitted for this module.
    pub code: String,
    /// Map from exported name (`"default"` or named export) -> unique top-level JS identifier.
    pub exports: BTreeMap<String, String>,
    /// Export names rendered ambiguous by conflicting `export *` re-exports (omitted per ESM spec).
    pub ambiguous_exports: BTreeSet<String>,
    /// Allocated namespace const identifier (populated on demand if any importer uses `* as ns`).
    pub namespace_ident: Option<String>,
}

/// Flattens one module using already-flattened dependency export tables.
///
/// - Every locally declared root binding in both dependency modules (`__nv_m{idx}_*`) and the
///   entry module (`__nv_e_*`) is alpha-renamed via `oxc_semantic::Scoping` so `wasm-bindgen`
///   exports like `export class Event`/`URL`/`Node` never shadow browser globals or cause TDZ
///   `ReferenceError` inside inlined snippets above them.
/// - Direct `eval()` is rejected because lexical bindings referenced dynamically cannot be
///   safely alpha-renamed.
/// - Relative `import` declarations are stripped and their local `SymbolId`s are rebound directly
///   to the dependency's exported identifier (preserving ESM live-binding semantics).
/// - For dependency modules (`!is_entry`), `export` wrappers are unwrapped, non-relative
///   re-exports are rejected, and relative dynamic `import()` / non-WASM `new URL(..., import.meta.url)`
///   are rejected.
/// - For the entry module (`is_entry`), public export names are preserved via a single deduplicated
///   `export { __nv_e_<name> as <name>, ... };` clause (with `export default` kept intact) and
///   ESM `export *` precedence & conflict rules are enforced.
pub(crate) fn flatten_module(
    mod_idx: usize,
    module: &DiscoveredModule,
    is_entry: bool,
    wasm_from_filename: Option<&str>,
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

    if !is_entry {
        validate_snippet_runtime_refs(&program, &module.path, wasm_from_filename)?;
    }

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
                    let target =
                        resolve_dep_export(&prior[dep_idx], imported, spec, &module.path, "imports")?;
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

    // 2. Alpha-rename every non-local-import root binding in BOTH dependency modules and the entry
    //    module so top-level declarations never collide with other modules or shadow globals.
    let root_scope = scoping.root_scope_id();
    if scoping.scope_flags(root_scope).contains_direct_eval() {
        return Err(format!(
            "cannot safely alpha-rename module {}: direct `eval()` detected",
            module.path.display()
        ));
    }
    let root_bindings: Vec<(String, SymbolId)> = scoping
        .get_bindings(root_scope)
        .iter()
        .map(|(name, &sym_id)| (name.as_str().to_owned(), sym_id))
        .collect();
    let ident_prefix = if is_entry {
        "__nv_e".to_owned()
    } else {
        format!("__nv_m{mod_idx}")
    };
    for (orig_name, sym_id) in root_bindings {
        if local_import_syms.contains(&sym_id) {
            continue;
        }
        let fresh = alloc_unique_ident(&ident_prefix, &orig_name, reserved);
        scoping.set_symbol_name(sym_id, fresh.as_str().into());
    }

    // 3. Collect explicit exports, defer `export *` merging until after all explicit exports are
    //    known (ESM local-export precedence), and rewrite module statements in place.
    let ast = AstBuilder::new(alloc);
    let mut explicit_exports: BTreeMap<String, String> = BTreeMap::new();
    let mut explicit_external_names: BTreeSet<String> = BTreeSet::new();
    let mut star_sources: Vec<usize> = Vec::new();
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
                let inner_decl = decl.unbox().declaration;
                collect_declaration_exports(&inner_decl, &scoping, &mut explicit_exports);
                new_body.push(Statement::from(inner_decl));
            }
            Statement::ExportNamedDeclaration(decl) => {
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
                    explicit_exports.insert(exported.to_owned(), resolved);
                }
            }
            Statement::ExportFromDeclaration(decl) => {
                let spec = decl.source.value.as_str().unwrap_or_default();
                if is_relative_specifier(spec) {
                    let &dep_idx = module.local_deps.get(spec).ok_or_else(|| {
                        format!(
                            "internal error: missing re-export dep '{spec}' for {}",
                            module.path.display()
                        )
                    })?;
                    for sp in &decl.specifiers {
                        let imported = module_export_name_str(&sp.local).ok_or_else(|| {
                            format!("non-UTF-8 re-export local in {}", module.path.display())
                        })?;
                        let exported = module_export_name_str(&sp.exported).ok_or_else(|| {
                            format!("non-UTF-8 re-export name in {}", module.path.display())
                        })?;
                        let target = resolve_dep_export(
                            &prior[dep_idx],
                            imported,
                            spec,
                            &module.path,
                            "re-exports",
                        )?;
                        explicit_exports.insert(exported.to_owned(), target);
                    }
                } else if is_entry {
                    for sp in &decl.specifiers {
                        if let Some(exported) = module_export_name_str(&sp.exported) {
                            explicit_external_names.insert(exported.to_owned());
                        }
                    }
                    new_body.push(Statement::ExportFromDeclaration(decl));
                } else {
                    return Err(format!(
                        "dependency module {} contains unsupported non-relative re-export from '{spec}'; only relative re-exports can be flattened",
                        module.path.display()
                    ));
                }
            }
            Statement::ExportDefaultDeclaration(mut decl) => {
                if is_entry {
                    explicit_external_names.insert("default".to_owned());
                    new_body.push(Statement::ExportDefaultDeclaration(decl));
                } else {
                    let default_ident = alloc_unique_ident(&ident_prefix, "default", reserved);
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
                            explicit_exports.insert("default".to_owned(), target);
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
                            explicit_exports.insert("default".to_owned(), target);
                            Statement::ClassDeclaration(c)
                        }
                        other => {
                            let expr = other.into_expression();
                            explicit_exports.insert("default".to_owned(), default_ident.clone());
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
            Statement::ExportAllDeclaration(decl) => {
                let spec = decl.source.value.as_str().unwrap_or_default();
                if is_relative_specifier(spec) {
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
                        let ns_ident =
                            ensure_namespace_ident(dep_idx, &mut prior[dep_idx], reserved);
                        explicit_exports.insert(ns_name.to_owned(), ns_ident);
                    } else {
                        star_sources.push(dep_idx);
                    }
                } else if is_entry {
                    if let Some(ref exported_ns) = decl.exported
                        && let Some(ns_name) = module_export_name_str(exported_ns)
                    {
                        explicit_external_names.insert(ns_name.to_owned());
                    }
                    new_body.push(Statement::ExportAllDeclaration(decl));
                } else {
                    return Err(format!(
                        "dependency module {} contains unsupported non-relative `export *` from '{spec}'; only relative re-exports can be flattened",
                        module.path.display()
                    ));
                }
            }
            other => new_body.push(other),
        }
    }

    // 4. Merge `export *` sources honoring ESM local-export precedence and omitting ambiguous
    //    bindings when two different modules export the same name pointing to different bindings.
    let mut exports = explicit_exports;
    let mut star_exports: BTreeMap<String, String> = BTreeMap::new();
    let mut ambiguous_exports: BTreeSet<String> = BTreeSet::new();

    for dep_idx in star_sources {
        for amb in &prior[dep_idx].ambiguous_exports {
            if amb == "default"
                || exports.contains_key(amb)
                || explicit_external_names.contains(amb)
            {
                continue;
            }
            star_exports.remove(amb);
            ambiguous_exports.insert(amb.clone());
        }
        for (k, v) in &prior[dep_idx].exports {
            if k == "default"
                || exports.contains_key(k)
                || explicit_external_names.contains(k)
                || ambiguous_exports.contains(k)
            {
                continue;
            }
            match star_exports.get(k) {
                None => {
                    star_exports.insert(k.clone(), v.clone());
                }
                Some(existing) if existing == v => {
                    // Diamond `export *` pointing to the same underlying binding is unambiguous.
                }
                Some(_) => {
                    star_exports.remove(k);
                    ambiguous_exports.insert(k.clone());
                }
            }
        }
    }
    exports.extend(star_exports);

    let mut extra_tail = String::new();
    if is_entry && !exports.is_empty() {
        let pairs: Vec<(String, String)> = exports
            .iter()
            .map(|(exported, local)| (local.clone(), exported.clone()))
            .collect();
        append_export_clause(&mut extra_tail, &pairs);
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
        ambiguous_exports,
        namespace_ident: None,
    })
}
