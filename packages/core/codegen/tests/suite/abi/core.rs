//! Host ABI codegen (`nv codegen abi`): determinism, output layout, template hygiene, golden XXH64
//! vectors, generated C header schema hashes, and table spec validation.

use crate::common;

use nativeview_abi::table::{FieldKind, TableDesc};
use nativeview_codegen::{
    CodegenError, GeneratedFile, generate_abi_files, generate_all_abi_files, generate_c_abi_header,
    generate_hash_vector_files, generate_table_files,
};
use nativeview_tables::tables::CORE_TABLE_DESCS;

use crate::common::table_desc::{field, table};

fn all_files() -> Vec<GeneratedFile> {
    generate_all_abi_files(CORE_TABLE_DESCS, nativeview_tables::tables::CORE_FLAT_RECORDS).expect("generate every host ABI file")
}

/// Every `generated/*.generated.*` file a core Dart / TypeScript host source imports or exports
/// (`import 'generated/x.generated.dart'`, `export * from './generated/x.generated.ts'`) is one
/// `generate_all_abi_files` writes, so host packages and the codegen tests that materialise them
/// from that generator never reference a file only another generator (`nv codegen abi` module
/// registries) produces.
#[test]
fn every_generated_file_core_host_sources_reference_is_generated_by_the_core_generator() {
    use std::path::{Component, Path, PathBuf};
    // Lexically resolves `..` / `.` (no filesystem access: generated files need not exist).
    fn normalize(p: &Path) -> PathBuf {
        std::path::absolute(p).expect("absolute path").components().fold(PathBuf::new(), |mut out, c| {
            match c {
                Component::ParentDir => {
                    out.pop();
                }
                Component::CurDir => {}
                c => out.push(c),
            }
            out
        })
    }
    let generated: std::collections::BTreeSet<String> = all_files().into_iter().map(|f| f.relative_path).collect();
    let root = common::workspace_root();
    let base = normalize(&root);
    let mut referenced = 0;
    for (pkg, ext) in [("packages/core/host-dart/lib", "dart"), ("packages/core/host-ts/src", "ts")] {
        let mut stack = vec![root.join(pkg)];
        while let Some(dir) = stack.pop() {
            for entry in std::fs::read_dir(&dir).expect("read host source dir").flatten() {
                let path = entry.path();
                if path.is_dir() {
                    if path.file_name().is_some_and(|n| n != "generated") {
                        stack.push(path);
                    }
                    continue;
                }
                if path.extension().is_none_or(|e| e != ext) {
                    continue;
                }
                let text = std::fs::read_to_string(&path).expect("read host source");
                for spec in text.split(['\'', '"']).filter(|s| s.contains("generated/") && s.ends_with(&format!(".generated.{ext}"))) {
                    let target = normalize(&path.parent().expect("source dir").join(spec));
                    let rel = target.strip_prefix(&base).expect("inside the workspace").to_string_lossy().replace('\\', "/");
                    assert!(generated.contains(&rel), "{} references `{rel}`, which `generate_all_abi_files` does not write", path.display());
                    referenced += 1;
                }
            }
        }
    }
    assert!(referenced > 10, "the scan found the host sources' generated references ({referenced})");
}

#[test]
fn generation_is_deterministic_lf_only_and_lands_in_the_host_packages() {
    let first = all_files();
    let second = all_files();
    assert_eq!(
        first, second,
        "ABI codegen must be byte-for-byte deterministic"
    );
    for f in &first {
        assert!(
            !f.content.contains('\r'),
            "{} contains a carriage return",
            f.relative_path
        );
        assert!(
            f.content.ends_with('\n'),
            "{} must end with a newline",
            f.relative_path
        );
        assert!(
            !f.content.contains(" \n"),
            "{} has trailing spaces",
            f.relative_path
        );
        assert!(
            ["cxx", "swift", "java", "dart", "ts"].iter().any(|h| f
                .relative_path
                .starts_with(&format!("packages/core/host-{h}/"))),
            "{} must land next to its static runtime",
            f.relative_path
        );
    }
    let update = std::env::var("NV_UPDATE_ABI").is_ok();
    common::assert_generated_file_naming_and_optional_disk_parity(
        &first,
        &common::workspace_root(),
        update,
    );
}

