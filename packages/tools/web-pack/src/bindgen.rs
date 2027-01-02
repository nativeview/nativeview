//! `wasm-bindgen --target web` glue generation, in process (`bindgen` feature).
//!
//! The one place NativeView turns a compiled `wasm32-unknown-unknown` artifact into the
//! `<name>.js` + `<name>_bg.wasm` pair that [`crate::pack_web_bundle`] packs. The generated glue
//! keeps the default `new URL('<name>_bg.wasm', import.meta.url)` (the library default omits it,
//! unlike the CLI), which the packer rewrites to the hashed asset that a bare `init()` loads.
//! No `wasm-bindgen` executable is needed; the library version is the workspace's `wasm-bindgen`.

use std::path::{Path, PathBuf};

/// Options for [`bindgen_web`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BindgenOptions {
    /// Output stem (`<out_name>.js`, `<out_name>_bg.wasm`); the input file stem when `None`.
    pub out_name: Option<String>,
    /// Also emit `<out_name>.d.ts` / `<out_name>_bg.wasm.d.ts`.
    pub typescript: bool,
    /// Strip the `producers` custom section (release builds).
    pub remove_producers_section: bool,
}

/// Paths of the generated glue pair.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bindings {
    /// The ES module entry (`<out_name>.js`).
    pub entry_js: PathBuf,
    /// The processed WASM binary (`<out_name>_bg.wasm`).
    pub wasm: PathBuf,
}

#[cfg(feature = "bundle")]
impl Bindings {
    /// The [`crate::BundleInput`] packing this pair.
    pub fn bundle_input(&self) -> crate::BundleInput {
        crate::BundleInput::single_wasm_bindgen(self.entry_js.clone(), self.wasm.clone())
    }
}

/// Generates `--target web` glue for `wasm` into `out_dir` (created if missing).
pub fn bindgen_web(wasm: &Path, out_dir: &Path, opts: &BindgenOptions) -> Result<Bindings, String> {
    let out_name = match &opts.out_name {
        Some(name) => name.clone(),
        None => wasm
            .file_stem()
            .and_then(|s| s.to_str())
            .ok_or_else(|| format!("WASM input '{}' has no file stem", wasm.display()))?
            .to_owned(),
    };
    std::fs::create_dir_all(out_dir)
        .map_err(|e| format!("failed to create '{}': {e}", out_dir.display()))?;
    let mut bindgen = wasm_bindgen_cli_support::Bindgen::new();
    bindgen
        .input_path(wasm)
        .out_name(&out_name)
        .typescript(opts.typescript)
        .remove_producers_section(opts.remove_producers_section)
        // Keep link_to! payloads out of startup glue. The packer resolves
        // their import.meta.url references alongside the main WASM URL.
        .split_linked_modules(true)
        .omit_default_module_path(false);
    bindgen
        .web(true)
        .and_then(|b| b.generate(out_dir))
        .map_err(|e| format!("wasm-bindgen failed for '{}': {e:#}", wasm.display()))?;
    let bindings = Bindings {
        entry_js: out_dir.join(format!("{out_name}.js")),
        wasm: out_dir.join(format!("{out_name}_bg.wasm")),
    };
    #[cfg(feature = "bundle")]
    keep_code_refs(wasm, &bindings.wasm)?;
    Ok(bindings)
}

/// Saves the linker's reference marks for the splitter when `bound` has lazy chunks.
#[cfg(feature = "bundle")]
fn keep_code_refs(linked: &Path, bound: &Path) -> Result<(), String> {
    use crate::wasm_split::{attach_code_refs, may_contain_split_exports};
    let read = |path: &Path| std::fs::read(path).map_err(|e| format!("failed to read '{}': {e}", path.display()));
    let module = read(bound)?;
    if !may_contain_split_exports(&module) {
        return Ok(());
    }
    let module = attach_code_refs(&read(linked)?, module).map_err(|e| format!("'{}': {e}", linked.display()))?;
    std::fs::write(bound, module).map_err(|e| format!("failed to write '{}': {e}", bound.display()))
}
