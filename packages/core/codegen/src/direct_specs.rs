//! Discovery of the Direct-FFI capability specs `nve codegen abi` renders, and the module-leaf
//! layout their host bindings (and module-homed `nve_policy!` constants) land in.
//!
//! Every `packages/modules/<cap>/spec/<stem>.nve.rs` is a spec: no registration list exists
//! (`[INV:direct-ffi-specs-discovered]`). `<cap>` and `<stem>` come from the path; the Swift
//! target directory comes from the module root crate's
//! `packages/modules/<cap>/Cargo.toml`:
//!
//! ```toml
//! [package.metadata.nve]
//! swift_target = "Nve<Pascal>Apple"
//! ```
//!
//! A spec whose module lacks that key fails discovery with a message naming the file, and two
//! specs with one stem fail it too: their C/C++ headers would collide under `nve/<stem>/` on the
//! shared include path.

use std::path::{Path, PathBuf};

use crate::error::CodegenError;
use crate::schema::export::GeneratedFile;
use crate::schema::hybrid::HybridTarget;

/// Parent of every capability module.
pub const MODULES_DIR: &str = "packages/modules";

/// One discovered `.nve.rs` spec and the module it belongs to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DirectSpec {
    /// Repository-relative spec path (`packages/modules/<cap>/spec/<stem>.nve.rs`).
    pub spec_rel: String,
    /// The spec file as found on disk (`<repo root>/<spec_rel>`).
    pub path: PathBuf,
    /// Module directory name (`secure-store`).
    pub cap_dir: String,
    /// Spec file stem (`secure_store`): the C/C++ include directory under `cxx/include/nve/`.
    pub stem: String,
    /// `[package.metadata.nve] swift_target`: the `apple/Sources/<target>` directory.
    pub swift_target: String,
}

/// A module leaf directory generated host sources land in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModuleLeaf {
    CxxInclude,
    AppleSources,
    AppleHybridAbiInclude,
    KotlinSources,
    Jni,
    WebTs,
    DartLib,
}

impl DirectSpec {
    /// `packages/modules/<cap>/<leaf dir>`.
    pub fn leaf_dir(&self, leaf: ModuleLeaf) -> String {
        let root = format!("{MODULES_DIR}/{}", self.cap_dir);
        match leaf {
            ModuleLeaf::CxxInclude => format!("{root}/cxx/include/nve/{}", self.stem),
            ModuleLeaf::AppleSources => format!("{root}/apple/Sources/{}", self.swift_target),
            ModuleLeaf::AppleHybridAbiInclude => {
                format!(
                    "{root}/apple/Sources/{}HybridAbi/include",
                    crate::naming::to_pascal_case(&self.stem)
                )
            }
            ModuleLeaf::KotlinSources => format!("{root}/android/src/main/kotlin/dev/nve/hybrid"),
            ModuleLeaf::Jni => format!("{root}/android/jni"),
            ModuleLeaf::WebTs => format!("{root}/web/ts"),
            ModuleLeaf::DartLib => format!("{root}/dart/lib/src"),
        }
    }
}

fn io(path: &Path, e: impl std::fmt::Display) -> CodegenError {
    CodegenError::Io { path: path.display().to_string(), message: e.to_string() }
}

/// Sorted entries of `dir` (an absent directory has none).
fn sorted_entries(dir: &Path) -> Result<Vec<std::path::PathBuf>, CodegenError> {
    if !dir.is_dir() {
        return Ok(Vec::new());
    }
    let mut out = std::fs::read_dir(dir)
        .map_err(|e| io(dir, e))?
        .map(|entry| entry.map(|e| e.path()).map_err(|e| io(dir, e)))
        .collect::<Result<Vec<_>, _>>()?;
    out.sort();
    Ok(out)
}

/// `[package.metadata.nve] swift_target` of `manifest`.
fn swift_target(manifest: &Path, spec_rel: &str) -> Result<String, CodegenError> {
    let text = std::fs::read_to_string(manifest).map_err(|e| io(manifest, e))?;
    let table: toml::Table = text.parse().map_err(|e| io(manifest, e))?;
    let target = table
        .get("package")
        .and_then(|p| p.get("metadata"))
        .and_then(|m| m.get("nve"))
        .and_then(|n| n.get("swift_target"))
        .and_then(toml::Value::as_str)
        .ok_or_else(|| {
            CodegenError::validation(format!(
                "{spec_rel}: its module manifest {} has no `[package.metadata.nve] swift_target = \"Nve<Pascal>Apple\"`",
                manifest.display()
            ))
        })?;
    let valid = target.chars().next().is_some_and(|c| c.is_ascii_uppercase())
        && target.chars().all(|c| c.is_ascii_alphanumeric());
    if !valid {
        return Err(CodegenError::validation(format!(
            "{}: swift_target `{target}` must be a PascalCase Swift target name",
            manifest.display()
        )));
    }
    Ok(target.to_owned())
}

