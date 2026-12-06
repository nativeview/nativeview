//! Runs `import_rn` over `fixtures/*` into `$OUT_DIR/*.generated.rs` plus an `imported.rs` index.

use std::fmt::Write as _;
use std::path::PathBuf;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let fixtures = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").ok_or("missing CARGO_MANIFEST_DIR")?).join("fixtures");
    let out = PathBuf::from(std::env::var_os("OUT_DIR").ok_or("missing OUT_DIR")?);
    println!("cargo:rerun-if-changed={}", fixtures.display());
    let mut specs: Vec<PathBuf> = std::fs::read_dir(&fixtures)?
        .map(|entry| entry.map(|e| e.path()))
        .collect::<Result<_, _>>()?;
    specs.sort();
    let mut index = String::new();
    for spec in specs {
        let generated = nativeview_codegen::import_rn_file(&spec)
            .map_err(|e| format!("import_rn {}: {e}", spec.display()))?;
        for path in generated.write_to_dir(&out)? {
            let _ = writeln!(index, "include!({:?});", path.display().to_string());
        }
    }
    std::fs::write(out.join("imported.rs"), index)?;
    Ok(())
}
