//! Spec-crate metadata, module-leaf directory layout, and Android Direct-FFI JNI CMake manifest
//! generation.
//!
//! Each `#[nativeview_hybrid_spec]` crate generates its own 5-language SDK bindings from its own
//! `build.rs` via [`crate::build::emit_spec_bindings`]. Aggregate consumers (Android Direct JNI
//! CMake manifest, docs API extraction, `nv_policy!` layouts, tests, and arch invariants) enumerate
//! spec crates from Cargo metadata ([`crate::build::workspace_spec_crates`]), never from directory
//! globs.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use crate::build::parse_spec_crate_metadata;
use crate::error::CodegenError;
use crate::schema::export::GeneratedFile;
use crate::schema::hybrid::{HybridBinding, HybridImpl, HybridTarget};

/// Output path relative to the workspace root for the Android Direct-FFI JNI CMake manifest.
pub const ANDROID_DIRECT_JNI_CMAKE_PATH: &str = "cxx/cmake/NvAndroidDirectJni.generated.cmake";

pub use nativeview_hybrid_spec::source_has_hybrid_spec_attr;

/// One `#[nativeview_hybrid_spec]` crate resolved from Cargo metadata (wherever it lives in the
/// workspace: `packages/modules/*`, `packages/framework/*`, etc.).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpecCrate {
    /// Cargo package name (e.g. `"nativeview-clipboard"`).
    pub package_name: String,
    /// Workspace-relative crate root directory (e.g. `"packages/modules/clipboard"`).
    pub crate_rel: String,
    /// Workspace-relative spec path (e.g. `"packages/modules/clipboard/src/spec.rs"`).
    pub spec_rel: String,
    /// Absolute path to the crate root directory on disk.
    pub crate_dir: PathBuf,
    /// Absolute path to the spec file on disk.
    pub spec_path: PathBuf,
    /// Short capability/crate directory name (`"clipboard"`, `"math"`).
    pub cap_dir: String,
    /// Spec namespace/stem (`"clipboard"`): the C/C++ include directory under `cxx/include/nv/`.
    pub stem: String,
    /// Optional `[package.metadata.nativeview] swift_target`.
    pub swift_target: Option<String>,
    /// Optional `[package.metadata.nativeview] java_package`.
    pub java_package: Option<String>,
    /// `true` when the spec declares at least one `binding = "direct", impl = "host"` module and no
    /// `impl = "rust"` module (so its generated Android JNI bridge links against `libnv_runtime`
    /// alone without requiring an external Rust module library).
    pub android_host_jni: bool,
    /// Include-relative C ABI header (`nv/<stem>/<Pascal>HybridAbi.generated.h`), if emitted.
    pub cxx_abi_header_rel: Option<String>,
    /// Generated Android JNI `.generated.cpp` filenames (`<Pascal>HybridJni.generated.cpp`).
    pub android_jni_sources: Vec<String>,
    /// Generated Android Kotlin `.generated.kt` filenames (`<Pascal>HybridSpec.generated.kt`).
    pub android_kotlin_specs: Vec<String>,
}

/// A module leaf directory generated host sources land in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModuleLeaf {
    /// C/C++ public include tree (`cxx/include/nv/<stem>/...`).
    CxxInclude,
    /// Apple Swift package sources (`apple/Sources/<SwiftTarget>/...`).
    AppleSources,
    /// Generated Android Java ABI/table files (`android/src/main/java/.../generated`).
    JavaGenerated,
    /// Android Kotlin leaf sources (`android/src/main/kotlin/...`).
    KotlinSources,
    /// Android C/C++ JNI glue directory (`android/jni`).
    Jni,
    /// Browser TypeScript leaf directory (`web/ts` or `ts`).
    WebTs,
    /// Browser JavaScript leaf directory (`web/js`).
    WebJs,
    /// Flutter / Dart leaf library directory (`dart/lib/src`).
    DartLib,
}

impl SpecCrate {
    /// `<crate_rel>/<leaf dir>`, unified with [`ModuleLayout::leaf_dir`].
    pub fn leaf_dir(&self, leaf: ModuleLeaf) -> Result<String, CodegenError> {
        self.layout().leaf_dir(leaf)
    }

