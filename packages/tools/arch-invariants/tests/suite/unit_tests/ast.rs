//! `syn` AST scanners and `#[cfg(test)]` soundness.

use super::*;

#[test]
fn unit_cfg_test_attr_soundness_rejects_any_not_and_test_utils() {
    let parse_attrs = |code: &str| {
        let file = syn::parse_file(code).expect("valid rust snippet");
        match file.items.into_iter().next().expect("one item") {
            syn::Item::Fn(f) => f.attrs,
            _ => panic!("expected fn item in test snippet"),
        }
    };
    assert!(is_cfg_test_attr(&parse_attrs("#[cfg(test)] fn f() {}")));
    assert!(is_cfg_test_attr(&parse_attrs(
        "#[cfg(all(test, feature = \"extra\"))] fn f() {}"
    )));
    assert!(is_cfg_test_attr(&parse_attrs(
        "#[cfg(all(unix, all(test, not(windows))))] fn f() {}"
    )));
    assert!(!is_cfg_test_attr(&parse_attrs(
        "#[cfg(any(test, feature = \"extra\"))] fn f() {}"
    )));
    assert!(!is_cfg_test_attr(&parse_attrs(
        "#[cfg(not(test))] fn f() {}"
    )));
    assert!(!is_cfg_test_attr(&parse_attrs(
        "#[cfg(feature = \"test-utils\")] fn f() {}"
    )));
    assert!(!is_cfg_test_attr(&parse_attrs(
        "#[cfg(all(not(test), unix))] fn f() {}"
    )));
    assert!(!is_cfg_test_attr(&parse_attrs(
        "#[cfg(all(any(test, unix), feature = \"foo\"))] fn f() {}"
    )));
    // `TEST_ONLY_FEATURES` gate test code like `test` itself, alone or in an `all(..)`.
    assert!(is_cfg_test_attr(&parse_attrs("#[cfg(feature = \"issues-probes\")] fn f() {}")));
    assert!(is_cfg_test_attr(&parse_attrs(
        "#[cfg(all(target_arch = \"wasm32\", feature = \"issues-probes\"))] fn f() {}"
    )));
    assert!(!is_cfg_test_attr(&parse_attrs(
        "#[cfg(any(target_arch = \"wasm32\", feature = \"issues-probes\"))] fn f() {}"
    )));
    assert!(!is_cfg_test_attr(&parse_attrs("#[cfg(not(feature = \"issues-probes\"))] fn f() {}")));
}

