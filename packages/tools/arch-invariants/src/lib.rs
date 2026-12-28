//! Mechanical architectural invariant scanners for `native-view-engine` (L2 hybrid lint layer).
//!
//! Complements workspace Clippy lints (`Cargo.toml` + `clippy.toml`), `ast-grep`
//! (`lints/ast-grep/`), and `cargo-deny` (`deny.toml`) with cross-crate `guppy` DAG rules,
//! cross-file `syn` AST checks, repo hygiene, and benchmark / allocation-guard coverage.
#![cfg_attr(doctest, doc = include_str!("../README.md"))]

pub mod ast_enums;
pub mod dag;
pub mod dup_functions;
pub mod guards;
pub mod host_runtimes;
pub mod hygiene;
pub mod inline_style_keys;
pub mod manifest_boundaries;
pub mod native;
pub mod placement;
pub mod ratchet;
pub mod scene;
pub mod single_source_abi_guard;
pub mod source;
pub mod spec_registry;

pub use dag::{examples as examples_dag, rpc as rpc_dag};
pub use guards::{
    apple_platforms as apple_platforms_guard, close_request as close_request_guard,
    core_controls as core_controls_guard, docs_site_ui as docs_site_ui_guard,
    drag_drop as drag_drop_guard, dynamic_type as dynamic_type_guard,
    effective_display as effective_display_guard, langtabs as langtabs_guard,
    motion as motion_guard, persistence as persistence_guard, progress as progress_guard,
    showcase_docs as showcase_docs_guard, state_border as state_border_guard,
    ui_focus as ui_focus_guard, ui_primitives as ui_primitives_guard, ui_silos as ui_silos_guard,
    viewport_meta as viewport_meta_guard,
};
pub use guards::eviction::{
    image as image_eviction_guard, link as link_eviction_guard,
    table_semantics as table_semantics_eviction_guard, text_input as text_input_eviction_guard,
};
pub use hygiene::{
    bench, component_dispatch, dir_clutter, dom_readback, extension_points, handles as handle_hygiene, hot_path,
    publish_closure, purity, theme as theme_hygiene,
};
pub use native::{
    box_shape as box_shape_guard, build as native_build, direct_ffi as direct_ffi_guard, gpu_drop_order as gpu_drop_order_guard,
    os_unification as os_unification_guard, skia as skia_native_guard, svg as svg_native_guard,
    tui as tui_guard, widgets as widgets_guard,
};
pub use scene::{
    abi_guard as scene_abi_guard, ast_layout, codegen_53bit, core_tables as core_tables_guard,
    facts_guard as scene_facts_guard, sync_layout,
};
pub use source::{
    files as source_files, lexer as source_lexer, repo_index, rust_modules,
};

use std::fs;
use std::path::{Path, PathBuf};

pub use repo_index::{repo_index, DiskTree, RepoIndex, SourceTree};

/// Documentation files legitimately citing historical acronyms or retired buzzwords.
pub const DOC_EXCLUDES: &[&str] = &[
    "docs/CHANGELOG.md",
    "docs/BACKLOG.md",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Post1B1D,
}

impl Stage {
    pub fn label(self) -> &'static str {
        match self {
            Self::Post1B1D => "Post1B1D",
        }
    }

    pub fn is_enforced(self) -> bool {
        let Ok(raw) = std::env::var("NV_STRICT_INVARIANTS") else {
            return false;
        };
        let trimmed = raw.trim();
        if is_truthy_env(trimmed) {
            return true;
        }
        let needle = match self {
            Self::Post1B1D => "1b1d",
        };
        trimmed
            .split(',')
            .any(|tok| tok.trim().eq_ignore_ascii_case(needle))
    }
}

