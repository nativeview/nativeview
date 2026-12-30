//! Hashes the sources of `wasm_split`, so that its persistent cache never serves modules that an
//! older version of the splitter encoded.

use std::error::Error;
use std::path::Path;
use std::{env, fs};

use nativeview_hash::Xxh64Hasher;

const SOURCES: &str = "src/wasm_split";

fn main() -> Result<(), Box<dyn Error>> {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed={SOURCES}");
    let root = env::var_os("CARGO_MANIFEST_DIR").ok_or("missing CARGO_MANIFEST_DIR")?;
    let mut hash = Xxh64Hasher::new(0);
    hash_directory(&Path::new(&root).join(SOURCES), &mut hash)?;
    println!("cargo:rustc-env=NV_WASM_SPLIT_SOURCES={:016x}", hash.digest());
    Ok(())
}

fn hash_directory(dir: &Path, hash: &mut Xxh64Hasher) -> Result<(), Box<dyn Error>> {
    let mut entries = fs::read_dir(dir)?.collect::<Result<Vec<_>, _>>()?;
    entries.sort_by_key(fs::DirEntry::file_name);
    for entry in entries {
        if entry.file_type()?.is_dir() {
            hash_directory(&entry.path(), hash)?;
        } else {
            let source = fs::read(entry.path())?;
            hash.update(entry.file_name().as_encoded_bytes());
            hash.update_u64(source.len() as u64);
            hash.update(&source);
        }
    }
    Ok(())
}