    /// Converts this spec crate into a generic [`ModuleLayout`].
    #[must_use]
    pub fn layout(&self) -> ModuleLayout {
        ModuleLayout {
            crate_rel: self.crate_rel.clone(),
            cap_dir: self.cap_dir.clone(),
            stem: self.stem.clone(),
            swift_target: self.swift_target.clone(),
            java_package: self.java_package.clone(),
            has_direct_spec: true,
        }
    }
}

/// Leaf layout of any capability crate carrying `[package.metadata.nativeview]`, whether backed by
/// a `#[nativeview_hybrid_spec]` file or a table/policy-only manifest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModuleLayout {
    /// Workspace-relative crate root directory (e.g. `"packages/modules/image"`).
    pub crate_rel: String,
    /// Short module directory name (`"image"`, `"secure-store"`).
    pub cap_dir: String,
    /// C/C++ include stem (`"image"`, `"secure_store"`).
    pub stem: String,
    /// Optional `[package.metadata.nativeview]` `swift_target` / `swift_tables_target`.
    pub swift_target: Option<String>,
    /// Optional `[package.metadata.nativeview]` `java_package` (e.g. `io.github.nativeview.modules.image`).
    pub java_package: Option<String>,
    /// `true` for spec crates (`web/ts`), `false` for table/policy-only modules (`ts`).
    pub has_direct_spec: bool,
}

impl ModuleLayout {
    /// `<crate_rel>/<leaf dir>`, failing clearly if `AppleSources` or `JavaGenerated` is requested
    /// for a module without the required `[package.metadata.nativeview]` metadata.
    pub fn leaf_dir(&self, leaf: ModuleLeaf) -> Result<String, CodegenError> {
        let root = if self.crate_rel.is_empty() {
            format!("packages/modules/{}", self.cap_dir)
        } else {
            self.crate_rel.clone()
        };
        Ok(match leaf {
            ModuleLeaf::CxxInclude => format!("{root}/cxx/include/nv/{}", self.stem),
            ModuleLeaf::AppleSources => {
                let target = self.swift_target.as_deref().ok_or_else(|| {
                    CodegenError::validation(format!(
                        "module `{}` has no `[package.metadata.nativeview] swift_target` for Swift output",
                        self.cap_dir
                    ))
                })?;
                format!("{root}/apple/Sources/{target}")
            }
            ModuleLeaf::JavaGenerated => {
                let pkg = self.java_package.as_deref().ok_or_else(|| {
                    CodegenError::validation(format!(
                        "module `{}` has no `[package.metadata.nativeview] java_package` for Java output",
                        self.cap_dir
                    ))
                })?;
                format!("{root}/android/src/main/java/{}/generated", pkg.replace('.', "/"))
            }
            ModuleLeaf::KotlinSources => {
                format!("{root}/android/src/main/kotlin/io/github/nativeview/hybrid")
            }
            ModuleLeaf::Jni => format!("{root}/android/jni"),
            ModuleLeaf::WebTs => {
                if self.has_direct_spec {
                    format!("{root}/web/ts")
                } else {
                    format!("{root}/ts")
                }
            }
            ModuleLeaf::WebJs => format!("{root}/web/js"),
            ModuleLeaf::DartLib => format!("{root}/dart/lib/src"),
        })
    }
}