fn is_truthy_env(val: &str) -> bool {
    val.eq_ignore_ascii_case("1")
        || val.eq_ignore_ascii_case("true")
        || val.eq_ignore_ascii_case("all")
        || val.eq_ignore_ascii_case("yes")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Violation {
    pub path: String,
    pub line: usize,
    pub snippet: String,
    pub reason: String,
}

impl Violation {
    pub fn new(
        path: impl Into<String>,
        line: usize,
        snippet: impl Into<String>,
        reason: impl Into<String>,
    ) -> Self {
        let raw = snippet.into();
        let trimmed = raw.trim();
        let snippet = if trimmed.len() > 140 {
            let mut end = 140;
            while !trimmed.is_char_boundary(end) {
                end -= 1;
            }
            format!("{}...", &trimmed[..end])
        } else {
            trimmed.to_string()
        };
        Self {
            path: path.into(),
            line,
            snippet,
            reason: reason.into(),
        }
    }

    /// A violation at 1-based `line` of `src`, with that line as its snippet.
    pub fn at(path: impl Into<String>, src: &str, line: usize, reason: impl Into<String>) -> Self {
        Self::new(path, line, line_at(src, line), reason)
    }
}

/// Returns `true` ONLY for `#[cfg(test)]` and `#[cfg(all(..., test, ...))]` (direct un-negated
/// `test` identifier). NEVER skips `#[cfg(any(..., test))]`, `#[cfg(not(test))]`, or
/// `#[cfg(feature = "test-utils")]`.
pub fn is_cfg_test_attr(attrs: &[syn::Attribute]) -> bool {
    attrs.iter().any(|attr| {
        attr.path().is_ident("cfg")
            && attr
                .parse_args::<syn::Meta>()
                .is_ok_and(|meta| cfg_meta_is_test_only(&meta))
    })
}

/// [`is_cfg_test_attr`] for the tokens inside one `#[…]` (e.g. `cfg(test)`), for scanners that
/// walk `proc_macro2` tokens instead of a `syn` tree.
pub fn is_cfg_test_attr_tokens(tokens: proc_macro2::TokenStream) -> bool {
    match syn::parse2::<syn::Meta>(tokens) {
        Ok(syn::Meta::List(list)) if list.path.is_ident("cfg") => {
            list.parse_args::<syn::Meta>().is_ok_and(|meta| cfg_meta_is_test_only(&meta))
        }
        _ => false,
    }
}

/// Cargo features that only enable test code (live probes driven by an E2E harness, never
/// shipped): a `#[cfg(feature = "…")]` route gated by one counts as test code in every guard,
/// exactly like `#[cfg(test)]`.
pub const TEST_ONLY_FEATURES: &[&str] = &[
    // `hosts/web-shell`: the `wasm_*_probe` modules `examples/fullstack-issues/e2e` calls.
    "issues-probes",
    // `hosts/web-shell`: E2E-only dev probes (`wasm_probe.rs`) driven by `hosts/web-shell/e2e`.
    "dev-probes",
];

fn cfg_meta_is_test_only(meta: &syn::Meta) -> bool {
    match meta {
        syn::Meta::Path(p) => p.is_ident("test"),
        syn::Meta::NameValue(nv) if nv.path.is_ident("feature") => matches!(
            &nv.value,
            syn::Expr::Lit(syn::ExprLit { lit: syn::Lit::Str(s), .. }) if TEST_ONLY_FEATURES.contains(&s.value().as_str())
        ),
        syn::Meta::List(list) if list.path.is_ident("all") => list
            .parse_args_with(
                syn::punctuated::Punctuated::<syn::Meta, syn::Token![,]>::parse_terminated,
            )
            .is_ok_and(|items| items.iter().any(cfg_meta_is_test_only)),
        syn::Meta::List(list) if list.path.is_ident("any") => list
            .parse_args_with(
                syn::punctuated::Punctuated::<syn::Meta, syn::Token![,]>::parse_terminated,
            )
            .is_ok_and(|items| !items.is_empty() && items.iter().all(cfg_meta_is_test_only)),
        _ => false,
    }
}

pub struct ParsedRustFile {
    pub raw: String,
    pub ast: syn::File,
}

pub fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(3)
        .expect("packages/tools/arch-invariants must sit 3 levels below repo root")
        .to_path_buf()
}

