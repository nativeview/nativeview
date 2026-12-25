//! Source rewriting pipeline turning real `nativeview-ui` component files and `recipe!` blocks
//! into standalone copy-in modules for `nv add` (zero embedded component templates).

use nativeview_ui::source::{ComponentSource, SourceFile, RECIPE_FILES};

/// Default crate root used when rewriting `nativeview-ui` internal `crate::` imports.
pub const DEFAULT_UI_CRATE: &str = "nativeview_ui";

/// Renders one [`SourceFile`] of a `nativeview-ui` [`ComponentSource`] into editable user-crate
/// Rust source, rewriting `crate::` -> `nativeview_ui::`, stripping internal `#[cfg(...)]` gates
/// and crate-local `#[cfg(test)]` blocks, and embedding the component's `recipe! { pub struct ...
/// for nativeview_ui::recipes::... }` override on the primary file.
pub fn render_ui_component_file(comp: &ComponentSource, file: &SourceFile) -> String {
    let mut src = file.content.to_owned();

    // 1. Strip trailing/inline crate-internal `#[cfg(test)]` / `#[cfg(all(test, ...))]` items.
    src = strip_cfg_test_items(&src);

    // 2. Filter multi-component files (`forms.rs`, `overlays/mod.rs`, `tooltip.rs`) down to the
    //    single requested component without duplicating unrelated items.
    if let Some(keep) = comp.item_filter {
        src = filter_shared_file(&src, keep);
    }

    // 3. Resolve internal `nativeview-ui` feature gates cleanly for external app crates.
    src = resolve_internal_cfgs(&src, file.origin_path);

    // 4. For multi-file `slider/`, keep `fluid` as a sibling submodule.
    if comp.name == "slider" && file.rel_path.ends_with("mod.rs") {
        src = src.replace("crate::components::inputs::slider_fluid::", "self::fluid::");
        src = insert_after_inner_docs(&src, "mod fluid;\n\n");
    }

    // 5. Rewrite `crate::` -> `nativeview_ui::` at identifier boundaries.
    src = rewrite_crate_path(&src, DEFAULT_UI_CRATE);

    // 6. On the primary component file, embed the editable `recipe! { pub struct <R> for
    //    nativeview_ui::recipes::<R> { ... } }` override so users own the recipe directly while
    //    sharing `Props` and `Slots` types identically with `nativeview-ui`.
    let is_primary = comp.files.first().is_some_and(|f| f.rel_path == file.rel_path);
    if is_primary
        && let Some(recipe_name) = comp.recipe_name
        && let Some(recipe_block) = extract_recipe_for_override(recipe_name, DEFAULT_UI_CRATE)
    {
        src = strip_imported_recipe_idents(&src, recipe_name);
        src = ensure_recipe_macro_import(&src);
        if !src.ends_with('\n') {
            src.push('\n');
        }
        src.push('\n');
        src.push_str(&recipe_block);
        if !src.ends_with('\n') {
            src.push('\n');
        }
    }

    // 7. Prepend a concise origin banner after any inner `//!` doc comments.
    let banner = format!(
        "// Copied from `nativeview-ui` (`{}`) by `nv add`.\n",
        file.origin_path
    );
    insert_after_inner_docs(&src, &banner)
}

/// Rewrites `crate::` -> `<target>::` without touching identifiers like `my_crate::`.
pub fn rewrite_crate_path(source: &str, target_crate: &str) -> String {
    const NEEDLE: &str = "crate::";
    let mut out = String::with_capacity(source.len() + 64);
    let mut rest = source;
    while let Some(idx) = rest.find(NEEDLE) {
        let preceded_by_ident = idx > 0
            && (rest.as_bytes()[idx - 1].is_ascii_alphanumeric()
                || rest.as_bytes()[idx - 1] == b'_');
        out.push_str(&rest[..idx]);
        if preceded_by_ident {
            out.push_str(NEEDLE);
        } else {
            out.push_str(target_crate);
            out.push_str("::");
        }
        rest = &rest[idx + NEEDLE.len()..];
    }
    out.push_str(rest);
    out
}

fn insert_after_inner_docs(src: &str, insert: &str) -> String {
    let mut split_at = 0usize;
    for line in src.split_inclusive('\n') {
        let trimmed = line.trim_start();
        if trimmed.starts_with("//!") || trimmed.is_empty() {
            split_at += line.len();
        } else {
            break;
        }
    }
    let mut out = String::with_capacity(src.len() + insert.len());
    out.push_str(&src[..split_at]);
    out.push_str(insert);
    out.push_str(&src[split_at..]);
    out
}

