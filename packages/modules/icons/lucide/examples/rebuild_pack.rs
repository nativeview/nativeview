//! Deterministically regenerates `assets/pack.nvpack` from the curated Lucide catalog.

use std::path::PathBuf;

use nativeview_icons::IconPack;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let out_path = std::env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets/pack.nvpack"));

    let bytes = nativeview_icons_lucide::build_pack()?;
    let parsed = IconPack::parse(&bytes)?;

    if let Some(parent) = out_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&out_path, &bytes)?;

    println!(
        "wrote {} ({} icons, {} bytes, xxh64={:#018x})",
        out_path.display(),
        parsed.len(),
        bytes.len(),
        parsed.header().pack_hash,
    );
    Ok(())
}