/// Loads one [`SpecCrate`] from `crate_dir` inside `workspace_root` by parsing its `Cargo.toml`
/// `[package.metadata.nativeview]` metadata and its declarative spec file.
pub fn load_spec_crate(workspace_root: &Path, crate_dir: &Path) -> Result<SpecCrate, CodegenError> {
    let manifest = crate_dir.join("Cargo.toml");
    let meta = parse_spec_crate_metadata(&manifest)?;
    let spec_path = crate_dir.join(&meta.spec_rel);

    let crate_rel = crate_dir
        .strip_prefix(workspace_root)
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .unwrap_or_else(|_| crate_dir.to_string_lossy().replace('\\', "/"));
    let spec_rel = if crate_rel.is_empty() {
        meta.spec_rel.clone()
    } else {
        format!("{crate_rel}/{}", meta.spec_rel)
    };
    let cap_dir = crate_dir
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(&meta.package_name)
        .to_owned();

    if crate_dir.join("apple").is_dir() && meta.swift_target.is_none() {
        return Err(CodegenError::validation(format!(
            "{spec_rel}: crate has `apple/` leaf but manifest {} lacks `[package.metadata.nativeview] swift_target = \"NativeView<Pascal>Apple\"`",
            manifest.display()
        )));
    }

    let parsed = crate::parse_hybrid_rust_spec_file(&spec_path)
        .map_err(|e| CodegenError::validation(format!("{spec_rel}: {e}")))?;
    let stem = parsed.stem_snake();
    let android_host_jni = parsed
        .modules
        .iter()
        .any(|m| m.binding == HybridBinding::Direct && m.implementation == HybridImpl::Host)
        && !parsed
            .modules
            .iter()
            .any(|m| m.implementation == HybridImpl::Rust);

    let cpp_out = crate::generate_hybrid_target(&parsed, HybridTarget::Cpp)
        .map_err(|e| CodegenError::validation(format!("{spec_rel}: {e}")))?;
    let cxx_abi_header_rel = cpp_out
        .files
        .iter()
        .find(|f| f.relative_path.ends_with("HybridAbi.generated.h"))
        .map(|f| format!("nv/{stem}/{}", f.relative_path));

    let kt_out = crate::generate_hybrid_target(&parsed, HybridTarget::Kotlin)
        .map_err(|e| CodegenError::validation(format!("{spec_rel}: {e}")))?;
    let mut android_jni_sources = Vec::new();
    let mut android_kotlin_specs = Vec::new();
    for f in kt_out.files {
        if f.relative_path.ends_with(".generated.cpp") {
            android_jni_sources.push(f.relative_path);
        } else if f.relative_path.ends_with(".generated.kt") {
            android_kotlin_specs.push(f.relative_path);
        }
    }
    android_jni_sources.sort();
    android_kotlin_specs.sort();

    Ok(SpecCrate {
        package_name: meta.package_name,
        crate_rel,
        spec_rel,
        crate_dir: crate_dir.to_path_buf(),
        spec_path,
        cap_dir,
        stem,
        swift_target: meta.swift_target,
        java_package: meta.java_package,
        android_host_jni,
        cxx_abi_header_rel,
        android_jni_sources,
        android_kotlin_specs,
    })
}

/// Rejects any two spec crates sharing a C/C++ include stem (`nv/<stem>/` would collide).
pub fn validate_unique_spec_stems(specs: &[SpecCrate]) -> Result<(), CodegenError> {
    for (i, spec) in specs.iter().enumerate() {
        if let Some(first) = specs[..i].iter().find(|s| s.stem == spec.stem) {
            return Err(CodegenError::validation(format!(
                "{} and {} share the spec stem `{}`: their headers would collide under `nv/{}/`; rename one",
                first.spec_rel, spec.spec_rel, spec.stem, spec.stem
            )));
        }
    }
    Ok(())
}

/// Builds [`ModuleLayout`]s for every workspace crate carrying `[package.metadata.nativeview]`
/// from explicit Cargo manifest paths (enumerated via Cargo metadata, never directory globs),
/// merged with pre-loaded [`SpecCrate`]s.
pub fn module_layouts_from_manifests(
    workspace_root: &Path,
    manifest_paths: &[PathBuf],
    specs: &[SpecCrate],
) -> Result<Vec<ModuleLayout>, CodegenError> {
    let mut by_cap: BTreeMap<String, ModuleLayout> = BTreeMap::new();
    for spec in specs {
        by_cap.insert(spec.cap_dir.clone(), spec.layout());
    }
    for manifest in manifest_paths {
        let Some(crate_dir) = manifest.parent() else {
            continue;
        };
        let Some(cap_dir) = crate_dir.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if by_cap.contains_key(cap_dir) {
            continue;
        }
        let text =
            std::fs::read_to_string(manifest).map_err(|e| CodegenError::io_path(manifest, e))?;
        let parsed: toml::Table = text.parse().map_err(|e| CodegenError::io_path(manifest, e))?;
        let Some(nv) = parsed
            .get("package")
            .and_then(|p| p.get("metadata"))
            .and_then(|m| m.get("nativeview"))
            .and_then(toml::Value::as_table)
        else {
            continue;
        };
        let crate_rel = crate_dir
            .strip_prefix(workspace_root)
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .unwrap_or_else(|_| crate_dir.to_string_lossy().replace('\\', "/"));
        let swift_raw = nv
            .get("swift_target")
            .or_else(|| nv.get("swift_tables_target"))
            .and_then(toml::Value::as_str);
        let swift_target = match swift_raw {
            Some(t) => Some(validate_swift_target(t, manifest)?),
            None => None,
        };
        let java_package = parse_optional_java_package(Some(nv), manifest)?;
        by_cap.insert(
            cap_dir.to_owned(),
            ModuleLayout {
                crate_rel,
                cap_dir: cap_dir.to_owned(),
                stem: cap_dir.replace('-', "_"),
                swift_target,
                java_package,
                has_direct_spec: false,
            },
        );
    }
    Ok(by_cap.into_values().collect())
}

