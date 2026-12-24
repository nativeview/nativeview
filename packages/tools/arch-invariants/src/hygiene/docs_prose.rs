//! [INV:honest-user-docs]: user-facing documentation (`README.md`, `docs/content/`, and
//! `<root>/*/docs/` plus `<root>/*/README.md` for every [`nativeview_mdx::COLOCATED_DOCS_ROOTS`]
//! root) describes real APIs,
//! behavior, and measured numbers rather than promotional adjectives, L0–L4 marketing badges,
//! or internal FFI hex IDs.

use std::sync::LazyLock;

use nativeview_mdx::validate::{EXTRA_HYPE_ADJECTIVES, FORBIDDEN_PROMO_WORDS};
use regex::Regex;

use crate::{RepoIndex, Violation};

/// Promotional adjectives that tell the reader how to feel instead of stating concrete facts.
/// Built from the single-source tables in `nativeview-mdx`.
pub(crate) static HYPE_ADJECTIVES: LazyLock<Regex> = LazyLock::new(|| {
    let joined = FORBIDDEN_PROMO_WORDS
        .iter()
        .chain(EXTRA_HYPE_ADJECTIVES.iter())
        .map(|w| regex::escape(w))
        .collect::<Vec<_>>()
        .join("|");
    Regex::new(&format!(r"(?i)\b({joined})\b")).expect("hype adjectives regex")
});

/// `badge: "L4"` (frontmatter) or `badge = "L4"` (`_meta.toml`) in module docs.
static MODULE_L_GRADE_BADGE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"\bbadge\s*[:=]\s*["']L[0-4]["']"#).expect("module L-grade badge regex")
});

/// Raw internal service ID hex assignment in module prose (e.g. `NV_MOD_CAMERA_SERVICE_ID = 0x0019`).
static INTERNAL_HEX_SERVICE_ID: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\bNV_MOD_[A-Z0-9_]+_SERVICE_ID\s*=\s*0x[0-9a-fA-F]+")
        .expect("internal hex service id regex")
});

fn is_user_facing_doc(rel: &str) -> bool {
    if rel == "README.md" {
        return true;
    }
    if rel.starts_with("docs/content/")
        && (rel.ends_with(".md") || rel.ends_with(".mdx") || rel.ends_with("/_meta.toml"))
    {
        return true;
    }
    is_module_doc_or_readme(rel)
}

fn is_module_doc_or_readme(rel: &str) -> bool {
    let Some(tail) = colocated_crate_tail(rel) else {
        return false;
    };
    tail == "README.md"
        || (tail.starts_with("docs/")
            && (tail.ends_with(".md") || tail.ends_with(".mdx") || tail.ends_with("_meta.toml")))
}

/// Path below `<root>/<crate>/` when `rel` sits in a colocated docs crate.
fn colocated_crate_tail(rel: &str) -> Option<&str> {
    nativeview_mdx::COLOCATED_DOCS_ROOTS.iter().find_map(|root| {
        let rest = rel.strip_prefix(root)?.strip_prefix('/')?;
        rest.split_once('/').map(|(_, tail)| tail)
    })
}

fn is_module_docs_tree(rel: &str) -> bool {
    rel.starts_with("docs/content/modules/")
        || colocated_crate_tail(rel).is_some_and(|tail| tail.starts_with("docs/"))
}

pub fn check_user_facing_docs_honesty(idx: &RepoIndex) -> Vec<Violation> {
    let mut violations = Vec::new();
    for rel in &idx.tracked {
        if !is_user_facing_doc(rel) {
            continue;
        }
        let Some(content) = idx.read_text(rel) else {
            continue;
        };
        let in_module_tree = is_module_docs_tree(rel);
        let in_module_doc = is_module_doc_or_readme(rel);
        let mut in_fence = false;

        for (i, line) in content.lines().enumerate() {
            let trimmed = line.trim_start();
            if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
                in_fence = !in_fence;
                continue;
            }
            if in_fence {
                continue;
            }
            if let Some(m) = HYPE_ADJECTIVES.find(line) {
                violations.push(Violation::new(
                    rel,
                    i + 1,
                    line,
                    format!(
                        "promotional adjective `{}` in user-facing docs; state concrete APIs, behavior, or measured numbers instead",
                        m.as_str()
                    ),
                ));
            }
            if in_module_tree && MODULE_L_GRADE_BADGE.is_match(line) {
                violations.push(Violation::new(
                    rel,
                    i + 1,
                    line,
                    "L0-L4 badge in user-facing module docs; maturity grades evolve passively from real work and are not marketing badges",
                ));
            }
            if in_module_doc && INTERNAL_HEX_SERVICE_ID.is_match(line) {
                violations.push(Violation::new(
                    rel,
                    i + 1,
                    line,
                    "raw internal FFI hex service ID in module docs prose; document the app-facing Rust API instead",
                ));
            }
        }
    }
    violations
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_hype_l_badges_and_hex_service_ids() {
        assert!(HYPE_ADJECTIVES.is_match("A flagship, high-performance camera engine"));
        assert!(!HYPE_ADJECTIVES.is_match("Cross-platform camera preview and capture"));
        assert!(MODULE_L_GRADE_BADGE.is_match(r#"badge: "L4""#));
        assert!(MODULE_L_GRADE_BADGE.is_match(r#"camera = { title = "Camera", badge = "L4" }"#));
        assert!(!MODULE_L_GRADE_BADGE.is_match(r#"badge: "v0.1""#));
        assert!(INTERNAL_HEX_SERVICE_ID.is_match("(`NV_MOD_CAMERA_SERVICE_ID = 0x0019`)"));
    }

    #[test]
    fn classifies_colocated_crate_docs_across_every_root() {
        for rel in [
            "packages/modules/camera/README.md",
            "packages/modules/camera/docs/index.mdx",
            "packages/modules/camera/docs/_meta.toml",
            "packages/framework/i18n/README.md",
            "packages/framework/i18n/docs/getting-started.mdx",
        ] {
            assert!(is_user_facing_doc(rel), "{rel} must be user-facing");
        }
        assert!(is_module_docs_tree("packages/framework/vault/docs/index.mdx"));
        assert!(is_module_docs_tree("docs/content/modules/_meta.toml"));
        for rel in [
            "packages/framework/i18n/src/lib.rs",
            "packages/framework/README.md",
            "packages/modules-extra/camera/README.md",
            "packages/core/abi/README.md",
            "packages/framework/i18n/docs/notes.txt",
        ] {
            assert!(!is_user_facing_doc(rel), "{rel} must not be user-facing");
        }
        assert!(!is_module_docs_tree("packages/framework/i18n/README.md"));
    }
}
