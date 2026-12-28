//! Tier-3 zero-linker app component manifest emitter (`emit_dev_components_manifest`).
//!
//! Walks the crate's reachable Rust module graph starting from its crate root (`lib.rs` or
//! `main.rs`), discovers concrete (non-generic, no `where` clause) `pub #[component]` functions,
//! propagates enclosing `#[cfg(...)]` gates, and writes `dev_components.generated.rs` into
//! `out_dir` with an idempotent `register_dev_components` function. Works identically on native
//! targets and `wasm32` without linker sections or `.rlib` dead-stripping.

mod lexer;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use crate::error::CodegenError;
use lexer::{Tok, TokKind, find_matching, lex_rust};

/// Generated filename written inside `out_dir` by [`emit_dev_components_manifest`].
pub const DEV_COMPONENTS_MANIFEST_FILE: &str = "dev_components.generated.rs";

#[derive(Clone, Debug, PartialEq, Eq)]
struct DiscoveredComponent {
    path: String,
    cfgs: Vec<String>,
}

/// Scans the target crate rooted at `src_dir` (`lib.rs`, or `main.rs` when no `lib.rs` exists)
/// along its reachable module graph and writes `dev_components.generated.rs` inside `out_dir`.
///
/// Only rewrites the output file when its generated contents change so incremental `build.rs`
/// builds avoid spurious recompilations.
pub fn emit_dev_components_manifest(
    src_dir: &Path,
    out_dir: &Path,
) -> Result<PathBuf, CodegenError> {
    let root_file = resolve_crate_root(src_dir)?;
    let discovered = discover_from_root(&root_file)?;
    let content = render_manifest(&discovered);
    fs::create_dir_all(out_dir).map_err(|e| CodegenError::io_path(out_dir, e))?;
    let out_path = out_dir.join(DEV_COMPONENTS_MANIFEST_FILE);
    let unchanged = fs::read_to_string(&out_path)
        .map(|existing| existing == content)
        .unwrap_or(false);
    if !unchanged {
        fs::write(&out_path, content).map_err(|e| CodegenError::io_path(&out_path, e))?;
    }
    Ok(out_path)
}

/// Discovers sorted crate-relative paths (`crate::...::CompName`) of concrete `pub #[component]`
/// items reachable from `src_dir/lib.rs` (or `src_dir/main.rs` if `lib.rs` is absent).
pub fn discover_dev_components(src_dir: &Path) -> Result<Vec<String>, CodegenError> {
    let root_file = resolve_crate_root(src_dir)?;
    Ok(discover_from_root(&root_file)?
        .into_iter()
        .map(|c| c.path)
        .collect())
}

fn resolve_crate_root(src_dir: &Path) -> Result<PathBuf, CodegenError> {
    if !src_dir.is_dir() {
        return Err(CodegenError::validation(format!(
            "src_dir '{}' does not exist or is not a directory",
            src_dir.display()
        )));
    }
    let lib_rs = src_dir.join("lib.rs");
    if lib_rs.is_file() {
        return Ok(lib_rs);
    }
    let main_rs = src_dir.join("main.rs");
    if main_rs.is_file() {
        return Ok(main_rs);
    }
    Err(CodegenError::validation(format!(
        "no crate root `lib.rs` or `main.rs` found in '{}'",
        src_dir.display()
    )))
}

fn discover_from_root(root_file: &Path) -> Result<Vec<DiscoveredComponent>, CodegenError> {
    let mut visited_files = BTreeSet::new();
    let mut found: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut mod_path = vec!["crate".to_owned()];
    let mut cfg_stack = Vec::new();
    walk_module_file(
        root_file,
        true,
        &mut mod_path,
        &mut cfg_stack,
        &mut visited_files,
        &mut found,
    )?;
    Ok(found
        .into_iter()
        .map(|(path, cfgs)| DiscoveredComponent { path, cfgs })
        .collect())
}