/// Removes `#[cfg(test)]` / `#[cfg(all(test, ...))]` items (blocks or semicolon statements).
fn strip_cfg_test_items(src: &str) -> String {
    let mut out = String::with_capacity(src.len());
    let mut idx = 0usize;
    let bytes = src.as_bytes();
    while idx < bytes.len() {
        let line_end = src[idx..]
            .find('\n')
            .map_or(bytes.len(), |off| idx + off + 1);
        let trimmed = src[idx..line_end].trim();
        if trimmed.starts_with("#[cfg(test)]") || trimmed.starts_with("#[cfg(all(test,") {
            idx = skip_annotated_item(src, idx);
            continue;
        }
        out.push_str(&src[idx..line_end]);
        idx = line_end;
    }
    out
}

/// Skips an attribute (and any chained attributes / doc comments) plus the following item or
/// expression statement (either ending with `;` or balanced `{ ... }`).
fn skip_annotated_item(src: &str, start: usize) -> usize {
    let bytes = src.as_bytes();
    let mut i = start;
    // Skip the attribute line itself and any stacked attributes / doc comments.
    loop {
        let line_end = src[i..].find('\n').map_or(bytes.len(), |off| i + off + 1);
        let trimmed = src[i..line_end].trim();
        if trimmed.starts_with("#[") || trimmed.starts_with("///") || trimmed.is_empty() {
            i = line_end;
            if i >= bytes.len() {
                return i;
            }
            continue;
        }
        break;
    }
    skip_item_body(src, i)
}

/// Advances past one Rust item/statement starting at `start` (ending at top-level `;` or balanced
/// `{ ... }` followed by optional `;` and trailing newline).
fn skip_item_body(src: &str, start: usize) -> usize {
    let bytes = src.as_bytes();
    let mut i = start;
    let mut brace_depth = 0usize;
    let mut paren_depth = 0usize;
    let mut saw_brace = false;
    let mut in_str = false;
    let mut in_line_comment = false;

    while i < bytes.len() {
        let b = bytes[i];
        if in_line_comment {
            if b == b'\n' {
                in_line_comment = false;
            }
            i += 1;
            continue;
        }
        if in_str {
            if b == b'\\' {
                i += 2;
                continue;
            }
            if b == b'"' {
                in_str = false;
            }
            i += 1;
            continue;
        }
        if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            in_line_comment = true;
            i += 2;
            continue;
        }
        if b == b'"' {
            in_str = true;
            i += 1;
            continue;
        }
        match b {
            b'(' => paren_depth += 1,
            b')' => paren_depth = paren_depth.saturating_sub(1),
            b'{' => {
                brace_depth += 1;
                saw_brace = true;
            }
            b'}' => {
                brace_depth = brace_depth.saturating_sub(1);
                if saw_brace && brace_depth == 0 && paren_depth == 0 {
                    i += 1;
                    while i < bytes.len() && (bytes[i] == b';' || bytes[i] == b' ') {
                        i += 1;
                    }
                    if i < bytes.len() && bytes[i] == b'\n' {
                        i += 1;
                    }
                    return i;
                }
            }
            b';' if brace_depth == 0 && paren_depth == 0 => {
                i += 1;
                if i < bytes.len() && bytes[i] == b'\n' {
                    i += 1;
                }
                return i;
            }
            _ => {}
        }
        i += 1;
    }
    bytes.len()
}

