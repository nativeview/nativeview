//! Provider wiring (`UiProvider` / `RecipeThemeProvider` / `ThemeProvider`), existing recipe
//! override detection (`with_*_recipe` / `extend_*`), and crate-root `mod <ui>;` declarations.

use std::path::{Path, PathBuf};

use nativeview_cargo::canonicalize_preserving_missing;
use nativeview_edit::{Change, Patch, Project, StepOp};
use nativeview_view_syntax::{Lex, LexTables, ViewArg, parse_call};

use crate::add::update_mod_rs;

use super::root_alias::{
    detect_crate_entry_path, detect_existing_root_ui_alias, is_primary_target_rust_file,
    resolve_root_mod_alias_clash, rewrite_sibling_files_for_displaced_root_alias,
};
use super::{RecipeSlotInfo, is_app_rust_file, stage_file_write};

/// Scans every tracked app `.rs` file under `app_root` in `project` for an existing
/// `.with_<slot>_recipe(` or `.extend_<slot>(` override call, returning
/// `(path, 1-based line, method_name)` if found.
pub(crate) fn find_existing_recipe_override(
    project: &Project,
    app_root: &Path,
    slot: &RecipeSlotInfo,
) -> Option<(PathBuf, u32, &'static str)> {
    let canon_root = canonicalize_preserving_missing(app_root);
    for (path, doc) in project.documents() {
        if !is_app_rust_file(path) || !path.starts_with(&canon_root) {
            continue;
        }
        let text = doc.text();
        let Ok(tables) = LexTables::tokenize(text) else {
            continue;
        };
        let lex = tables.lex(text);
        for i in 0..lex.len() {
            if !lex.is_punct(i, b'.') {
                continue;
            }
            let Some(method) = lex.ident(i + 1) else {
                continue;
            };
            let matched = if method == slot.with_method {
                Some(slot.with_method)
            } else if method == slot.extend_method {
                Some(slot.extend_method)
            } else {
                None
            };
            if let Some(m) = matched
                && lex.is_punct(i + 2, b'(')
            {
                let byte_off = lex.tokens[i + 1].start;
                let line = text[..byte_off].bytes().filter(|&b| b == b'\n').count() as u32 + 1;
                return Some((path.clone(), line, m));
            }
        }
    }
    None
}

/// Edits applied when declaring `pub mod <ui>;` in the crate root, plus the fresh alias name if a
/// colliding crate-root `use ... as ui;` / `use nativeview::ui;` was displaced (B2.3).
pub(crate) struct UiRootModuleDecls {
    pub(crate) edits: Vec<(PathBuf, Patch)>,
    pub(crate) displaced_ui_alias: Option<String>,
    pub(crate) entry_path: Option<PathBuf>,
}