pub fn rel_path(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

/// Codegen test fixtures: `.rs` specs that are inputs of codegen tests, never module specs.
pub const CODEGEN_FIXTURES_DIR: &str = "packages/core/codegen/tests/fixtures/";

pub fn is_self_invariant_file(rel: &str) -> bool {
    rel.starts_with("packages/tools/arch-invariants/") || rel.starts_with("lints/ast-grep/")
}

pub fn is_binary_ext(rel: &str) -> bool {
    const EXTS: &[&str] = &[
        ".png", ".jpg", ".jpeg", ".gif", ".webp", ".ico", ".bmp", ".ttf", ".otf", ".woff",
        ".woff2", ".wasm", ".pdf", ".zip", ".gz", ".tar", ".tgz", ".jar", ".class", ".dex",
        ".so", ".dylib", ".dll", ".a", ".o", ".rlib", ".svg", ".ppm", ".nvpack",
    ];
    EXTS.iter().any(|ext| {
        rel.len() >= ext.len()
            && rel.as_bytes()[rel.len() - ext.len()..].eq_ignore_ascii_case(ext.as_bytes())
    })
}

pub fn line_at(src: &str, line_1based: usize) -> &str {
    src.lines()
        .nth(line_1based.saturating_sub(1))
        .unwrap_or("")
}

/// 1-based line number of byte `offset` in `src` (clamped to its end).
pub fn line_of_offset(src: &str, offset: usize) -> usize {
    src[..offset.min(src.len())].bytes().filter(|&b| b == b'\n').count() + 1
}

/// `true` for an ASCII identifier character (`[A-Za-z0-9_]`).
pub fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Panics with [`violations_report`] unless `violations` is empty.
pub fn assert_no_violations(invariant: &str, violations: &[Violation]) {
    if violations.is_empty() {
        return;
    }
    let msg = violations_report(invariant, violations);
    #[expect(clippy::panic, reason = "architectural invariant assertion failure")]
    {
        panic!("{msg}");
    }
}

/// The failure message of `invariant`: up to 60 violations with their snippets (all of them under
/// `NV_INVARIANTS_FULL=1`).
pub fn violations_report(invariant: &str, violations: &[Violation]) -> String {
    // `NV_INVARIANTS_FULL=1` lists every violation (a fix sweep needs the whole list).
    let shown = if std::env::var("NV_INVARIANTS_FULL").is_ok_and(|raw| is_truthy_env(raw.trim())) {
        violations.len()
    } else {
        60
    };
    let mut msg = format!(
        "\nArchitectural invariant violated: {invariant} ({} violation(s)):\n",
        violations.len()
    );
    for v in violations.iter().take(shown) {
        if v.line > 0 {
            msg.push_str(&format!("  - {}:{}: {}\n", v.path, v.line, v.reason));
        } else {
            msg.push_str(&format!("  - {}: {}\n", v.path, v.reason));
        }
        if !v.snippet.is_empty() {
            msg.push_str(&format!("      snippet: {}\n", v.snippet));
        }
    }
    if violations.len() > shown {
        msg.push_str(&format!(
            "  ... and {} more violation(s) (NV_INVARIANTS_FULL=1 lists all)\n",
            violations.len() - shown
        ));
    }
    msg
}

/// Enforces a shrink-only monotonic ratchet on a staged architectural invariant:
/// - Under `NV_STRICT_INVARIANTS=1` (or the stage name), requires **0** violations.
/// - By default, FAILS if `violations.len() > max_violations` (regression) AND FAILS if
///   `violations.len() < max_violations` (stale ceiling: lower `max_violations` immediately so
///   fixed debt can never silently regress back in).
#[track_caller]
pub fn assert_staged_ratchet(
    stage: Stage,
    invariant: &str,
    max_violations: usize,
    violations: &[Violation],
) {
    if stage.is_enforced() {
        assert_no_violations(&format!("{invariant} [{}]", stage.label()), violations);
        return;
    }
    let report = std::env::var("NV_REPORT_INVARIANTS").is_ok_and(|raw| is_truthy_env(raw.trim()));
    if report {
        eprintln!(
            "\n[NV_REPORT_INVARIANTS][{}] {} — {}/{} violation(s):",
            stage.label(),
            invariant,
            violations.len(),
            max_violations
        );
        for v in violations.iter().take(40) {
            if v.line > 0 {
                eprintln!("  - {}:{}: {}", v.path, v.line, v.reason);
            } else {
                eprintln!("  - {}: {}", v.path, v.reason);
            }
        }
    }
    if violations.len() > max_violations {
        assert_no_violations(
            &format!(
                "{invariant} [{} ratchet regression: {} > ceiling {max_violations}]",
                stage.label(),
                violations.len()
            ),
            violations,
        );
    }
    if violations.len() < max_violations {
        #[expect(clippy::panic, reason = "architectural invariant ratchet ceiling must shrink")]
        {
            panic!(
                "\nStale staged ratchet ceiling for `{invariant}` [{}]: actual violations dropped to {} (ceiling is {max_violations}). Lower the ceiling to {} at {}.\n",
                stage.label(),
                violations.len(),
                violations.len(),
                std::panic::Location::caller(),
            );
        }
    }
}

pub fn walk_files_no_symlinks(dir: &Path, out: &mut Vec<PathBuf>) {
    const SKIP: &[&str] = &[
        "target",
        ".git",
        "node_modules",
        "build",
        ".build",
        ".gradle",
        ".cxx",
        ".dart_tool",
        ".nitro",
        "nitrogen",
        ".kotlin",
        ".vite",
        "Pods",
        "nv-host",
        "pkg",
        "dist",
    ];
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    for path in paths {
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_dir() {
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if !SKIP.contains(&name) {
                walk_files_no_symlinks(&path, out);
            }
        } else if meta.is_file() {
            out.push(path);
        }
    }
}
