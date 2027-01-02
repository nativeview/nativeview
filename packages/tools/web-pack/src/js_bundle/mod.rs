//! Pure-Rust `oxc` ESM glue bundler & minifier (zero Node/Bun/terser).
//!
//! Flattens an entry ES module (such as `wasm-bindgen --target web` output) and all static
//! relative `./snippets/...` imports into one self-contained ES module, rewrites WASM URL
//! string literals (`new URL('<stem>_bg.wasm', import.meta.url)`), and runs `oxc_minifier`
//! (`CompressOptions::smallest()`, `MangleOptions::default()`) + `CodegenOptions::minify()` in
//! release builds.

mod graph;
mod helpers;
mod rewrite;
pub mod trap_guard;
mod validate;

pub use self::trap_guard::render_wasm_trap_guard_js;

use std::collections::BTreeMap;
use std::path::Path;

use oxc::allocator::{Allocator, ArenaVec, TakeIn};
use oxc::ast::ast::{
    Argument, CallExpression, ClassType, ExportDefaultDeclarationKind, Expression, FunctionType,
    IdentifierReference, ModuleExportName, NewExpression, Statement, StringLiteral,
};
use oxc::ast::builder::AstBuilder;
use oxc::ast_visit::VisitMut;
use oxc::minifier::{CompressOptions, MangleOptions, Minifier, MinifierOptions};
use oxc::parser::Parser;
use oxc::span::{SPAN, SourceType};
use oxc::str::Ident;
use oxc_codegen::{Codegen, CodegenOptions};

use self::graph::discover_module_graph;
use self::helpers::render_namespace_binding;
use self::rewrite::{FlattenedModule, flatten_module};
use self::validate::{is_import_meta_url, is_url_ctor};

/// Rewrites references to `from_wasm_filename` (e.g. `"app_bg.wasm"`) to `to_wasm_url`
/// (e.g. `"app.a1b2c3d4e5f6.wasm"` or `"/assets/app.a1b2c3d4e5f6.wasm"`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WasmUrlRewrite {
    /// Original unhashed `.wasm` filename emitted by `wasm-bindgen` (e.g. `"app_bg.wasm"`).
    pub from_filename: String,
    /// Replacement URL/filename written into `new URL(..., import.meta.url)`.
    pub to_url: String,
}

/// Options controlling [`bundle_esm_entry`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JsBundleOptions {
    /// Run `oxc_minifier` (`CompressOptions::smallest()` + `MangleOptions::default()`) and
    /// minified codegen. Set `false` for fast readable dev output.
    pub minify: bool,
    /// Optional `.wasm` filename -> hashed URL rewrite inside the bundled JS.
    pub wasm_rewrite: Option<WasmUrlRewrite>,
    /// Optional lazy WASM split chunk map (`chunk_id` -> sibling hashed `.wasm` filename).
    /// When non-empty, injects `document.__nvHost.loadChunk(chunkId)` into the entry bundle.
    pub wasm_split_chunks: BTreeMap<String, String>,
    /// Optional Subresource Integrity map (`chunk_id` -> `sha384-...`) for split chunks.
    pub wasm_split_chunk_sri: BTreeMap<String, String>,
    /// Per-chunk topologically ordered shared chunk dependencies (`chunk_id` -> `[shared_id, ...]`).
    pub wasm_split_chunk_deps: BTreeMap<String, Vec<String>>,
    /// Wrap default / `initSync` exports in a `WebAssembly.RuntimeError` trap-recovery guard
    /// forwarding traps to `globalThis.__nvOnCrash`, `document.__nvHost.onWasmTrap`, and
    /// `[data-nv-crash-fallback]` DOM fallbacks.
    pub wasm_trap_guard: bool,
}

impl Default for JsBundleOptions {
    fn default() -> Self {
        Self {
            minify: true,
            wasm_rewrite: None,
            wasm_split_chunks: BTreeMap::new(),
            wasm_split_chunk_sri: BTreeMap::new(),
            wasm_split_chunk_deps: BTreeMap::new(),
            wasm_trap_guard: false,
        }
    }
}

/// Result of flattening and optionally minifying one ES module entry point.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BundledJs {
    /// Self-contained ES module source code.
    pub code: String,
    /// Number of local dependency modules (snippets) inlined into the entry.
    pub inlined_modules: usize,
    /// Number of WASM URL literals rewritten.
    pub wasm_urls_rewritten: usize,
}

