//! `[INV:scene-facts-registered]`: every per-frame fact a host reads from the runtime is declared
//! once in `nve_abi::SceneFact`, published by the runtime through one exhaustive `match`, and read
//! by all five host `SceneReader`s only through generated accessors (`nve codegen abi`).

use nve_abi::SceneFact;
use nve_arch_invariants::repo_index;
use nve_codegen::generate_abi_files;

/// How one host language spells the accessor id of fact `name`.
type Spelling = fn(&str) -> String;

/// The generated fact file of each host language and how it spells fact `name`.
const READERS: [(&str, Spelling); 5] = [
    ("packages/core/host-cxx/include/nve/generated/nve_scene_facts.generated.hpp", |n| {
        format!("SCENE_FACT_{}_ID", n.to_ascii_uppercase())
    }),
    ("packages/core/host-swift/Sources/NveHost/SceneFacts.generated.swift", |n| format!("{}Id", camel(n))),
    ("packages/core/host-java/src/main/java/dev/nve/host/generated/NveSceneFacts.java", |n| {
        format!("NveJniFrame.S_FACT_{}", n.to_ascii_uppercase())
    }),
    ("packages/core/host-dart/lib/src/generated/scene_facts.generated.dart", |n| {
        let c = camel(n);
        format!("sceneFact{}{}IdLo", c[..1].to_ascii_uppercase(), &c[1..])
    }),
    ("packages/core/host-ts/src/generated/scene_facts.generated.ts", |n| {
        format!("SCENE_FACT_{}_ID", n.to_ascii_uppercase())
    }),
];

/// The hand-written reader of each host language and the generated resolver it must call.
const RESOLVER_CALLS: [(&str, &str); 5] = [
    ("packages/core/host-cxx/include/nve/host/scene_reader.hpp", "SceneFacts::resolve("),
    ("packages/core/host-swift/Sources/NveHost/SceneReader.swift", "SceneFacts.resolve("),
    ("packages/core/host-java/src/main/java/dev/nve/host/SceneReader.java", "facts.resolve("),
    ("packages/core/host-dart/lib/src/scene_reader.dart", "SceneFacts.resolve("),
    ("packages/core/host-ts/src/scene_reader.ts", "resolveSceneFacts("),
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

/// Enforces [INV:scene-facts-registered]: `nve codegen abi` emits a fact accessor for every
/// registered `SceneFact` in each of the five host languages, and each hand-written
/// `SceneReader` validates the table through its generated resolver.
#[test]
fn every_registered_scene_fact_reaches_all_five_readers() {
    let files = generate_abi_files().expect("nve codegen abi");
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
    let idx = repo_index();
    for (path, call) in RESOLVER_CALLS {
        let src = idx.read_text(path).unwrap_or_else(|| panic!("{path} must exist"));
        assert!(
            src.contains(call),
            "[INV:scene-facts-registered] {path} must validate the fact table through `{call}`"
        );
    }
}

/// Enforces [INV:scene-facts-registered]: fact identities exist only in the registry (no
/// hand-written `"nve.fact.*"` id anywhere else), the runtime publishes the registry through an
/// exhaustive `match` (no wildcard arm that could skip a new fact), and `NveSceneView` grows no
/// ad-hoc `_reserved` pointer.
#[test]
fn scene_fact_ids_live_only_in_the_registry_and_publish_exhaustively() {
    const REGISTRY: &str = "packages/core/abi/src/runtime/scene_facts.rs";
    let idx = repo_index();
    let stray: Vec<&String> = idx
        .tracked
        .iter()
        .filter(|p| {
            p.as_str() != REGISTRY
                && !p.starts_with("docs/")
                && !p.starts_with("packages/core/codegen/templates/")
                && !p.starts_with("packages/tools/arch-invariants/")
                && idx.read_text(p).is_some_and(|t| t.contains("\"nve.fact."))
        })
        .collect();
    assert!(stray.is_empty(), "[INV:scene-facts-registered] fact ids spelled outside {REGISTRY}: {stray:?}");

    let publisher = idx.read_text("packages/core/runtime/src/scene_facts.rs").expect("runtime publisher");
    assert!(
        publisher.contains("for (slot, fact) in SceneFact::ALL") && !publisher.contains("_ =>"),
        "[INV:scene-facts-registered] the runtime publishes every `SceneFact::ALL` entry through an exhaustive match"
    );
    let view = idx.read_text("packages/core/abi/src/runtime/scene_view.rs").expect("NveSceneView");
    assert!(
        !view.contains("_reserved"),
        "[INV:scene-facts-registered] new per-frame host facts are `SceneFact`s, never `_reserved` view fields"
    );
}