/// Ensures `src/lib.rs` (or `src/main.rs`) declares `pub mod <first_seg>;` (and any intermediate
/// `mod.rs` files along `ui_mod_segs`) directly inside `scratch`, returning every applied
/// `(path, patch)` (including sibling files updated for displaced `crate::ui` / `super::ui`)
/// so callers can map byte offsets and rewrite displaced UI alias references.
pub(crate) fn apply_ui_root_module_decls(
    scratch: &mut Project,
    app_root: &Path,
    ui_mod_segs: &[String],
) -> Result<UiRootModuleDecls, String> {
    let mut result = UiRootModuleDecls {
        edits: Vec::new(),
        displaced_ui_alias: None,
        entry_path: None,
    };
    let Some(root_seg) = ui_mod_segs.first() else {
        return Ok(result);
    };
    let entry_path = detect_crate_entry_path(scratch, app_root);
    result.entry_path = entry_path.clone();

    if let Some(entry) = entry_path {
        if !scratch.contains(&entry) {
            let text = std::fs::read_to_string(&entry)
                .map_err(|e| format!("cannot read `{}`: {e}", entry.display()))?;
            scratch.insert(entry.clone(), text.as_str());
        }
        let current = scratch
            .document(&entry)
            .expect("inserted")
            .text()
            .to_owned();
        if !file_declares_mod(&current, root_seg) {
            let resolution = resolve_root_mod_alias_clash(&current, root_seg, &entry)?;
            let mut edits = resolution.entry_edits;
            let insert_at = mod_decl_insert_offset(&current);
            edits.push((insert_at, insert_at, format!("pub mod {root_seg};\n")));
            edits.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| b.1.cmp(&a.1)));
            let mut changes = Vec::with_capacity(edits.len());
            let mut cursor = 0usize;
            for (s, e, repl) in edits {
                if s < cursor || e < s || e > current.len() {
                    continue;
                }
                changes.push(Change::new(s..e, repl));
                cursor = e;
            }
            let patch = Patch::new(changes);
            scratch
                .apply_step(vec![StepOp::Edited {
                    path: entry.clone(),
                    patch: patch.clone(),
                }])
                .map_err(|e| e.to_string())?;
            result.edits.push((entry.clone(), patch));

            if let Some(new_alias) = resolution.renamed_to {
                let sibling_edits = rewrite_sibling_files_for_displaced_root_alias(
                    scratch, app_root, &entry, root_seg, &new_alias,
                );
                if !sibling_edits.is_empty() {
                    let ops: Vec<StepOp> = sibling_edits
                        .iter()
                        .map(|(path, patch)| StepOp::Edited {
                            path: path.clone(),
                            patch: patch.clone(),
                        })
                        .collect();
                    scratch.apply_step(ops).map_err(|e| e.to_string())?;
                    result.edits.extend(sibling_edits);
                }
                result.displaced_ui_alias = Some(new_alias);
            } else {
                result.displaced_ui_alias = detect_existing_root_ui_alias(&current, root_seg);
            }
        } else {
            result.displaced_ui_alias = detect_existing_root_ui_alias(&current, root_seg);
        }
    }

    let mut dir = app_root.join("src");
    for window in ui_mod_segs.windows(2) {
        dir = dir.join(&window[0]);
        let mod_rs = canonicalize_preserving_missing(&dir.join("mod.rs"));
        let existing = scratch
            .document(&mod_rs)
            .map(|d| d.text().to_owned())
            .or_else(|| std::fs::read_to_string(&mod_rs).ok());
        let next = update_mod_rs(existing.as_deref(), &[window[1].as_str()]);
        if existing.as_deref() != Some(next.as_str()) {
            let mut ops = Vec::new();
            stage_file_write(scratch, &mut ops, mod_rs, next)?;
            if !ops.is_empty() {
                scratch.apply_step(ops).map_err(|e| e.to_string())?;
            }
        }
    }
    Ok(result)
}

fn file_declares_mod(src: &str, name: &str) -> bool {
    let Ok(tables) = LexTables::tokenize(src) else {
        return false;
    };
    let lex = tables.lex(src);
    let mut i = 0usize;
    while i < lex.len() {
        if lex.is_ident(i, "mod") && lex.is_ident(i + 1, name) && lex.is_punct(i + 2, b';') {
            return true;
        }
        if matches!(lex.punct_byte(i), Some(b'(' | b'[' | b'{')) {
            i = lex.close(i) + 1;
        } else {
            i += 1;
        }
    }
    false
}

fn mod_decl_insert_offset(src: &str) -> usize {
    let mut insert_at = 0usize;
    for line in src.split_inclusive('\n') {
        let t = line.trim_start();
        if t.starts_with("//!") || t.starts_with("#![") || t.is_empty() {
            insert_at += line.len();
        } else {
            break;
        }
    }
    insert_at
}

