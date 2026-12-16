//! Minifies the inline browser scripts at build time using Oxc's JavaScript parser,
//! minifier and code generator. Inline scripts need neither transpilation nor source maps.

use std::env;
use std::fs;
use std::path::Path;

use oxc::allocator::Allocator;
use oxc::minifier::{CompressOptions, MangleOptions, Minifier, MinifierOptions};
use oxc::parser::Parser;
use oxc::span::SourceType;
use oxc_codegen::{Codegen, CodegenOptions};

const SCRIPTS: &[(&str, &str)] = &[
    ("js/replay_page.js", "replay_page.min.js"),
    ("js/replay_island.js", "replay_island.min.js"),
    ("js/snapshot_boot.js", "snapshot_boot.min.js"),
];

fn main() {
    let manifest_dir = env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR");
    let out_dir = env::var("OUT_DIR").expect("OUT_DIR");

    for &(src_rel, out_name) in SCRIPTS {
        println!("cargo:rerun-if-changed={src_rel}");
        let src_path = Path::new(&manifest_dir).join(src_rel);
        let source = fs::read_to_string(&src_path)
            .unwrap_or_else(|e| panic!("failed to read {}: {e}", src_path.display()));
        let minified = minify_script(&src_path, &source);
        assert!(
            !minified.to_ascii_lowercase().contains("</script"),
            "{src_rel} minified output contains raw `</script` breakout sequence"
        );
        let out_path = Path::new(&out_dir).join(out_name);
        fs::write(&out_path, minified)
            .unwrap_or_else(|e| panic!("failed to write {}: {e}", out_path.display()));
    }
}

fn minify_script(path: &Path, source: &str) -> String {
    let allocator = Allocator::default();
    let source_type = SourceType::mjs();
    let parsed = Parser::new(&allocator, source, source_type).parse();
    assert!(
        parsed.diagnostics.is_empty(),
        "oxc parse diagnostics in {}: {:?}",
        path.display(),
        parsed.diagnostics
    );
    let mut program = parsed.program;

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