/// Parses `entry_path` and every statically imported relative ES module with `oxc_parser`,
/// flattens them into one self-contained ES module with collision-free alpha-renaming, rewrites
/// any configured WASM URL reference, and optionally minifies with `oxc_minifier`.
/// Writes content-hashed siblings for lazy `link_to!` references under `snippets/`.
pub fn bundle_esm_entry(entry_path: &Path, opts: &JsBundleOptions) -> Result<BundledJs, String> {
    // Standalone flattening (including nv dev) removes the snippets directory
    // afterwards. Leave lazy resources beside the stable entry in this case.
    let mut stats = crate::cache::CacheStats::default();
    let dir = entry_path.parent().unwrap_or_else(|| Path::new("."));
    let mut writer = crate::AssetWriter::new(dir, "", false, false, None, &mut stats);
    crate::pack::bundle_with_assets(entry_path, opts, &mut writer, &mut BTreeMap::new())
}

/// The packer supplies a content-addressed sibling for each linked module.
pub(crate) fn bundle_with_links(
    entry_path: &Path,
    opts: &JsBundleOptions,
    link: &mut dyn FnMut(&str) -> Result<String, String>,
) -> Result<BundledJs, String> {
    let mut graph = discover_module_graph(entry_path)?;
    let total = graph.modules.len();
    if total == 0 {
        return Err(format!("empty module graph for {}", entry_path.display()));
    }

    let wasm_from_filename = opts
        .wasm_rewrite
        .as_ref()
        .map(|rw| rw.from_filename.as_str());
    let mut flattened: Vec<FlattenedModule> = Vec::with_capacity(total);
    for (idx, module) in graph.modules.iter().enumerate() {
        let is_entry = idx + 1 == total;
        let flat = flatten_module(
            idx,
            module,
            is_entry,
            wasm_from_filename,
            &mut flattened,
            &mut graph.reserved_idents,
        )?;
        flattened.push(flat);
    }

    let mut combined = String::new();
    if opts.wasm_trap_guard {
        combined.push_str(render_wasm_trap_guard_js());
    }
    if !opts.wasm_split_chunks.is_empty() {
        combined.push_str(&crate::wasm_split::render_chunk_loader_js_with_deps(
            &opts.wasm_split_chunks,
            &opts.wasm_split_chunk_sri,
            &opts.wasm_split_chunk_deps,
        ));
    }
    for flat in &flattened {
        combined.push_str(&flat.code);
        if !combined.ends_with('\n') {
            combined.push('\n');
        }
        if let Some(ns_decl) = render_namespace_binding(flat) {
            combined.push_str(&ns_decl);
        }
    }

    let (code, wasm_urls_rewritten) = finalize_combined_esm(&combined, opts, link)?;
    Ok(BundledJs {
        code,
        inlined_modules: total.saturating_sub(1),
        wasm_urls_rewritten,
    })
}

fn finalize_combined_esm(
    combined: &str,
    opts: &JsBundleOptions,
    link: &mut dyn FnMut(&str) -> Result<String, String>,
) -> Result<(String, usize), String> {
    let allocator = Allocator::default();
    let parsed = Parser::new(&allocator, combined, SourceType::mjs()).parse();
    if !parsed.diagnostics.is_empty() {
        let details = parsed
            .diagnostics
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("; ");
        return Err(format!(
            "oxc failed to parse flattened ESM output: {details}"
        ));
    }
    let mut program = parsed.program;

    let mut visitor = AssetUrlRewriter {
        allocator: &allocator,
        wasm: opts.wasm_rewrite.as_ref(),
        link,
        rewrites: 0,
        error: None,
    };
    visitor.visit_program(&mut program);
    if let Some(error) = visitor.error {
        return Err(error);
    }
    let rewrites = visitor.rewrites;

    if !opts.wasm_split_chunks.is_empty() {
        wrap_entry_exports(&allocator, &mut program, "__nv_wrap_split_init", "__nv_split_wrap", false);
    }
    if opts.wasm_trap_guard {
        wrap_entry_exports(&allocator, &mut program, "__nv_wrap_wasm_trap", "__nv_trap_wrap", true);
    }

    let code = if opts.minify {
        let min_opts = MinifierOptions {
            mangle: Some(MangleOptions::default()),
            compress: Some(CompressOptions::smallest()),
            ..MinifierOptions::default()
        };
        let min_ret = Minifier::new(min_opts).minify(&allocator, &mut program);
        Codegen::new()
            .with_options(CodegenOptions::minify())
            .with_scoping(min_ret.scoping)
            .build(&program)
            .code
    } else {
        Codegen::new()
            .with_options(CodegenOptions::default())
            .build(&program)
            .code
    };

    Ok((code, rewrites))
}