/// Filters shared multi-component files (`forms.rs`, `overlays/mod.rs`, `tooltip.rs`) down to the
/// single requested component cleanly.
fn filter_shared_file(src: &str, keep: &str) -> String {
    match keep {
        "Checkbox" => strip_named_component(src, "Switch", &[
            "use nativeview_abi::ColorRgba;",
            "use crate::components::native_switch::NativeSwitch;",
            "use crate::components::actions::PressHapticProp;",
            "use crate::parts::{switch_haptic_prop, switch_leaf_presentation, switch_toggle_table_mod};",
            "use crate::recipes::{SwitchRecipe, SwitchRecipeProps, SwitchSlots};",
            "pub use crate::components::inputs::input::Input;",
        ]),
        "Switch" => strip_named_component(src, "Checkbox", &[
            "use nativeview_view::{ModifierList, Text};",
            "use crate::components::native_checkbox::NativeCheckbox;",
            "use crate::parts::checkbox_leaf_presentation;",
            "use crate::recipes::{CheckboxRecipe, CheckboxRecipeProps, CheckboxSlots};",
            "pub use crate::components::inputs::input::Input;",
            "pub use crate::parts::CheckboxState;",
        ]),
        "Popover" => {
            let mut out = String::with_capacity(src.len());
            let mut idx = 0usize;
            while idx < src.len() {
                let line_end = src[idx..]
                    .find('\n')
                    .map_or(src.len(), |off| idx + off + 1);
                let trimmed = src[idx..line_end].trim();
                if trimmed.starts_with("pub mod ")
                    || trimmed.starts_with("pub(crate) mod ")
                    || trimmed.starts_with("pub use self::")
                    || trimmed.starts_with("pub use nativeview_primitives::hover_intent::")
                    || trimmed.starts_with("pub use crate::components::dropdown::")
                    || trimmed.starts_with("pub use crate::components::tooltip::")
                {
                    idx = skip_item_body(src, idx);
                    continue;
                }
                out.push_str(&src[idx..line_end]);
                idx = line_end;
            }
            // Popover calls helpers that were `pub use self::helpers::*`; import from `crate::parts`.
            insert_after_inner_docs(
                &out,
                "use crate::parts::{anchored_position_data, apply_anchored_viewport_bounds, resolve_anchored_position};\n",
            )
        }
        "Tooltip" => src.to_owned(),
        _ => src.to_owned(),
    }
}

fn strip_named_component(src: &str, drop_fn: &str, drop_lines: &[&str]) -> String {
    let fn_sig = format!("pub fn {drop_fn}(");
    let mut out = String::with_capacity(src.len());
    let mut idx = 0usize;
    let lines: Vec<(usize, usize)> = src
        .split_inclusive('\n')
        .scan(0usize, |pos, line| {
            let start = *pos;
            *pos += line.len();
            Some((start, *pos))
        })
        .collect();

    // Locate the start of doc comments/attributes immediately preceding `pub fn <drop_fn>(`.
    let mut drop_range: Option<(usize, usize)> = None;
    for (li, &(s, e)) in lines.iter().enumerate() {
        if src[s..e].trim_start().starts_with(&fn_sig) {
            let mut block_start = s;
            let mut back = li;
            while back > 0 {
                back -= 1;
                let (ps, pe) = lines[back];
                let pt = src[ps..pe].trim();
                if pt.starts_with("///") || pt.starts_with("#[") {
                    block_start = ps;
                } else {
                    break;
                }
            }
            let block_end = skip_item_body(src, s);
            drop_range = Some((block_start, block_end));
            break;
        }
    }

    while idx < src.len() {
        if let Some((ds, de)) = drop_range
            && idx >= ds
            && idx < de
        {
            idx = de;
            continue;
        }
        let line_end = src[idx..]
            .find('\n')
            .map_or(src.len(), |off| idx + off + 1);
        let trimmed = src[idx..line_end].trim();
        if drop_lines.iter().any(|dl| trimmed == *dl) {
            idx = line_end;
            continue;
        }
        out.push_str(&src[idx..line_end]);
        idx = line_end;
    }
    out
}

/// Resolves internal `nativeview-ui` `#[cfg(feature = "...")]` attributes cleanly so copied
/// component files compile with zero `unexpected_cfgs` warnings in user crates.
fn resolve_internal_cfgs(src: &str, origin_path: &str) -> String {
    let keep_slider_fallback =
        origin_path.ends_with("slider.rs") || origin_path.ends_with("slider_fluid.rs");

    let mut out = String::with_capacity(src.len());
    let mut idx = 0usize;
    while idx < src.len() {
        let line_end = src[idx..]
            .find('\n')
            .map_or(src.len(), |off| idx + off + 1);
        let trimmed = src[idx..line_end].trim();

        if trimmed.starts_with("#[cfg(") && trimmed.contains("feature =") {
            let is_not = trimmed.starts_with("#[cfg(not(");
            let is_slider = trimmed.contains("\"slider\"");
            let drop_branch = if is_slider && keep_slider_fallback {
                !is_not
            } else {
                is_not
            };
            if drop_branch {
                idx = skip_annotated_item(src, idx);
                continue;
            }
            // Strip the `#[cfg(...)]` line and keep the body unconditionally.
            idx = line_end;
            continue;
        }

        out.push_str(&src[idx..line_end]);
        idx = line_end;
    }
    out
}

