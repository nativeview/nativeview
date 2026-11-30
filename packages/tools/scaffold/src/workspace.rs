//! Edits of shared repository files: the root `Cargo.toml` and `docs/quality-audit.md`, plus the
//! next free Direct-FFI interface id.

use std::fs;
use std::path::Path;

use crate::names::CapName;
use crate::{ModuleRequest, PlannedFile, ScaffoldError};

const MODULES_PREFIX: &str = "packages/modules/";
const AUDIT: &str = "docs/quality-audit.md";
const AUDIT_TABLE: &str = "### Remaining & Deleted Module Crates";

pub(crate) fn read(repo_root: &Path, rel: &str) -> Result<String, ScaffoldError> {
    fs::read_to_string(repo_root.join(rel)).map_err(|e| ScaffoldError(format!("read {rel}: {e}")))
}

/// One past the highest `interface_id = 0x…` declared by any `packages/modules/*/spec/*.nve.rs`.
pub fn next_interface_id(repo_root: &Path) -> Result<u16, ScaffoldError> {
    let modules = repo_root.join(MODULES_PREFIX);
    let mut max = 0u16;
    for module in fs::read_dir(&modules).map_err(|e| ScaffoldError(format!("read {MODULES_PREFIX}: {e}")))?.flatten() {
        let Ok(specs) = fs::read_dir(module.path().join("spec")) else { continue };
        for spec in specs.flatten() {
            let Ok(text) = fs::read_to_string(spec.path()) else { continue };
            for (at, marker) in text.match_indices("interface_id = 0x") {
                let hex: String = text[at + marker.len()..].chars().take_while(char::is_ascii_hexdigit).collect();
                if let Ok(id) = u16::from_str_radix(&hex, 16) {
                    max = max.max(id);
                }
            }
        }
    }
    max.checked_add(1).ok_or_else(|| ScaffoldError("Direct-FFI interface ids are exhausted".into()))
}

/// Inserts `line` among the lines of `lines` that `key` maps to `Some`, keeping them sorted by key.
/// The keyed lines must already be sorted and contiguous, so the module block stays one block.
fn insert_sorted(lines: &mut Vec<String>, line: String, key: impl Fn(&str) -> Option<String>, what: &str) -> Result<(), ScaffoldError> {
    let keyed: Vec<(usize, String)> = lines.iter().enumerate().filter_map(|(i, l)| key(l).map(|k| (i, k))).collect();
    let (Some(&(first, _)), Some(&(last, _))) = (keyed.first(), keyed.last()) else {
        return Err(ScaffoldError(format!("root Cargo.toml has no {what} under {MODULES_PREFIX}")));
    };
    if last - first + 1 != keyed.len() || keyed.windows(2).any(|w| w[0].1 >= w[1].1) {
        return Err(ScaffoldError(format!("root Cargo.toml {what} under {MODULES_PREFIX} must be one sorted block")));
    }
    let new_key = key(&line).ok_or_else(|| ScaffoldError(format!("{line:?} is not a {what} line")))?;
    let at = keyed.iter().find(|(_, k)| *k > new_key).map_or(last + 1, |&(i, _)| i);
    lines.insert(at, line);
    Ok(())
}

fn member_key(line: &str) -> Option<String> {
    let path = line.trim().strip_prefix('"')?.strip_suffix("\",")?;
    path.starts_with(MODULES_PREFIX).then(|| path.to_string())
}

fn dependency_key(line: &str) -> Option<String> {
    if !line.starts_with("nve-") {
        return None;
    }
    let path = line.split("path = \"").nth(1)?.split('"').next()?;
    path.starts_with(MODULES_PREFIX).then(|| path.to_string())
}

/// Adds every module crate to the root `members` and `[workspace.dependencies]`, sorted.
pub fn edit_root_manifest(repo_root: &Path, name: &CapName, req: &ModuleRequest) -> Result<PlannedFile, ScaffoldError> {
    let text = read(repo_root, "Cargo.toml")?;
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let mut crates = vec![(format!("nve-{}", name.kebab), format!("{MODULES_PREFIX}{}", name.kebab))];
    crates.extend(req.leaves.iter().filter(|l| l.is_rust()).map(|l| (format!("nve-{}-{l}", name.kebab), format!("{MODULES_PREFIX}{}/{l}", name.kebab))));
    for (package, path) in &crates {
        insert_sorted(&mut lines, format!("    \"{path}\","), member_key, "workspace members")?;
        insert_sorted(&mut lines, format!("{package} = {{ version = \"0.1.0\", path = \"{path}\" }}"), dependency_key, "workspace dependencies")?;
    }
    let mut content = lines.join("\n");
    if text.ends_with('\n') {
        content.push('\n');
    }
    Ok(PlannedFile { rel: "Cargo.toml".into(), content, edits_existing: true })
}

/// Appends an L0 row for the module to the quality audit's module table.
pub fn edit_quality_audit(repo_root: &Path, name: &CapName, req: &ModuleRequest) -> Result<PlannedFile, ScaffoldError> {
    let text = read(repo_root, AUDIT)?;
    let mut lines: Vec<&str> = text.lines().collect();
    let heading = lines
        .iter()
        .position(|l| l.trim() == AUDIT_TABLE)
        .ok_or_else(|| ScaffoldError(format!("{AUDIT} has no `{AUDIT_TABLE}` table")))?;
    let first_row = lines[heading..]
        .iter()
        .position(|l| l.starts_with('|'))
        .map(|i| heading + i)
        .ok_or_else(|| ScaffoldError(format!("{AUDIT}: `{AUDIT_TABLE}` has no table")))?;
    let end = lines[first_row..].iter().position(|l| !l.starts_with('|')).map_or(lines.len(), |i| first_row + i);
    let leaves = if req.leaves.is_empty() {
        String::new()
    } else {
        format!(" (+ {})", req.leaves.iter().map(|l| format!("`{l}/`")).collect::<Vec<_>>().join(", "))
    };
    let spec = if req.direct_spec { " and a Direct-FFI `spec/` host interface" } else { "" };
    let row = format!(
        "| `{MODULES_PREFIX}{}`{leaves} | 0 | **L0** | {}. Scaffolded by `nve new module`: leaf registration stubs{spec}, no capability logic yet. | **Implement** |",
        name.kebab,
        req.summary.trim_end_matches('.')
    );
    lines.insert(end, &row);
    let mut content = lines.join("\n");
    if text.ends_with('\n') {
        content.push('\n');
    }
    Ok(PlannedFile { rel: AUDIT.into(), content, edits_existing: true })
}
