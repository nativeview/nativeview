//! Copies the probe body named by `NVE_FG_PROBE` (default: one instance of every construct)
//! into `OUT_DIR/probe.rs`, so plain workspace builds need no environment.
fn main() {
    println!("cargo:rerun-if-env-changed=NVE_FG_PROBE");
    let out = std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).join("probe.rs");
    let src = match std::env::var("NVE_FG_PROBE") {
        Ok(path) => {
            println!("cargo:rerun-if-changed={path}");
            std::fs::read_to_string(path).unwrap()
        }
        Err(_) => include_str!("src/default_probe.rs").to_owned(),
    };
    std::fs::write(out, src).unwrap();
}
