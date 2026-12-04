//! `[INV:scene-facts-registered]`: every per-frame fact a host reads from the runtime is declared
//! once in `nativeview_abi::SceneFact`, published by the runtime through one exhaustive `match`, and read
//! by all five host `SceneReader`s only through generated accessors (`nv codegen abi`).

use nativeview_abi::SceneFact;
use nativeview_arch_invariants::{assert_no_violations, repo_index, scene_facts_guard};
use nativeview_codegen::generate_abi_files;

/// How one host language spells the accessor id of fact `name`.
type Spelling = fn(&str) -> String;

/// The generated fact file of each host language and how it spells fact `name`.
const READERS: [(&str, Spelling); 5] = [
    ("packages/core/host-cxx/include/nv/generated/nv_scene_facts.generated.hpp", |n| {
        format!("SCENE_FACT_{}_ID", n.to_ascii_uppercase())
    }),
    ("packages/core/host-swift/Sources/NativeViewHost/SceneFacts.generated.swift", |n| format!("{}Id", camel(n))),
    ("packages/core/host-java/src/main/java/io/github/nativeview/host/generated/NvSceneFacts.java", |n| {
        format!("NvJniFrame.S_FACT_{}", n.to_ascii_uppercase())
    }),
    ("packages/core/host-dart/lib/src/generated/scene_facts.generated.dart", |n| {
        let c = camel(n);
        format!("sceneFact{}{}IdLo", c[..1].to_ascii_uppercase(), &c[1..])
    }),
    ("packages/core/host-ts/src/generated/scene_facts.generated.ts", |n| {
        format!("SCENE_FACT_{}_ID", n.to_ascii_uppercase())
    }),
];

fn camel(snake: &str) -> String {
    let mut out = String::new();
    for (i, part) in snake.split('_').enumerate() {
        if i == 0 {
            out.push_str(part);
        } else {
            out.push_str(&part[..1].to_ascii_uppercase());
            out.push_str(&part[1..]);
        }
    }
    out
}

/// Enforces [INV:scene-facts-registered]: `nv codegen abi` emits a fact accessor for every
/// registered `SceneFact` in each of the five host languages, and each hand-written
/// `SceneReader` validates the table through its generated resolver.
#[test]
fn every_registered_scene_fact_reaches_all_five_readers() {
    let files = generate_abi_files().expect("nv codegen abi");
    for (path, spell) in READERS {
        let file = files
            .iter()
            .find(|f| f.relative_path == path)
            .unwrap_or_else(|| panic!("[INV:scene-facts-registered] codegen emits no {path}"));
        for fact in SceneFact::ALL {
            let name = spell(fact.name());
            assert!(
                file.content.contains(&name),
                "[INV:scene-facts-registered] {path} has no accessor for {fact:?} (`{name}`)"
            );
        }
    }
}


/// Enforces [INV:scene-facts-registered] over the live sources: the `scene_facts!` registry is the
/// compiled one (same variants, names and order as `SceneFact::ALL`), the runtime derives each fact
/// in one `source` arm, nothing else spells a fact identity, and every hand-written reader resolves
/// the table through its generated resolver.
#[test]
fn scene_facts_are_declared_once_and_published_exhaustively() {
    let idx = repo_index();
    let registry = idx.parse_rust(scene_facts_guard::REGISTRY).expect("registry parses");
    let entries = scene_facts_guard::registry_entries(&registry.ast).expect("scene_facts! invocation");
    let compiled: Vec<(String, String)> = SceneFact::ALL.iter().map(|f| (format!("{f:?}"), f.name().to_owned())).collect();
    let parsed: Vec<(String, String)> = entries.iter().map(|e| (e.variant.clone(), e.name.clone())).collect();
    assert_eq!(parsed, compiled, "[INV:scene-facts-registered] the guard reads the registry the runtime compiles");
    for (e, f) in entries.iter().zip(SceneFact::ALL) {
        assert_eq!(e.id(), f.id(), "[INV:scene-facts-registered] the guard derives {} like the registry", e.name);
    }
    assert_no_violations(
        "Scene facts declared once, published exhaustively, read through generated accessors ([INV:scene-facts-registered])",
        &scene_facts_guard::check_scene_facts_registered(idx),
    );
}

fn parse(src: &str) -> syn::File {
    syn::parse_file(src).expect("fixture parses")
}

