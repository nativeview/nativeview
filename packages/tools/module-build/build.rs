//! Provides the core C runtime `core_include_dir` and `core_source` point at.
//!
//! In a checkout (a clone, a worktree, or a Cargo `git` dependency) it is collected from
//! `packages/core/host-cxx` into `OUT_DIR`, so nothing has to be generated before the first build
//! and the files never lag behind the sources. The crates.io package ships them instead.

use std::error::Error;
use std::path::{Path, PathBuf};
use std::{env, fs};

use nativeview_codegen::build::{CORE_C_RUNTIME_DIRS, core_c_runtime_files};

fn main() -> Result<(), Box<dyn Error>> {
    println!("cargo:rerun-if-changed=build.rs");
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR")?);
    let root = match checkout_of(&manifest_dir) {
        Some(checkout) => {
            let out = PathBuf::from(env::var("OUT_DIR")?).join("core");
            collect(&checkout, &out)?;
            out
        }
        None => manifest_dir,
    };
    println!("cargo:rustc-env=NV_CORE_C_RUNTIME={}", root.display());
    Ok(())
}

/// The checkout this crate is part of. `cargo package` verifies the package below the checkout's
/// `target/`, so a `packages/` directory three levels up is not enough: it has to hold this crate.
fn checkout_of(manifest_dir: &Path) -> Option<PathBuf> {
    let checkout = manifest_dir.ancestors().nth(3)?;
    let here = checkout.join("packages/tools/module-build").canonicalize().ok()?;
    (here == manifest_dir.canonicalize().ok()?).then(|| checkout.to_path_buf())
}

fn collect(checkout: &Path, out: &Path) -> Result<(), Box<dyn Error>> {
    // A file the runtime no longer has must not stay behind.
    for dir in CORE_C_RUNTIME_DIRS {
        if out.join(dir).is_dir() {
            fs::remove_dir_all(out.join(dir))?;
        }
    }
    for file in core_c_runtime_files(checkout)? {
        // Generated headers come from `nativeview-codegen`; a copy in the checkout is not read.
        if !file.relative_path.contains(".generated.") {
            let host_source = checkout
                .join("packages/core/host-cxx")
                .join(&file.relative_path);
            let source = if host_source.is_file() {
                host_source
            } else {
                checkout.join("cxx").join(&file.relative_path)
            };
            println!("cargo:rerun-if-changed={}", source.display());
        }
        let path = out.join(&file.relative_path);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(path, file.content)?;
    }
    Ok(())
}
