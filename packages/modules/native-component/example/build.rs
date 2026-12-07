//! Runs `nativeview_codegen::import_rn_file` over `specs/RatingCardNativeComponent.ts` into
//! `$OUT_DIR`, emitting `$OUT_DIR/imported.rs` without committing any generated files.

use std::fmt::Write as _;
use std::path::PathBuf;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let manifest_dir = PathBuf::from(
        std::env::var_os("CARGO_MANIFEST_DIR").ok_or("missing CARGO_MANIFEST_DIR")?,
    );
    let spec = manifest_dir
        .join("specs")
        .join("RatingCardNativeComponent.ts");
    let out_dir = PathBuf::from(std::env::var_os("OUT_DIR").ok_or("missing OUT_DIR")?);

    println!("cargo:rerun-if-changed={}", spec.display());

    let generated = nativeview_codegen::import_rn_file(&spec)
        .map_err(|err| format!("import_rn_file {}: {err}", spec.display()))?;
    let written = generated.write_to_dir(&out_dir)?;

    let mut index = String::new();
    for path in written {
        let _ = writeln!(index, "include!({:?});", path.display().to_string());
    }
    std::fs::write(out_dir.join("imported.rs"), index)?;
    Ok(())
}