/// Extracts `recipe! { ... pub struct <recipe_name> { ... } }` from `nativeview_ui::source` and
/// converts it to `recipe! { pub struct <recipe_name> for <target_crate>::recipes::<recipe_name> { ... } }`
/// (removing `slots:` and `default_variants:` so it shares `Props` and `Slots` with `nativeview-ui`).
pub fn extract_recipe_for_override(recipe_name: &str, target_crate: &str) -> Option<String> {
    let header_needle = format!("pub struct {recipe_name} {{");
    for file in RECIPE_FILES {
        let Some(struct_pos) = file.find(&header_needle) else {
            continue;
        };
        let recipe_start = file[..struct_pos].rfind("recipe! {")?;
        let block_end = skip_item_body(file, recipe_start);
        let raw_block = &file[recipe_start..block_end];

        let mut converted = raw_block.replace(
            &header_needle,
            &format!("pub struct {recipe_name} for {target_crate}::recipes::{recipe_name} {{"),
        );
        converted = remove_recipe_section(&converted, "slots:");
        converted = remove_recipe_section(&converted, "default_variants:");
        converted = rewrite_crate_path(&converted, target_crate);
        return Some(converted);
    }
    None
}

fn remove_recipe_section(src: &str, section_key: &str) -> String {
    let mut out = String::with_capacity(src.len());
    let mut idx = 0usize;
    while idx < src.len() {
        let line_end = src[idx..]
            .find('\n')
            .map_or(src.len(), |off| idx + off + 1);
        let trimmed = src[idx..line_end].trim_start();
        if trimmed.starts_with(section_key) {
            // Skip balanced `{ ... }` plus optional trailing `,` and newline.
            let mut i = idx;
            let bytes = src.as_bytes();
            let mut depth = 0usize;
            let mut saw_brace = false;
            while i < bytes.len() {
                match bytes[i] {
                    b'{' => {
                        depth += 1;
                        saw_brace = true;
                    }
                    b'}' => {
                        depth = depth.saturating_sub(1);
                        if saw_brace && depth == 0 {
                            i += 1;
                            while i < bytes.len() && (bytes[i] == b',' || bytes[i] == b' ') {
                                i += 1;
                            }
                            if i < bytes.len() && bytes[i] == b'\n' {
                                i += 1;
                            }
                            break;
                        }
                    }
                    _ => {}
                }
                i += 1;
            }
            idx = i;
            continue;
        }
        out.push_str(&src[idx..line_end]);
        idx = line_end;
    }
    out
}

/// Removes `<RecipeName>` and `<RecipeName>Props` from `use nativeview_ui::recipes::{ ... };`
/// because the embedded `recipe! { pub struct <RecipeName> for ... }` defines them locally.
fn strip_imported_recipe_idents(src: &str, recipe_name: &str) -> String {
    let props_name = format!("{recipe_name}Props");
    let mut out = String::with_capacity(src.len());
    let mut idx = 0usize;
    while idx < src.len() {
        if src[idx..].starts_with("use nativeview_ui::recipes::") {
            let end = skip_item_body(src, idx);
            let stmt = &src[idx..end];
            if let (Some(open), Some(close)) = (stmt.find('{'), stmt.rfind('}')) {
                let items: Vec<&str> = stmt[open + 1..close]
                    .split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty() && *s != recipe_name && *s != props_name)
                    .collect();
                if !items.is_empty() {
                    out.push_str("use nativeview_ui::recipes::{");
                    out.push_str(&items.join(", "));
                    out.push_str("};\n");
                }
                idx = end;
                continue;
            }
        }
        let line_end = src[idx..]
            .find('\n')
            .map_or(src.len(), |off| idx + off + 1);
        out.push_str(&src[idx..line_end]);
        idx = line_end;
    }
    out
}

fn ensure_recipe_macro_import(src: &str) -> String {
    if src.contains("nativeview_style::recipe") || src.contains("recipe,") || src.contains(", recipe")
    {
        return src.to_owned();
    }
    if let Some(pos) = src.find("use nativeview_style::{") {
        let mut out = String::with_capacity(src.len() + 8);
        out.push_str(&src[..pos + "use nativeview_style::{".len()]);
        out.push_str("recipe, ");
        out.push_str(&src[pos + "use nativeview_style::{".len()..]);
        return out;
    }
    insert_after_inner_docs(src, "use nativeview_style::recipe;\n")
}
