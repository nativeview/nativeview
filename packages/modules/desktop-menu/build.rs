use std::env;
use std::error::Error;
use std::fs;
use std::path::PathBuf;

fn main() -> Result<(), Box<dyn Error>> {
    let spec_path = PathBuf::from("spec/desktop_menu.nve.rs");
    println!("cargo:rerun-if-changed={}", spec_path.display());

    let spec = nve_codegen::parse_hybrid_rust_spec_file(&spec_path)?;
    let files = nve_codegen::generate_hybrid_rust(&spec)?;
    let [file] = files.as_slice() else {
        return Err(format!("expected 1 generated Rust file, got {}", files.len()).into());
    };

    let out_path = PathBuf::from(env::var("OUT_DIR")?).join("desktop_menu_hybrid.generated.rs");
    fs::write(&out_path, &file.content)?;
    Ok(())
}
