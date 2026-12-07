//! `cargo xtask docs sync [--check] [-p <pkg>]` — single-source crate `README.md` generator.
//!
//! Extracts each publishable crate's top-level `//!` rustdoc from `src/lib.rs` (or `src/main.rs`
//! for binary-only crates), strips rustdoc-only `# ` hidden lines inside Rust code blocks,
//! rewrites Rust intra-doc links to `https://docs.rs/<crate>/latest/<lib_name>/...`, and renders a
//! clean, consistent `README.md` with crates.io / docs.rs / MIT badges.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use clap::Subcommand;

/// Marker line placed at the top of every synced crate `README.md`.
pub const GENERATED_HEADER: &str =
    "<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->";

/// Subcommands under `cargo xtask docs`.
#[derive(Subcommand, Debug, Clone)]
pub enum DocsAction {
    /// Sync publishable crate `README.md` files from crate-level `//!` rustdoc (`src/lib.rs`).
    Sync {
        /// Verify every migrated crate's `README.md` matches its `src/lib.rs` without writing.
        #[arg(long, default_value_t = false)]
        check: bool,
        /// Fail if any publishable crate still uses `include_str!("../README.md")`.
        #[arg(long, default_value_t = false)]
        require_all: bool,
        /// Limit sync/check to a single workspace package name (e.g. `-p nativeview`).
        #[arg(long, short = 'p')]
        package: Option<String>,
    },
}

/// Discovered metadata for a publishable workspace crate.
#[derive(Debug, Clone)]
pub struct CrateDocMeta {
    /// Cargo package name (e.g. `nativeview-store`).
    pub name: String,
    /// Library target identifier used in `docs.rs` URLs (e.g. `nv_runtime`).
    pub lib_name: String,
    /// Workspace-relative crate directory (e.g. `packages/core/store`).
    pub rel_dir: String,
    /// Workspace-relative entry source file (`src/lib.rs` or `src/main.rs`).
    pub entry_rel: String,
    /// Workspace-relative `README.md` path.
    pub readme_rel: String,
}

/// Entrypoint for `cargo xtask docs`.
pub fn cmd_docs(action: DocsAction) {
    let result = match action {
        DocsAction::Sync {
            check,
            require_all,
            package,
        } => run_docs_sync(Path::new("."), check, require_all, package.as_deref()),
    };
    if let Err(err) = result {
        eprintln!("error: {err}");
        std::process::exit(1);
    }
}

/// Runs `docs sync` or `docs sync --check` across publishable workspace crates.
pub fn run_docs_sync(
    workspace_root: &Path,
    check: bool,
    require_all: bool,
    only_package: Option<&str>,
) -> Result<(), String> {
    let crates = discover_publishable_crates(workspace_root)?;
    let siblings: HashMap<&str, (&str, &str)> = crates
        .iter()
        .map(|c| (c.lib_name.as_str(), (c.name.as_str(), c.lib_name.as_str())))
        .collect();
    let mut synced = 0usize;
    let mut skipped_legacy = Vec::new();
    let mut drifted = Vec::new();
    let mut matched = false;

    for meta in &crates {
        if let Some(filter) = only_package {
            if meta.name != filter {
                continue;
            }
            matched = true;
        }

        let entry_path = workspace_root.join(&meta.entry_rel);
        let src = fs::read_to_string(&entry_path)
            .map_err(|e| format!("read {}: {e}", entry_path.display()))?;

        if has_legacy_readme_include(&src) {
            skipped_legacy.push(meta.name.clone());
            continue;
        }

        let raw_doc = extract_crate_inner_doc(&src);
        if raw_doc.trim().is_empty() {
            return Err(format!(
                "{} ({}) has empty crate-level `//!` docs",
                meta.name, meta.entry_rel
            ));
        }

        let expected = render_readme(meta, &raw_doc, &siblings);
        let readme_path = workspace_root.join(&meta.readme_rel);
        let current = fs::read_to_string(&readme_path).unwrap_or_default();

        if current != expected {
            if check {
                drifted.push(meta.readme_rel.clone());
            } else {
                fs::write(&readme_path, &expected)
                    .map_err(|e| format!("write {}: {e}", readme_path.display()))?;
            }
        }
        synced += 1;
    }

    if let Some(filter) = only_package {
        if !matched {
            return Err(format!("publishable crate `{filter}` not found in workspace"));
        }
    }

    if require_all && !skipped_legacy.is_empty() {
        return Err(format!(
            "{} publishable crate(s) still use `include_str!(\"../README.md\")`: {}",
            skipped_legacy.len(),
            skipped_legacy.join(", ")
        ));
    }

    if !drifted.is_empty() {
        return Err(format!(
            "{} crate README(s) out of sync with `src/lib.rs` (run `cargo xtask docs sync`):\n  - {}",
            drifted.len(),
            drifted.join("\n  - ")
        ));
    }

    let mode = if check { "checked" } else { "synced" };
    println!(
        "docs sync: {mode} {synced} publishable crate(s); {} unmigrated remaining.",
        skipped_legacy.len()
    );
    Ok(())
}

