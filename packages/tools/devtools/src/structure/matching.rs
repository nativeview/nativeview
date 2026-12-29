//! Pure source-place matching, component-name validation, sibling resolution, and default-prop
//! helpers for structural DevTools tree editing.

use std::collections::BTreeSet;

use nativeview_engine::devtools::{
    ComponentCatalogEntry, NodeDetailInfo, SourcePlace, SourcePlacement, TreeNodeInfo, TreeSnapshot,
};

use super::types::InsertCategory;

/// Returns the effective `(line, col)` of `place`, preferring `now` over build-time coordinates.
pub fn effective_place_pos(place: &SourcePlace) -> (u32, u32) {
    place.now.unwrap_or((place.line, place.col))
}

fn normalize_path(path: &str) -> String {
    let slash = path.replace('\\', "/");
    slash.strip_prefix("./").unwrap_or(&slash).to_owned()
}

/// Returns `true` when `a` and `b` refer to the same Rust source file.
pub fn same_source_file(a: &str, b: &str) -> bool {
    let na = normalize_path(a);
    let nb = normalize_path(b);
    if na.is_empty() || nb.is_empty() {
        return false;
    }
    if na == nb {
        return true;
    }
    na.ends_with(&format!("/{nb}")) || nb.ends_with(&format!("/{na}"))
}

/// Returns `true` when `place` points to an editable app source file (not a library/toolchain path).
pub fn is_editable_source_place(place: &SourcePlace) -> bool {
    let path = normalize_path(&place.file);
    if path.is_empty() {
        return false;
    }
    const NON_EDITABLE_FRAGMENTS: &[&str] = &[
        "nativeview-ui/src/",
        "packages/framework/ui/src/",
        ".cargo/registry/",
        "/rustc/",
        "library/core/",
        "library/alloc/",
        "library/std/",
    ];
    !NON_EDITABLE_FRAGMENTS
        .iter()
        .any(|frag| path.contains(frag))
}

/// Resolves the [`SourcePlace`] that structural edits (`Move`, `Remove`, `Wrap`, `Unwrap`,
/// `Extract`, `Insert`, drag-drop) should target for `node`.
///
/// For component boundary rows (e.g. `Button` or `Card`), targets the component's call site
/// (`component_used`), preferring fresher `now` coordinates from `detail` when available.
/// For internal elements inside a component body, targets `detail.place` / `node.place`.
pub fn structural_place_of(
    node: &TreeNodeInfo,
    detail: Option<&NodeDetailInfo>,
) -> Option<SourcePlace> {
    if let Some(ref used) = node.component_used {
        let fresh = detail.filter(|d| d.node_id == node.node_id).and_then(|d| {
            d.components
                .iter()
                .filter_map(|c| c.used.as_ref())
                .find(|u| {
                    same_source_file(&u.file, &used.file)
                        && u.line == used.line
                        && u.col == used.col
                })
                .cloned()
        });
        return Some(fresh.unwrap_or_else(|| used.clone()));
    }
    detail
        .filter(|d| d.node_id == node.node_id)
        .and_then(|d| d.place.clone())
        .or_else(|| node.place.clone())
}

/// Validates a PascalCase Rust component name for `ExtractComponent`, matching
/// `nativeview-edit::structure::extract::validate_component_name`.
pub fn is_valid_component_name(name: &str) -> Result<(), &'static str> {
    let trimmed = name.trim();
    let mut chars = trimmed.chars();
    let Some(first) = chars.next() else {
        return Err("Enter a PascalCase component name (e.g. HeroCard)");
    };
    if matches!(trimmed, "Self" | "self" | "super" | "crate") {
        return Err("Reserved Rust keyword; choose a different component name");
    }
    if matches!(trimmed, "Node" | "LeafNode" | "Text") {
        return Err("Collides with a built-in `view!` primitive name");
    }
    if !first.is_ascii_uppercase() {
        return Err("Component name must start with an uppercase ASCII letter (A-Z)");
    }
    if !chars.all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return Err("Component name may contain only ASCII letters, digits, and `_`");
    }
    Ok(())
}