/// Every `packages/modules/*/spec/*.nve.rs` under `repo_root`, sorted by path.
pub fn discover_direct_specs(repo_root: &Path) -> Result<Vec<DirectSpec>, CodegenError> {
    let mut out = Vec::new();
    for module in sorted_entries(&repo_root.join(MODULES_DIR))? {
        let Some(cap_dir) = module.file_name().and_then(|n| n.to_str()) else { continue };
        for spec in sorted_entries(&module.join("spec"))? {
            let Some(stem) = spec.file_name().and_then(|n| n.to_str()).and_then(|n| n.strip_suffix(".nve.rs")) else {
                continue;
            };
            let spec_rel = format!("{MODULES_DIR}/{cap_dir}/spec/{stem}.nve.rs");
            let swift_target = swift_target(&module.join("Cargo.toml"), &spec_rel)?;
            let (cap_dir, stem) = (cap_dir.to_owned(), stem.to_owned());
            out.push(DirectSpec { spec_rel, path: spec, cap_dir, stem, swift_target });
        }
    }
    unique_stems(out)
}

/// Rejects two specs with one stem (`nve/<stem>/` include directories would collide).
fn unique_stems(specs: Vec<DirectSpec>) -> Result<Vec<DirectSpec>, CodegenError> {
    for (i, spec) in specs.iter().enumerate() {
        if let Some(first) = specs[..i].iter().find(|s| s.stem == spec.stem) {
            return Err(CodegenError::validation(format!(
                "{} and {} share the spec stem `{}`: their headers would collide under `nve/{}/`; rename one",
                first.spec_rel, spec.spec_rel, spec.stem, spec.stem
            )));
        }
    }
    Ok(specs)
}

/// The host languages a Direct-FFI spec's bindings are generated for (Rust is built in-crate).
const HOST_TARGETS: &[HybridTarget] =
    &[HybridTarget::Cpp, HybridTarget::Swift, HybridTarget::Kotlin, HybridTarget::TypeScript, HybridTarget::Dart];

/// Every spec under each of `roots`, the first root winning a `spec_rel` several hold (an
/// out-of-tree workspace overlaying a checkout), sorted by `spec_rel`.
pub fn discover_direct_specs_in(roots: &[&Path]) -> Result<Vec<DirectSpec>, CodegenError> {
    let mut out: Vec<DirectSpec> = Vec::new();
    for root in roots {
        for spec in discover_direct_specs(root)? {
            if !out.iter().any(|s| s.spec_rel == spec.spec_rel) {
                out.push(spec);
            }
        }
    }
    out.sort_by(|a, b| a.spec_rel.cmp(&b.spec_rel));
    unique_stems(out)
}

