//! Pure-Rust `oxc` ESM glue bundler & minifier (zero Node/Bun/terser).
//!
//! Flattens an entry ES module (such as `wasm-bindgen --target web` output) and all static
//! relative `./snippets/...` imports into one self-contained ES module, rewrites WASM URL
//! string literals (`new URL('<stem>_bg.wasm', import.meta.url)`), and runs `oxc_minifier`
//! (`CompressOptions::smallest()`, `MangleOptions::default()`) + `CodegenOptions::minify()` in
//! release builds.

mod graph;
mod rewrite;

use std::path::Path;

use oxc::allocator::Allocator;
use oxc::ast::ast::{Argument, Expression, NewExpression, StringLiteral};
use oxc::ast_visit::VisitMut;
use oxc::codegen::{Codegen, CodegenOptions};
use oxc::minifier::{CompressOptions, MangleOptions, Minifier, MinifierOptions};
use oxc::parser::Parser;
use oxc::span::SourceType;

use self::graph::discover_module_graph;
use self::rewrite::{FlattenedModule, flatten_module, render_namespace_binding};

/// Rewrites references to `from_wasm_filename` (e.g. `"app_bg.wasm"`) to `to_wasm_url`
/// (e.g. `"app.a1b2c3d4e5f6.wasm"` or `"/assets/app.a1b2c3d4e5f6.wasm"`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WasmUrlRewrite {
    /// Original unhashed `.wasm` filename emitted by `wasm-bindgen` (e.g. `"app_bg.wasm"`).
    pub from_filename: String,
    /// Replacement URL/filename written into `new URL(..., import.meta.url)` and matching literals.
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
}

impl Default for JsBundleOptions {
    fn default() -> Self {
        Self {
            minify: true,
            wasm_rewrite: None,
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

    let mut flattened: Vec<FlattenedModule> = Vec::with_capacity(total);
    for (idx, module) in graph.modules.iter().enumerate() {
        let is_entry = idx + 1 == total;
        let flat = flatten_module(idx, module, is_entry, &mut flattened, &mut graph.reserved_idents)?;
        flattened.push(flat);
    }

    let mut combined = String::new();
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
        let is_url_ctor = matches!(
            &expr.callee,
            Expression::Identifier(id) if id.name.as_str() == "URL"
        );
        if is_url_ctor
            && expr.arguments.len() == 2
            && is_import_meta_url(&expr.arguments[1])
            && let Argument::StringLiteral(lit) = &mut expr.arguments[0]
        {
            self.rewrite_literal(lit);
            return;
        }
        oxc::ast_visit::walk_mut::walk_new_expression(self, expr);
    }

    fn visit_string_literal(&mut self, lit: &mut StringLiteral<'a>) {
        self.rewrite_literal(lit);
    }
}

fn is_import_meta_url(arg: &Argument<'_>) -> bool {
    let Argument::StaticMemberExpression(member) = arg else {
        return false;
    };
    if member.property.name.as_str() != "url" {
        return false;
    }
    matches!(&member.object, Expression::ImportMeta(_))
}