/// Returns `true` when `node` is an editable container element with at least one child.
pub fn can_unwrap_node(node: &TreeNodeInfo) -> bool {
    node.child_count > 0
        && structural_place_of(node, None)
            .as_ref()
            .is_some_and(is_editable_source_place)
}

fn non_zero_positions(place: &SourcePlace) -> impl Iterator<Item = (u32, u32)> {
    [
        place.now,
        (place.line > 0).then_some((place.line, place.col)),
    ]
    .into_iter()
    .flatten()
    .filter(|&(l, _)| l > 0)
}

/// Locates the exact tree node matching `target` by `(file, line, col)` (rank 0) or exact
/// `(file, line)` with nearest column (rank 1), checking both `component_used` and `place`.
///
/// Never guesses an unrelated sibling at an arbitrary line distance.
pub fn find_node_for_place(tree: &TreeSnapshot, target: &SourcePlace) -> Option<u32> {
    let target_coords: Vec<(u32, u32)> = non_zero_positions(target).collect();
    if target_coords.is_empty() {
        return None;
    }
    let mut best: Option<((u8, u32, u8), u32)> = None;
    for node in &tree.nodes {
        let places = [
            (0u8, node.component_used.as_ref()),
            (1u8, node.place.as_ref()),
        ];
        for (source_bias, opt_np) in places {
            let Some(np) = opt_np else {
                continue;
            };
            if !same_source_file(&np.file, &target.file) {
                continue;
            }
            for (n_line, n_col) in non_zero_positions(np) {
                for &(t_line, t_col) in &target_coords {
                    if n_line != t_line {
                        continue;
                    }
                    let col_dist = n_col.abs_diff(t_col);
                    let rank = u8::from(col_dist != 0);
                    let key = (rank, col_dist, source_bias);
                    if best.is_none_or(|(b_key, _)| key < b_key) {
                        best = Some((key, node.node_id.raw()));
                    }
                }
            }
        }
    }
    best.map(|(_, id)| id)
}

/// Picks the shallowest newly inserted or wrapped node absent from `pre_edit_ids`, preferring
/// direct children of `target_parent_id` when known (used for Tier-1 `Insert`/`Wrap` lock-on).
pub fn find_newly_inserted_node(
    tree: &TreeSnapshot,
    pre_edit_ids: &BTreeSet<u32>,
    target_parent_id: Option<u32>,
) -> Option<u32> {
    let mut best: Option<((u8, u16, usize), u32)> = None;
    for (idx, node) in tree.nodes.iter().enumerate() {
        let raw = node.node_id.raw();
        if pre_edit_ids.contains(&raw) {
            continue;
        }
        let parent_rank = match target_parent_id {
            Some(pid) if node.parent_id.raw() == pid => 0u8,
            _ => 1u8,
        };
        let key = (parent_rank, node.depth, idx);
        if best.is_none_or(|(b_key, _)| key < b_key) {
            best = Some((key, raw));
        }
    }
    best.map(|(_, id)| id)
}

/// Computes `(source_place, target_place, placement)` for moving `selected_id` up (`delta < 0`) or
/// down (`delta > 0`) among direct siblings sharing the same parent and source file.
pub fn sibling_move_target(
    tree: &TreeSnapshot,
    selected_id: u32,
    delta: isize,
) -> Option<(SourcePlace, SourcePlace, SourcePlacement)> {
    if delta == 0 {
        return None;
    }
    let sel = tree.nodes.iter().find(|n| n.node_id.raw() == selected_id)?;
    let sel_place = structural_place_of(sel, None).filter(is_editable_source_place)?;
    let siblings: Vec<&TreeNodeInfo> = tree
        .nodes
        .iter()
        .filter(|n| n.parent_id == sel.parent_id && n.depth == sel.depth)
        .collect();
    let idx = siblings
        .iter()
        .position(|n| n.node_id.raw() == selected_id)?;
    let target_idx = idx.checked_add_signed(delta)?;
    let dst = siblings.get(target_idx)?;
    if dst.node_id.raw() == selected_id {
        return None;
    }
    let dst_place = structural_place_of(dst, None).filter(is_editable_source_place)?;
    if !same_source_file(&sel_place.file, &dst_place.file) {
        return None;
    }
    let placement = if delta < 0 {
        SourcePlacement::Before
    } else {
        SourcePlacement::After
    };
    Some((sel_place, dst_place, placement))
}