fn collect_template_files(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
    for entry in std::fs::read_dir(dir).expect("read template dir").flatten() {
        let name = entry.file_name();
        if name.to_string_lossy().starts_with('.') {
            continue;
        }
        let path = entry.path();
        if path.is_dir() {
            collect_template_files(&path, out);
        } else {
            out.push(path);
        }
    }
}

#[test]
fn templates_are_lf_only_and_under_650_lines() {
    let dir = common::workspace_root().join("packages/core/codegen/templates");
    let mut files = Vec::new();
    collect_template_files(&dir, &mut files);
    for path in &files {
        let text = std::fs::read_to_string(path).expect("read template");
        assert!(
            !text.contains('\r'),
            "{} contains a carriage return",
            path.display()
        );
        assert!(
            text.lines().count() < 650,
            "{} has 650+ lines",
            path.display()
        );
    }
    assert!(!files.is_empty(), "no templates in {}", dir.display());
}

#[test]
fn golden_hash_vectors_come_from_nv_hash() {
    let c = generate_hash_vector_files().expect("vectors").remove(0);
    assert!(c.relative_path.ends_with("hash_vectors.generated.h"));
    let expected = nativeview_hash::xxh64(b"nv.visual", 0);
    assert!(c.content.contains(&format!("\"nv.visual\", \"6e762e76697375616c\", UINT64_C(0x0000000000000000), UINT64_C(0x{expected:016X})")));
    assert_eq!(c.content.matches("UINT64_C(").count(), 2 * 19);
    let empty = nativeview_hash::xxh64(b"", 0);
    assert!(c.content.contains(&format!(
        "{{\"empty\", \"\", UINT64_C(0x0000000000000000), UINT64_C(0x{empty:016X})}}"
    )));
}

#[test]
fn c_headers_carry_their_schema_hashes_and_no_hand_written_layout_cases() {
    let h = generate_c_abi_header().expect("C header");
    assert!(h.contains(&format!(
        "#define NV_CORE_ABI_SCHEMA_HASH 0x{:016X}ULL",
        nativeview_abi::NV_CORE_ABI_SCHEMA_HASH
    )));
    // Uniform 64-byte pointer-free `NvEvent` (Rust slab-aligns to 64, C keeps natural alignment
    // for Swift ClangImporter compatibility) and `NvEventBatch`.
    assert!(h.contains("sizeof(NvEvent) == 64u"));
    assert!(h.contains("offsetof(NvEvent, bytes) == 56u"));
    assert!(h.contains("sizeof(NvEventBatch) == (sizeof(void*) == 8u ? 24u : 16u)"));
    assert!(h.contains(&format!(
        "#define NV_TABLE_CUSTOM 0x{:016X}ULL",
        nativeview_abi::NV_TABLE_CUSTOM.0
    )));
    assert!(!h.contains("struct NvDirectEvent {"));
    assert!(h.contains("NvDirectOpsHeader"));
    assert!(h.contains("NvDirectEventSink"));
    assert!(h.contains("NvDirectHostEnv"));
    // `NvValue` has no explicit alignment: i386 differs from other 32-bit targets.
    assert!(h.contains("sizeof(NvValue) == (sizeof(void*) == 8u ? 24u : (NV_ABI_U64_FIELD_ALIGN == 8u ? 16u : 12u))"));
    assert!(h.contains("offsetof(NvTableView, row_index_pages) == (sizeof(void*) == 8u ? 80u : 60u)"));
    assert!(h.contains("#include \"../host/api.h\""));
    let files = generate_abi_files().expect("abi");
    assert_eq!(files[0].content, h);
    let rt = &files[1].content;
    assert!(rt.contains(&format!(
        "#define NV_RUNTIME_SCHEMA_HASH 0x{:016X}ULL",
        nativeview_abi::NV_RUNTIME_SCHEMA_HASH
    )));
    assert!(!rt.contains("NvTableCommand"));
    assert!(rt.contains("offsetof(NvSceneView, rows) == 88u"));
    assert!(rt.contains("offsetof(NvSceneView, tables) == (sizeof(void*) == 8u ? 136u : 112u)"));
}

/// The validation message `t` must be rejected with, or the unexpected outcome.
fn try_table_error(t: &TableDesc) -> Result<String, String> {
    match generate_table_files(&[t]) {
        Err(CodegenError::Validation(msg)) => Ok(msg),
        other => Err(format!("expected a validation error, got {other:?}")),
    }
}

