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
pub fn bundle_esm_entry(entry_path: &Path, opts: &JsBundleOptions) -> Result<BundledJs, String> {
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

    let (code, wasm_urls_rewritten) = finalize_combined_esm(&combined, opts)?;
    Ok(BundledJs {
        code,
        inlined_modules: total.saturating_sub(1),
        wasm_urls_rewritten,
    })
}

fn finalize_combined_esm(
    combined: &str,
    opts: &JsBundleOptions,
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

    let mut rewrites = 0usize;
    if let Some(ref rw) = opts.wasm_rewrite {
        let mut visitor = WasmUrlRewriter {
            allocator: &allocator,
            from_filename: &rw.from_filename,
            to_url: &rw.to_url,
            rewrites: 0,
        };
        visitor.visit_program(&mut program);
        rewrites = visitor.rewrites;
    }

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
                let inner_expr = match decl.declaration.take_in(&allocator) {
                    ExportDefaultDeclarationKind::FunctionDeclaration(mut f) => {
                        f.r#type = FunctionType::FunctionExpression;
                        Expression::FunctionExpression(f)
                    }
                    ExportDefaultDeclarationKind::ClassDeclaration(mut c) => {
                        c.r#type = ClassType::ClassExpression;
                        Expression::ClassExpression(c)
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

struct WasmUrlRewriter<'a, 'b> {
    allocator: &'a Allocator,
    from_filename: &'b str,
    to_url: &'b str,
    rewrites: usize,
}

impl<'a> WasmUrlRewriter<'a, '_> {
    fn matches_wasm_literal(&self, raw: &str) -> bool {
        let stripped = raw.strip_prefix("./").unwrap_or(raw);
        stripped == self.from_filename
    }

    fn rewrite_literal(&mut self, lit: &mut StringLiteral<'a>) {
        if let Some(raw) = lit.value.as_str()
            && self.matches_wasm_literal(raw)
        {
            lit.value = self.allocator.alloc_str(self.to_url).into();
            lit.raw = None;
            self.rewrites += 1;
        }
    }
}

impl<'a> VisitMut<'a> for WasmUrlRewriter<'a, '_> {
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