/// Wraps `export default <expr>` and named `export { ... }` bindings in `wrapper_fn(...)`.
/// When `wrap_all_named` is `false`, only `default` and `initSync` are wrapped; when `true`,
/// every named export is wrapped (classes and non-functions pass through untouched at runtime).
fn wrap_entry_exports<'a>(
    allocator: &'a Allocator,
    program: &mut oxc::ast::ast::Program<'a>,
    wrapper_fn: &str,
    local_prefix: &str,
    wrap_all_named: bool,
) {
    let ast = AstBuilder::new(allocator);
    let mut wrapped_stmts: Vec<(usize, Statement<'a>)> = Vec::new();
    let mut seq = 0usize;
    for (idx, stmt) in program.body.iter_mut().enumerate() {
        match stmt {
            Statement::ExportDefaultDeclaration(decl) => {
                // Keep named `export default function f(){}` / `export default class C{}`
                // declarations at module scope so sibling code and re-exports keep their binding
                // (including function hoisting), and wrap only a reference to the binding; convert
                // anonymous declarations into expressions inline.
                let inner_expr = match decl.declaration.take_in(&allocator) {
                    ExportDefaultDeclarationKind::FunctionDeclaration(mut f) => {
                        if let Some(ref id) = f.id {
                            let name = id.name;
                            wrapped_stmts.push((idx, Statement::FunctionDeclaration(f)));
                            Expression::Identifier(IdentifierReference::boxed(SPAN, name, &ast))
                        } else {
                            f.r#type = FunctionType::FunctionExpression;
                            Expression::FunctionExpression(f)
                        }
                    }
                    ExportDefaultDeclarationKind::ClassDeclaration(mut c) => {
                        if let Some(ref id) = c.id {
                            let name = id.name;
                            wrapped_stmts.push((idx, Statement::ClassDeclaration(c)));
                            Expression::Identifier(IdentifierReference::boxed(SPAN, name, &ast))
                        } else {
                            c.r#type = ClassType::ClassExpression;
                            Expression::ClassExpression(c)
                        }
                    }
                    other => other.into_expression(),
                };
                let callee = Expression::Identifier(IdentifierReference::boxed(
                    SPAN,
                    Ident::from_str_in(wrapper_fn, &ast),
                    &ast,
                ));
                let mut args = ArenaVec::with_capacity_in(1, &allocator);
                args.push(Argument::from(inner_expr));
                let call = Expression::CallExpression(CallExpression::boxed(
                    SPAN, callee, None, args, false, &ast,
                ));
                decl.declaration = ExportDefaultDeclarationKind::from(call);
            }
            Statement::ExportNamedDeclaration(decl) => {
                for spec in &mut decl.specifiers {
                    let exported = spec.exported.name();
                    if !wrap_all_named && exported != "default" && exported != "initSync" {
                        continue;
                    }
                    let local_name = spec.local.name().as_str();
                    let wrapper_name = format!("{local_prefix}_{seq}");
                    seq += 1;
                    let snippet = allocator.alloc_str(&format!(
                        "const {wrapper_name}={wrapper_fn}({local_name});"
                    ));
                    let mut parsed = Parser::new(allocator, snippet, SourceType::mjs()).parse();
                    if let Some(var_stmt) = parsed.program.body.pop() {
                        wrapped_stmts.push((idx, var_stmt));
                        spec.local = ModuleExportName::IdentifierReference(
                            IdentifierReference::new(
                                SPAN,
                                Ident::from_str_in(&wrapper_name, &ast),
                                &ast,
                            ),
                        );
                    }
                }
            }
            _ => {}
        }
    }
    for (offset, (idx, var_stmt)) in wrapped_stmts.into_iter().enumerate() {
        program.body.insert(idx + offset, var_stmt);
    }
}

struct AssetUrlRewriter<'a, 'b> {
    allocator: &'a Allocator,
    wasm: Option<&'b WasmUrlRewrite>,
    link: &'b mut dyn FnMut(&str) -> Result<String, String>,
    rewrites: usize,
    error: Option<String>,
}

impl<'a> AssetUrlRewriter<'a, '_> {
    fn rewrite_literal(&mut self, lit: &mut StringLiteral<'a>) {
        let Some(raw) = lit.value.as_str() else { return };
        let name = raw.strip_prefix("./").unwrap_or(raw);
        if let Some(rw) = self.wasm.filter(|rw| name == rw.from_filename) {
            lit.value = self.allocator.alloc_str(&rw.to_url).into();
            self.rewrites += 1;
        } else if name.starts_with("snippets/") && self.error.is_none() {
            match (self.link)(name) {
                Ok(url) => lit.value = self.allocator.alloc_str(&url).into(),
                Err(error) => {
                    self.error = Some(error);
                    return;
                }
            }
        } else {
            return;
        }
        lit.raw = None;
    }
}

