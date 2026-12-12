//! Build-time TypeScript -> minified ES browser script compiler for `packages/backends/web/js/*.ts`.
//!
//! Uses pure-Rust `oxc` (parse -> semantic -> TS strip -> compress + mangle -> minified codegen)
//! so inline scripts stay readable TypeScript sources in `js/` while emitting minimal bytes with
//! zero external Node/Bun build dependencies.

use std::env;
use std::fs;
use std::path::Path;

use oxc::allocator::Allocator;
use oxc::codegen::{Codegen, CodegenOptions};
use oxc::minifier::{CompressOptions, MangleOptions, Minifier, MinifierOptions};
use oxc::parser::Parser;
use oxc::semantic::SemanticBuilder;
use oxc::span::SourceType;
use oxc::transformer::{TransformOptions, Transformer};

const SCRIPTS: &[(&str, &str)] = &[
    ("js/replay_page.ts", "replay_page.min.js"),
    ("js/replay_island.ts", "replay_island.min.js"),
    ("js/snapshot_boot.ts", "snapshot_boot.min.js"),
];

fn main() {
    let manifest_dir = env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR");
    let out_dir = env::var("OUT_DIR").expect("OUT_DIR");

    for &(src_rel, out_name) in SCRIPTS {
        println!("cargo:rerun-if-changed={src_rel}");
        let src_path = Path::new(&manifest_dir).join(src_rel);
        let source = fs::read_to_string(&src_path)
            .unwrap_or_else(|e| panic!("failed to read {}: {e}", src_path.display()));
        let minified = compile_and_minify_ts(&src_path, &source);
        assert!(
            !minified.to_ascii_lowercase().contains("</script"),
            "{src_rel} minified output contains raw `</script` breakout sequence"
        );
        let out_path = Path::new(&out_dir).join(out_name);
        fs::write(&out_path, minified)
            .unwrap_or_else(|e| panic!("failed to write {}: {e}", out_path.display()));
    }
}

fn compile_and_minify_ts(path: &Path, source: &str) -> String {
    let allocator = Allocator::default();
    let source_type = SourceType::ts().with_module(true);
    let parsed = Parser::new(&allocator, source, source_type).parse();
    assert!(
        parsed.diagnostics.is_empty(),
        "oxc parse diagnostics in {}: {:?}",
        path.display(),
        parsed.diagnostics
    );
    let mut program = parsed.program;

    let scoping = SemanticBuilder::new().build(&program).semantic.into_scoping();
    let transformed = Transformer::new(&allocator, path, &TransformOptions::default())
        .build_with_scoping(scoping, &mut program);
    assert!(
        transformed.diagnostics.is_empty(),
        "oxc transform diagnostics in {}: {:?}",
        path.display(),
        transformed.diagnostics
    );

    let min_opts = MinifierOptions {
        mangle: Some(MangleOptions::default()),
        compress: Some(CompressOptions::smallest()),
        ..MinifierOptions::default()
    };
    let min_ret = Minifier::new(min_opts).minify(&allocator, &mut program);

    let code = Codegen::new()
        .with_options(CodegenOptions::minify())
        .with_scoping(min_ret.scoping)
        .build(&program)
        .code;

    // Strip `export default` and trailing `;` so callers can invoke `({fn})(args...)` directly.
    let trimmed = code.trim();
    let body = trimmed
        .strip_prefix("export default")
        .unwrap_or_else(|| panic!("expected `export default` in {}: {trimmed}", path.display()))
        .trim()
        .trim_end_matches(';');
    assert!(!body.is_empty(), "empty minified output for {}", path.display());
    body.to_owned()
}