const REGISTRY_FIXTURE: &str = r#"
scene_facts! {
    /// a
    Alpha { name: "alpha", shape: Scalar, elem: NodeId, doc: "a", },
    Beta { name: "beta", shape: PerNode, elem: U8 { max: 3 }, doc: "b", },
}
"#;

/// Mutation test for [INV:scene-facts-registered]: a duplicated variant or name, a missing or
/// doubled publisher arm, a wildcard / or-pattern arm, and a hand-written fact id in a host source
/// (full id, either 32-bit half, hex with a type suffix or decimal) are each caught; a clean
/// registry and publisher, a longer number containing an id and an identifier are not.
#[test]
fn scene_fact_guard_mutations() {
    let entries = scene_facts_guard::registry_entries(&parse(REGISTRY_FIXTURE)).expect("entries");
    assert_eq!(entries.iter().map(|e| e.variant.as_str()).collect::<Vec<_>>(), ["Alpha", "Beta"]);
    assert!(scene_facts_guard::registry_violations(&entries).is_empty());
    let doubled = scene_facts_guard::registry_entries(&parse(&REGISTRY_FIXTURE.replace("Beta { name: \"beta\"", "Alpha { name: \"alpha\""))).expect("entries");
    assert_eq!(scene_facts_guard::registry_violations(&doubled).len(), 2, "duplicate variant and name");
    assert!(scene_facts_guard::registry_entries(&parse("fn f() {}")).is_err(), "no registry invocation");

    let publisher = |arms: &str| scene_facts_guard::publisher_violations(&parse(&format!("fn source(f: SceneFact) -> u8 {{ match f {{ {arms} }} }}")), &entries);
    assert!(publisher("SceneFact::Alpha => 0, SceneFact::Beta => 1,").is_empty());
    assert_eq!(publisher("SceneFact::Alpha => 0,").len(), 1, "missing arm");
    assert_eq!(publisher("SceneFact::Alpha => 0, SceneFact::Alpha => 1, SceneFact::Beta => 2,").len(), 1, "doubled arm");
    assert!(!publisher("SceneFact::Alpha => 0, _ => 1,").is_empty(), "wildcard");
    assert!(!publisher("SceneFact::Alpha | SceneFact::Beta => 0,").is_empty(), "or-pattern");
    assert_eq!(scene_facts_guard::publisher_violations(&parse("fn other() {}"), &entries).len(), 1, "no source fn");

    let id = entries[0].id();
    let host = |text: String| scene_facts_guard::host_fact_literal_violations("hosts/x/Reader.kt", &text, &entries).len();
    assert_eq!(host(format!("val id = 0x{id:x}uL")), 1, "full hex id with a suffix");
    assert_eq!(host(format!("const lo = 0x{:X};", id & 0xFFFF_FFFF)), 1, "upper-case low half");
    assert_eq!(host(format!("const hi = {};", id >> 32)), 1, "decimal high half");
    assert_eq!(host(format!("val x = 0x{id:x}0")), 0, "a longer number");
    assert_eq!(host(format!("val x = f0x{id:x}")), 0, "inside an identifier");
    assert_eq!(host("val x = SceneFacts.alphaId".into()), 0, "a generated accessor");

    // Extracted backends under `packages/backends/` and packs under `packages/packs/` are covered
    // like `hosts/` (generated skipped).
    assert!(scene_facts_guard::is_hand_written_host_source("packages/backends/apple/NativeViewAppleHost.mm"));
    assert!(scene_facts_guard::is_hand_written_host_source("packages/backends/skia-desktop/src/window.rs"));
    assert!(scene_facts_guard::is_hand_written_host_source("packages/backends/compose/src/NvSurface.kt"));
    assert!(scene_facts_guard::is_hand_written_host_source("packages/packs/standard-flutter/lib/src/standard_painters.dart"));
    assert!(scene_facts_guard::is_hand_written_host_source("packages/packs/standard-swift/Sources/NativeViewStandardSwift/NvStandardComponents.swift"));
    assert!(!scene_facts_guard::is_hand_written_host_source("packages/backends/apple/SceneFacts.generated.swift"));
    assert!(!scene_facts_guard::is_hand_written_host_source("packages/packs/standard-flutter/lib/src/foo.generated.dart"));
    assert_eq!(
        scene_facts_guard::host_fact_literal_violations(
            "packages/backends/skia-desktop/src/window.rs",
            &format!("const ID: u64 = 0x{id:x};"),
            &entries,
        )
        .len(),
        1,
        "backend hardcoded fact id must be flagged"
    );
    assert_eq!(
        scene_facts_guard::host_fact_literal_violations(
            "packages/packs/standard-flutter/lib/src/standard_painters.dart",
            &format!("const idLo = 0x{:x};", id & 0xFFFF_FFFF),
            &entries,
        )
        .len(),
        1,
        "pack hardcoded fact id must be flagged"
    );
}

