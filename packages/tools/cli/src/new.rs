//! `nv new module <cap>` / `nv new scene-fact <name>`: scaffolds through `nativeview-scaffold`.

use std::path::PathBuf;
use std::process::exit;

use clap::{Subcommand, ValueEnum};
use nativeview_scaffold::{FactShape, Leaf, ModuleRequest, PlannedFile, SceneFactRequest};

#[derive(Subcommand)]
pub(crate) enum NewAction {
    /// Scaffold `packages/modules/<cap>/`: a spec-only root crate, its leaves, tests, benchmarks,
    /// sorted workspace entries and an L0 `docs/progress.json` entry.
    Module {
        /// Kebab-case capability name (`ambient-light`).
        cap: String,
        /// One-line summary for the crate description, README, docs and `docs/progress.json`.
        #[arg(long)]
        summary: String,
        /// Leaves to create (comma-separated): `web`, `skia` (Rust table-system leaves) and `apple`,
        /// `android`, `cxx`, `dart` (Direct-FFI host leaves, need `--spec direct`).
        #[arg(long, value_delimiter = ',')]
        leaves: Vec<Leaf>,
        /// Add a Direct-FFI host interface spec (`src/spec.rs`).
        #[arg(long)]
        spec: Option<SpecKind>,
        /// Mark the module as a realizing component plugin (`realization_priority = 100` +
        /// `[package.metadata.nativeview.component]` catalog metadata).
        #[arg(long, default_value_t = false)]
        component: bool,
        /// Repository root to scaffold into.
        #[arg(long, default_value = ".")]
        root: PathBuf,
    },
    /// Declare a scene fact ([INV:scene-facts-registered]): a `scene_facts!` registry entry, its
    /// arm in the runtime publisher's `source` match and a derivation stub on `LaidOutScene`; host
    /// accessors come from `nv codegen abi`.
    SceneFact {
        /// Snake-case fact name (`focus_root`).
        name: String,
        /// `scalar` (one node id) or `per-node:<max>` (one `u8` `0..=max` per node slot).
        #[arg(long)]
        shape: FactShape,
        /// One-line host-facing description.
        #[arg(long)]
        doc: String,
        /// Repository root to scaffold into.
        #[arg(long, default_value = ".")]
        root: PathBuf,
    },
}

#[derive(Clone, Copy, ValueEnum)]
pub(crate) enum SpecKind {
    /// A Direct-FFI host capability (`binding = "direct"`, `impl = "host"`).
    Direct,
}

pub(crate) fn cmd_new(action: NewAction) {
    match action {
        NewAction::Module { cap, summary, leaves, spec, component, root } => {
            new_module(cap, summary, leaves, spec, component, root)
        }
        NewAction::SceneFact { name, shape, doc, root } => new_scene_fact(SceneFactRequest { name, shape, doc }, root),
    }
}

fn report(files: &[PlannedFile]) {
    for file in files {
        println!("{} {}", if file.edits_existing { "edited " } else { "created" }, file.rel);
    }
}

fn new_scene_fact(request: SceneFactRequest, root: PathBuf) {
    let plan = nativeview_scaffold::plan_scene_fact(&root, &request).unwrap_or_else(|e| {
        eprintln!("nv new scene-fact: {e}");
        exit(2);
    });
    if let Err(e) = plan.write(&root) {
        eprintln!("nv new scene-fact: write failed: {e}");
        exit(1);
    }
    report(&plan.files);
    println!("\nnext: derive `LaidOutScene::{}` in packages/core/layout/src/scene/fact_{}.rs", request.name, request.name);
    println!("      cargo run -p nativeview-cli -- codegen abi   # accessors in every host SceneReader");
}

fn new_module(
    cap: String,
    summary: String,
    leaves: Vec<Leaf>,
    spec: Option<SpecKind>,
    component: bool,
    root: PathBuf,
) {
    let request = ModuleRequest::new(&cap, &summary, leaves, matches!(spec, Some(SpecKind::Direct)))
        .with_component(component);
    let plan = match nativeview_scaffold::plan_module(&root, &request) {
        Ok(plan) => plan,
        Err(e) => {
            eprintln!("nv new module: {e}");
            exit(2);
        }
    };
    if let Err(e) = plan.write(&root) {
        eprintln!("nv new module: write failed: {e}");
        exit(1);
    }
    report(&plan.files);
    let packages: Vec<String> = plan.crate_names().iter().map(|c| format!("-p {c}")).collect();
    println!("\nnext: cargo test {}", packages.join(" "));
    if request.direct_spec {
        println!("      cargo run -p nativeview-cli -- codegen abi   # host bindings of packages/modules/{}/src/spec.rs", plan.name.kebab);
    }
}