/// Wires `.with_<slot>_recipe(<recipe_expr>)` into every matching `UiProvider`,
/// `RecipeThemeProvider`, or `ThemeProvider` inside `app_root`, returning all `(path, patch)`
/// pairs so multi-provider apps stay consistent across every root.
pub(crate) fn plan_provider_recipe_wiring(
    project: &Project,
    app_root: &Path,
    entry_path: Option<&Path>,
    slot: &RecipeSlotInfo,
    ui_crate: &str,
    recipe_expr: &str,
) -> Result<Vec<(PathBuf, Patch)>, String> {
    // Prefer `lib.rs`, `main.rs`, `app.rs` first for deterministic ordering; skip sibling targets
    // (such as `src/main.rs` beside `src/lib.rs`, `src/bin/*`, `tests/*`).
    let mut paths: Vec<&PathBuf> = project
        .documents()
        .map(|(p, _)| p)
        .filter(|p| is_primary_target_rust_file(project, app_root, entry_path, p))
        .collect();
    paths.sort_by_key(|p| {
        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
        (
            match name {
                "lib.rs" => 0u8,
                "main.rs" => 1,
                "app.rs" => 2,
                _ => 3,
            },
            p.as_os_str(),
        )
    });

    // Pass 1: every `UiProvider` (view! or builder) in this crate
    let mut ui_patches = Vec::new();
    for &path in &paths {
        let text = project.document(path).expect("tracked").text();
        if let Some(patch) =
            wire_into_provider(text, "UiProvider", "recipes", slot, ui_crate, recipe_expr)
        {
            ui_patches.push((path.clone(), patch));
        }
    }
    if !ui_patches.is_empty() {
        return Ok(ui_patches);
    }

    // Pass 2: every `RecipeThemeProvider` (view! or builder) in this crate
    let mut rtp_patches = Vec::new();
    for &path in &paths {
        let text = project.document(path).expect("tracked").text();
        if let Some(patch) = wire_into_provider(
            text,
            "RecipeThemeProvider",
            "theme",
            slot,
            ui_crate,
            recipe_expr,
        ) {
            rtp_patches.push((path.clone(), patch));
        }
    }
    if !rtp_patches.is_empty() {
        return Ok(rtp_patches);
    }

    // Pass 3: every `ThemeProvider` (wrap children in `RecipeThemeProvider` inheriting `use_theme()`)
    let mut tp_patches = Vec::new();
    for &path in &paths {
        let text = project.document(path).expect("tracked").text();
        if let Some(patch) = wire_into_theme_provider(text, slot, ui_crate, recipe_expr) {
            tp_patches.push((path.clone(), patch));
        }
    }
    if !tp_patches.is_empty() {
        return Ok(tp_patches);
    }

    Err(format!(
        "could not find `UiProvider`, `RecipeThemeProvider`, or `ThemeProvider` in `{}` to wire `{}`; wrap your app root in `UiProvider` or `RecipeThemeProvider` first",
        app_root.display(),
        slot.recipe_name
    ))
}

fn wire_into_provider(
    text: &str,
    provider_name: &str,
    prop_name: &str,
    slot: &RecipeSlotInfo,
    ui_crate: &str,
    recipe_expr: &str,
) -> Option<Patch> {
    let tables = LexTables::tokenize(text).ok()?;
    let lex = tables.lex(text);
    let method_call = format!(".{}({recipe_expr})", slot.with_method);
    let mut changes: Vec<Change> = Vec::new();

    for i in 0..lex.len() {
        if !lex.is_ident(i, provider_name) {
            continue;
        }
        // Skip `use ...::UiProvider;` or `fn UiProvider`
        if i > 0
            && (lex.is_ident(i - 1, "fn")
                || lex.is_ident(i - 1, "struct")
                || lex.is_ident(i - 1, "use"))
        {
            continue;
        }
        let mut path_start = i;
        while path_start >= 2
            && lex.is_punct(path_start - 1, b':')
            && lex.is_punct(path_start - 2, b':')
        {
            if path_start >= 3 && lex.ident(path_start - 3).is_some() {
                path_start -= 3;
            } else {
                break;
            }
        }
        // Builder form: `UiProvider::builder()...build()`
        if lex.is_punct(i + 1, b':')
            && lex.is_punct(i + 2, b':')
            && lex.is_ident(i + 3, "builder")
            && lex.is_punct(i + 4, b'(')
        {
            if let Some(change) = wire_builder_chain(
                &lex,
                i + 4,
                prop_name,
                provider_name,
                ui_crate,
                &method_call,
            ) {
                changes.push(change);
            }
            continue;
        }

        // `view!` element form: `UiProvider(...) { ... }` or `UiProvider { ... }`
        let after_ident = i + 1;
        if lex.is_punct(after_ident, b'(') {
            let Ok(call) = parse_call(&lex, path_start) else {
                continue;
            };
            let close_paren = lex.close(after_ident);
            let args = call.args.as_deref().unwrap_or(&[]);
            if let Some(existing) = args.iter().find_map(|arg| match arg {
                ViewArg::Named { name, value, .. } if name == prop_name => Some(value),
                _ => None,
            }) {
                changes.push(append_method_to_expr(
                    text,
                    existing.span.start,
                    existing.span.end,
                    &method_call,
                ));
                continue;
            }
            let skin_expr = if provider_name == "UiProvider" {
                args.iter().find_map(|arg| match arg {
                    ViewArg::Named { name, value, .. } if name == "skin" => {
                        Some(text[value.span.start..value.span.end].trim().to_owned())
                    }
                    _ => None,
                })
            } else {
                None
            };
            let value_expr = build_recipe_theme_expr(
                skin_expr.as_deref(),
                ui_crate,
                &method_call,
                provider_name == "UiProvider",
            );
            let insert_pos = lex.tokens[close_paren].start;
            let prefix = if args.is_empty() {
                String::new()
            } else {
                let prev_tok = close_paren.saturating_sub(1);
                if lex.is_punct(prev_tok, b',') {
                    " ".to_owned()
                } else {
                    ", ".to_owned()
                }
            };
            changes.push(Change::new(
                insert_pos..insert_pos,
                format!("{prefix}{prop_name}: {value_expr}"),
            ));
        } else if lex.is_punct(after_ident, b'{') {
            let insert_pos = lex.tokens[i].end;
            let value_expr = format!("{ui_crate}::recipes::RecipeTheme::new(){method_call}");
            changes.push(Change::new(
                insert_pos..insert_pos,
                format!("({prop_name}: {value_expr})"),
            ));
        }
    }
    (!changes.is_empty()).then(|| Patch::new(changes))
}

