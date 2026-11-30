//! `nve new module <cap>`: renders a capability module from embedded templates
//! ([INV:module-scaffold-roundtrip]).

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

mod names;
mod template;
mod templates;
mod workspace;

use std::fmt;
use std::fs;
use std::io::{self, Write as _};
use std::path::Path;
use std::str::FromStr;

pub use names::CapName;

/// One leaf of a capability module.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Leaf {
    Web,
    Skia,
    Apple,
    Android,
    Cxx,
    Dart,
}

impl Leaf {
    pub const ALL: [Self; 6] = [Self::Web, Self::Skia, Self::Apple, Self::Android, Self::Cxx, Self::Dart];

    /// The leaf directory name (`web`, `skia`, …), also its `--leaves` spelling.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Web => "web",
            Self::Skia => "skia",
            Self::Apple => "apple",
            Self::Android => "android",
            Self::Cxx => "cxx",
            Self::Dart => "dart",
        }
    }

    /// A Rust crate leaf rendering the module table through a backend's table registry. The
    /// others are host-language leaves implementing the generated Direct-FFI host interface.
    pub const fn is_rust(self) -> bool {
        matches!(self, Self::Web | Self::Skia)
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

/// What `nve new module` was asked to create.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModuleRequest {
    /// Kebab-case capability name: the `packages/modules/<cap>` directory.
    pub cap: String,
    /// One-line description: crate `description`, README, crate docs and the quality-audit row.
    pub summary: String,
    /// Sorted, deduplicated leaves.
    pub leaves: Vec<Leaf>,
    /// `--spec direct`: a Direct-FFI host capability spec (`spec/<cap>.nve.rs`).
    pub direct_spec: bool,
}

impl ModuleRequest {
    pub fn new(cap: &str, summary: &str, mut leaves: Vec<Leaf>, direct_spec: bool) -> Self {
        leaves.sort_unstable();
        leaves.dedup();
        Self { cap: cap.to_string(), summary: summary.trim().to_string(), leaves, direct_spec }
    }

    /// The module declares a node table (its Rust leaves render it).
    pub fn has_table(&self) -> bool {
        self.leaves.iter().any(|l| l.is_rust())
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
    /// An existing repository file rewritten in place (root `Cargo.toml`, quality audit); every
    /// other file is new and never overwrites anything.
    pub edits_existing: bool,
}

/// Everything `nve new module` writes, rendered in memory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModulePlan {
    pub name: CapName,
    pub request: ModuleRequest,
    pub files: Vec<PlannedFile>,
}

impl ModulePlan {
    /// Cargo package names of the module's crates: the root crate, then each Rust leaf.
    pub fn crate_names(&self) -> Vec<String> {
        let mut out = vec![format!("nve-{}", self.name.kebab)];
        out.extend(self.request.leaves.iter().filter(|l| l.is_rust()).map(|l| format!("nve-{}-{l}", self.name.kebab)));
        out
    }

    /// Writes the plan under `root`. New files are created exclusively: when any of them exists,
    /// nothing is written.
    pub fn write(&self, root: &Path) -> io::Result<()> {
        if let Some(taken) = self.files.iter().find(|f| !f.edits_existing && root.join(&f.rel).exists()) {
            return Err(io::Error::new(io::ErrorKind::AlreadyExists, format!("{} already exists", taken.rel)));
        }
        for file in &self.files {
            let path = root.join(&file.rel);
            if let Some(dir) = path.parent() {
                fs::create_dir_all(dir)?;
            }
            if file.edits_existing {
                fs::write(&path, &file.content)?;
            } else {
                fs::OpenOptions::new().write(true).create_new(true).open(&path)?.write_all(file.content.as_bytes())?;
            }
        }
        Ok(())
    }
}

/// Validates `request` against the repository at `repo_root` and renders every file.
///
/// # Errors
/// An invalid or taken capability name, an invalid leaf set or summary, or a repository whose
/// root `Cargo.toml` / `docs/quality-audit.md` lack the anchors the edits need.
pub fn plan_module(repo_root: &Path, request: &ModuleRequest) -> Result<ModulePlan, ScaffoldError> {
    let name = CapName::parse(&request.cap)?;
    names::check_available(repo_root, &name)?;
    names::check_summary(&request.summary)?;
    if request.leaves.is_empty() && !request.direct_spec {
        return Err(ScaffoldError("nothing to scaffold: pass --leaves and/or --spec direct".into()));
    }
    if let Some(host) = request.leaves.iter().find(|l| !l.is_rust())
        && !request.direct_spec
    {
        return Err(ScaffoldError(format!(
            "the `{host}` leaf implements the generated Direct-FFI host interface: add --spec direct"
        )));
    }
    let interface_id = if request.direct_spec { Some(workspace::next_interface_id(repo_root)?) } else { None };
    let mut files = templates::render_module(&name, request, interface_id)?;
    files.push(workspace::edit_root_manifest(repo_root, &name, request)?);
    files.push(workspace::edit_quality_audit(repo_root, &name, request)?);
    Ok(ModulePlan { name, request: request.clone(), files })
}