#[test]
fn table_specs_are_validated_before_any_host_sees_them() {
    let table_error = |t: &TableDesc| try_table_error(t).expect("validation error");
    static OK: TableDesc = table(
        "nv.test",
        &[0, 0, 0],
        &[
            field("title", FieldKind::Str, 0, 0, 64),
            field("flag", FieldKind::Bool, 2, 31, 1),
        ],
    );
    let files = generate_table_files(&[&OK]).expect("valid table");
    // A two-word `Str` is `bits = 64` in Rust and `(shift 0, bits 32)` on every host.
    assert!(
        files[0]
            .content
            .contains("NV_TABLE_TEST_TITLE = { 0u, 0u, 32u, NV_FIELD_STR, NV_OPT_REQUIRED, 0xFFu, 0xFFu, 0u }")
    );
    assert!(
        files[0]
            .content
            .contains("NV_TABLE_TEST_FLAG = { 2u, 31u, 1u, NV_FIELD_BOOL, NV_OPT_REQUIRED, 0xFFu, 0xFFu, 0u }")
    );

    static STR_PAST_END: TableDesc = table(
        "nv.test",
        &[0, 0, 0],
        &[field("s", FieldKind::Str, 2, 0, 64)],
    );
    assert!(table_error(&STR_PAST_END).contains("field `s` does not fit its row"));
    static BITS_PAST_WORD: TableDesc = table(
        "nv.test",
        &[0, 0, 0],
        &[field("b", FieldKind::U32, 0, 30, 4)],
    );
    assert!(table_error(&BITS_PAST_WORD).contains("field `b` does not fit its row"));
    static ZERO_BITS: TableDesc = table(
        "nv.test",
        &[0, 0, 0],
        &[field("z", FieldKind::Enum, 0, 0, 0)],
    );
    assert!(table_error(&ZERO_BITS).contains("field `z`"));
    static SHIFTED_STR: TableDesc = table(
        "nv.test",
        &[0, 0, 0],
        &[field("s", FieldKind::Str, 0, 8, 64)],
    );
    assert!(table_error(&SHIFTED_STR).contains("field `s`"));
    let mut wrong_key = table("nv.test", &[0, 0, 0], &[]);
    wrong_key.key = nativeview_hash::Key64::of("nv.other");
    assert!(table_error(&wrong_key).contains("key is not `xxh64(name)`"));
    let mut bad_effects = table("nv.test", &[0, 0, 0], &[]);
    bad_effects.word_effects = &[0];
    assert!(table_error(&bad_effects).contains("word count"));
    assert!(
        matches!(generate_table_files(&[&OK, &OK]), Err(CodegenError::Validation(m)) if m.contains("duplicate"))
    );

    let dart_mod = nativeview_codegen::generate_dart_module_table_file(
        "NvTestTables",
        "nvTestTables",
        &[&OK],
        &[],
        &[],
        "packages/modules/test/dart/lib/src/nv_test_tables.generated.dart".into(),
    )
    .expect("dart per-module tables");
    assert_eq!(
        dart_mod.relative_path,
        "packages/modules/test/dart/lib/src/nv_test_tables.generated.dart"
    );
    assert!(!dart_mod.content.contains('\r'));
    assert!(dart_mod.content.ends_with('\n'));
    assert!(dart_mod.content.contains("import 'package:nativeview_host/nativeview_host.dart' show FieldKind, FieldSpec, Key64, NvTableInfo, OptEncoding, TableReader;"));
    assert!(dart_mod.content.contains("final List<NvTableInfo> nvTestTables ="));
    assert!(dart_mod.content.contains("abstract final class NvTestTables {"));
    assert!(dart_mod.content.contains("abstract final class TestTable {"));
    assert!(!dart_mod.content.contains("final class NvTableInfo {"));
}