fn walk_module_file(
    file: &Path,
    is_crate_root: bool,
    mod_path: &mut Vec<String>,
    cfg_stack: &mut Vec<String>,
    visited_files: &mut BTreeSet<PathBuf>,
    found: &mut BTreeMap<String, Vec<String>>,
) -> Result<(), CodegenError> {
    let canon = fs::canonicalize(file).unwrap_or_else(|_| file.to_path_buf());
    if !visited_files.insert(canon) {
        return Ok(());
    }
    let source = fs::read_to_string(file).map_err(|e| CodegenError::io_path(file, e))?;
    let toks = lex_rust(&source);
    let is_mod_dir_file =
        is_crate_root || file.file_name().and_then(|n| n.to_str()) == Some("mod.rs");
    scan_module_tokens(
        &source,
        &toks,
        0,
        toks.len(),
        file,
        is_mod_dir_file,
        is_crate_root,
        mod_path,
        cfg_stack,
        visited_files,
        found,
    )
}

#[allow(clippy::too_many_arguments)]
fn scan_module_tokens(
    src: &str,
    toks: &[Tok<'_>],
    start: usize,
    end: usize,
    current_file: &Path,
    is_mod_dir_file: bool,
    is_crate_root: bool,
    mod_path: &mut Vec<String>,
    cfg_stack: &mut Vec<String>,
    visited_files: &mut BTreeSet<PathBuf>,
    found: &mut BTreeMap<String, Vec<String>>,
) -> Result<(), CodegenError> {
    let mut i = start;
    let mut has_component_attr = false;
    let mut has_cfg_test = false;
    let mut item_cfgs: Vec<String> = Vec::new();
    let mut mod_path_attr: Option<String> = None;

    while i < end {
        if toks[i].kind == TokKind::Punct(b'#')
            && i + 1 < end
            && toks[i + 1].kind == TokKind::Punct(b'[')
            && let Some(close) = find_matching(toks, i + 1, end, b'[', b']')
        {
            let inner = &toks[i + 2..close];
            if is_component_attr(inner) {
                has_component_attr = true;
            }
            if is_cfg_attr(inner) {
                if is_cfg_test_attr(inner) {
                    has_cfg_test = true;
                } else {
                    item_cfgs.push(src[toks[i].start..toks[close].end].trim().to_owned());
                }
            }
            if let Some(p) = extract_path_attr(inner) {
                mod_path_attr = Some(p);
            }
            i = close + 1;
            continue;
        }
        if toks[i].kind == TokKind::Punct(b'#')
            && i + 2 < end
            && toks[i + 1].kind == TokKind::Punct(b'!')
            && toks[i + 2].kind == TokKind::Punct(b'[')
            && let Some(close) = find_matching(toks, i + 2, end, b'[', b']')
        {
            i = close + 1;
            continue;
        }

        if has_cfg_test {
            has_cfg_test = false;
            has_component_attr = false;
            item_cfgs.clear();
            mod_path_attr = None;
            i = skip_item(toks, i, end);
            continue;
        }

        let (vis, after_vis) = parse_visibility(toks, i, end);

        if after_vis + 2 < end
            && toks[after_vis].kind == TokKind::Ident("mod")
            && let TokKind::Ident(mod_name) = toks[after_vis + 1].kind
        {
            let reachable = is_crate_root || matches!(vis, Vis::Pub | Vis::PubCrate);
            let next = after_vis + 2;
            let cfgs = core::mem::take(&mut item_cfgs);
            let path_override = mod_path_attr.take();
            has_component_attr = false;
            if toks[next].kind == TokKind::Punct(b';') {
                if reachable
                    && let Some(child_file) = resolve_child_mod_file(
                        current_file,
                        is_mod_dir_file,
                        mod_name,
                        path_override.as_deref(),
                    )
                {
                    let prev_cfg_len = cfg_stack.len();
                    cfg_stack.extend(cfgs);
                    mod_path.push(mod_name.to_owned());
                    walk_module_file(
                        &child_file,
                        false,
                        mod_path,
                        cfg_stack,
                        visited_files,
                        found,
                    )?;
                    mod_path.pop();
                    cfg_stack.truncate(prev_cfg_len);
                }
                i = next + 1;
                continue;
            }
            if toks[next].kind == TokKind::Punct(b'{')
                && let Some(close) = find_matching(toks, next, end, b'{', b'}')
            {
                if reachable {
                    let prev_cfg_len = cfg_stack.len();
                    cfg_stack.extend(cfgs);
                    mod_path.push(mod_name.to_owned());
                    scan_module_tokens(
                        src,
                        toks,
                        next + 1,
                        close,
                        current_file,
                        is_mod_dir_file,
                        false,
                        mod_path,
                        cfg_stack,
                        visited_files,
                        found,
                    )?;
                    mod_path.pop();
                    cfg_stack.truncate(prev_cfg_len);
                }
                i = close + 1;
                continue;
            }
        }

        if has_component_attr {
            let cfgs = core::mem::take(&mut item_cfgs);
            mod_path_attr = None;
            has_component_attr = false;
            if vis == Vis::Pub
                && after_vis + 2 < end
                && toks[after_vis].kind == TokKind::Ident("fn")
                && let TokKind::Ident(fn_name) = toks[after_vis + 1].kind
                && toks[after_vis + 2].kind == TokKind::Punct(b'(')
                && !fn_has_where_clause(toks, after_vis + 2, end)
            {
                let full_path = format!("{}::{fn_name}", mod_path.join("::"));
                let mut all_cfgs = cfg_stack.clone();
                all_cfgs.extend(cfgs);
                found.entry(full_path).or_insert(all_cfgs);
            }
            i = skip_item(toks, i, end);
            continue;
        }

        item_cfgs.clear();
        mod_path_attr = None;
        i = skip_item(toks, i, end);
    }
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Vis {
    Private,
    Pub,
    PubCrate,
    PubRestricted,
}

fn parse_visibility(toks: &[Tok<'_>], i: usize, end: usize) -> (Vis, usize) {
    if i >= end || toks[i].kind != TokKind::Ident("pub") {
        return (Vis::Private, i);
    }
    if i + 1 < end
        && toks[i + 1].kind == TokKind::Punct(b'(')
        && let Some(close) = find_matching(toks, i + 1, end, b'(', b')')
    {
        let vis = if close == i + 3 && toks[i + 2].kind == TokKind::Ident("crate") {
            Vis::PubCrate
        } else {
            Vis::PubRestricted
        };
        return (vis, close + 1);
    }
    (Vis::Pub, i + 1)
}

fn fn_has_where_clause(toks: &[Tok<'_>], open_paren: usize, end: usize) -> bool {
    let Some(close_paren) = find_matching(toks, open_paren, end, b'(', b')') else {
        return true;
    };
    let mut i = close_paren + 1;
    while i < end {
        match toks[i].kind {
            TokKind::Punct(b'{') | TokKind::Punct(b';') => return false,
            TokKind::Ident("where") => return true,
            _ => i += 1,
        }
    }
    false
}

fn skip_item(toks: &[Tok<'_>], mut i: usize, end: usize) -> usize {
    while i < end {
        match toks[i].kind {
            TokKind::Punct(b';') => return i + 1,
            TokKind::Punct(b'{') => {
                return find_matching(toks, i, end, b'{', b'}').map_or(end, |c| c + 1);
            }
            TokKind::Punct(b'(') => {
                i = find_matching(toks, i, end, b'(', b')').map_or(end, |c| c + 1);
            }
            TokKind::Punct(b'[') => {
                i = find_matching(toks, i, end, b'[', b']').map_or(end, |c| c + 1);
            }
            _ => i += 1,
        }
    }
    end
}

fn resolve_child_mod_file(
    current_file: &Path,
    is_mod_dir_file: bool,
    mod_name: &str,
    path_override: Option<&str>,
) -> Option<PathBuf> {
    let parent_dir = current_file.parent()?;
    let base_dir = if is_mod_dir_file {
        parent_dir.to_path_buf()
    } else {
        let stem = current_file.file_stem()?.to_str()?;
        parent_dir.join(stem)
    };
    if let Some(rel) = path_override {
        let p = parent_dir.join(rel);
        if p.is_file() {
            return Some(p);
        }
        let alt = base_dir.join(rel);
        return alt.is_file().then_some(alt);
    }
    let direct = base_dir.join(format!("{mod_name}.rs"));
    if direct.is_file() {
        return Some(direct);
    }
    let nested = base_dir.join(mod_name).join("mod.rs");
    nested.is_file().then_some(nested)
}

fn render_manifest(items: &[DiscoveredComponent]) -> String {
    let mut out = String::from(
        "// @generated by `nativeview_codegen::emit_dev_components_manifest`.\n\
         // Do not edit by hand; regenerate via your crate's `build.rs`.\n\n\
         /// Registers all discovered concrete `pub #[component]` constructors in this crate.\n\
         #[cfg(feature = \"origins\")]\n\
         pub fn register_dev_components() {\n\
         \x20\x20\x20\x20static REGISTERED: ::core::sync::atomic::AtomicBool =\n\
         \x20\x20\x20\x20\x20\x20\x20\x20::core::sync::atomic::AtomicBool::new(false);\n\
         \x20\x20\x20\x20if REGISTERED.load(::core::sync::atomic::Ordering::Relaxed)\n\
         \x20\x20\x20\x20\x20\x20\x20\x20|| REGISTERED.swap(true, ::core::sync::atomic::Ordering::AcqRel)\n\
         \x20\x20\x20\x20{\n\
         \x20\x20\x20\x20\x20\x20\x20\x20return;\n\
         \x20\x20\x20\x20}\n",
    );
    for item in items {
        for cfg in &item.cfgs {
            out.push_str("    ");
            out.push_str(cfg);
            out.push('\n');
        }
        out.push_str("    ");
        out.push_str(&item.path);
        out.push_str("::__nv_register_dev_component();\n");
    }
    out.push_str("}\n");
    out
}

fn is_component_attr(inner: &[Tok<'_>]) -> bool {
    let mut last_ident = None;
    let mut i = 0;
    while i < inner.len() {
        match inner[i].kind {
            TokKind::Ident(id) => {
                last_ident = Some(id);
                i += 1;
            }
            TokKind::Punct(b':')
                if i + 1 < inner.len() && inner[i + 1].kind == TokKind::Punct(b':') =>
            {
                i += 2;
            }
            TokKind::Punct(b'(') => break,
            _ => return false,
        }
    }
    matches!(last_ident, Some("component" | "component_with_origins"))
}

fn is_cfg_attr(inner: &[Tok<'_>]) -> bool {
    inner
        .first()
        .is_some_and(|t| t.kind == TokKind::Ident("cfg"))
        && inner.get(1).is_some_and(|t| t.kind == TokKind::Punct(b'('))
}

/// Returns `true` ONLY when `#[cfg(...)]` affirmatively requires `test` (`#[cfg(test)]` or
/// `#[cfg(all(..., test, ...))]`), never for `#[cfg(not(test))]`!
fn is_cfg_test_attr(inner: &[Tok<'_>]) -> bool {
    if !is_cfg_attr(inner) {
        return false;
    }
    let Some(close) = find_matching(inner, 1, inner.len(), b'(', b')') else {
        return false;
    };
    cfg_pred_is_test_only(&inner[2..close])
}

fn cfg_pred_is_test_only(pred: &[Tok<'_>]) -> bool {
    if pred.len() == 1 && pred[0].kind == TokKind::Ident("test") {
        return true;
    }
    if pred
        .first()
        .is_some_and(|t| t.kind == TokKind::Ident("all"))
        && pred.get(1).is_some_and(|t| t.kind == TokKind::Punct(b'('))
        && let Some(close) = find_matching(pred, 1, pred.len(), b'(', b')')
    {
        return split_top_level_commas(&pred[2..close])
            .into_iter()
            .any(cfg_pred_is_test_only);
    }
    false
}

fn split_top_level_commas<'a, 'b>(toks: &'a [Tok<'b>]) -> Vec<&'a [Tok<'b>]> {
    let mut parts = Vec::new();
    let mut start = 0usize;
    let mut depth = 0usize;
    for (idx, tok) in toks.iter().enumerate() {
        match tok.kind {
            TokKind::Punct(b'(' | b'[' | b'{') => depth += 1,
            TokKind::Punct(b')' | b']' | b'}') => depth = depth.saturating_sub(1),
            TokKind::Punct(b',') if depth == 0 => {
                parts.push(&toks[start..idx]);
                start = idx + 1;
            }
            _ => {}
        }
    }
    if start <= toks.len() {
        parts.push(&toks[start..]);
    }
    parts
}

fn extract_path_attr(inner: &[Tok<'_>]) -> Option<String> {
    if inner.len() == 3
        && inner[0].kind == TokKind::Ident("path")
        && inner[1].kind == TokKind::Punct(b'=')
        && let TokKind::Str(ref s) = inner[2].kind
    {
        return Some(s.clone());
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn walks_crate_module_graph_propagates_cfgs_and_skips_private_where_test_and_bins() {
        let tmp = std::env::temp_dir().join(format!("nv_codegen_h8_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let src = tmp.join("src");
        let out = tmp.join("out");
        fs::create_dir_all(src.join("cards")).unwrap();
        fs::create_dir_all(src.join("bin")).unwrap();
        fs::create_dir_all(src.join("internal_root")).unwrap();

        fs::write(
            src.join("lib.rs"),
            r##"
            // #[component] pub fn CommentedOut() -> impl View {}
            const DOC: &str = "#[component] pub fn InString() {}";
            pub mod cards;
            mod internal_root;
            #[cfg(test)]
            mod external_tests;

            #[component]
            pub fn AppRoot() -> impl View {}

            #[cfg(not(test))]
            #[component]
            pub fn ProdOnlyCard() -> impl View {}

            #[component]
            pub fn GenericBox<T>(val: T) -> impl View {}

            #[component]
            pub fn WhereBox(val: impl Clone) -> impl View where String: Clone {}

            #[component]
            fn PrivateHelper() -> impl View {}
            "##,
        )
        .unwrap();
        fs::write(
            src.join("main.rs"),
            "#[component]\npub fn MainBinComp() -> impl View {}\n",
        )
        .unwrap();
        fs::write(
            src.join("bin/tool.rs"),
            "#[component]\npub fn ExtraBinComp() -> impl View {}\n",
        )
        .unwrap();
        fs::write(
            src.join("external_tests.rs"),
            "#[component]\npub fn ExternalTestComp() -> impl View {}\n",
        )
        .unwrap();
        fs::write(
            src.join("internal_root.rs"),
            "mod deep_private;\n#[component]\npub fn RootModPublicComp() -> impl View {}\n",
        )
        .unwrap();
        fs::write(
            src.join("internal_root/deep_private.rs"),
            "#[component]\npub fn UnreachablePrivateSub() -> impl View {}\n",
        )
        .unwrap();
        fs::write(
            src.join("cards/mod.rs"),
            r#"
            #[cfg(feature = "billing")]
            pub mod badge;
            #[component]
            pub fn PricingCard() -> impl View {}
            "#,
        )
        .unwrap();
        fs::write(
            src.join("cards/badge.rs"),
            "#[nativeview_view::component]\npub fn StatusBadge() -> impl View {}\n",
        )
        .unwrap();
        fs::write(
            src.join("cards/orphan.rs"),
            "#[component]\npub fn OrphanComp() -> impl View {}\n",
        )
        .unwrap();

        let manifest = emit_dev_components_manifest(&src, &out).unwrap();
        let text = fs::read_to_string(&manifest).unwrap();

        assert!(text.contains("crate::AppRoot::__nv_register_dev_component();"));
        assert!(text.contains(
            "#[cfg(not(test))]\n    crate::ProdOnlyCard::__nv_register_dev_component();"
        ));
        assert!(
            text.contains(
                "crate::internal_root::RootModPublicComp::__nv_register_dev_component();"
            )
        );
        assert!(text.contains("crate::cards::PricingCard::__nv_register_dev_component();"));
        assert!(text.contains(
            "#[cfg(feature = \"billing\")]\n    crate::cards::badge::StatusBadge::__nv_register_dev_component();"
        ));

        for forbidden in [
            "CommentedOut",
            "InString",
            "GenericBox",
            "WhereBox",
            "PrivateHelper",
            "MainBinComp",
            "ExtraBinComp",
            "ExternalTestComp",
            "UnreachablePrivateSub",
            "OrphanComp",
        ] {
            assert!(
                !text.contains(forbidden),
                "unexpected `{forbidden}` in:\n{text}"
            );
        }

        let manifest2 = emit_dev_components_manifest(&src, &out).unwrap();
        assert_eq!(fs::read_to_string(&manifest2).unwrap(), text);
        let _ = fs::remove_dir_all(&tmp);
    }
}
