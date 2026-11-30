//! `nve new module <cap>`: scaffolds a capability module through `nve-scaffold`.

use std::path::PathBuf;
use std::process::exit;

use clap::{Subcommand, ValueEnum};
use nve_scaffold::{Leaf, ModuleRequest};

#[derive(Subcommand)]
pub(crate) enum NewAction {
    /// Scaffold `packages/modules/<cap>/`: a spec-only root crate, its leaves, tests, benchmarks,
    /// sorted workspace entries and an L0 quality-audit row.
    Module {
        /// Kebab-case capability name (`ambient-light`).
        cap: String,
        /// One-line summary for the crate description, README, docs and quality audit.
        #[arg(long)]
        summary: String,
        /// Leaves to create (comma-separated): `web`, `skia` (Rust table-system leaves) and `apple`,
        /// `android`, `cxx`, `dart` (Direct-FFI host leaves, need `--spec direct`).
        #[arg(long, value_delimiter = ',')]
        leaves: Vec<Leaf>,
        /// Add a Direct-FFI host interface spec (`spec/<cap>.nve.rs`).
        #[arg(long)]
        spec: Option<SpecKind>,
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
    let NewAction::Module { cap, summary, leaves, spec, root } = action;
    let request = ModuleRequest::new(&cap, &summary, leaves, matches!(spec, Some(SpecKind::Direct)));
    let plan = match nve_scaffold::plan_module(&root, &request) {
        Ok(plan) => plan,
        Err(e) => {
            eprintln!("nve new module: {e}");
            exit(2);
        }
    };
    if let Err(e) = plan.write(&root) {
        eprintln!("nve new module: write failed: {e}");
        exit(1);
    }
    for file in &plan.files {
        println!("{} {}", if file.edits_existing { "edited " } else { "created" }, file.rel);
    }
    let packages: Vec<String> = plan.crate_names().iter().map(|c| format!("-p {c}")).collect();
    println!("\nnext: cargo test {}", packages.join(" "));
    if request.direct_spec {
        println!("      cargo run -p nve-cli -- codegen abi   # host bindings of spec/{}.nve.rs", plan.name.snake);
    }
}