/// Generates `cxx/cmake/NvAndroidDirectJni.generated.cmake` from Cargo-metadata-enumerated
/// `impl = "host"` Direct-FFI [`SpecCrate`]s so Android JNI builds stay automatically in sync
/// with workspace spec crates without directory globs or hand-maintained module lists.
///
/// `impl = "rust"` specs (such as `http` and `storage`) export symbols from their own Rust module
/// library and are excluded from the shared host JNI runtime.
pub fn generate_android_direct_jni_cmake(specs: &[SpecCrate]) -> Result<GeneratedFile, CodegenError> {
    let mut jni_sources: BTreeSet<String> = BTreeSet::new();
    let mut include_dirs: BTreeSet<String> = BTreeSet::new();
    let mut kotlin_specs: BTreeSet<String> = BTreeSet::new();

    for spec in specs.iter().filter(|s| s.android_host_jni) {
        let jni_dir = spec.leaf_dir(ModuleLeaf::Jni)?;
        for file in &spec.android_jni_sources {
            jni_sources.insert(format!("{jni_dir}/{file}"));
        }
        let kt_dir = spec.leaf_dir(ModuleLeaf::KotlinSources)?;
        for file in &spec.android_kotlin_specs {
            kotlin_specs.insert(format!("{kt_dir}/{file}"));
        }
        include_dirs.insert(format!("{}/cxx/include", spec.crate_rel));
        include_dirs.insert(spec.leaf_dir(ModuleLeaf::CxxInclude)?);
    }

    let mut out = String::with_capacity(4096);
    out.push_str("# @generated by nativeview-codegen (direct_specs.rs) from Cargo workspace spec crates. DO NOT EDIT.\n");
    out.push_str("# Android Direct-FFI JNI sources, C++ include directories, and Kotlin specs enumerated from Cargo metadata.\n\n");
    out.push_str("include_guard(GLOBAL)\n\n");
    out.push_str("get_filename_component(_nv_android_jni_repo_root \"${CMAKE_CURRENT_LIST_DIR}/../..\" ABSOLUTE)\n\n");

    out.push_str("set(NV_ANDROID_DIRECT_JNI_SOURCES \"\")\n");
    for rel in &jni_sources {
        let _ = writeln!(out, "if(EXISTS \"${{_nv_android_jni_repo_root}}/{rel}\")");
        let _ = writeln!(
            out,
            "  list(APPEND NV_ANDROID_DIRECT_JNI_SOURCES \"${{_nv_android_jni_repo_root}}/{rel}\")"
        );
        out.push_str("endif()\n");
    }

    out.push_str("\nset(NV_ANDROID_DIRECT_JNI_INCLUDES \"\")\n");
    for rel in &include_dirs {
        let _ = writeln!(out, "if(EXISTS \"${{_nv_android_jni_repo_root}}/{rel}\")");
        let _ = writeln!(
            out,
            "  list(APPEND NV_ANDROID_DIRECT_JNI_INCLUDES \"${{_nv_android_jni_repo_root}}/{rel}\")"
        );
        out.push_str("endif()\n");
    }

    out.push_str("\nset(NV_ANDROID_DIRECT_KOTLIN_SPECS \"\")\n");
    for rel in &kotlin_specs {
        let _ = writeln!(out, "if(EXISTS \"${{_nv_android_jni_repo_root}}/{rel}\")");
        let _ = writeln!(
            out,
            "  list(APPEND NV_ANDROID_DIRECT_KOTLIN_SPECS \"${{_nv_android_jni_repo_root}}/{rel}\")"
        );
        out.push_str("endif()\n");
    }

    Ok(GeneratedFile {
        relative_path: ANDROID_DIRECT_JNI_CMAKE_PATH.to_owned(),
        content: out,
    })
}