impl<'a> VisitMut<'a> for AssetUrlRewriter<'a, '_> {
    fn visit_new_expression(&mut self, expr: &mut NewExpression<'a>) {
        if is_url_ctor(&expr.callee)
            && expr.arguments.len() == 2
            && is_import_meta_url(&expr.arguments[1])
            && let Argument::StringLiteral(lit) = &mut expr.arguments[0]
        {
            self.rewrite_literal(lit);
            return;
        }
        oxc::ast_visit::walk_mut::walk_new_expression(self, expr);
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::process::Command;

    use super::*;

    #[test]
    fn wrapped_named_default_function_and_class_keep_module_scope_binding() {
        let tmp = tempfile::tempdir().expect("tempdir");

        let fn_entry = tmp.path().join("fn_entry.js");
        fs::write(
            &fn_entry,
            "export const early = f();\nexport default function f() { return 7; }\nexport function other() { return f(); }\nexport { f as alias };\n",
        )
        .expect("write fn_entry");

        let cls_entry = tmp.path().join("cls_entry.js");
        fs::write(
            &cls_entry,
            "export default class Widget { value() { return 9; } }\nexport function make() { return new Widget().value(); }\n",
        )
        .expect("write cls_entry");

        let anon_fn_entry = tmp.path().join("anon_fn.js");
        fs::write(&anon_fn_entry, "export default function() { return 11; }\n")
            .expect("write anon_fn");

        let anon_cls_entry = tmp.path().join("anon_cls.js");
        fs::write(
            &anon_cls_entry,
            "export default class { value() { return 13; } }\n",
        )
        .expect("write anon_cls");

        let mut split_chunks = BTreeMap::new();
        split_chunks.insert("lazy".to_owned(), "lazy.1234.wasm".to_owned());

        let configs = [
            (
                "trap_unminified",
                JsBundleOptions {
                    minify: false,
                    wasm_trap_guard: true,
                    ..JsBundleOptions::default()
                },
            ),
            (
                "trap_minified",
                JsBundleOptions {
                    minify: true,
                    wasm_trap_guard: true,
                    ..JsBundleOptions::default()
                },
            ),
            (
                "split_and_trap_minified",
                JsBundleOptions {
                    minify: true,
                    wasm_trap_guard: true,
                    wasm_split_chunks: split_chunks,
                    ..JsBundleOptions::default()
                },
            ),
        ];

        assert!(
            Command::new("node").arg("--version").output().is_ok(),
            "node must be available to execute bundled ESM"
        );

        for (label, opts) in &configs {
            let run_dir = tmp.path().join(label);
            fs::create_dir_all(&run_dir).expect("mkdir run_dir");
            fs::write(run_dir.join("package.json"), r#"{"type":"module"}"#).expect("package.json");

            for (out_name, src) in [
                ("fn.mjs", &fn_entry),
                ("cls.mjs", &cls_entry),
                ("anon_fn.mjs", &anon_fn_entry),
                ("anon_cls.mjs", &anon_cls_entry),
            ] {
                let bundled = bundle_esm_entry(src, opts).expect("bundle entry");
                fs::write(run_dir.join(out_name), &bundled.code).expect("write bundled");
            }

            let check_default_cls = if opts.wasm_split_chunks.is_empty() {
                "if (new clsMod.default().value() !== 9 || new anonCls.default().value() !== 13) process.exit(4);\n"
            } else {
                ""
            };
            let script = format!(
                "const fnMod = await import('./fn.mjs');\n\
                 const clsMod = await import('./cls.mjs');\n\
                 const anonFn = await import('./anon_fn.mjs');\n\
                 const anonCls = await import('./anon_cls.mjs');\n\
                 if (fnMod.early !== 7 || fnMod.other() !== 7 || fnMod.default() !== 7 || fnMod.alias() !== 7) process.exit(1);\n\
                 if (clsMod.make() !== 9) process.exit(2);\n\
                 if (anonFn.default() !== 11) process.exit(3);\n\
                 {check_default_cls}"
            );
            let out = Command::new("node")
                .current_dir(&run_dir)
                .args(["-e", &script])
                .output()
                .expect("run node");
            assert!(
                out.status.success(),
                "node check failed for {label}:\nstderr: {}\nfn.mjs:\n{}\ncls.mjs:\n{}",
                String::from_utf8_lossy(&out.stderr),
                fs::read_to_string(run_dir.join("fn.mjs")).unwrap_or_default(),
                fs::read_to_string(run_dir.join("cls.mjs")).unwrap_or_default(),
            );
        }
    }
}