#[test]
fn top_layer_vectors_spell_every_float_and_reject_unescapable_text() {
    use nativeview_codegen::abi::top_layer_vectors::F;
    use nativeview_codegen::{PressVector, TopLayerVectors, generate_top_layer_vector_files};
    assert_eq!(F(50.0).c(), "50.0f");
    assert_eq!(F(f32::NAN).java(), "Float.NaN");
    assert_eq!(F(f32::NEG_INFINITY).swift(), "-Float.infinity");
    assert_eq!(F(f32::INFINITY).dart(), "double.infinity");
    assert_eq!(F(f32::NAN).ts(), "NaN");
    let case = |name: &'static str| PressVector {
        name,
        tree: 0,
        overlays: vec![nativeview_abi::NvOverlayItem { node_id: nativeview_abi::NodeId::new(3, 0), width: 1.0, height: 1.0, backdrop_color: 0xFF00_0000, ..Default::default() }],
        x: f32::NAN,
        y: 0.0,
        hit: nativeview_abi::NodeId::NULL,
        topmost_modal: nativeview_abi::NodeId::NULL,
        outcome: "LightDismiss".into(),
        modal_barrier: false,
        until: nativeview_abi::NodeId::new(3, 0),
        dismissed: vec![nativeview_abi::NodeId::new(3, 0)],
    };
    let ok = TopLayerVectors { trees: vec![vec![(nativeview_abi::NodeId::new(1, 0), nativeview_abi::NodeId::NULL), (nativeview_abi::NodeId::new(3, 0), nativeview_abi::NodeId::new(1, 0))]], press: vec![case("outside")], close_keys: vec![("Escape", true)] };
    let files = generate_top_layer_vector_files(&ok).expect("renders");
    assert_eq!(files.len(), 5);
    assert!(files.iter().all(|f| f.relative_path.contains("top_layer_vectors.generated.") || f.relative_path.ends_with("TopLayerVectors.generated.swift") || f.relative_path.ends_with("generated/TopLayerVectors.java")));
    assert!(files[2].content.contains("OverlaySlab.PRESS_LIGHT_DISMISS") && files[2].content.contains("0xFF000000"));
    assert!(files[1].content.contains("outcome: .lightDismiss") && files[0].content.contains("PressOutcome::LightDismiss"));
    let quoted = TopLayerVectors { press: vec![case("it's")], ..ok.clone() };
    assert!(generate_top_layer_vector_files(&quoted).is_err(), "a quote would break the string literals");
    let dangling = TopLayerVectors { trees: vec![], ..ok.clone() };
    assert!(generate_top_layer_vector_files(&dangling).is_err(), "a case naming a missing tree");
    let key = TopLayerVectors { close_keys: vec![("Esc\\", false)], ..ok };
    assert!(generate_top_layer_vector_files(&key).is_err(), "a backslash key needs escaping");
}

#[test]
fn scroll_snap_vectors_reach_four_hosts_and_reject_malformed_scenes() {
    use nativeview_abi::NodeId;
    use nativeview_codegen::abi::top_layer_vectors::F;
    use nativeview_codegen::{SnapVector, SnapVectorFling, SnapVectorNode, generate_scroll_snap_vector_files};
    let id = |slot: u32| NodeId::new(slot, 0);
    let node = |parent: NodeId| SnapVectorNode {
        parent, x: F(0.0), y: F(0.0), width: F(300.0), height: F(100.0), box_kind: 0, is_top_layer: false, position: 0,
        align: 1, stop: 0, axes: -1, overflow: 0,
    };
    let fling = SnapVectorFling { is_horizontal: true, current: F(0.0), projected: F(320.0), offset: F(300.0), item: -1 };
    let ok = SnapVector {
        name: "one item", container: id(2), axis: 1, strictness: 1, padding: [0; 4], is_rtl: false, content_width: F(600.0),
        content_height: F(100.0), nodes: vec![node(NodeId::NULL), node(id(1)), node(id(2))], items: vec![id(3)], flings: vec![fling],
    };
    let without_items = SnapVector { name: "no items", items: vec![], ..ok.clone() };
    let files = generate_scroll_snap_vector_files(&[ok.clone(), without_items]).expect("renders");
    let paths: Vec<_> = files.iter().map(|file| file.relative_path.as_str()).collect();
    assert_eq!(paths, [
        "packages/core/host-cxx/tests/scroll_snap_vectors.generated.hpp",
        "packages/core/host-swift/Tests/NativeViewHostTests/ScrollSnapVectors.generated.swift",
        "packages/core/host-java/src/test/java/io/github/nativeview/host/generated/ScrollSnapVectors.java",
        "packages/core/host-dart/test/src/scroll_snap_vectors.generated.dart",
    ]);
    assert!(files[0].content.contains("kItems0[] = {3u, }") && !files[0].content.contains("kItems1"), "C++ has no empty arrays");
    let malformed = |change: fn(&mut SnapVector)| {
        let mut bad = ok.clone();
        change(&mut bad);
        generate_scroll_snap_vector_files(&[bad]).is_err()
    };
    assert!(malformed(|bad| bad.name = "it's"), "a quote would break the string literals");
    assert!(malformed(|bad| bad.container = NodeId::new(4, 0)), "a container that is not there");
    assert!(malformed(|bad| bad.nodes[1].parent = NodeId::new(2, 0)), "a node before its parent");
    assert!(malformed(|bad| bad.items = vec![NodeId::new(9, 0)]), "an item that is not there");
}