fn wire_builder_chain(
    lex: &Lex<'_>,
    builder_open_paren: usize,
    prop_name: &str,
    provider_name: &str,
    ui_crate: &str,
    method_call: &str,
) -> Option<Change> {
    let mut cur = lex.close(builder_open_paren) + 1;
    let mut skin_expr: Option<String> = None;
    let mut insert_before: Option<usize> = None;

    while cur + 2 < lex.len() && lex.is_punct(cur, b'.') {
        let method = lex.ident(cur + 1)?;
        if !lex.is_punct(cur + 2, b'(') {
            break;
        }
        let open = cur + 2;
        let close = lex.close(open);
        if method == prop_name && close > open + 1 {
            let val_start = lex.tokens[open + 1].start;
            let val_end = lex.tokens[close - 1].end;
            return Some(append_method_to_expr(
                lex.src,
                val_start,
                val_end,
                method_call,
            ));
        }
        if provider_name == "UiProvider" && method == "skin" && close > open + 1 {
            let s = lex.tokens[open + 1].start;
            let e = lex.tokens[close - 1].end;
            skin_expr = Some(lex.src[s..e].trim().to_owned());
        }
        if method == "build" || method == "children" {
            insert_before.get_or_insert(lex.tokens[cur].start);
            if method == "build" {
                break;
            }
        }
        cur = close + 1;
    }

    let pos = insert_before?;
    let value_expr = build_recipe_theme_expr(
        skin_expr.as_deref(),
        ui_crate,
        method_call,
        provider_name == "UiProvider",
    );
    Some(Change::new(pos..pos, format!(".{prop_name}({value_expr})")))
}

fn strip_zero_arg_closure_body(expr: &str) -> Option<&str> {
    let trimmed = expr.trim();
    if let Some(after_move) = trimmed.strip_prefix("move") {
        let rest = after_move.trim_start();
        if let Some(body) = rest.strip_prefix("||") {
            return Some(body.trim());
        }
    }
    if let Some(body) = trimmed.strip_prefix("||") {
        return Some(body.trim());
    }
    None
}

fn build_recipe_theme_expr(
    skin_expr: Option<&str>,
    ui_crate: &str,
    method_call: &str,
    is_opt_prop: bool,
) -> String {
    let Some(skin) = skin_expr else {
        return format!("{ui_crate}::recipes::RecipeTheme::new(){method_call}");
    };
    let trimmed = skin.trim();
    if is_opt_prop {
        // `UiProvider` already provides its reactive `theme_sig` synced to `skin` BEFORE mounting
        // `RecipeThemeProvider`, so reading `use_theme().skin` inside the `recipes` closure tracks
        // static `Skin`, struct fields (`st.skin`), `LocalSignal<Skin>`, AND non-`Copy` `move ||`
        // closures cleanly without duplicating or re-evaluating the caller's `skin` expression.
        return format!(
            "move || Some({ui_crate}::recipes::RecipeTheme::for_skin({ui_crate}::use_theme().skin){method_call})"
        );
    }
    format!("{ui_crate}::recipes::RecipeTheme::for_skin({trimmed}){method_call}")
}

