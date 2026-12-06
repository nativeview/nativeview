//! Runs `import_rn` over `fixtures/*` into `$OUT_DIR/*.generated.rs` plus an `imported.rs` index.

use std::fmt::Write as _;
use std::path::PathBuf;

fn main() {
    let fixtures = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("manifest dir")).join("fixtures");
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR"));
    println!("cargo:rerun-if-changed={}", fixtures.display());
    let mut specs: Vec<PathBuf> = std::fs::read_dir(&fixtures)
        .expect("read fixtures")
        .map(|entry| entry.expect("fixture entry").path())
        .collect();
    specs.sort();
    let mut index = String::new();
    for spec in specs {
        let generated = nativeview_codegen::import_rn_file(&spec)
            .unwrap_or_else(|e| panic!("import_rn {}: {e}", spec.display()));
        for path in generated.write_to_dir(&out).expect("write generated files") {
            let _ = writeln!(index, "include!({:?});", path.display().to_string());
        }
    }
    std::fs::write(out.join("imported.rs"), index).expect("write imported.rs");
}
