//! Architectural guards for `packages/modules/widgets/**`.
//!
//! Enforces `widgets-no-static-init-registry`: bans `inventory`, `linkme`, `ctor`, and
//! `#[used]` / `#[link_section(...)]` link-section registration anywhere inside
//! `packages/modules/widgets/**`.

use syn::spanned::Spanned as _;
use syn::visit::{self, Visit};
use syn::{Attribute, Macro, UseTree};

use crate::{RepoIndex, Violation};

const BANNED_CRATES: &[&str] = &["inventory", "linkme", "ctor"];

/// Scans every `Cargo.toml` and `.rs` file under `packages/modules/widgets` for static-init
/// registration crates (`inventory`, `linkme`, `ctor`) or `#[used]` / `#[link_section]` attributes.
pub fn check_widgets_no_static_init_registry(idx: &RepoIndex) -> Vec<Violation> {
    let mut violations = Vec::new();
    let files = idx.files_under("packages/modules/widgets");

    for rel in files {
        let Some(src) = idx.read_text(&rel) else {
            continue;
        };
        if rel.ends_with("/Cargo.toml") || rel == "packages/modules/widgets/Cargo.toml" {
            check_manifest(&rel, &src, &mut violations);
        } else if rel.ends_with(".rs") {
            check_rust_source(&rel, &src, &mut violations);
        }
    }

    violations
}

fn check_manifest(rel: &str, src: &str, violations: &mut Vec<Violation>) {
    for (idx, line) in src.lines().enumerate() {
        let trimmed = line.split('#').next().unwrap_or("").trim();
        for &banned in BANNED_CRATES {
            let prefix_eq = format!("{banned} ");
            let prefix_tight = format!("{banned}=");
            if trimmed.starts_with(&prefix_eq)
                || trimmed.starts_with(&prefix_tight)
                || trimmed.contains(&format!("package = \"{banned}\""))
            {
                violations.push(Violation::new(
                    rel,
                    idx + 1,
                    trimmed,
                    format!(
                        "forbidden static-init registry dependency `{banned}` in widgets crate \
                         (use explicit WidgetActionRouter / WidgetRuntime::install)"
                    ),
                ));
            }
        }
    }
}

fn check_rust_source(rel: &str, src: &str, violations: &mut Vec<Violation>) {
    let Ok(file) = syn::parse_file(src) else {
        violations.push(Violation::new(
            rel,
            1,
            "<parse error>",
            "failed to parse Rust file under packages/modules/widgets/ during static-init guard",
        ));
        return;
    };
    let mut visitor = StaticInitVisitor { rel, violations };
    visitor.visit_file(&file);
}

struct StaticInitVisitor<'a> {
    rel: &'a str,
    violations: &'a mut Vec<Violation>,
}

impl StaticInitVisitor<'_> {
    fn check_path(&mut self, path: &syn::Path) {
        let segs: Vec<String> = path.segments.iter().map(|s| s.ident.to_string()).collect();
        if let Some(first) = segs.first()
            && BANNED_CRATES.contains(&first.as_str())
        {
            let joined = segs.join("::");
            self.violations.push(Violation::new(
                self.rel,
                path.span().start().line,
                &joined,
                format!("forbidden static-init registry path `{joined}` in packages/modules/widgets/"),
            ));
        }
    }
}

impl<'ast> Visit<'ast> for StaticInitVisitor<'_> {
    fn visit_attribute(&mut self, attr: &'ast Attribute) {
        let segs: Vec<String> = attr
            .path()
            .segments
            .iter()
            .map(|s| s.ident.to_string())
            .collect();
        let line = attr.span().start().line;
        if segs.len() == 1 && (segs[0] == "used" || segs[0] == "link_section") {
            let tag = format!("#[{}]", segs[0]);
            self.violations.push(Violation::new(
                self.rel,
                line,
                &tag,
                format!("forbidden `{tag}` link-section registration in packages/modules/widgets/"),
            ));
        } else if segs.first().is_some_and(|s| BANNED_CRATES.contains(&s.as_str()))
            || segs.last().is_some_and(|s| s == "distributed_slice")
        {
            let joined = segs.join("::");
            let tag = format!("#[{joined}]");
            self.violations.push(Violation::new(
                self.rel,
                line,
                &tag,
                format!("forbidden static-init attribute `{tag}` in packages/modules/widgets/"),
            ));
        }
        visit::visit_attribute(self, attr);
    }

    fn visit_macro(&mut self, mac: &'ast Macro) {
        self.check_path(&mac.path);
        visit::visit_macro(self, mac);
    }

    fn visit_use_tree(&mut self, tree: &'ast UseTree) {
        match tree {
            UseTree::Path(p) => {
                let ident = p.ident.to_string();
                if BANNED_CRATES.contains(&ident.as_str()) {
                    self.violations.push(Violation::new(
                        self.rel,
                        p.ident.span().start().line,
                        &ident,
                        format!(
                            "forbidden static-init registry import `{ident}` in packages/modules/widgets/"
                        ),
                    ));
                }
            }
            UseTree::Name(n) => {
                let ident = n.ident.to_string();
                if BANNED_CRATES.contains(&ident.as_str()) {
                    self.violations.push(Violation::new(
                        self.rel,
                        n.ident.span().start().line,
                        &ident,
                        format!(
                            "forbidden static-init registry import `{ident}` in packages/modules/widgets/"
                        ),
                    ));
                }
            }
            _ => {}
        }
        visit::visit_use_tree(self, tree);
    }
}

#[cfg(test)]
mod tests {
    use super::{check_manifest, check_rust_source};

    #[test]
    fn catches_banned_deps_and_attributes_but_ignores_comments() {
        let mut v = Vec::new();
        check_manifest(
            "packages/modules/widgets/Cargo.toml",
            "[dependencies]\ninventory = \"0.3\"\n# linkme = \"0.3\"\n",
            &mut v,
        );
        assert_eq!(v.len(), 1);

        let mut v2 = Vec::new();
        check_rust_source(
            "packages/modules/widgets/src/bad.rs",
            "/// Mentions inventory, linkme, ctor, and #[used] only in docs.\n\
             #[used]\n\
             #[link_section = \".init_array\"]\n\
             static REG: usize = 0;\n\
             use linkme::distributed_slice;\n\
             fn x() { inventory::submit!(1); }\n",
            &mut v2,
        );
        assert_eq!(v2.len(), 4, "got: {v2:?}");
    }
}
