//! Restored active / staged scanners, generated banners, scene ABI and platform purity.

use super::*;

#[test]
fn unit_dom_access_scanner_flags_reads_ufcs_macros_inline_js_and_module_core_writes() {
    let src = r#"
#[wasm_bindgen(inline_js = "export function f(el) { return el.getAttribute('x'); }")]
extern "C" { fn f(el: &web_sys::Element) -> String; }
fn sync(el: &web_sys::Element, node: &web_sys::Node) {
    let _ = el.get_attribute("class");
    let _ = el.has_attribute("x");
    let _ = node.node_value();
    let _ = el.tag_name();
    let _ = el.class_list().contains("x");
    let _ = node.first_child();
    let _ = web_sys::Element::get_attribute(el, "y");
    let _ = format!("{:?}", el.text_content());
    el.set_attribute("class", "a");
    let _ = el.style().set_property("width", "1px");
    let _ = row.style().is_linear();
    let _ = slot_data.inner_html(node_id);
    let _ = sys.tag_name(store, node_id);
    let _ = store.first_child(node_id);
    let _ = row.id();
}
fn attach_into(el: &web_sys::Element) { let _ = el.get_attribute("scope"); }
#[cfg(test)]
mod tests { fn t(el: &web_sys::Element) { let _ = el.get_attribute("x"); } }
"#;
    let ast = syn::parse_file(src).unwrap();
    let lines = |rel: &str| {
        let mut v = Vec::new();
        dom_readback::scan_dom_access(rel, src, &ast, &mut v);
        v.into_iter().map(|x| x.line).collect::<Vec<_>>()
    };
    // `attach_into` is an allowed read in wasm/dom.rs only.
    assert_eq!(lines("packages/backends/web/src/wasm/dom.rs"), vec![2, 5, 6, 7, 8, 9, 10, 11, 12]);
    assert_eq!(lines("packages/backends/web/src/wasm/element.rs"), vec![2, 5, 6, 7, 8, 9, 10, 11, 12, 21]);
    // Module systems additionally may not write core-owned state: `class_list()` (line 9 twice),
    // `setAttribute("class")` (13), CSSOM `style()` writes (14); a row's `style()` is no write.
    let module = lines("packages/modules/x/web/src/lib.rs");
    assert_eq!(module, vec![2, 5, 6, 7, 8, 9, 9, 10, 11, 12, 13, 14, 21]);
    // Hydration and event code read browser state by design.
    assert!(lines("packages/backends/web/src/hydrate/wasm.rs").is_empty());
}