/// Mutation test for [INV:scene-facts-registered]: a fact identity in a string literal is caught
/// in every quote form the lexer knows (double, single, backtick template, Kotlin / Swift / Dart
/// triple-quoted, Swift and Rust raw), while comments and docs never are.
#[test]
fn fact_identity_literals_in_every_quote_form() {
    let caught = |rel: &str, src: &str| scene_facts_guard::fact_identity_literal_lines(rel, src);
    assert_eq!(caught("hosts/a/x.ts", "const a = 1;\nconst id = \"nv.fact.close_target\";"), [2], "double quote");
    assert_eq!(caught("hosts/a/x.ts", "const id = 'nv.fact.close_target';"), [1], "single quote");
    assert_eq!(caught("hosts/a/x.ts", "const id = `nv.fact.${name}`;"), [1], "template literal");
    assert_eq!(caught("hosts/a/X.kt", "val id = \"\"\"\nnv.fact.close_target\"\"\""), [2], "Kotlin raw");
    assert_eq!(caught("hosts/a/X.swift", "let id = #\"nv.fact.close_target\"#"), [1], "Swift raw");
    assert_eq!(caught("hosts/a/x.dart", "final id = r'nv.fact.close_target';"), [1], "Dart raw");
    assert_eq!(caught("hosts/a/x.rs", "const ID: &str = r#\"nv.fact.close_target\"#;"), [1], "Rust raw");
    assert_eq!(caught("hosts/a/x.cpp", "auto id = R\"(nv.fact.close_target)\";"), [1], "C++ raw");
    assert!(caught("hosts/a/x.ts", "// reads nv.fact.close_target\n/* nv.fact.x */ const a = 1;").is_empty(), "comments");
    assert!(caught("hosts/a/x.rs", "/// `const_id(\"nv.fact.<name>\")`\nfn f() {}").is_empty(), "doc comment");
    assert!(caught("docs/x.md", "\"nv.fact.close_target\"").is_empty(), "no lexer for prose");
}

/// Mutation test for [INV:scene-facts-registered]: `NvSceneView`'s field set is pinned; an
/// unpinned slab pointer, an unpinned scalar (a `_reserved` word included) and a stale pinned row
/// are each caught, while the pinned set itself is clean.
#[test]
fn scene_view_field_set_is_pinned() {
    let view = |extra: &str, drop: &str| {
        let mut fields: Vec<String> = scene_facts_guard::SCENE_VIEW_SCALARS.iter().map(|f| format!("pub {f}: u32,")).collect();
        fields.extend(scene_facts_guard::SCENE_VIEW_POINTERS.iter().map(|(f, _)| format!("pub {f}: *const u8,")));
        fields.retain(|f| !drop.is_empty() && !f.starts_with(&format!("pub {drop}:")) || drop.is_empty());
        parse(&format!("#[repr(C)] pub struct NvSceneView {{ {} {extra} }}", fields.join(" ")))
    };
    assert!(scene_facts_guard::scene_view_violations(&view("", "")).is_empty());
    assert_eq!(scene_facts_guard::scene_view_violations(&view("pub focus_ring: *const u8,", "")).len(), 1, "new pointer");
    assert_eq!(scene_facts_guard::scene_view_violations(&view("pub _reserved: u32,", "")).len(), 1, "reserved word");
    assert_eq!(scene_facts_guard::scene_view_violations(&view("pub close_target: u32,", "")).len(), 1, "a fact as a field");
    assert_eq!(scene_facts_guard::scene_view_violations(&view("", "overlays")).len(), 1, "stale row");
    assert_eq!(scene_facts_guard::scene_view_violations(&parse("struct Other;")).len(), 1, "no view");
}