/// Discovers every workspace crate without `publish = false`.
pub fn discover_publishable_crates(workspace_root: &Path) -> Result<Vec<CrateDocMeta>, String> {
    let root_toml_path = workspace_root.join("Cargo.toml");
    let root_text = fs::read_to_string(&root_toml_path)
        .map_err(|e| format!("read {}: {e}", root_toml_path.display()))?;
    let root_val: toml::Value = toml::from_str(&root_text)
        .map_err(|e| format!("parse {}: {e}", root_toml_path.display()))?;

    let members = root_val
        .get("workspace")
        .and_then(|w| w.get("members"))
        .and_then(toml::Value::as_array)
        .ok_or_else(|| "missing [workspace].members in Cargo.toml".to_owned())?;

    let mut out = Vec::new();
    for m in members {
        let Some(rel_dir) = m.as_str() else {
            continue;
        };
        let manifest_path = workspace_root.join(rel_dir).join("Cargo.toml");
        let Ok(manifest_text) = fs::read_to_string(&manifest_path) else {
            continue;
        };
        let Ok(val) = toml::from_str::<toml::Value>(&manifest_text) else {
            continue;
        };
        let Some(pkg) = val.get("package").and_then(toml::Value::as_table) else {
            continue;
        };
        if pkg.get("publish").and_then(toml::Value::as_bool) == Some(false) {
            continue;
        }
        let Some(name) = pkg.get("name").and_then(toml::Value::as_str) else {
            continue;
        };
        let lib_name = val
            .get("lib")
            .and_then(|l| l.get("name"))
            .and_then(toml::Value::as_str)
            .map(str::to_owned)
            .unwrap_or_else(|| name.replace('-', "_"));
        let lib_path = val
            .get("lib")
            .and_then(|l| l.get("path"))
            .and_then(toml::Value::as_str);

        let entry_rel = if let Some(lp) = lib_path {
            format!("{rel_dir}/{lp}")
        } else if workspace_root.join(rel_dir).join("src/lib.rs").exists() {
            format!("{rel_dir}/src/lib.rs")
        } else {
            format!("{rel_dir}/src/main.rs")
        };

        let readme_file = pkg
            .get("readme")
            .and_then(toml::Value::as_str)
            .unwrap_or("README.md");
        let readme_rel = PathBuf::from(rel_dir)
            .join(readme_file)
            .to_string_lossy()
            .replace('\\', "/");

        out.push(CrateDocMeta {
            name: name.to_owned(),
            lib_name,
            rel_dir: rel_dir.to_owned(),
            entry_rel,
            readme_rel,
        });
    }
    Ok(out)
}

/// Returns `true` if `src` still embeds `README.md` via `include_str!("../README.md")`.
pub fn has_legacy_readme_include(src: &str) -> bool {
    src.contains("include_str!(\"../README.md\")")
}

/// Extracts the leading crate-level `//!` doc comment block from a Rust entry file.
pub fn extract_crate_inner_doc(src: &str) -> String {
    let mut lines = Vec::new();
    let mut started = false;
    for raw_line in src.lines() {
        let trimmed = raw_line.trim_start();
        if let Some(rest) = trimmed.strip_prefix("//!") {
            started = true;
            let content = rest.strip_prefix(' ').unwrap_or(rest);
            lines.push(content.trim_end());
        } else if !started && (trimmed.is_empty() || trimmed.starts_with("#![")) {
            continue;
        } else if started && trimmed.is_empty() {
            // Allow an isolated blank line before trailing `#![...]` attributes only if more `//!`
            // does not follow; stop at the first non-`//!` item.
            break;
        } else {
            break;
        }
    }
    while lines.last().is_some_and(|l| l.is_empty()) {
        lines.pop();
    }
    lines.join("\n")
}