#[test]
fn unit_syn_ast_checks_positive_and_negative() {
    let core_a_src = "pub enum TextAlign { Left, Center, Right }\npub enum Display { Flex, None }\n#[cfg(any(test, feature = \"extra\"))] pub struct ExposedInProd { pub node_id: u32 }\n#[cfg(test)] pub struct OnlyTest { pub node_id: u32 }";
    let core_b_src = "pub enum TextAlign { Start, End }\npub enum PatchAlign { Start, End }\nimpl From<PatchAlign> for TextAlign { fn from(_: PatchAlign) -> Self { Self::Start } }";
    let backend_src = r#"
        pub fn decode_align(raw: u8) -> TextAlign {
            match raw { 0 => TextAlign::Left, 1 => TextAlign::Center, 2 => TextAlign::Right, _ => TextAlign::Left }
        }
        pub fn to_skia_align(a: TextAlign) -> skia_safe::textlayout::TextAlign { unreachable!() }
        impl TextAlign {
            pub fn fwd(self) -> &'static str { match self { Self::Left => "l", Self::Center => "c", Self::Right => "r", Self::Justify => "j" } }
            pub fn rev(s: &str) -> Option<Self> { match s { "l" => Some(Self::Left), "c" => Some(Self::Center), "r" => Some(Self::Right), "j" => Some(Self::Justify), _ => None } }
        }
    "#;
    let ast_a = syn::parse_file(core_a_src).unwrap();
    let ast_b = syn::parse_file(core_b_src).unwrap();
    let ast_bk = syn::parse_file(backend_src).unwrap();

    let mut v_fields = Vec::new();
    ast_layout::scan_bare_primitive_domain_fields("a.rs", core_a_src, &ast_a, &mut v_fields);
    assert_eq!(
        v_fields.len(),
        1,
        "cfg(any(test, ...)) must be scanned, cfg(test) skipped: {v_fields:?}"
    );

    let spec_dsl_src = r#"
        #[nativeview_hybrid_macros::nativeview_hybrid_spec(namespace = "demo")]
        pub mod ffi {
            #[nv_hybrid_struct]
            pub struct WireReq { pub timeout_ms: u32 }
        }
        #[nv_hybrid_struct]
        pub struct IncludedWireReq { pub timeout_ms: u32 }
        pub mod domain {
            pub struct DomainCfg { pub timeout_ms: u32 }
        }
    "#;
    let ast_dsl = syn::parse_file(spec_dsl_src).unwrap();
    let mut v_dsl_fields = Vec::new();
    ast_layout::scan_bare_primitive_domain_fields("dsl.rs", spec_dsl_src, &ast_dsl, &mut v_dsl_fields);
    assert_eq!(
        v_dsl_fields.len(),
        1,
        "nativeview_hybrid_spec DSL mod skipped while normal domain mod is scanned: {v_dsl_fields:?}"
    );
    assert!(v_dsl_fields[0].reason.contains("DomainCfg"));

    let mut v_enum = Vec::new();
    ast_enums::scan_duplicate_enums_and_converters(
        &[
            ("core/a.rs".into(), core_a_src, &ast_a),
            ("core/b.rs".into(), core_b_src, &ast_b),
            ("backends/skia.rs".into(), backend_src, &ast_bk),
        ],
        &mut v_enum,
    );
    assert_eq!(
        v_enum.len(),
        4,
        "2 dup TextAlign + 1 impl From + 1 decode_align (not to_skia_align): {v_enum:?}"
    );
    assert!(!v_enum.iter().any(|v| v.reason.contains("to_skia_align")));

    let mut v_match = Vec::new();
    ast_enums::scan_match_tables("backends/skia.rs", backend_src, &ast_bk, &mut v_match);
    assert_eq!(v_match.len(), 1, "expected 1 compact int decode_align: {v_match:?}");

    let dups = ast_enums::scan_duplicate_enum_match_arms(&[("backends/skia.rs", backend_src, &ast_bk)]);
    assert_eq!(dups.len(), 1, "expected 1 mirrored fwd/rev from fingerprint scanner: {dups:?}");

    let abi_a = syn::parse_file("#[derive(NvAbi)] #[nativeview_abi(size = 32)] #[repr(C)] pub struct NvNodeRow { pub x: u32 }\n#[repr(C)] pub struct NvApi { pub f: usize }").unwrap();
    let abi_b = syn::parse_file("const _: () = { assert!(size_of::<NvApi>() == 8); assert!(align_of::<NvApi>() == 8); assert!(offset_of!(NvApi, f) == 0); };").unwrap();
    let store_a = syn::parse_file("#[repr(C)] pub struct NodeRow { pub x: u32 }\nconst _: () = { assert!(size_of::<NodeRow>() == 32); };").unwrap();
    let v_abi = ast_layout::scan_repr_c_abi_locks(
        &[("abi/a.rs".into(), &abi_a), ("abi/b.rs".into(), &abi_b)],
        &[("store/row.rs".into(), &store_a)],
    );
    assert_eq!(
        v_abi.len(),
        1,
        "only missing NvEvent should fail: {v_abi:?}"
    );
    assert!(v_abi[0].reason.contains("`NvEvent`"));

    assert!(hygiene::detect_personal_endpoint_or_path("/Users/alice/dev", false).is_some());
    assert!(hygiene::detect_personal_endpoint_or_path("https://box.tail.ts.net", false).is_some());
    assert!(hygiene::detect_personal_endpoint_or_path("192.168.1.5", false).is_some());
    assert!(hygiene::detect_personal_endpoint_or_path("192.168.1.5", true).is_none());
    assert!(hygiene::detect_personal_endpoint_or_path("127.0.0.1", false).is_none());
    assert_eq!(
        hygiene::is_banned_legacy_persistence_path("packages/core/engine/src/mmap_arena/mod.rs"),
        Some("mmap_arena")
    );
    assert_eq!(
        hygiene::is_banned_legacy_persistence_path("packages/backends/skia/src/reloc_scene.rs"),
        Some("reloc_scene")
    );
    assert_eq!(
        hygiene::is_banned_legacy_persistence_path(
            "cxx/nv-fabric-bridge/include/nv_snapshot.hpp"
        ),
        Some("nv_snapshot")
    );
    assert_eq!(
        hygiene::is_banned_legacy_persistence_path("hosts/skia-shell/src/window/instant_boot.rs"),
        Some("instant_boot")
    );
    assert_eq!(
        hygiene::is_banned_legacy_persistence_path("packages/core/engine/src/Mmap-Arena/mod.rs"),
        Some("mmap_arena")
    );
    assert_eq!(
        hygiene::is_banned_legacy_persistence_path("packages/core/engine/src/reloc/node.rs"),
        Some("/reloc/")
    );
    assert_eq!(
        hygiene::is_banned_legacy_persistence_path("packages/core/engine/src/reloc.rs"),
        Some("/reloc/")
    );
    assert_eq!(
        hygiene::is_banned_legacy_persistence_path("cxx/nv-fabric-bridge/include/RELOC.hpp"),
        Some("/reloc/")
    );
    assert_eq!(
        hygiene::is_banned_legacy_persistence_path("cxx/tests/test-mmap-snapshot.cpp"),
        Some("mmap_snapshot")
    );
    assert!(
        hygiene::is_banned_legacy_persistence_path("packages/core/engine/src/persistence.rs")
            .is_none()
    );
    assert!(
        hygiene::is_banned_legacy_persistence_path(
            "packages/backends/headless/benches/frame0_boot.rs"
        )
        .is_none()
    );
    assert!(
        hygiene::is_banned_legacy_persistence_path("packages/core/store/src/relocated_rows.rs")
            .is_none()
    );
    assert_eq!(
        hygiene::detect_banned_legacy_persistence_symbol("pub struct MmapOffsetArena;"),
        Some("MmapOffsetArena")
    );
    assert_eq!(
        hygiene::detect_banned_legacy_persistence_symbol("let n: RelocSceneNode = x;"),
        Some("RelocSceneNode")
    );
    assert_eq!(
        hygiene::detect_banned_legacy_persistence_symbol("use crate::RelocSceneRoot;"),
        Some("RelocSceneRoot")
    );
    assert_eq!(
        hygiene::detect_banned_legacy_persistence_symbol("RelocatableStateArena::open()"),
        Some("RelocatableStateArena")
    );
    assert!(
        hygiene::detect_banned_legacy_persistence_symbol("Frame0File::boot_into_replica").is_none()
    );
    assert!(hygiene::detect_banned_legacy_persistence_symbol("MyRelocSceneNodeHelper").is_none());

    let memmap_json = format!(
        r#"{{
        "version": 1, "workspace_root": "/repo", "target_directory": "/repo/target",
        "workspace_members": [
            "path+file:///repo/packages/core/engine#0.1.0",
            "path+file:///repo/packages/tools/devtool#0.1.0"
        ],
        "packages": [
            {{
                "id": "path+file:///repo/packages/core/engine#0.1.0", "name": "nativeview-engine", "version": "0.1.0",
                "manifest_path": "/repo/packages/core/engine/Cargo.toml", "targets": {t_eng}, "features": {{}},
                "dependencies": [
                    {{"name": "helper-crate", "req": "^0.1", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null}}
                ]
            }},
            {{
                "id": "path+file:///repo/packages/tools/devtool#0.1.0", "name": "nativeview-devtool", "version": "0.1.0",
                "manifest_path": "/repo/packages/tools/devtool/Cargo.toml", "targets": {t_dx}, "features": {{}},
                "dependencies": [
                    {{"name": "hotpatch-lib", "req": "^0.7", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null}}
                ]
            }},
            {{
                "id": "registry+https://github.com/rust-lang/crates.io-index#helper-crate@0.1.0", "name": "helper-crate", "version": "0.1.0",
                "manifest_path": "/cargo/helper-crate/Cargo.toml", "targets": {t_hlp}, "features": {{}},
                "dependencies": [
                    {{"name": "memmap2", "req": "^0.9", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null}}
                ]
            }},
            {{
                "id": "registry+https://github.com/rust-lang/crates.io-index#hotpatch-lib@0.7.0", "name": "hotpatch-lib", "version": "0.7.0",
                "manifest_path": "/cargo/hotpatch-lib/Cargo.toml", "targets": {t_sub}, "features": {{}},
                "dependencies": [
                    {{"name": "memmap2", "req": "^0.9", "kind": null, "optional": false, "uses_default_features": true, "features": [], "target": null}}
                ]
            }},
            {{"id": "registry+https://github.com/rust-lang/crates.io-index#memmap2@0.9.0", "name": "memmap2", "version": "0.9.0", "manifest_path": "/cargo/memmap2/Cargo.toml", "targets": {t_mm}, "features": {{}}, "dependencies": []}}
        ],
        "resolve": {{
            "nodes": [
                {{
                    "id": "path+file:///repo/packages/core/engine#0.1.0",
                    "dependencies": ["registry+https://github.com/rust-lang/crates.io-index#helper-crate@0.1.0"],
                    "deps": [{{"name": "helper_crate", "pkg": "registry+https://github.com/rust-lang/crates.io-index#helper-crate@0.1.0", "dep_kinds": [{{"kind": null, "target": null}}]}}]
                }},
                {{
                    "id": "path+file:///repo/packages/tools/devtool#0.1.0",
                    "dependencies": ["registry+https://github.com/rust-lang/crates.io-index#hotpatch-lib@0.7.0"],
                    "deps": [{{"name": "hotpatch_lib", "pkg": "registry+https://github.com/rust-lang/crates.io-index#hotpatch-lib@0.7.0", "dep_kinds": [{{"kind": null, "target": null}}]}}]
                }},
                {{
                    "id": "registry+https://github.com/rust-lang/crates.io-index#helper-crate@0.1.0",
                    "dependencies": ["registry+https://github.com/rust-lang/crates.io-index#memmap2@0.9.0"],
                    "deps": [{{"name": "memmap2", "pkg": "registry+https://github.com/rust-lang/crates.io-index#memmap2@0.9.0", "dep_kinds": [{{"kind": null, "target": null}}]}}]
                }},
                {{
                    "id": "registry+https://github.com/rust-lang/crates.io-index#hotpatch-lib@0.7.0",
                    "dependencies": ["registry+https://github.com/rust-lang/crates.io-index#memmap2@0.9.0"],
                    "deps": [{{"name": "memmap2", "pkg": "registry+https://github.com/rust-lang/crates.io-index#memmap2@0.9.0", "dep_kinds": [{{"kind": null, "target": null}}]}}]
                }},
                {{"id": "registry+https://github.com/rust-lang/crates.io-index#memmap2@0.9.0", "dependencies": [], "deps": []}}
            ]
        }}
    }}"#,
        t_eng = lib_target("nativeview_engine", "/repo/packages/core/engine"),
        t_dx = lib_target("nativeview_devtool", "/repo/packages/tools/devtool"),
        t_hlp = lib_target("helper_crate", "/cargo/helper-crate"),
        t_sub = lib_target("hotpatch_lib", "/cargo/hotpatch-lib"),
        t_mm = lib_target("memmap2", "/cargo/memmap2"),
    );
    let mm_graph = PackageGraph::from_json(&memmap_json).expect("valid memmap2 synthetic graph");
    let mm_v = dag::check_no_memmap2_dep(&mm_graph);
    assert!(
        mm_v.iter()
            .any(|v| v.snippet == "nativeview-engine -> helper-crate -> memmap2"),
        "transitive memmap2 in packages/core/engine must fail check_no_memmap2_dep: {mm_v:?}"
    );
    assert!(
        !mm_v.iter().any(|v| v.snippet.contains("nativeview-devtool")),
        "transitive memmap2 outside core/headless/web must not false-positive: {mm_v:?}"
    );
    assert!(bench::check_bench_not_stub("fn main() {}").is_some());
    assert!(
        bench::check_bench_not_stub(
            "use std::hint::black_box; fn b(c: &mut Criterion) { let _ = 1; }"
        )
        .is_some(),
        "unused black_box import without call must fail anti-stub check"
    );
    assert!(
        bench::check_bench_not_stub(
            "use std::hint::black_box; fn b(c: &mut Criterion) { black_box(1); }"
        )
        .is_none()
    );

    // Multi-file benchmark group: both files have inner doc comments + inner `#![allow(dead_code)]`.
    let bench_main = "//! Main bench\n#![allow(dead_code)]\nmod sub;\ncriterion_main!(benches);\n";
    let bench_sub = "//! Sub bench\n#![allow(dead_code)]\nuse std::hint::black_box;\nfn run() { black_box(42); }\n";
    assert!(
        bench::check_bench_group_not_stub(&[("main.rs", bench_main), ("sub.rs", bench_sub)])
            .is_none(),
        "multi-file benchmark with inner attrs in each file must parse and pass"
    );
    assert!(
        bench::check_bench_group_not_stub(&[("main.rs", "fn broken(")])
            .is_some_and(|msg| msg.contains("Failed to parse")),
        "unparseable benchmark file must fail loudly"
    );
}