fn strip_prop_wrapper(ty: &str) -> &str {
    let t = ty.trim();
    if let Some(inner) = t.strip_prefix("Prop<").and_then(|s| s.strip_suffix('>')) {
        return inner.trim();
    }
    if let Some(inner) = t
        .strip_prefix("IntoProp<")
        .and_then(|s| s.strip_suffix('>'))
    {
        return inner.trim();
    }
    t
}

fn default_expr_for_prop(component_name: &str, prop_name: &str, ty: &str) -> String {
    let raw_ty = ty.trim();
    let inner = strip_prop_wrapper(raw_ty);
    if inner == "bool" {
        return "false".to_owned();
    }
    if matches!(inner, "f32" | "f64") {
        return "0.0".to_owned();
    }
    if matches!(
        inner,
        "i8" | "i16" | "i32" | "i64" | "isize" | "u8" | "u16" | "u32" | "u64" | "usize"
    ) {
        return "0".to_owned();
    }
    let is_owned_string = raw_ty == "String" || raw_ty == "std::string::String";
    let is_string_like = is_owned_string
        || inner.contains("str")
        || inner.contains("String")
        || inner.contains("Cow")
        || inner.contains("TextProp")
        || matches!(
            prop_name,
            "label" | "title" | "text" | "placeholder" | "name"
        );
    if is_string_like {
        let lit = match prop_name {
            "label" | "title" => format!("{component_name:?}"),
            "text" => "\"Text\"".to_owned(),
            _ => "\"...\"".to_owned(),
        };
        return if is_owned_string {
            format!("{lit}.into()")
        } else {
            lit
        };
    }
    "Default::default()".to_owned()
}

/// Computes sensible default `(props, text)` arguments when inserting `entry` from the picker.
pub fn default_insert_args(
    entry: &ComponentCatalogEntry,
) -> (Vec<(String, String)>, Option<String>) {
    match entry.name.as_str() {
        "Text" => (Vec::new(), Some("Text".to_owned())),
        "Node" => (
            vec![("class".to_owned(), "\"flex-col gap-2\"".to_owned())],
            None,
        ),
        "LeafNode" => (
            vec![("class".to_owned(), "\"h-8 w-8 rounded\"".to_owned())],
            None,
        ),
        _ => {
            let props = entry
                .props
                .iter()
                .filter(|p| p.required)
                .map(|p| {
                    (
                        p.name.clone(),
                        default_expr_for_prop(&entry.name, &p.name, &p.ty),
                    )
                })
                .collect();
            (props, None)
        }
    }
}

/// Filters `catalog` by `category` and case-insensitive `query`, ranking name prefix matches first.
pub fn filter_catalog_entries(
    catalog: &[ComponentCatalogEntry],
    category: InsertCategory,
    query: &str,
) -> Vec<ComponentCatalogEntry> {
    let needle = query.trim();
    let mut matches: Vec<(u8, ComponentCatalogEntry)> = catalog
        .iter()
        .filter(|entry| category.matches_source(&entry.source))
        .filter_map(|entry| {
            if needle.is_empty() {
                return Some((0u8, entry.clone()));
            }
            if entry
                .name
                .get(..needle.len())
                .is_some_and(|prefix| prefix.eq_ignore_ascii_case(needle))
            {
                return Some((0u8, entry.clone()));
            }
            if nativeview_abi::contains_ignore_ascii_case(&entry.name, needle) {
                return Some((1u8, entry.clone()));
            }
            let prop_hit = entry
                .props
                .iter()
                .any(|p| nativeview_abi::contains_ignore_ascii_case(&p.name, needle));
            let file_hit = entry
                .file
                .as_deref()
                .is_some_and(|f| nativeview_abi::contains_ignore_ascii_case(f, needle));
            (prop_hit || file_hit).then(|| (2u8, entry.clone()))
        })
        .collect();
    matches.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.name.cmp(&b.1.name)));
    matches.into_iter().map(|(_, entry)| entry).collect()
}