/// Renders a complete crates.io / GitHub `README.md` from a crate's metadata and `//!` rustdoc,
/// resolving cross-crate intra-doc links against workspace `siblings`.
pub fn render_readme(
    meta: &CrateDocMeta,
    raw_doc: &str,
    siblings: &HashMap<&str, (&str, &str)>,
) -> String {
    let transformed =
        transform_rustdoc_to_markdown(raw_doc, &meta.name, &meta.lib_name, siblings);
    let mut out = String::with_capacity(transformed.len() + 512);
    out.push_str(GENERATED_HEADER);
    out.push_str("\n\n");
    out.push_str(&format!("# `{}`\n\n", meta.name));
    out.push_str(&format!(
        "[![crates.io](https://img.shields.io/crates/v/{name}.svg)](https://crates.io/crates/{name})\n\
         [![docs.rs](https://docs.rs/{name}/badge.svg)](https://docs.rs/{name})\n\
         [![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)\n\n",
        name = meta.name,
    ));

    if meta.name == "nativeview" {
        out.push_str(
            "[Website](https://nativeview.org) · [Documentation](https://nativeview.org/docs) · [Live Examples](https://nativeview.org/examples) · [API Reference](https://docs.rs/nativeview)\n\n",
        );
    } else {
        out.push_str(&format!(
            "Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.\n\n\
             [Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/{name}) · [Repository](https://github.com/nativeview/nativeview/tree/main/{dir})\n\n",
            name = meta.name,
            dir = meta.rel_dir,
        ));
    }

    out.push_str(transformed.trim());
    out.push_str("\n\n## License\n\nLicensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).\n");
    out
}

/// Converts rustdoc markdown into GitHub / crates.io markdown:
/// - Strips hidden `# ` lines inside Rust code fences and normalizes fence tags (`rust,no_run` → `rust`).
/// - Rewrites Rust intra-doc links to `https://docs.rs/<crate>/latest/<lib_name>/?search=<item>`
///   (or sibling crate / `doc.rust-lang.org` URLs for cross-crate and stdlib paths).
pub fn transform_rustdoc_to_markdown(
    input: &str,
    crate_name: &str,
    lib_name: &str,
    siblings: &HashMap<&str, (&str, &str)>,
) -> String {
    let mut out = Vec::new();
    let mut in_fence = false;
    let mut in_rust_fence = false;
    let mut fence_delim = "```";

    for line in input.lines() {
        let trimmed = line.trim_start();
        if !in_fence {
            if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
                fence_delim = if trimmed.starts_with("~~~") { "~~~" } else { "```" };
                let info = trimmed[3..].trim();
                in_fence = true;
                in_rust_fence = is_rust_fence_info(info);
                if in_rust_fence {
                    let indent = &line[..line.len() - trimmed.len()];
                    out.push(format!("{indent}{fence_delim}rust"));
                } else {
                    out.push(line.to_owned());
                }
                continue;
            }
            out.push(rewrite_intradoc_links(line, crate_name, lib_name, siblings));
        } else {
            if trimmed.starts_with(fence_delim) && trimmed[3..].trim().is_empty() {
                in_fence = false;
                in_rust_fence = false;
                out.push(line.to_owned());
                continue;
            }
            if in_rust_fence && is_hidden_doctest_line(line) {
                continue;
            }
            if in_rust_fence {
                if let Some(unescaped) = line.strip_prefix("##") {
                    out.push(format!("#{unescaped}"));
                    continue;
                }
            }
            out.push(line.to_owned());
        }
    }

    out.join("\n")
}

fn is_rust_fence_info(info: &str) -> bool {
    if info.is_empty() {
        return true;
    }
    let tokens: Vec<&str> = info.split([',', ' ']).filter(|s| !s.is_empty()).collect();
    if tokens.iter().any(|t| *t == "rust") {
        return true;
    }
    tokens.iter().all(|t| {
        matches!(
            *t,
            "no_run" | "ignore" | "should_panic" | "compile_fail" | "edition2021" | "edition2024"
        )
    })
}

fn is_hidden_doctest_line(line: &str) -> bool {
    if line == "#" {
        return true;
    }
    line.starts_with("# ") && !line.starts_with("##")
}

