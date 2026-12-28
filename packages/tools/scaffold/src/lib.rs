//! `nv new module <cap>`: renders a capability module from embedded templates
//! ([INV:module-scaffold-roundtrip]); `nv new scene-fact <name>`: declares a scene fact
//! ([INV:scene-facts-registered]).

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

mod guest_policy;
mod names;
mod scene_fact;
mod template;
mod templates;
mod workspace;
mod write;

use std::fmt;
use std::path::Path;
use std::str::FromStr;

pub use names::CapName;
pub use workspace::{edit_gradle_test_settings, edit_modules_docs_meta, workspace_version};
pub use scene_fact::{plan_scene_fact, FactShape, SceneFactPlan, SceneFactRequest};

/// One leaf of a capability module.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Leaf {
    Web,
    Skia,
    Tui,
    Apple,
    Android,
    Cxx,
    Dart,
}

impl Leaf {
    pub const ALL: [Self; 7] = [
        Self::Web,
        Self::Skia,
        Self::Tui,
        Self::Apple,
        Self::Android,
        Self::Cxx,
        Self::Dart,
    ];

    /// The leaf directory name (`web`, `skia`, `tui`, …), also its `--leaves` spelling.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Web => "web",
            Self::Skia => "skia",
            Self::Tui => "tui",
            Self::Apple => "apple",
            Self::Android => "android",
            Self::Cxx => "cxx",
            Self::Dart => "dart",
        }
    }

    /// A Rust crate leaf rendering the module table through a backend's table registry. The
    /// others are host-language leaves implementing the generated Direct-FFI host interface.
    pub const fn is_rust(self) -> bool {
        matches!(self, Self::Web | Self::Skia | Self::Tui)
    }
}

impl fmt::Display for Leaf {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

impl FromStr for Leaf {
    type Err = ScaffoldError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::ALL.into_iter().find(|l| l.name() == s).ok_or_else(|| {
            let known: Vec<&str> = Self::ALL.iter().map(|l| l.name()).collect();
            ScaffoldError(format!("unknown leaf `{s}` (known: {})", known.join(", ")))
        })
    }
}

/// What `nv new module` was asked to create.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModuleRequest {
    /// Kebab-case capability name: the `packages/modules/<cap>` directory.
    pub cap: String,
    /// One-line description: crate `description`, README, crate docs and the `docs/progress.json` entry.
    pub summary: String,
    /// Sorted, deduplicated leaves.
    pub leaves: Vec<Leaf>,
    /// `--spec direct`: a Direct-FFI host capability spec (`src/spec.rs`).
    pub direct_spec: bool,
    /// `--component`: a realizing native/Rust component module (`#[nv_table(priority = 100)]` +
    /// `[package.metadata.nativeview.component]` catalog metadata).
    pub component: bool,
}

impl ModuleRequest {
    pub fn new(cap: &str, summary: &str, mut leaves: Vec<Leaf>, direct_spec: bool) -> Self {
        leaves.sort_unstable();
        leaves.dedup();
        Self { cap: cap.to_string(), summary: summary.trim().to_string(), leaves, direct_spec, component: false }
    }

    pub fn with_component(mut self, component: bool) -> Self {
        self.component = component;
        self
    }

    /// The module declares a node table (its Rust leaves or component leaves render it).
    pub fn has_table(&self) -> bool {
        self.component || self.leaves.iter().any(|l| l.is_rust())
    }
}

/// A rejected request or an unexpected repository layout.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScaffoldError(pub String);

impl fmt::Display for ScaffoldError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ScaffoldError {}

/// One file of a plan, relative to the repository root.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlannedFile {
    pub rel: String,
    pub content: String,
    /// An existing repository file rewritten in place (root `Cargo.toml`, `docs/progress.json`); every
    /// other file is new and never overwrites anything.
    pub edits_existing: bool,
}

/// Everything `nv new module` writes, rendered in memory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModulePlan {
    pub name: CapName,
    pub request: ModuleRequest,
    pub files: Vec<PlannedFile>,
}

impl ModulePlan {
    /// Cargo package names of the module's crates: the root crate, then each Rust leaf.
    pub fn crate_names(&self) -> Vec<String> {
        let mut out = vec![format!("nativeview-{}", self.name.kebab)];
        out.extend(self.request.leaves.iter().filter(|l| l.is_rust()).map(|l| format!("nativeview-{}-{l}", self.name.kebab)));
        out
    }
}

/// Validates `request` against the repository at `repo_root` and renders every file.
///
/// # Errors
/// An invalid or taken capability name, an invalid leaf set or summary, or a repository whose
/// root `Cargo.toml` / `docs/progress.json` lack the anchors or valid schema the edits need.
pub fn plan_module(repo_root: &Path, request: &ModuleRequest) -> Result<ModulePlan, ScaffoldError> {
    let name = CapName::parse(&request.cap)?;
    names::check_available(repo_root, &name)?;
    names::check_summary(&request.summary)?;
    if request.leaves.is_empty() && !request.direct_spec && !request.component {
        return Err(ScaffoldError("nothing to scaffold: pass --leaves, --component, and/or --spec direct".into()));
    }
    if let Some(host) = request.leaves.iter().find(|l| !l.is_rust())
        && !request.direct_spec
    {
        return Err(ScaffoldError(format!(
            "the `{host}` leaf implements the generated Direct-FFI host interface: add --spec direct"
        )));
    }
    let version = workspace::workspace_version(&workspace::read(repo_root, "Cargo.toml")?)?;
    let mut files = templates::render_module(&name, request, &version)?;
    files.push(workspace::edit_root_manifest(repo_root, &name, request, &version)?);
    if request.has_table() {
        files.push(workspace::edit_cli_manifest(repo_root, &name)?);
    }
    if request.leaves.contains(&Leaf::Android) {
        files.push(workspace::edit_gradle_test_settings(repo_root, &name)?);
    }
    let (progress_file, updated_doc) = workspace::edit_progress_json(repo_root, &name, request)?;
    files.push(progress_file);
    if let Some(history_file) = workspace::edit_progress_history_jsonl(repo_root, &updated_doc)? {
        files.push(history_file);
    }
    if request.direct_spec {
        files.push(guest_policy::edit_guest_wasm_manifest(repo_root, &name)?);
        files.push(guest_policy::edit_guest_wasm_policy(repo_root, &name)?);
    }
    files.push(workspace::edit_modules_docs_meta(repo_root, &name, request)?);
    Ok(ModulePlan { name, request: request.clone(), files })
}