/// The C/C++, Swift, Kotlin + JNI, TypeScript and Dart bindings of every spec in `specs`, at
/// their module-leaf paths.
pub fn generate_direct_spec_host_files(specs: &[DirectSpec]) -> Result<Vec<GeneratedFile>, CodegenError> {
    let mut out = Vec::with_capacity(specs.len() * 9);
    for spec in specs {
        let in_spec = |e: CodegenError| CodegenError::validation(format!("{}: {e}", spec.spec_rel));
        let parsed = crate::parse_hybrid_rust_spec_file(&spec.path).map_err(in_spec)?;
        for bundle in crate::generate_hybrid_all(&parsed, HOST_TARGETS).map_err(in_spec)? {
            for file in bundle.files {
                let leaf = match bundle.target {
                    HybridTarget::Cpp => ModuleLeaf::CxxInclude,
                    HybridTarget::Swift => ModuleLeaf::AppleSources,
                    HybridTarget::Kotlin if file.relative_path.ends_with(".kt") => ModuleLeaf::KotlinSources,
                    HybridTarget::Kotlin => ModuleLeaf::Jni,
                    HybridTarget::TypeScript => ModuleLeaf::WebTs,
                    HybridTarget::Dart => ModuleLeaf::DartLib,
                    HybridTarget::Rust => continue,
                };
                if bundle.target == HybridTarget::Cpp
                    && file.relative_path.ends_with("HybridWire.generated.h")
                    && !spec.swift_target.is_empty()
                {
                    out.push(GeneratedFile {
                        relative_path: format!(
                            "{}/{}",
                            spec.leaf_dir(ModuleLeaf::AppleHybridAbiInclude),
                            file.relative_path
                        ),
                        content: file.content.clone(),
                    });
                }
                out.push(GeneratedFile {
                    relative_path: format!("{}/{}", spec.leaf_dir(leaf), file.relative_path),
                    content: file.content,
                });
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str, modules: &[(&str, &[&str], &str)]) -> std::path::PathBuf {
        let root = std::env::temp_dir().join(format!("nve_direct_specs_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for (cap, specs, manifest) in modules {
            let dir = root.join(MODULES_DIR).join(cap);
            std::fs::create_dir_all(dir.join("spec")).expect("mkdir");
            std::fs::write(dir.join("Cargo.toml"), manifest).expect("manifest");
            for spec in *specs {
                std::fs::write(dir.join("spec").join(spec), "").expect("spec");
            }
        }
        root
    }

    const META: &str = "[package]\nname = \"x\"\n\n[package.metadata.nve]\nswift_target = \"NveSecureStoreApple\"\n";

    #[test]
    fn discovers_sorted_specs_with_their_swift_target() {
        let root = fixture("ok", &[("secure-store", &["secure_store.nve.rs", "notes.md"], META), ("tv", &[], "[package]\n"), ("alpha", &["a.nve.rs", "b.nve.rs"], &META.replace("SecureStore", "Alpha"))]);
        let specs = discover_direct_specs(&root).expect("discover");
        let rels: Vec<&str> = specs.iter().map(|s| s.spec_rel.as_str()).collect();
        assert_eq!(rels, ["packages/modules/alpha/spec/a.nve.rs", "packages/modules/alpha/spec/b.nve.rs", "packages/modules/secure-store/spec/secure_store.nve.rs"]);
        let s = &specs[2];
        assert_eq!((s.cap_dir.as_str(), s.stem.as_str(), s.swift_target.as_str()), ("secure-store", "secure_store", "NveSecureStoreApple"));
        assert_eq!(s.leaf_dir(ModuleLeaf::CxxInclude), "packages/modules/secure-store/cxx/include/nve/secure_store");
        assert_eq!(s.leaf_dir(ModuleLeaf::AppleSources), "packages/modules/secure-store/apple/Sources/NveSecureStoreApple");
        assert_eq!(s.path, root.join(&s.spec_rel));
        assert!(discover_direct_specs(&root.join("absent")).expect("no modules dir").is_empty());
        let overlay = fixture("overlay", &[("secure-store", &["secure_store.nve.rs"], META), ("beta", &["beta.nve.rs"], &META.replace("SecureStore", "Beta"))]);
        let merged = discover_direct_specs_in(&[&overlay, &root]).expect("merge");
        let rels: Vec<&str> = merged.iter().map(|s| s.spec_rel.as_str()).collect();
        assert_eq!(rels.len(), 4, "{rels:?}");
        let store = merged.iter().find(|s| s.cap_dir == "secure-store").expect("store");
        assert!(store.path.starts_with(&overlay), "the first root wins a shared spec");
        let _ = std::fs::remove_dir_all(&overlay);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_spec_without_valid_metadata_fails_naming_it() {
        let error = |name: &str, manifest: &str| {
            let root = fixture(name, &[("haptics", &["haptics.nve.rs"], manifest)]);
            let err = discover_direct_specs(&root).expect_err(name).to_string();
            let _ = std::fs::remove_dir_all(&root);
            err
        };
        let err = error("missing", "[package]\nname = \"nve-haptics\"\n");
        assert!(err.contains("packages/modules/haptics/spec/haptics.nve.rs") && err.contains("swift_target"), "{err}");
        assert!(error("invalid", &META.replace("NveSecureStoreApple", "nve-haptics")).contains("PascalCase"));
        assert!(!error("broken", "[package").is_empty(), "unparsable manifest");
    }

    #[test]
    fn duplicate_spec_stems_fail_naming_both() {
        let root = fixture("dup", &[("alpha", &["shared.nve.rs"], &META.replace("SecureStore", "Alpha")), ("beta", &["shared.nve.rs"], &META.replace("SecureStore", "Beta"))]);
        let err = discover_direct_specs(&root).expect_err("duplicate stem").to_string();
        assert!(
            err.contains("packages/modules/alpha/spec/shared.nve.rs") && err.contains("packages/modules/beta/spec/shared.nve.rs") && err.contains("nve/shared/"),
            "{err}"
        );
        let other = fixture("dup-overlay", &[("gamma", &["shared.nve.rs"], &META.replace("SecureStore", "Gamma"))]);
        let alone = fixture("dup-alone", &[("alpha", &["shared.nve.rs"], &META.replace("SecureStore", "Alpha"))]);
        let err = discover_direct_specs_in(&[&other, &alone]).expect_err("duplicate stem across roots").to_string();
        assert!(err.contains("share the spec stem `shared`"), "{err}");
        for dir in [root, other, alone] {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}
