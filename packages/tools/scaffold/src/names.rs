//! Capability name validation and its spellings.

use std::fs;
use std::path::Path;

use crate::{Leaf, ScaffoldError};

/// Names a module may not take: leaf and backend directories, crate layout directories, and words
/// the generated bindings already use.
const RESERVED: &[&str] = &[
    "web", "skia", "tui", "apple", "android", "cxx", "dart", "headless", "core", "spec", "src",
    "tests", "benches", "generated", "hybrid", "host", "module", "modules", "backend", "backends",
];

/// A validated capability name in every spelling the templates need.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CapName {
    /// `ambient-light`: directory and crate suffix.
    pub kebab: String,
    /// `ambient_light`: Rust identifiers, spec stem, Dart package.
    pub snake: String,
    /// `AmbientLight`: types.
    pub pascal: String,
    /// `AMBIENT_LIGHT`: generated constants.
    pub upper: String,
    /// `ambientlight`: Kotlin package segment.
    pub flat: String,
}

impl CapName {
    /// Parses a kebab-case name: lowercase ASCII words of letters and digits joined by single
    /// hyphens, starting with a letter, at most 32 bytes.
    ///
    /// # Errors
    /// Any other shape, a reserved name, or an `nv` prefix.
    pub fn parse(cap: &str) -> Result<Self, ScaffoldError> {
        let words: Vec<&str> = cap.split('-').collect();
        let valid = !cap.is_empty()
            && cap.len() <= 32
            && cap.starts_with(|c: char| c.is_ascii_lowercase())
            && words.iter().all(|w| !w.is_empty() && w.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit()));
        if !valid {
            return Err(ScaffoldError(format!(
                "`{cap}` is not a kebab-case capability name (lowercase letters and digits in hyphen-joined words, starting with a letter, <= 32 bytes)"
            )));
        }
        if RESERVED.contains(&cap) || Leaf::ALL.iter().any(|l| l.name() == cap) {
            return Err(ScaffoldError(format!("`{cap}` is a reserved leaf, backend or layout name")));
        }
        if words[0] == "nv" {
            return Err(ScaffoldError(format!("`{cap}`: drop the `nv` prefix, crates are named `nv-<cap>` already")));
        }
        let pascal = words.iter().map(|w| w[..1].to_ascii_uppercase() + &w[1..]).collect();
        Ok(Self {
            kebab: cap.to_string(),
            snake: words.join("_"),
            pascal,
            upper: words.join("_").to_ascii_uppercase(),
            flat: words.concat(),
        })
    }

    /// The name's words, as the capability-name guard splits identifiers.
    pub fn words(&self) -> Vec<&str> {
        self.kebab.split('-').collect()
    }
}

/// The module directory must not exist, and no file or directory under `packages/backends/*/src`
/// may already carry the name: a new module bans its name in backends
/// ([INV:backend-no-capability-names]), so such a name would break the backend instead.
pub fn check_available(repo_root: &Path, name: &CapName) -> Result<(), ScaffoldError> {
    let dir = repo_root.join("packages/modules").join(&name.kebab);
    if dir.exists() {
        return Err(ScaffoldError(format!("packages/modules/{} already exists", name.kebab)));
    }
    let words = name.words();
    let backends = fs::read_dir(repo_root.join("packages/backends"))
        .map_err(|e| ScaffoldError(format!("{} is not the repository root: packages/backends: {e}", repo_root.display())))?;
    for backend in backends.flatten() {
        let mut stack = vec![backend.path().join("src")];
        while let Some(dir) = stack.pop() {
            let Ok(entries) = fs::read_dir(&dir) else { continue };
            for entry in entries.flatten() {
                let path = entry.path();
                let file = entry.file_name().to_string_lossy().into_owned();
                let stem = file.split('.').next().unwrap_or(&file);
                let parts: Vec<&str> = stem.split(['_', '-']).collect();
                if parts.windows(words.len()).any(|w| w == words.as_slice()) {
                    let rel = path.strip_prefix(repo_root).unwrap_or(&path).display().to_string();
                    return Err(ScaffoldError(format!(
                        "`{}` already names backend code ({rel}): a module of that name would ban it [INV:backend-no-capability-names]; pick a more specific name",
                        name.kebab
                    )));
                }
                if path.is_dir() {
                    stack.push(path);
                }
            }
        }
    }
    Ok(())
}

/// A one-line summary that is safe inside TOML strings, Markdown tables and doc comments.
pub fn check_summary(summary: &str) -> Result<(), ScaffoldError> {
    if summary.is_empty() || summary.len() > 160 || summary.contains(['"', '\\', '|', '`', '\n', '\r']) {
        return Err(ScaffoldError(
            "--summary must be one line of 1..=160 bytes without `\"`, `\\`, `|` or backticks".into(),
        ));
    }
    Ok(())
}