#[test]
fn unit_restored_active_and_staged_scanners_positive_and_negative() {
    let inner_test_src = "#![cfg(test)]\npub const BAD_SCHEMA_HASH: u64 = 0x1234;\npub fn write_css() {}\npub fn hot() { let _ = std::str::from_utf8(b\"x\"); let _ = x.downcast_ref::<u32>(); }";
    let inner_ast = syn::parse_file(inner_test_src).unwrap();
    let mut v = Vec::new();
    ast_layout::scan_hardcoded_schema_hashes("a.rs", inner_test_src, &inner_ast, &mut v);
    purity::scan_platform_purity(
        "packages/core/abi/src/a.rs",
        inner_test_src,
        &inner_ast,
        &mut v,
    );
    hot_path::scan_hot_path_ast(
        "packages/core/store/src/a.rs",
        inner_test_src,
        &inner_ast,
        true,
        &mut v,
    );
    hot_path::scan_downcast_ref_ast(
        "packages/backends/web/src/a.rs",
        inner_test_src,
        &inner_ast,
        &mut v,
    );
    assert!(
        v.is_empty(),
        "inner #![cfg(test)] must skip entire file: {v:?}"
    );

    let nested_hash = "mod inner { impl Foo { const MY_SCHEMA_HASH: u64 = 0xDEAD_BEEF; } }";
    let nested_ast = syn::parse_file(nested_hash).unwrap();
    let mut vh = Vec::new();
    ast_layout::scan_hardcoded_schema_hashes("a.rs", nested_hash, &nested_ast, &mut vh);
    assert_eq!(
        vh.len(),
        1,
        "expected nested impl SCHEMA_HASH violation: {vh:?}"
    );

    let web_src = "impl WebBackend { pub fn new() { #[cfg(feature = \"camera\")] let _ = 1; } }";
    let web_ast = syn::parse_file(web_src).unwrap();
    let mut vw = Vec::new();
    assert!(dag::scan_web_backend_ast(
        "web.rs", web_src, &web_ast, &mut vw
    ));
    assert_eq!(vw.len(), 1, "expected camera cfg violation: {vw:?}");

    let hot_src = r#"
        fn new() { let _ = String::new(); let _ = std::str::from_utf8(b"ok"); }
        fn hot_step(b: &[u8]) {
            debug_assert!(std::str::from_utf8(b).is_ok());
            let _ = std::str::from_utf8(b);
            let _ = format!("hi");
        }
    "#;
    let hot_ast = syn::parse_file(hot_src).unwrap();
    let mut vhot = Vec::new();
    hot_path::scan_hot_path_ast(
        "packages/core/store/src/store/mod.rs",
        hot_src,
        &hot_ast,
        true,
        &mut vhot,
    );
    assert_eq!(
        vhot.len(),
        2,
        "expected from_utf8 + format! violations only in allowlisted store/mod.rs: {vhot:?}"
    );

    let non_allow_src = "fn new() { let _ = format!(\"alloc\"); }";
    let non_allow_ast = syn::parse_file(non_allow_src).unwrap();
    let mut v_non_allow = Vec::new();
    hot_path::scan_hot_path_ast(
        "packages/core/store/src/str_arena.rs",
        non_allow_src,
        &non_allow_ast,
        true,
        &mut v_non_allow,
    );
    assert_eq!(
        v_non_allow.len(),
        1,
        "arbitrary fn new() must not be exempted: {v_non_allow:?}"
    );

    let trait_src = "trait T { fn try_str(&self) -> Option<&str>; }\nfn hot(b: &[u8]) { let _ = std::str::from_utf8(b); }";
    let trait_ast = syn::parse_file(trait_src).unwrap();
    let mut v_trait = Vec::new();
    hot_path::scan_hot_path_ast(
        "packages/core/store/src/span_pool.rs",
        trait_src,
        &trait_ast,
        true,
        &mut v_trait,
    );
    assert_eq!(
        v_trait.len(),
        1,
        "trait decl must not exempt next fn: {v_trait:?}"
    );

    // Per-node downcast_ref AST check (catches method w/ and w/o turbofish + Any::downcast_ref, skips #[cfg(test)]).
    let dc_src = r#"
        fn prod(a: &dyn std::any::Any) {
            let _ = a.downcast_ref::<u32>();
            let _: Option<&u32> = a.downcast_ref();
            let _ = std::any::Any::downcast_ref::<u32>(a);
        }
        #[cfg(test)]
        fn ok_in_test(a: &dyn std::any::Any) { let _ = a.downcast_ref::<u32>(); }
    "#;
    let dc_ast = syn::parse_file(dc_src).unwrap();
    let mut vdc = Vec::new();
    hot_path::scan_downcast_ref_ast("packages/backends/web/src/x.rs", dc_src, &dc_ast, &mut vdc);
    assert_eq!(
        vdc.len(),
        3,
        "expected 3 prod downcast_ref violations only: {vdc:?}"
    );

    assert!(hot_path::line_has_fnv1a("use fnv::FnvHashMap;"));
    assert!(hot_path::line_has_fnv1a(
        "const OFFSET: u64 = 0xcbf2_9ce4_8422_2325;"
    ));
    assert!(!hot_path::line_has_fnv1a("use nativeview_hash::xxh64;"));

    let tbl_src = r#"
        #[derive(NvTable)]
        pub struct BadTable {
            #[bits(16)] pub small: u16,
            #[default(u32::MAX)] pub sentinel: u32,
            pub has_color: bool,
            pub color: u32,
        }
        pub enum BadAlign { Unset, Left }
        pub const SET_COLOR: u32 = 1;
        #[repr(C)] pub struct Pod { pub x: u32 }
        impl Pod { pub fn encode_bytes(&self) {} }
    "#;
    let tbl_ast = syn::parse_file(tbl_src).unwrap();
    let mut vt = Vec::new();
    purity::scan_table_and_codec_hygiene(
        "packages/core/tables/src/t.rs",
        tbl_src,
        &tbl_ast,
        &mut vt,
    );
    assert_eq!(
        vt.len(),
        6,
        "expected bits + default + split bool + Unset + SET_ + encode_bytes: {vt:?}"
    );

    // Dart 53-bit codegen check: every line alone, `true` = must be flagged.
    for (line, unsafe_) in [
        ("const int H = 0x1234567890ABCDEF;", true),
        ("const int W = 0x12345678901234;", true),
        ("static const int A = 0x{hash:016X};", true),
        ("static const int B = 0x{hash:X};", true),
        ("static const int C = 0x{hash};", true),
        ("final int D = 0x{lo:08X} + 0x{hi:x};", true),
        ("static const int U = 0X{h:016X};", true),
        ("const int E = 0x{hi:08X}{lo:08X};", true),
        ("const int F = 0x{hi:08X}00000000;", true),
        ("const int G = {h:#018X};", true),
        ("const int I = {h:#x};", true),
        ("const int J = 0x{h:016X}; // not BigInt", true),
        ("const int L = 0x1234567890ABCDEF; // BigInt.parse elsewhere", true),
        ("const int L2 = 0x1234567890ABCDEF; /* BigInt */", true),
        ("const int L3 = /* BigInt */ 0x{h:016X};", true),
        ("const int T = 0x10000000{lo:08X};", true),
        ("const int V = 0x{hi:08X}_{lo:08X};", true),
        ("const int X = {h:>#018X};", true),
        ("const int Y = {h:0<#018x};", true),
        (r#"w(out, "const int A = 0x{a:08X}; // 0x{wide:016X} inside the emitted text");"#, true),
        (r#"w(out, "// head\nconst int ID = 0x{id:016X};");"#, true),
        (r#"w(out, "const url = 'https://x.dev'; const int ID = 0x{id:016X};");"#, true),
        (r##"w(out, r#"const int R = 0x{r:016X}; " // "x"#); // BigInt"##, true),
        (r##"w(out, cr#"const int C = 0x{c:016X}; " // "x"#); // BigInt"##, true),
        (r#"w(out, cr"const int C2 = 0x{c:016X}; \"); // BigInt"#, true),
        (r#"if cond { w(out, "const int A = 0x{a:016X};"); }"#, true),
        (r#"fn f<'a>(x: &'a str) { w(out, "const int Q = 0x{q:016X};"); }"#, true),
        (r#"if cond { w(out, "const int A = 0x{a:08X}; const int B = 0x{b:X};"); }"#, true),
        (r#"w(out, "const int Z = 0x{z:016X};", '"'); // BigInt"#, true),
        ("  static const int interfaceId = 0x{interface_id:08X};", false),
        ("const int K = 0x{k:04x};", false),
        ("const int S = 0x{s:02X};", false),
        ("const int M = {m:#010X};", false),
        ("const int M2 = {m:>#010X};", false),
        (r#"if cond { w(out, "const int A = 0x{a:08X};"); }"#, false),
        ("const int M3 = 0x{m:08X}; /* 0x{wide:016X} */", false),
        (r#"w(out, "const String u = 'https://x.dev/{path}';"); // 0x{wide:016X}"#, false),
        (r#"fn f<'a>(x: &'a str) { w(out, "const int Q = 0x{q:08X};"); } // 0x{h:016X}"#, false),
        ("const int Q = 0x{id:08X}; // 0x{wide:016X} in a comment", false),
        ("const int N = 0x1234567890123;", false),
        ("const String name = '{label}';", false),
        ("const int R = 0x{{literal}};", false),
        ("final h = BigInt.parse('0x{hash:016X}');", false),
        ("final BigInt H = BigInt.parse('1234567890ABCDEF', radix: 16); // 0x1234567890ABCDEF", false),
    ] {
        let mut vd = Vec::new();
        codegen_53bit::scan_dart_53bit_safety("dart/a.rs", line, &mut vd);
        assert_eq!(vd.len(), usize::from(unsafe_), "{line}: {vd:?}");
    }
    // Block comments and strings span lines: line 2 ends a comment (its `BigInt` is no exemption),
    // line 4 is inside a string opened on line 3 (its `//` is emitted text, not a comment).
    let mut vd = Vec::new();
    codegen_53bit::scan_dart_53bit_safety(
        "dart/a.rs",
        "/* a\n BigInt */ const int A = 0x{a:016X};\nw(out, \"head\n// x const int B = 0x{b:016X};\");\nconst int C = 0x{c:08X}; /* 0x{w:016X}\n0x{w:016X} */",
        &mut vd,
    );
    assert_eq!(vd.iter().map(|v| v.line).collect::<Vec<_>>(), [2, 4], "{vd:?}");

    let mut vts_bad = Vec::new();
    codegen_53bit::scan_ts_53bit_safety(
        "typescript/a.rs",
        "const id = Number(view.getBigUint64(0, true));\nconst signed = Number(view.getBigInt64(0, true));\nconst x = hi * 4294967296 + lo;\nconst y = hi << 32;",
        &mut vts_bad,
    );
    assert_eq!(
        vts_bad.len(),
        4,
        "expected 4 TS 53-bit violations: {vts_bad:?}"
    );

    let mut vts_ok = Vec::new();
    codegen_53bit::scan_ts_53bit_safety(
        "typescript/a.rs",
        "const id: bigint = view.getBigUint64(0, true);\nconst hi = BigInt(h) << 32n;\nconst lo = view.getUint32(0, true); // Number(getBigUint64) would lose bits",
        &mut vts_ok,
    );
    assert!(vts_ok.is_empty(), "safe BigInt TS must pass: {vts_ok:?}");
    let mut vts_comment = Vec::new();
    codegen_53bit::scan_ts_53bit_safety("typescript/a.rs", "const y = hi << 32; // BigInt", &mut vts_comment);
    assert_eq!(vts_comment.len(), 1, "a comment cannot exempt a line: {vts_comment:?}");

    // Multi-platform guppy CargoSet catches optional third-party features & macOS-only edges.
    let multi_json = format!(
        r#"{{
        "version": 1, "workspace_root": "/repo", "target_directory": "/repo/target",
        "workspace_members": ["path+file:///repo/packages/core/foo#0.1.0"],
        "packages": [
            {{
                "id": "path+file:///repo/packages/core/foo#0.1.0", "name": "nv-foo", "version": "0.1.0",
                "manifest_path": "/repo/packages/core/foo/Cargo.toml", "targets": {t_foo},
                "features": {{"opt": ["third-party/json"]}},
                "dependencies": [
                    {{"name": "third-party", "req": "^1", "kind": null, "optional": false, "uses_default_features": false, "features": [], "target": "cfg(target_os = \"macos\")"}}
                ]
            }},
            {{
                "id": "registry+https://github.com/rust-lang/crates.io-index#third-party@1.0.0", "name": "third-party", "version": "1.0.0",
                "manifest_path": "/cargo/third-party/Cargo.toml", "targets": {t_tp},
                "features": {{"json": ["dep:serde_json"]}},
                "dependencies": [
                    {{"name": "serde_json", "req": "^1", "kind": null, "optional": true, "uses_default_features": true, "features": [], "target": null}}
                ]
            }},
            {{"id": "registry+https://github.com/rust-lang/crates.io-index#serde_json@1.0.0", "name": "serde_json", "version": "1.0.0", "manifest_path": "/cargo/serde_json/Cargo.toml", "targets": {t_sj}, "features": {{}}, "dependencies": []}}
        ],
        "resolve": {{
            "nodes": [
                {{
                    "id": "path+file:///repo/packages/core/foo#0.1.0",
                    "dependencies": ["registry+https://github.com/rust-lang/crates.io-index#third-party@1.0.0"],
                    "deps": [{{"name": "third_party", "pkg": "registry+https://github.com/rust-lang/crates.io-index#third-party@1.0.0", "dep_kinds": [{{"kind": null, "target": "cfg(target_os = \"macos\")"}}]}}]
                }},
                {{
                    "id": "registry+https://github.com/rust-lang/crates.io-index#third-party@1.0.0",
                    "dependencies": ["registry+https://github.com/rust-lang/crates.io-index#serde_json@1.0.0"],
                    "deps": [{{"name": "serde_json", "pkg": "registry+https://github.com/rust-lang/crates.io-index#serde_json@1.0.0", "dep_kinds": [{{"kind": null, "target": null}}]}}]
                }},
                {{"id": "registry+https://github.com/rust-lang/crates.io-index#serde_json@1.0.0", "dependencies": [], "deps": []}}
            ]
        }}
    }}"#,
        t_foo = lib_target("nv_foo", "/repo/packages/core/foo"),
        t_tp = lib_target("third_party", "/cargo/third-party"),
        t_sj = lib_target("serde_json", "/cargo/serde_json"),
    );
    let multi_graph = PackageGraph::from_json(&multi_json).expect("valid multi-platform graph");
    let v_sj = dag::check_zero_serde_json(&multi_graph);
    assert!(
        v_sj.iter()
            .any(|x| x.snippet.contains("nv-foo -> third-party -> serde_json")),
        "CargoSet must catch macOS-gated optional third-party serde_json: {v_sj:?}"
    );
}

#[test]
fn unit_generated_banner_naming_exempts_codegen_templates() {
    use nativeview_arch_invariants::hygiene::misnamed_generated_banner;
    let banner = "/* @generated by nativeview-codegen. DO NOT EDIT. */\n#pragma once\n";
    assert_eq!(misnamed_generated_banner("packages/core/codegen/templates/c/nv_abi.h", banner), None);
    assert_eq!(misnamed_generated_banner("packages/core/host-cxx/include/nv/generated/nv_abi.generated.h", banner), None);
    assert_eq!(misnamed_generated_banner("packages/core/host-java/src/main/java/io/github/nativeview/host/generated/NvAbi.java", "// @generated\n"), None);
    assert_eq!(misnamed_generated_banner("hosts/x/nv_abi.h", banner), Some((1, "/* @generated by nativeview-codegen. DO NOT EDIT. */")));
    assert_eq!(misnamed_generated_banner("hosts/x/plain.h", "#pragma once\n"), None);
}

#[test]
fn single_scene_abi_detects_retired_symbols_and_bridge_tokens() {
    use nativeview_arch_invariants::scene_abi_guard::detect_retired_scene_reference;
    assert_eq!(detect_retired_scene_reference("let n: NvRenderNode = x;"), Some("NvRenderNode"));
    assert_eq!(detect_retired_scene_reference("#include <nv_scene_abi.h> // NvSceneBuffer"), Some("NvSceneBuffer"));
    assert_eq!(detect_retired_scene_reference("cmake -S cxx/nv-fabric-bridge -B b"), Some("nv_fabric_bridge"));
    assert_eq!(detect_retired_scene_reference("target_link_libraries(x NV_FABRIC_BRIDGE)"), Some("nv_fabric_bridge"));
    assert_eq!(detect_retired_scene_reference("nv_fabric_host_create(cfg);"), Some("nv_fabric_host"));
    assert_eq!(detect_retired_scene_reference("class NvFabricHost {};"), Some("nv_fabric_host"));
    assert_eq!(detect_retired_scene_reference("struct NvFabricBridge {};"), Some("nv_fabric_bridge"));
    assert_eq!(detect_retired_scene_reference("let x = nv_render_node_size;"), Some("nv_render_node"));
    assert_eq!(detect_retired_scene_reference("const NvFrameStats* s;"), Some("NvFrameStats"));
    assert_eq!(detect_retired_scene_reference("const m = new SceneMirror();"), Some("SceneMirror"));
    assert_eq!(detect_retired_scene_reference("m.nv_web_scene_view_ptr"), Some("nv_web_scene_view_ptr"));
    // Identifier boundaries: the canonical names and look-alikes pass.
    assert_eq!(detect_retired_scene_reference("const NvSceneView* v; SceneReader r;"), None);
    assert_eq!(detect_retired_scene_reference("MyNvRenderNodeish x;"), None);
    assert_eq!(detect_retired_scene_reference("NvRuntimeSceneViews"), None);
    // Runtime-prefixed reader names retired in Slice 2B-5 (the runtime ABI's own
    // `NvRuntimeSceneAcquire*` typedefs are different identifiers and pass).
    assert_eq!(detect_retired_scene_reference("final r = readRuntimeScene(v);"), Some("readRuntimeScene"));
    assert_eq!(detect_retired_scene_reference("extension V: RuntimeSceneViewABI {}"), Some("RuntimeSceneViewABI"));
    assert_eq!(detect_retired_scene_reference("let s: NvRuntimeScene"), Some("NvRuntimeScene"));
    assert_eq!(detect_retired_scene_reference("typedef NvRuntimeSceneAcquireNative = x;"), None);
}

#[test]
fn unit_platform_purity_flags_css_html_formatters_and_motion_in_core_only() {
    let scan = |rel: &str, src: &str| {
        let ast = syn::parse_file(src).expect("parse");
        let mut v = Vec::new();
        purity::scan_platform_purity(rel, src, &ast, &mut v);
        v
    };
    for bad in [
        "pub fn write_css_into(out: &mut String) {}",
        "impl X { pub const fn as_css(self) -> &'static str { \"\" } }",
        "impl X { pub const fn as_html_type(self) -> &'static str { \"\" } }",
        "impl X { pub const fn to_css_keyword(&self) -> &'static str { \"\" } }",
        "pub trait Fmt { fn format_css(&self); }",
        "pub fn parse_box_shadow(raw: &str) {}",
        "pub mod motion {}",
        "pub struct S { clock: MotionClock }",
    ] {
        assert_eq!(scan("packages/core/interop/src/a.rs", bad).len(), 1, "core must flag: {bad}");
        assert!(scan("packages/backends/web/src/a.rs", bad).is_empty(), "backends may: {bad}");
    }
    assert_eq!(scan("packages/core/engine/src/motion.rs", "").len(), 1, "motion-named core file");
    for good in [
        "pub fn whatwg_token() {}",
        "pub struct ReducedMotion(bool);",
        "#[cfg(test)] mod tests { fn write_css() {} }",
    ] {
        assert!(scan("packages/core/tables/src/a.rs", good).is_empty(), "allowed: {good}");
    }
}

#[test]
fn unit_zero_overhead_component_dispatch_flags_linear_scans_and_node_slot_maps() {
    let scan = |src: &str| {
        let ast = syn::parse_file(src).expect("parse");
        let mut v = Vec::new();
        hot_path::scan_zero_overhead_component_dispatch_ast("packages/backends/skia/src/a.rs", src, &ast, &mut v);
        v
    };
    for bad in [
        "fn f() -> bool { self.table_registry.iter().any(|s| s.ok()) }",
        "fn f() -> bool { self.table_registry.iter().iter().any(|s| s.ok()) }",
        "fn f() -> bool { self.registry.systems.iter().any(|s| s.watches_slot(slot)) }",
        "fn f() -> bool { plugins.iter().any(|s| store.has_slot(id, s.slot())) }",
        "fn f() { let _ = self.table_registry.iter().find(|s| s.slot() == slot); }",
        "fn f() { let _ = self.plugin_registry.iter().filter(|s| s.ok()).count(); }",
        "fn f() { let _ = self.web_registry.iter().position(|s| s.ok()); }",
        "fn f() { self.skia_registry.iter().for_each(|s| s.reset()); }",
        "fn f() { for s in self.table_registry.iter() { if store.has_slot(id, s.slot()) { return; } } }",
        "fn f() { for s in plugins.iter() { let _ = s.slot(); } }",
        "struct S { slot_attrs: HashMap<(NodeId, TableSlot), Vec<u32>> }",
        "type M = std::collections::HashMap<(TableSlot, NodeId), String>;",
        "struct S { seen: HashSet<(NodeId, TableSlot)> }",
        "struct S { seen: FxHashSet<(TableSlot, NodeId)> }",
        "struct S { map: FxHashMap<(NodeId, TableSlot), u64> }",
        "struct S { set: BTreeSet<(TableSlot, NodeId)> }",
    ] {
        assert_eq!(scan(bad).len(), 1, "must flag: {bad}");
    }
    for good in [
        "fn f() -> bool { self.table_registry.has_foreground_on(store, id) }",
        "struct S { attrs: HashMap<NodeId, Vec<(String, String)>> }",
        "struct S { committed: HashMap<NodeId, u128> }",
        "fn f(items: &[u32]) -> bool { items.iter().any(|&x| x == 0) }",
        "fn f() -> bool { self.font_registry.iter().any(|f| f.loaded()) }",
        "fn f() -> bool { self.external_frames_registry.iter().any(|f| f.ready()) }",
        "fn f() { for s in self.table_registry.iter() { s.reset(); } }",
        "#[cfg(test)] mod tests { fn ok() { let _: HashMap<(NodeId, TableSlot), u8>; let _ = registry.iter().any(|_| true); } }",
    ] {
        assert!(scan(good).is_empty(), "must allow: {good}");
    }
}