#[test]
fn press_focus_vectors_reach_four_hosts_and_reject_malformed_cases() {
    use nativeview_abi::{DurationMs, NodeId, TimestampUs};
    use nativeview_codegen::abi::top_layer_vectors::F;
    use nativeview_codegen::{
        FocusPressStep, FocusPressVector, FocusTargetNode, FocusTargetPress, FocusTargetVector, generate_press_focus_vector_files,
    };
    let id = |slot: u32| NodeId::new(slot, 0);
    let node = |parent: NodeId| FocusTargetNode { parent, keeps_focus: false, is_focusable: true };
    let target = FocusTargetVector {
        name: "one field",
        nodes: vec![node(NodeId::NULL), node(id(1))],
        presses: vec![FocusTargetPress { hit: id(2), focused: NodeId::NULL, target: id(2) }],
    };
    let step = FocusPressStep {
        event: 5, id: 0, pointer_type: 2, button: 0, x: F(1.0), y: F(-2.5), timestamp_us: TimestampUs(90_000_000), outcome: 256, before: true,
        after: false,
    };
    let press = FocusPressVector { name: "one tap", slop: F(8.0), long_press_ms: DurationMs(500), samples: vec![step] };
    let files = generate_press_focus_vector_files(
        std::slice::from_ref(&target),
        std::slice::from_ref(&press),
    )
    .expect("renders");
    let paths: Vec<_> = files.iter().map(|file| file.relative_path.as_str()).collect();
    assert_eq!(paths, [
        "packages/core/host-cxx/tests/press_focus_vectors.generated.hpp",
        "packages/core/host-swift/Tests/NativeViewHostTests/PressFocusVectors.generated.swift",
        "packages/core/host-java/src/test/java/io/github/nativeview/host/generated/PressFocusVectors.java",
        "packages/core/host-dart/test/src/press_focus_vectors.generated.dart",
    ]);
    assert!(files[0].content.contains("{2u, 0u, 2u}") && files[2].content.contains("90000000L"));
    let bad_target = |change: fn(&mut FocusTargetVector)| {
        let mut bad = target.clone();
        change(&mut bad);
        generate_press_focus_vector_files(&[bad], &[]).is_err()
    };
    assert!(bad_target(|bad| bad.name = "it's"), "a quote would break the string literals");
    assert!(bad_target(|bad| bad.nodes[1].parent = NodeId::new(2, 0)), "a node before its parent");
    assert!(bad_target(|bad| bad.presses.clear()), "C++ has no empty arrays");
    let bad_press = |change: fn(&mut FocusPressVector)| {
        let mut bad = press.clone();
        change(&mut bad);
        generate_press_focus_vector_files(&[], &[bad]).is_err()
    };
    assert!(bad_press(|bad| bad.name = "$tap"), "Dart reads a dollar sign");
    assert!(bad_press(|bad| bad.samples.clear()), "C++ has no empty arrays");
}