/// Inserts `method_call` onto the `RecipeTheme` expression inside `src[start..end]`, cleanly
/// handling plain `RecipeTheme::...`, `Some(RecipeTheme::...)`, reactive closures
/// `move || Some(RecipeTheme::...)`, and `move || RecipeTheme::...` (or block-bodied closures).
fn append_method_to_expr(src: &str, start: usize, end: usize, method_call: &str) -> Change {
    let slice = &src[start..end];
    let trimmed_end = slice.trim_end();
    let trimmed_start_offset = trimmed_end.len() - trimmed_end.trim_start().len();
    let base_start = start + trimmed_start_offset;
    let raw = &src[base_start..start + trimmed_end.len()];

    // Unwrap optional leading `move ||` / `||` closure header so chaining a second recipe copy
    // onto `move || Some(RecipeTheme::...)` inserts inside `Some(...)`, never onto `Option`.
    let inner_offset = if let Some(body) = strip_zero_arg_closure_body(raw) {
        raw.len() - body.len()
    } else {
        0
    };
    let body_start = base_start + inner_offset;
    let body = &src[body_start..start + trimmed_end.len()];

    if body.starts_with("Some(") && body.ends_with(')') {
        let close_pos = body_start + body.len() - 1;
        return Change::new(close_pos..close_pos, method_call);
    }
    if body.starts_with('{') && body.ends_with('}') {
        let inner = body[1..body.len() - 1].trim_end();
        let inner_end = body_start + 1 + inner.len();
        if inner.ends_with(')')
            && let Some(some_rel) = inner.rfind("Some(")
            && !inner[some_rel..].contains(';')
        {
            let close_pos = inner_end - 1;
            return Change::new(close_pos..close_pos, method_call);
        }
        return Change::new(inner_end..inner_end, method_call);
    }
    let insert_at = start + trimmed_end.len();
    Change::new(insert_at..insert_at, method_call)
}

fn wire_into_theme_provider(
    text: &str,
    slot: &RecipeSlotInfo,
    ui_crate: &str,
    recipe_expr: &str,
) -> Option<Patch> {
    let tables = LexTables::tokenize(text).ok()?;
    let lex = tables.lex(text);
    let theme_closure = format!(
        "move || {{ let __nv_t = {ui_crate}::use_theme(); {ui_crate}::recipes::RecipeTheme::for_skin_and_look(__nv_t.skin, __nv_t.look).{}({recipe_expr}) }}",
        slot.with_method
    );
    let mut changes: Vec<Change> = Vec::new();

    for i in 0..lex.len() {
        if !lex.is_ident(i, "ThemeProvider") {
            continue;
        }
        if i > 0
            && (lex.is_ident(i - 1, "fn")
                || lex.is_ident(i - 1, "struct")
                || lex.is_ident(i - 1, "use"))
        {
            continue;
        }
        let brace_idx = if lex.is_punct(i + 1, b'(') {
            let after_paren = lex.close(i + 1) + 1;
            lex.is_punct(after_paren, b'{').then_some(after_paren)
        } else if lex.is_punct(i + 1, b'{') {
            Some(i + 1)
        } else {
            None
        };
        if let Some(open_brace) = brace_idx {
            let close_brace = lex.close(open_brace);
            let inner_start = lex.tokens[open_brace].end;
            let inner_end = lex.tokens[close_brace].start;
            changes.push(Change::new(
                inner_start..inner_start,
                format!(
                    "\n    {ui_crate}::recipes::RecipeThemeProvider(theme: {theme_closure}) {{"
                ),
            ));
            changes.push(Change::new(inner_end..inner_end, "\n    }\n"));
        }
    }
    (!changes.is_empty()).then(|| Patch::new(changes))
}
