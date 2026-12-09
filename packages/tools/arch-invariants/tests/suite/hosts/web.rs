//! `[INV:web-host-generated-bindings]` (ADR-018): an `impl = "host"` module whose web leaf talks to
//! the browser does it through its generated `export_<snake>_web_host!` binding and a
//! `// @ts-check` host module `web/js/host.js`, never through hand-written `wasm-bindgen`
//! `inline_js` / `module` extern blocks for its spec'd methods.

use std::path::{Path, PathBuf};

/// Modules still on hand-written glue, migrating onto `export_<snake>_web_host!` (BACKLOG). The
/// list only shrinks: a module that no longer has hand-written glue must leave it.
const PENDING_MIGRATION: &[&str] = &[];

/// How a host module's web leaf reaches the browser.
#[derive(Debug, PartialEq, Eq)]
enum WebLeaf {
    /// No `wasm-bindgen` glue at all (pure Rust leaf).
    PureRust,
    /// Hand-written `#[wasm_bindgen(inline_js | module)]` extern blocks, in these files.
    HandWritten(Vec<String>),
    /// The generated binding over a checked host module.
    Generated,
}

fn rs_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = entry.path();
        if p.is_dir() {
            rs_files(&p, out);
        } else if p.extension().is_some_and(|e| e == "rs") {
            out.push(p);
        }
    }
}

/// Classifies the web leaf of module `cap` (`snake`: its spec module name in snake case).
fn classify(module: &Path, snake_names: &[String]) -> Result<WebLeaf, String> {
    let mut files = Vec::new();
    rs_files(&module.join("web/src"), &mut files);
    let mut hand_written = Vec::new();
    let mut closure_glue = Vec::new();
    let mut generated = false;
    for f in &files {
        let src = std::fs::read_to_string(f).map_err(|e| format!("{}: {e}", f.display()))?;
        if src.contains("#[wasm_bindgen(inline_js") || src.contains("#[wasm_bindgen(module") {
            hand_written.push(f.display().to_string());
        }
        if src.contains("wasm_bindgen::closure") {
            closure_glue.push(f.display().to_string());
        }
        generated |= snake_names.iter().any(|s| src.contains(&format!("export_{s}_web_host!(")));
    }
    if !generated && !closure_glue.is_empty() {
        hand_written.extend(closure_glue);
    }
    match (generated, hand_written.is_empty()) {
        (true, true) => {
            let js_dir = module.join("web/js");
            let checked = std::fs::read_dir(&js_dir)
                .into_iter()
                .flatten()
                .flatten()
                .filter(|e| e.file_name() == "host.js")
                .any(|e| std::fs::read_to_string(e.path()).is_ok_and(|s| s.starts_with("// @ts-check")));
            if !checked {
                return Err(format!("{}: generated binding without a `// @ts-check` web/js/host.js", module.display()));
            }
            let dead = dead_browser_deps(module, &files)?;
            if dead.is_empty() {
                Ok(WebLeaf::Generated)
            } else {
                Err(format!(
                    "{}: migrated leaf still depends on {dead:?} that no source uses; the generated binding reaches the browser through nativeview-hybrid-web",
                    module.display()
                ))
            }
        }
        (true, false) => Err(format!(
            "{}: generated binding next to hand-written wasm-bindgen glue in {hand_written:?}",
            module.display()
        )),
        (false, true) => Ok(WebLeaf::PureRust),
        (false, false) => Ok(WebLeaf::HandWritten(hand_written)),
    }
}

/// Browser binding crates in `web/Cargo.toml` that no `web/src` file uses directly (a leaf with its
/// own rendering part, such as a `WebTableSystem`, keeps them legitimately).
fn dead_browser_deps(module: &Path, files: &[PathBuf]) -> Result<Vec<&'static str>, String> {
    let manifest = std::fs::read_to_string(module.join("web/Cargo.toml")).map_err(|e| e.to_string())?;
    let mut sources = String::new();
    for f in files {
        sources.push_str(&std::fs::read_to_string(f).map_err(|e| e.to_string())?);
    }
    Ok([("wasm-bindgen", "wasm_bindgen"), ("web-sys", "web_sys"), ("js-sys", "js_sys")]
        .into_iter()
        .filter(|(dep, path)| {
            manifest.lines().any(|l| l.trim_start().starts_with(&format!("{dep} ")) || l.trim_start().starts_with(&format!("{dep}=")))
                && !sources.contains(&format!("{path}::"))
                && !sources.contains(&format!("use {path}"))
        })
        .map(|(dep, _)| dep)
        .collect())
}