fn percent_encode_query(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

fn docs_rs_url(
    crate_name: &str,
    lib_name: &str,
    target: &str,
    siblings: &HashMap<&str, (&str, &str)>,
) -> String {
    let trimmed = target.trim().trim_matches('`');
    let without_disambig = trimmed
        .split_once('@')
        .map_or(trimmed, |(_, rest)| rest);
    let stripped_local = without_disambig
        .strip_prefix("crate::")
        .or_else(|| without_disambig.strip_prefix("self::"));
    let (is_local, raw_path) = match stripped_local {
        Some(rest) => (true, rest),
        None => (false, without_disambig),
    };
    let cleaned = raw_path.trim_end_matches("()").trim_end_matches('!');

    if !is_local {
        let (first, rest_opt) = match cleaned.split_once("::") {
            Some((head, tail)) => (head, Some(tail)),
            None => (cleaned, None),
        };
        if matches!(first, "std" | "core" | "alloc") {
            return match rest_opt {
                Some(rest) => format!(
                    "https://doc.rust-lang.org/{first}/?search={}",
                    percent_encode_query(rest)
                ),
                None => format!("https://doc.rust-lang.org/{first}/"),
            };
        }
        if let Some(&(target_pkg, target_lib)) = siblings.get(first) {
            return match rest_opt {
                Some(rest) => format!(
                    "https://docs.rs/{target_pkg}/latest/{target_lib}/?search={}",
                    percent_encode_query(rest)
                ),
                None => format!("https://docs.rs/{target_pkg}/latest/{target_lib}/"),
            };
        }
        if first.starts_with("nativeview_") {
            let target_pkg = first.replace('_', "-");
            return match rest_opt {
                Some(rest) => format!(
                    "https://docs.rs/{target_pkg}/latest/{first}/?search={}",
                    percent_encode_query(rest)
                ),
                None => format!("https://docs.rs/{target_pkg}/latest/{first}/"),
            };
        }
    }

    let encoded = percent_encode_query(cleaned);
    format!("https://docs.rs/{crate_name}/latest/{lib_name}/?search={encoded}")
}

fn looks_like_rust_path(s: &str) -> bool {
    let inner = s.trim().trim_matches('`');
    if inner.is_empty()
        || inner.contains(' ')
        || inner.starts_with("http://")
        || inner.starts_with("https://")
        || inner.starts_with('#')
        || inner.starts_with('/')
        || inner.contains(".md")
    {
        return false;
    }
    inner.bytes().all(|b| {
        b.is_ascii_alphanumeric() || matches!(b, b'_' | b':' | b'!' | b'(' | b')' | b'@')
    })
}

/// Rewrites `[`Item`]` and `[label](crate::Item)` intra-doc links outside inline code spans.
fn rewrite_intradoc_links(
    line: &str,
    crate_name: &str,
    lib_name: &str,
    siblings: &HashMap<&str, (&str, &str)>,
) -> String {
    let bytes = line.as_bytes();
    let mut out = String::with_capacity(line.len() + 32);
    let mut i = 0;

    while i < bytes.len() {
        // Preserve inline code spans verbatim.
        if bytes[i] == b'`' {
            let start = i;
            let mut ticks = 0;
            while i < bytes.len() && bytes[i] == b'`' {
                ticks += 1;
                i += 1;
            }
            let close = find_closing_ticks(line, i, ticks);
            match close {
                Some(end) => {
                    out.push_str(&line[start..end]);
                    i = end;
                }
                None => {
                    out.push_str(&line[start..i]);
                }
            }
            continue;
        }

        // Preserve image syntax `![alt](url)`.
        if bytes[i] == b'!' && i + 1 < bytes.len() && bytes[i + 1] == b'[' {
            out.push('!');
            i += 1;
            continue;
        }

        if bytes[i] == b'[' {
            if let Some(close_bracket) = find_matching_bracket(line, i) {
                let label = &line[i + 1..close_bracket];
                let after = close_bracket + 1;

                // Explicit link `[label](target)`
                if after < bytes.len() && bytes[after] == b'(' {
                    if let Some(close_paren) = line[after + 1..].find(')') {
                        let target = &line[after + 1..after + 1 + close_paren];
                        if looks_like_rust_path(target) {
                            let url = docs_rs_url(crate_name, lib_name, target, siblings);
                            out.push_str(&format!("[{label}]({url})"));
                        } else {
                            out.push_str(&line[i..after + 2 + close_paren]);
                        }
                        i = after + 2 + close_paren;
                        continue;
                    }
                }

                // Reference link `[label][target]`
                if after < bytes.len() && bytes[after] == b'[' {
                    if let Some(close_ref) = line[after + 1..].find(']') {
                        let target = &line[after + 1..after + 1 + close_ref];
                        if looks_like_rust_path(target) {
                            let url = docs_rs_url(crate_name, lib_name, target, siblings);
                            out.push_str(&format!("[{label}]({url})"));
                            i = after + 2 + close_ref;
                            continue;
                        }
                    }
                }

                // Shortcut intra-doc link `` [`Type`] `` or `` [`mod::Type`] ``
                if label.starts_with('`')
                    && label.ends_with('`')
                    && label.len() > 2
                    && looks_like_rust_path(label)
                {
                    let url = docs_rs_url(crate_name, lib_name, label, siblings);
                    out.push_str(&format!("[{label}]({url})"));
                    i = after;
                    continue;
                }
            }
        }

        let ch = line[i..].chars().next().unwrap_or(' ');
        out.push(ch);
        i += ch.len_utf8();
    }

    out
}

fn find_closing_ticks(s: &str, mut i: usize, ticks: usize) -> Option<usize> {
    let bytes = s.as_bytes();
    while i < bytes.len() {
        if bytes[i] == b'`' {
            let mut count = 0;
            while i < bytes.len() && bytes[i] == b'`' {
                count += 1;
                i += 1;
            }
            if count == ticks {
                return Some(i);
            }
        } else {
            i += 1;
        }
    }
    None
}

fn find_matching_bracket(s: &str, open: usize) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut i = open + 1;
    let mut in_tick = false;
    while i < bytes.len() {
        match bytes[i] {
            b'`' => in_tick = !in_tick,
            b']' if !in_tick => return Some(i),
            b'[' if !in_tick => return None,
            _ => {}
        }
        i += 1;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_leading_inner_doc_and_skips_leading_attrs() {
        let src = "#![allow(dead_code)]\n//! Title line\n//!\n//! Body with [`Foo`].\n\npub struct Foo;\n";
        assert_eq!(extract_crate_inner_doc(src), "Title line\n\nBody with [`Foo`].");
    }

    #[test]
    fn strips_hidden_doctest_lines_and_normalizes_rust_fence() {
        let doc = "Intro [`NodeStore`] and [tx](crate::Transaction).\n\n```rust,no_run\n# fn main() {\nlet x = 1;\n##[derive(Debug)]\n# }\n```\n";
        let md = transform_rustdoc_to_markdown(
            doc,
            "nativeview-store",
            "nativeview_store",
            &HashMap::new(),
        );
        assert!(md.contains("[`NodeStore`](https://docs.rs/nativeview-store/latest/nativeview_store/?search=NodeStore)"));
        assert!(md.contains("[tx](https://docs.rs/nativeview-store/latest/nativeview_store/?search=Transaction)"));
        assert!(md.contains("```rust\nlet x = 1;\n#[derive(Debug)]\n```"), "{md}");
        assert!(!md.contains("# fn main()"));
    }

    #[test]
    fn preserves_external_links_images_and_inline_code() {
        let doc = "![Hero](https://nativeview.org/assets/docs/hero-dark.svg)\nSee `[`NotALink`]` and [Docs](https://nativeview.org/docs).";
        let md = transform_rustdoc_to_markdown(doc, "nativeview", "nativeview", &HashMap::new());
        assert_eq!(md, doc);
    }

    #[test]
    fn resolves_cross_crate_and_stdlib_links_to_target_docs() {
        let mut siblings = HashMap::new();
        siblings.insert("nv_runtime", ("nativeview-runtime", "nv_runtime"));
        siblings.insert("nativeview_store", ("nativeview-store", "nativeview_store"));

        let doc = "Uses [`core::hash::Hasher`], [`nv_runtime::SurfaceRuntime`], [`nativeview_store`], and [view](mod@view).";
        let md = transform_rustdoc_to_markdown(
            doc,
            "nativeview-hash",
            "nativeview_hash",
            &siblings,
        );
        assert!(md.contains("[`core::hash::Hasher`](https://doc.rust-lang.org/core/?search=hash%3A%3AHasher)"), "{md}");
        assert!(md.contains("[`nv_runtime::SurfaceRuntime`](https://docs.rs/nativeview-runtime/latest/nv_runtime/?search=SurfaceRuntime)"), "{md}");
        assert!(md.contains("[`nativeview_store`](https://docs.rs/nativeview-store/latest/nativeview_store/)"), "{md}");
        assert!(md.contains("[view](https://docs.rs/nativeview-hash/latest/nativeview_hash/?search=view)"), "{md}");
    }
}