fn validate_swift_target(target: &str, manifest: &Path) -> Result<String, CodegenError> {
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

fn validate_java_package(pkg: &str, manifest: &Path) -> Result<String, CodegenError> {
    let valid = !pkg.is_empty()
        && pkg.split('.').all(|seg| {
            !seg.is_empty()
                && seg
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
                && seg.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        });
    if !valid {
        return Err(CodegenError::validation(format!(
            "{}: java_package `{pkg}` must be a dot-separated Java package identifier (e.g. `io.github.nativeview.modules.image`)",
            manifest.display()
        )));
    }
    Ok(pkg.to_owned())
}

fn parse_optional_java_package(
    nv: Option<&toml::Table>,
    manifest: &Path,
) -> Result<Option<String>, CodegenError> {
    let Some(val) = nv.and_then(|n| n.get("java_package")) else {
        return Ok(None);
    };
    let pkg = val.as_str().ok_or_else(|| {
        CodegenError::validation(format!(
            "{}: `[package.metadata.nativeview] java_package` must be a string",
            manifest.display()
        ))
    })?;
    validate_java_package(pkg, manifest).map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn minimal_spec(ns: &str, pascal: &str) -> String {
        format!(
            "#[nativeview_hybrid_macros::nativeview_hybrid_spec(namespace = \"{ns}\")]\n\
             pub mod ffi {{\n\
                 #[nv_hybrid_module(name = \"{pascal}\", binding = \"direct\", impl = \"host\")]\n\
                 pub trait {pascal}Spec {{\n\
                     fn ping(&self) -> Result<bool, NvModStatus>;\n\
                 }}\n\
             }}\n\
             pub use ffi::*;\n"
        )
    }

    fn write_crate(root: &Path, rel: &str, manifest: &str, spec_src: &str, with_apple: bool) -> PathBuf {
        let dir = root.join(rel);
        std::fs::create_dir_all(dir.join("src")).expect("mkdir");
        if with_apple {
            std::fs::create_dir_all(dir.join("apple")).expect("apple dir");
        }
        std::fs::write(dir.join("Cargo.toml"), manifest).expect("manifest");
        std::fs::write(dir.join("src/spec.rs"), spec_src).expect("spec");
        dir
    }

    const META: &str = "[package]\nname = \"nativeview-secure-store\"\n\n[package.metadata.nativeview]\nspec = \"src/spec.rs\"\nswift_target = \"NativeViewSecureStoreApple\"\n";

    #[test]
    fn loads_spec_crates_from_any_workspace_path_and_rejects_duplicate_stems() {
        let root = std::env::temp_dir().join(format!("nv_spec_crate_load_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let ss_dir = write_crate(
            &root,
            "packages/modules/secure-store",
            META,
            &minimal_spec("secure_store", "SecureStore"),
            true,
        );
        let fw_dir = write_crate(
            &root,
            "packages/framework/math",
            "[package]\nname = \"nativeview-math\"\n\n[package.metadata.nativeview]\nspec = \"src/spec.rs\"\nswift_target = \"NativeViewMathApple\"\n",
            &minimal_spec("math", "Math"),
            true,
        );
        let ss = load_spec_crate(&root, &ss_dir).expect("load secure-store");
        let fw = load_spec_crate(&root, &fw_dir).expect("load framework math");
        assert_eq!(ss.crate_rel, "packages/modules/secure-store");
        assert_eq!(ss.spec_rel, "packages/modules/secure-store/src/spec.rs");
        assert_eq!(ss.stem, "secure_store");
        assert_eq!(
            ss.cxx_abi_header_rel.as_deref(),
            Some("nv/secure_store/SecureStoreHybridAbi.generated.h")
        );
        assert_eq!(fw.crate_rel, "packages/framework/math");
        assert_eq!(
            fw.leaf_dir(ModuleLeaf::AppleSources).unwrap(),
            "packages/framework/math/apple/Sources/NativeViewMathApple"
        );
        validate_unique_spec_stems(&[ss.clone(), fw]).expect("unique stems");

        let dup_dir = write_crate(
            &root,
            "packages/modules/other",
            "[package]\nname = \"nativeview-other\"\n\n[package.metadata.nativeview]\nspec = \"src/spec.rs\"\n",
            &minimal_spec("secure_store", "Other"),
            false,
        );
        let dup = load_spec_crate(&root, &dup_dir).expect("load dup");
        let err = validate_unique_spec_stems(&[ss, dup])
            .expect_err("duplicate stem must fail")
            .to_string();
        assert!(err.contains("share the spec stem `secure_store`"), "{err}");

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn apple_leaf_without_swift_target_fails_validation() {
        let root = std::env::temp_dir().join(format!("nv_spec_crate_meta_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let dir = write_crate(
            &root,
            "packages/modules/haptics",
            "[package]\nname = \"nativeview-haptics\"\n\n[package.metadata.nativeview]\nspec = \"src/spec.rs\"\n",
            &minimal_spec("haptics", "Haptics"),
            true,
        );
        let err = load_spec_crate(&root, &dir)
            .expect_err("apple dir without swift_target must fail")
            .to_string();
        assert!(err.contains("swift_target"), "{err}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn android_direct_jni_cmake_emits_host_sources_includes_and_kotlin_specs_only() {
        let root = std::env::temp_dir().join(format!("nv_spec_crate_cmake_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let ss_dir = write_crate(
            &root,
            "packages/modules/secure-store",
            META,
            &minimal_spec("secure_store", "SecureStore"),
            false,
        );
        let fw_dir = write_crate(
            &root,
            "packages/framework/alpha",
            "[package]\nname = \"nativeview-alpha\"\n\n[package.metadata.nativeview]\nspec = \"src/spec.rs\"\n",
            &minimal_spec("alpha", "Alpha"),
            false,
        );
        let rust_dir = write_crate(
            &root,
            "packages/modules/kv-store",
            "[package]\nname = \"nativeview-kv-store\"\n\n[package.metadata.nativeview]\nspec = \"src/spec.rs\"\n",
            &minimal_spec("kv_store", "KvStore").replace("impl = \"host\"", "impl = \"rust\""),
            false,
        );
        let specs = vec![
            load_spec_crate(&root, &fw_dir).unwrap(),
            load_spec_crate(&root, &rust_dir).unwrap(),
            load_spec_crate(&root, &ss_dir).unwrap(),
        ];
        let cmake = generate_android_direct_jni_cmake(&specs).expect("cmake");
        assert_eq!(cmake.relative_path, ANDROID_DIRECT_JNI_CMAKE_PATH);
        assert!(cmake.content.contains("packages/framework/alpha/android/jni/AlphaHybridJni.generated.cpp"));
        assert!(cmake.content.contains("packages/modules/secure-store/android/jni/SecureStoreHybridJni.generated.cpp"));
        assert!(cmake.content.contains("packages/framework/alpha/cxx/include/nv/alpha"));
        assert!(cmake.content.contains("packages/modules/secure-store/cxx/include/nv/secure_store"));
        assert!(cmake.content.contains("packages/framework/alpha/android/src/main/kotlin/io/github/nativeview/hybrid/AlphaHybridSpec.generated.kt"));
        assert!(cmake.content.contains("packages/modules/secure-store/android/src/main/kotlin/io/github/nativeview/hybrid/SecureStoreHybridSpec.generated.kt"));
        assert!(
            !cmake.content.contains("kv-store") && !cmake.content.contains("KvStore"),
            "impl=\"rust\" specs must be excluded:\n{}",
            cmake.content
        );
        let _ = std::fs::remove_dir_all(&root);
    }
}