/// Snake-case names of the `impl = "host"` modules a spec declares.
fn host_module_names(spec: &str) -> Vec<String> {
    let Ok(parsed) = nativeview_codegen::parse_hybrid_rust_spec(spec) else { return Vec::new() };
    parsed
        .modules
        .iter()
        .filter(|m| m.implementation == nativeview_codegen::HybridImpl::Host)
        .map(|m| nativeview_codegen::naming::to_snake_case(&m.name))
        .collect()
}

/// [INV:web-host-generated-bindings] every `impl = "host"` web leaf is pure Rust or uses its
/// generated binding over a checked host module; hand-written glue exists only in the shrinking
/// `PENDING_MIGRATION` list.
#[test]
fn host_module_web_leaves_use_generated_bindings() {
    let modules = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../modules");
    let mut violations = Vec::new();
    let mut generated = 0;
    for entry in std::fs::read_dir(&modules).expect("read packages/modules").flatten() {
        let module = entry.path();
        let cap = entry.file_name().to_string_lossy().into_owned();
        let Ok(spec) = std::fs::read_to_string(module.join("src/spec.rs")) else { continue };
        let names = host_module_names(&spec);
        if names.is_empty() || !module.join("web/src").is_dir() {
            continue;
        }
        match classify(&module, &names) {
            Ok(WebLeaf::Generated) => {
                generated += 1;
                if PENDING_MIGRATION.contains(&cap.as_str()) {
                    violations.push(format!("{cap} migrated: remove it from PENDING_MIGRATION"));
                }
            }
            Ok(WebLeaf::HandWritten(files)) if !PENDING_MIGRATION.contains(&cap.as_str()) => {
                violations.push(format!("{cap}: hand-written wasm-bindgen glue in {files:?}; use export_*_web_host!"));
            }
            Ok(WebLeaf::PureRust) if PENDING_MIGRATION.contains(&cap.as_str()) => {
                violations.push(format!("{cap} has no wasm-bindgen glue left: remove it from PENDING_MIGRATION"));
            }
            Ok(_) => {}
            Err(e) => violations.push(e),
        }
    }
    assert!(generated >= 1, "expected at least clipboard on its generated web binding");
    assert!(violations.is_empty(), "web host binding violations:\n{}", violations.join("\n"));
}

/// [INV:web-host-generated-bindings] the classifier tells hand-written glue, generated bindings
/// and their mix apart.
#[test]
fn web_leaf_classifier_detects_hand_written_glue() {
    let dir = std::env::temp_dir().join(format!("nv_web_leaf_classify_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("web/src")).expect("mkdir");
    std::fs::create_dir_all(dir.join("web/js")).expect("mkdir");
    let names = vec!["clipboard".to_owned()];
    let lib = dir.join("web/src/lib.rs");
    std::fs::write(&lib, "#[wasm_bindgen(inline_js = \"export function f() {}\")]\nextern \"C\" { fn f(); }\n").unwrap();
    assert!(matches!(classify(&dir, &names), Ok(WebLeaf::HandWritten(_))));
    std::fs::write(&lib, "use wasm_bindgen::closure::Closure;\n").unwrap();
    assert!(
        matches!(classify(&dir, &names), Ok(WebLeaf::HandWritten(_))),
        "non-generated leaf using wasm_bindgen::closure must be flagged as hand-written glue"
    );
    std::fs::write(&lib, "nativeview_clipboard::export_clipboard_web_host!(nativeview_clipboard::spec, \"/js/host.js\");\n").unwrap();
    assert!(classify(&dir, &names).is_err(), "generated binding needs a checked host module");
    std::fs::write(dir.join("web/js/host.js"), "// @ts-check\nexport const createClipboardHost = () => ({});\n").unwrap();
    std::fs::write(dir.join("web/Cargo.toml"), "[dependencies]\nwasm-bindgen = { workspace = true }\n").unwrap();
    assert!(classify(&dir, &names).is_err(), "a migrated leaf may not keep an unused wasm-bindgen dependency");
    std::fs::write(dir.join("web/Cargo.toml"), "[dependencies]\nnativeview-hybrid-web = { workspace = true }\n").unwrap();
    assert_eq!(classify(&dir, &names), Ok(WebLeaf::Generated));
    std::fs::write(dir.join("web/src/extra.rs"), "#[wasm_bindgen(module = \"/x.js\")]\nextern \"C\" { fn g(); }\n").unwrap();
    assert!(classify(&dir, &names).is_err(), "mixing generated and hand-written glue is rejected");
    let _ = std::fs::remove_dir_all(&dir);
}
