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
