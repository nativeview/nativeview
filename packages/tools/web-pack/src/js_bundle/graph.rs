//! Recursive relative ESM dependency graph discovery, post-order topological sort, and
//! global identifier collection for collision-free alpha-renaming.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fs;
use std::path::{Component, Path, PathBuf};

use oxc::allocator::Allocator;
use oxc::ast::ast::Statement;
use oxc::parser::Parser;
use oxc::span::SourceType;

/// One discovered ES module in the local import graph.
#[derive(Debug, Clone)]
pub(crate) struct DiscoveredModule {
    pub path: PathBuf,
    pub source: String,
    /// Maps raw relative import/re-export specifier string -> index in topological `modules` vec.
    pub local_deps: BTreeMap<String, usize>,
}

/// Complete local ESM module graph rooted at an entry file, ordered topologically (dependencies
/// first, entry module last).
#[derive(Debug)]
pub(crate) struct ModuleGraph {
    pub modules: Vec<DiscoveredModule>,
    /// Set of identifier-like tokens appearing in any module source so fresh `__nv_m*` names
    /// are guaranteed never to shadow or collide with existing bindings or globals.
    pub reserved_idents: HashSet<String>,
}

/// Discovers all static relative ESM dependencies reachable from `entry_path` using `oxc_parser`.
pub(crate) fn discover_module_graph(entry_path: &Path) -> Result<ModuleGraph, String> {
    let canonical_entry = normalize_existing_path(entry_path)?;
    let mut visited: BTreeMap<PathBuf, usize> = BTreeMap::new();
    let mut in_progress: BTreeSet<PathBuf> = BTreeSet::new();
    let mut modules: Vec<DiscoveredModule> = Vec::new();
    let mut reserved_idents: HashSet<String> = HashSet::new();

    visit_module(
        &canonical_entry,
        &mut visited,
        &mut in_progress,
        &mut modules,
        &mut reserved_idents,
    )?;

    Ok(ModuleGraph {
        modules,
        reserved_idents,
    })
}

fn visit_module(
    path: &Path,
    visited: &mut BTreeMap<PathBuf, usize>,
    in_progress: &mut BTreeSet<PathBuf>,
    modules: &mut Vec<DiscoveredModule>,
    reserved_idents: &mut HashSet<String>,
) -> Result<usize, String> {
    if let Some(&idx) = visited.get(path) {
        return Ok(idx);
    }
    if !in_progress.insert(path.to_path_buf()) {
        return Err(format!(
            "circular relative ESM import involving {}",
            path.display()
        ));
    }

    let source = fs::read_to_string(path)
        .map_err(|e| format!("failed to read ES module {}: {e}", path.display()))?;
    collect_ident_tokens(&source, reserved_idents);

    let relative_specs = parse_relative_module_requests(path, &source)?;
    let parent_dir = path.parent().unwrap_or_else(|| Path::new("."));

    let mut local_deps = BTreeMap::new();
    for spec in relative_specs {
        let resolved = resolve_relative_specifier(parent_dir, &spec, path)?;
        let dep_idx = visit_module(&resolved, visited, in_progress, modules, reserved_idents)?;
        local_deps.insert(spec, dep_idx);
    }

    in_progress.remove(path);
    let idx = modules.len();
    visited.insert(path.to_path_buf(), idx);
    modules.push(DiscoveredModule {
        path: path.to_path_buf(),
        source,
        local_deps,
    });
    Ok(idx)
}

fn parse_relative_module_requests(path: &Path, source: &str) -> Result<Vec<String>, String> {
    let allocator = Allocator::default();
    let parsed = Parser::new(&allocator, source, SourceType::mjs()).parse();
    if !parsed.diagnostics.is_empty() {
        let details = parsed
            .diagnostics
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("; ");
        return Err(format!(
            "oxc parse error in {}: {details}",
            path.display()
        ));
    }

    let mut specs = Vec::new();
    let mut seen = BTreeSet::new();
    for stmt in &parsed.program.body {
        let raw_spec = match stmt {
            Statement::ImportDeclaration(decl) => decl.source.value.as_str(),
            Statement::ExportFromDeclaration(decl) => decl.source.value.as_str(),
            Statement::ExportAllDeclaration(decl) => decl.source.value.as_str(),
            _ => None,
        };
        if let Some(spec) = raw_spec
            && is_relative_specifier(spec)
            && seen.insert(spec.to_owned())
        {
            specs.push(spec.to_owned());
        }
    }
    Ok(specs)
}

pub(crate) fn is_relative_specifier(spec: &str) -> bool {
    spec.starts_with("./") || spec.starts_with("../")
}

fn resolve_relative_specifier(
    parent_dir: &Path,
    spec: &str,
    importer: &Path,
) -> Result<PathBuf, String> {
    let clean = spec.split(['?', '#']).next().unwrap_or(spec);
    let candidate = parent_dir.join(clean);
    if candidate.is_file() {
        return normalize_existing_path(&candidate);
    }
    for ext in [".js", ".mjs"] {
        let mut os = candidate.as_os_str().to_os_string();
        os.push(ext);
        let with_ext = PathBuf::from(os);
        if with_ext.is_file() {
            return normalize_existing_path(&with_ext);
        }
    }
    let index_js = candidate.join("index.js");
    if index_js.is_file() {
        return normalize_existing_path(&index_js);
    }
    Err(format!(
        "unresolved relative import '{spec}' in {} (looked for {})",
        importer.display(),
        candidate.display()
    ))
}

fn normalize_existing_path(path: &Path) -> Result<PathBuf, String> {
    if let Ok(canon) = fs::canonicalize(path) {
        return Ok(canon);
    }
    if !path.is_file() {
        return Err(format!("ES module not found: {}", path.display()));
    }
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    Ok(out)
}

/// Scans identifier-like ASCII tokens so freshly allocated `__nv_m*` symbols cannot collide
/// with any existing local, global, or property identifier in any module.
fn collect_ident_tokens(source: &str, out: &mut HashSet<String>) {
    let bytes = source.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if is_ident_start(bytes[i]) {
            let start = i;
            i += 1;
            while i < bytes.len() && is_ident_continue(bytes[i]) {
                i += 1;
            }
            if let Ok(tok) = std::str::from_utf8(&bytes[start..i]) {
                out.insert(tok.to_owned());
            }
        } else {
            i += 1;
        }
    }
}

fn is_ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_' || b == b'$'
}

fn is_ident_continue(b: u8) -> bool {
    is_ident_start(b) || b.is_ascii_digit()
}
