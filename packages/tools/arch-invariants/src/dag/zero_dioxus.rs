//! `[INV:zero-dioxus]`: the repository carries zero Dioxus.
//!
//! - No tracked `Cargo.toml` declares (and no `Cargo.lock` resolves) a `dioxus*`,
//!   `generational-box`, or `subsecond*` package.
//! - No tracked Rust source imports Dioxus (`use dioxus…`, `dioxus_*::` paths) or invokes `rsx!`
//!   in code (comments and string literals are blanked first, so docs and test fixtures may name
//!   them).
//!
//! History (`docs/CHANGELOG.md`, `docs/research/`) is out of scope: neither holds manifests or
//! sources this guard reads.

use crate::source::lexer::{Strip, strip_path};
use crate::{RepoIndex, Violation};

/// Package-name prefixes banned from every manifest and lockfile.
pub const BANNED_DIOXUS_PACKAGE_PREFIXES: &[&str] = &["dioxus", "generational-box", "subsecond"];

const REASON_DEP: &str = "Dioxus is removed from the repository ([INV:zero-dioxus]); build UI with `nativeview-view` (`view!`, typed modifiers) instead";
const REASON_SRC: &str = "Dioxus APIs and `rsx!` are removed from the repository ([INV:zero-dioxus]); use `nativeview-view` (`view!`, `ReactiveSurface`) instead";

fn is_banned_package(name: &str) -> bool {
    BANNED_DIOXUS_PACKAGE_PREFIXES
        .iter()
        .any(|p| name.starts_with(p))
}

/// The package name declared by a `Cargo.toml` dependency line (`name = …`, `name.workspace = …`)
/// or a `Cargo.lock` `name = "…"` line.
fn declared_package(line: &str, lockfile: bool) -> Option<&str> {
    let t = line.trim_start();
    if lockfile {
        return t.strip_prefix("name = \"")?.split('"').next();
    }
    let key = t.split(['=', ' ', '.']).next()?.trim_matches('"');
    (!key.is_empty() && t[key.len()..].trim_start().starts_with(['=', '.'])).then_some(key)
}

/// Source tokens banned in comment- and string-stripped Rust code.
fn banned_source_token(code_line: &str) -> Option<&'static str> {
    let t = code_line.trim_start();
    if t.starts_with("use dioxus") || t.starts_with("pub use dioxus") {
        return Some("use dioxus");
    }
    let bytes = code_line.as_bytes();
    for (pat, label) in [("dioxus_", "dioxus_*:: path"), ("rsx!", "rsx!")] {
        let mut from = 0;
        while let Some(rel) = code_line[from..].find(pat) {
            let at = from + rel;
            let boundary =
                at == 0 || !(bytes[at - 1].is_ascii_alphanumeric() || bytes[at - 1] == b'_');
            let is_path = pat != "dioxus_"
                || code_line[at..]
                    .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                    .next()
                    .is_some_and(|ident| code_line[at + ident.len()..].starts_with("::"));
            if boundary && is_path {
                return Some(label);
            }
            from = at + pat.len();
        }
    }
    None
}

pub fn check_zero_dioxus(idx: &RepoIndex) -> Vec<Violation> {
    let mut violations = Vec::new();
    let mut manifests = 0usize;
    for rel in &idx.tracked {
        let file = rel.rsplit('/').next().unwrap_or(rel);
        let lockfile = file == "Cargo.lock";
        if file == "Cargo.toml" || lockfile {
            manifests += 1;
            let Some(text) = idx.read_text(rel) else {
                continue;
            };
            for (i, line) in text.lines().enumerate() {
                if let Some(name) = declared_package(line, lockfile)
                    && is_banned_package(name)
                {
                    violations.push(Violation::new(rel.clone(), i + 1, line.trim(), REASON_DEP));
                }
            }
        } else if rel.ends_with(".rs") {
            let Some(text) = idx.read_text(rel) else {
                continue;
            };
            if !text.contains("dioxus") && !text.contains("rsx!") {
                continue;
            }
            let Some(code) = strip_path(rel, &text, Strip::CommentsAndStrings) else {
                continue;
            };
            for (i, line) in code.lines().enumerate() {
                if let Some(token) = banned_source_token(line) {
                    violations.push(Violation::new(rel.clone(), i + 1, token, REASON_SRC));
                }
            }
        }
    }
    assert!(
        manifests > 0,
        "expected Cargo manifests for [INV:zero-dioxus]"
    );
    violations
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_and_lock_lines_name_their_package() {
        assert_eq!(
            declared_package("dioxus-core = \"0.7\"", false),
            Some("dioxus-core")
        );
        assert_eq!(
            declared_package("subsecond.workspace = true", false),
            Some("subsecond")
        );
        assert_eq!(
            declared_package("  generational-box = { git = \"x\" }", false),
            Some("generational-box")
        );
        assert_eq!(
            declared_package("name = \"dioxus-signals\"", true),
            Some("dioxus-signals")
        );
        assert_eq!(
            declared_package("description = \"no dioxus here\"", false),
            Some("description")
        );
        assert!(!is_banned_package("description"));
        assert!(is_banned_package("dioxus"));
        assert!(!is_banned_package("nativeview-view"));
    }

    #[test]
    fn source_tokens_flag_imports_paths_and_rsx_only_at_identifier_boundaries() {
        assert_eq!(
            banned_source_token("use dioxus_core::Element;"),
            Some("use dioxus")
        );
        assert_eq!(
            banned_source_token("    let e = dioxus_core::consume_context::<T>();"),
            Some("dioxus_*:: path")
        );
        assert_eq!(banned_source_token("    rsx! { view {} }"), Some("rsx!"));
        assert_eq!(banned_source_token("fn has_dioxus_flag() {}"), None);
        assert_eq!(banned_source_token("let my_rsx! = 1;"), None);
        assert_eq!(
            banned_source_token("let n = nativeview_view::Node::new();"),
            None
        );
    }
}