#[test]
fn direct_spec_java_package_propagates_and_policy_java_fails_closed() {
    use nativeview_abi::policy::{PolicyConsumer, PolicyHome, PolicyLang};
    use nativeview_codegen::direct_specs::{
        load_spec_crate, module_layouts_from_manifests, ModuleLeaf,
    };
    use nativeview_codegen::generate_policy_files;

    let root = std::env::temp_dir().join(format!("nv_direct_spec_java_pkg_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let spec_src = "\
        #[nativeview_hybrid_macros::nativeview_hybrid_spec(namespace = \"linking\")]\n\
        pub mod ffi {\n\
            #[nv_hybrid_module(name = \"Linking\", binding = \"direct\", impl = \"host\")]\n\
            pub trait LinkingSpec {\n\
                fn ping(&self) -> Result<bool, NvModStatus>;\n\
            }\n\
        }\n\
        pub use ffi::*;\n";

    let mod_dir = root.join("packages/modules/linking");
    let manifest_path = mod_dir.join("Cargo.toml");
    std::fs::create_dir_all(mod_dir.join("src")).expect("mkdir");
    std::fs::write(mod_dir.join("src/spec.rs"), spec_src).expect("spec");
    std::fs::write(
        &manifest_path,
        "[package]\nname = \"nativeview-linking\"\n\n[package.metadata.nativeview]\nspec = \"src/spec.rs\"\nswift_target = \"NativeViewLinkingApple\"\njava_package = \"io.github.nativeview.linking\"\n",
    )
    .expect("manifest");

    let spec = load_spec_crate(&root, &mod_dir).expect("load with java_package");
    assert_eq!(spec.java_package.as_deref(), Some("io.github.nativeview.linking"));
    assert_eq!(spec.layout().java_package.as_deref(), Some("io.github.nativeview.linking"));
    assert_eq!(
        spec.leaf_dir(ModuleLeaf::JavaGenerated).unwrap(),
        "packages/modules/linking/android/src/main/java/io/github/nativeview/linking/generated"
    );
    assert_eq!(
        spec.leaf_dir(ModuleLeaf::JavaGenerated).unwrap(),
        spec.layout().leaf_dir(ModuleLeaf::JavaGenerated).unwrap()
    );

    nativeview_abi::nv_policy! {
        /// Direct-spec Java policy.
        pub policy LINK_JAVA = "link-java" in PolicyHome::Module("linking"), consumers [
            PolicyConsumer { lang: PolicyLang::Java, path: "packages/modules/linking/android/src/main/java/" },
        ];
        /// Limit.
        pub const MAX_LINKS: usize = 16;
    }

    let layouts = module_layouts_from_manifests(&root, std::slice::from_ref(&manifest_path), &[spec]).expect("layouts");
    let files = generate_policy_files(&[&LINK_JAVA], &layouts).expect("render module Java policy");
    assert_eq!(files.len(), 1);
    assert_eq!(
        files[0].relative_path,
        "packages/modules/linking/android/src/main/java/io/github/nativeview/linking/generated/NvLinkJavaPolicy.java"
    );
    assert!(files[0].content.contains("package io.github.nativeview.linking.generated;\n"));

    // Omitting `java_package` must fail closed instead of falling back to `io.github.nativeview.host.generated`.
    std::fs::write(
        &manifest_path,
        "[package]\nname = \"nativeview-linking\"\n\n[package.metadata.nativeview]\nspec = \"src/spec.rs\"\nswift_target = \"NativeViewLinkingApple\"\n",
    )
    .expect("manifest without java_package");
    let spec_no_pkg = load_spec_crate(&root, &mod_dir).expect("load without java_package");
    assert_eq!(spec_no_pkg.java_package, None);
    assert!(spec_no_pkg.leaf_dir(ModuleLeaf::JavaGenerated).is_err());
    let layouts_no_pkg =
        module_layouts_from_manifests(&root, std::slice::from_ref(&manifest_path), &[spec_no_pkg]).expect("layouts");
    let err = generate_policy_files(&[&LINK_JAVA], &layouts_no_pkg)
        .expect_err("module Java policy without java_package must fail closed")
        .to_string();
    assert!(err.contains("java_package"), "{err}");

    // Invalid `java_package` must fail validation during loading.
    std::fs::write(
        &manifest_path,
        "[package]\nname = \"nativeview-linking\"\n\n[package.metadata.nativeview]\nspec = \"src/spec.rs\"\nswift_target = \"NativeViewLinkingApple\"\njava_package = \"io.github.nativeview..bad\"\n",
    )
    .expect("manifest with invalid java_package");
    let bad_err = load_spec_crate(&root, &mod_dir).expect_err("invalid java_package").to_string();
    assert!(bad_err.contains("java_package"), "{bad_err}");

    let _ = std::fs::remove_dir_all(&root);
}
