//! Structural `view!` edit dispatch (`Insert`, `Remove`, `Move`, `Wrap`, `Unwrap`,
//! `ExtractComponent`), tracked `Document::live_edits_since` bridge, and the `ListComponents`
//! catalog over built-in primitives, project `#[component]`s, and `nativeview-ui` sources.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use nativeview_abi::xxh64;
use nativeview_edit::{LiveEdit, Placement, StepId, live_edits, params};
use nativeview_engine::devtools::{
    ComponentCatalogEntry, ComponentCatalogProp, SourceChange, SourceEdit, SourcePlace,
    SourcePlacement,
};
use nativeview_ui::source::COMPONENT_SOURCES;
use nativeview_view_syntax::{Lex, LexTables, is_macro_rules_at};

use super::library::{is_app_rust_file, resolve_library_file};
use super::{PreviewPlan, Sources, relative_display_path, text};

/// Outcome of applying a structural `SourceChange` onto [`Sources`].
pub(crate) struct StructuralResult {
    pub(crate) step_id: Option<StepId>,
    pub(crate) paths: Vec<PathBuf>,
    pub(crate) focus_place: Option<SourcePlace>,
    pub(crate) label: String,
    /// `true` when the operation inherently requires a synchronous Tier-2 rebuild
    /// (`ExtractComponent`), `false` when it is Tier-1 `LiveTemplate`-eligible.
    pub(crate) is_tier2: bool,
}

/// Returns `true` when `change` is one of the 6 Studio structural `view!` operations.
pub(crate) fn is_structural_change(change: &SourceChange) -> bool {
    matches!(
        change,
        SourceChange::Insert { .. }
            | SourceChange::Remove
            | SourceChange::Move { .. }
            | SourceChange::Wrap { .. }
            | SourceChange::Unwrap { .. }
            | SourceChange::ExtractComponent { .. }
    )
}

/// Human-readable description of a structural change for rollback diagnostics and logs.
pub(crate) fn structural_label(change: &SourceChange) -> String {
    match change {
        SourceChange::Insert { tag, .. } => format!("insert `{tag}`"),
        SourceChange::Remove => "remove element".to_owned(),
        SourceChange::Move { .. } => "move element".to_owned(),
        SourceChange::Wrap { tag, .. } => format!("wrap in `{tag}`"),
        SourceChange::Unwrap { .. } => "unwrap element".to_owned(),
        SourceChange::ExtractComponent { name } => format!("extract component `{name}`"),
        _ => "source edit".to_owned(),
    }
}

fn to_edit_placement(placement: SourcePlacement) -> Placement {
    match placement {
        SourcePlacement::Before => Placement::Before,
        SourcePlacement::After => Placement::After,
        SourcePlacement::InsideFirst => Placement::InsideFirst,
        SourcePlacement::InsideLast => Placement::InsideLast,
        SourcePlacement::InsideAt(i) => Placement::InsideAt(i as usize),
    }
}

impl Sources {
    /// Computes live edits since the running build using the document's tracked [`ElementMap`]s
    /// when `path`'s current tracked text matches `text` (preserving Studio `MovedRange`
    /// identities across duplicate siblings), falling back to plain `live_edits(built, text)`
    /// otherwise (e.g. unsaved previews).
    pub(crate) fn live_edits_since_build(
        &self,
        path: &Path,
        text: &str,
    ) -> Result<Vec<LiveEdit>, String> {
        let doc = self
            .project
            .document(path)
            .ok_or_else(|| format!("new uncached Rust file: {}", path.display()))?;
        let built = doc
            .text_of(self.build)
            .ok_or_else(|| format!("new uncached Rust file: {}", path.display()))?;
        if doc.text() == text
            && let Some(res) = doc.live_edits_since(self.build)
        {
            return res.map_err(|e| e.to_string());
        }
        live_edits(built, text).map_err(|e| e.to_string())
    }

    /// Deterministic `xxh64` fingerprint of all tracked project documents in path order.
    pub(crate) fn content_fingerprint(&self) -> u64 {
        let mut acc = 0u64;
        for (path, doc) in self.project.documents() {
            acc = xxh64(path.to_string_lossy().as_bytes(), acc);
            acc = xxh64(&[0u8], acc);
            acc = xxh64(doc.text().as_bytes(), acc);
            acc = xxh64(&[0xFFu8], acc);
        }
        acc
    }

    /// Returns `true` when `id` is still active on the project undo stack.
    pub(crate) fn has_undo_step(&self, id: StepId) -> bool {
        self.project.has_undo_step(id)
    }

    /// Refuses structural edits that target an unwatched library file cleanly before dispatch.
    fn refuse_if_library_target(&self, edit: &SourceEdit) -> Result<(), String> {
        let check = |file: &str| {
            if resolve_library_file(self, file).is_some() {
                return Err(format!(
                    "{file} belongs to `nativeview-ui`; copy the component into the app (`nv add`) before editing its structure"
                ));
            }
            Ok(())
        };
        check(&edit.place.file)?;
        if let SourceChange::Move { target, .. } = &edit.change {
            check(&target.file)?;
        }
        Ok(())
    }

    /// Computes a non-mutating structural preview with precomputed tracked `live_edits_since`
    /// so duplicate-sibling `Move` previews preserve exact `ElementId`s.
    pub(super) fn preview_structural(&self, edit: &SourceEdit) -> Result<PreviewPlan, String> {
        if matches!(edit.change, SourceChange::ExtractComponent { .. }) {
            return Err("extracting a component cannot be previewed; save to build it".to_owned());
        }
        self.refuse_if_library_target(edit)?;
        let found = self.find(&edit.place)?;
        self.check_place_fresh(&edit.place, &found)?;
        let mut next = self.project.clone();
        apply_structural_on_project(&mut next, self, &found.path, found.offset, edit)?;
        let doc = next.document(&found.path).expect("validated tracked file");
        let text = doc.text().to_owned();
        let live_edits = doc
            .live_edits_since(self.build)
            .map(|res| res.map_err(|e| e.to_string()));
        Ok(PreviewPlan {
            path: found.path,
            text,
            live_edits,
        })
    }

    /// Plans, commits to disk atomically, and records one unified undo step for a structural
    /// `SourceChange`.
    pub(crate) fn structural_edit(
        &mut self,
        edit: &SourceEdit,
    ) -> Result<StructuralResult, String> {
        self.refuse_if_library_target(edit)?;
        // Sync disk changes before planning so external saves are never overwritten.
        if let Ok(path) = self.file_of(&edit.place) {
            self.read(&path)?;
        }
        if let SourceChange::Move { target, .. } = &edit.change
            && let Ok(path) = self.file_of(target)
        {
            self.read(&path)?;
        }

        let found = self.find(&edit.place)?;
        self.check_place_fresh(&edit.place, &found)?;

        let mut next = self.project.clone();
        let applied =
            apply_structural_on_project(&mut next, self, &found.path, found.offset, edit)?;

        let paths = if applied.disk_ops.is_empty() {
            Vec::new()
        } else {
            let outcome = self.commit_checked(&applied.disk_ops)?;
            for (path, dirs) in outcome.created_dirs {
                self.created_dirs.insert(path, dirs);
            }
            let saved: Vec<PathBuf> = applied
                .disk_ops
                .into_iter()
                .map(|op| op.path().to_path_buf())
                .collect();
            self.project = next;
            saved
        };

        let focus_place = applied.edit.new_focus_offset.and_then(|offset| {
            let doc = self.project.document(&found.path)?;
            let (line, col) = doc.position(offset);
            let code = text::code_at(doc, offset);
            let (build_line, build_col) = match &edit.change {
                SourceChange::Move { .. } | SourceChange::Unwrap { .. } => {
                    if doc.text_of(self.build) == Some(doc.text()) {
                        (line, col)
                    } else {
                        doc.place_moves_since(self.build)
                            .and_then(|moves| moves.iter().find_map(|m| m.map_to_old(line, col)))
                            .or_else(|| {
                                matches!(edit.change, SourceChange::Move { .. })
                                    .then_some((edit.place.line, edit.place.col))
                                    .filter(|&(l, _)| l > 0)
                            })
                            .unwrap_or((0, 0))
                    }
                }
                _ => (0, 0),
            };
            Some(SourcePlace {
                file: edit.place.file.clone(),
                line: build_line,
                col: build_col,
                code,
                now: Some((line, col)),
                value: None,
            })
        });

        let label = structural_label(&edit.change);
        if let Some(id) = applied.step_id
            && !paths.is_empty()
        {
            self.structural_steps.insert(id, label.clone());
        }

        Ok(StructuralResult {
            step_id: applied.step_id,
            paths,
            focus_place,
            label,
            is_tier2: matches!(edit.change, SourceChange::ExtractComponent { .. }),
        })
    }

    /// Lists built-in primitives, project `#[component]`s across watched `.rs` files, and
    /// `nativeview-ui` library components extracted directly from `COMPONENT_SOURCES`.
    pub(crate) fn list_components(&self) -> Vec<ComponentCatalogEntry> {
        let mut out = primitive_catalog_entries();

        let mut project_entries = Vec::new();
        for (path, doc) in self.project.documents() {
            if !is_app_rust_file(path) {
                continue;
            }
            let file_label = if let Some(root) = &self.app_root {
                let canon = nativeview_cargo::canonicalize_preserving_missing(path);
                let Ok(rel) = canon.strip_prefix(root) else {
                    continue;
                };
                rel.to_string_lossy().replace('\\', "/")
            } else {
                relative_display_path(path)
            };
            for comp in scan_components_in_source(doc.text(), false) {
                let (accepts_children, props) = extract_catalog_props(doc.text(), comp.name_offset);
                project_entries.push(ComponentCatalogEntry {
                    name: comp.name,
                    source: "project".to_owned(),
                    accepts_children,
                    file: Some(file_label.clone()),
                    props,
                });
            }
        }
        project_entries.sort_by(|a, b| a.name.cmp(&b.name).then(a.file.cmp(&b.file)));
        out.extend(project_entries);

        let mut seen_lib = BTreeSet::new();
        let mut lib_entries = Vec::new();
        for comp_src in COMPONENT_SOURCES {
            for sf in comp_src.files {
                let file_label = format!("nativeview-ui/src/{}", sf.origin_path);
                for comp in scan_components_in_source(sf.content, true) {
                    if let Some(filter) = comp_src.item_filter
                        && comp.name != filter
                    {
                        continue;
                    }
                    if !seen_lib.insert(comp.name.clone()) {
                        continue;
                    }
                    let (accepts_children, props) =
                        extract_catalog_props(sf.content, comp.name_offset);
                    lib_entries.push(ComponentCatalogEntry {
                        name: comp.name,
                        source: "library".to_owned(),
                        accepts_children,
                        file: Some(file_label.clone()),
                        props,
                    });
                }
            }
        }
        lib_entries.sort_by(|a, b| a.name.cmp(&b.name));
        out.extend(lib_entries);
        out
    }
}

fn apply_structural_on_project(
    next: &mut nativeview_edit::Project,
    sources: &Sources,
    path: &Path,
    offset: usize,
    edit: &SourceEdit,
) -> Result<nativeview_edit::StructuralApplied, String> {
    match &edit.change {
        SourceChange::Insert {
            placement,
            tag,
            props,
            text,
        } => next
            .insert_node(
                path,
                offset,
                to_edit_placement(*placement),
                tag,
                props,
                text.as_deref(),
            )
            .map_err(|e| e.to_string()),
        SourceChange::Remove => next.remove_node(path, offset).map_err(|e| e.to_string()),
        SourceChange::Move { target, placement } => {
            let dst = sources.find(target)?;
            sources.check_place_fresh(target, &dst)?;
            if dst.path != path {
                return Err(format!(
                    "cannot move an element across different files (`{}` -> `{}`)",
                    edit.place.file, target.file
                ));
            }
            next.move_node(path, offset, dst.offset, to_edit_placement(*placement))
                .map_err(|e| e.to_string())
        }
        SourceChange::Wrap { tag, props } => next
            .wrap_node(path, offset, tag, props)
            .map_err(|e| e.to_string()),
        SourceChange::Unwrap { force } => next
            .unwrap_node(path, offset, *force)
            .map_err(|e| e.to_string()),
        SourceChange::ExtractComponent { name } => next
            .extract_component(path, offset, name)
            .map_err(|e| e.to_string()),
        _ => Err("not a structural change".to_owned()),
    }
}

fn primitive_catalog_entries() -> Vec<ComponentCatalogEntry> {
    let prop = |name: &str, ty: &str, required: bool| ComponentCatalogProp {
        name: name.to_owned(),
        ty: ty.to_owned(),
        required,
    };
    vec![
        ComponentCatalogEntry {
            name: "Node".to_owned(),
            source: "primitive".to_owned(),
            accepts_children: true,
            file: None,
            props: vec![
                prop("class", "&str", false),
                prop("style", "TypedStyle", false),
                prop("test_id", "&str", false),
                prop("opacity", "f32", false),
                prop("z_index", "i32", false),
            ],
        },
        ComponentCatalogEntry {
            name: "LeafNode".to_owned(),
            source: "primitive".to_owned(),
            accepts_children: false,
            file: None,
            props: vec![
                prop("class", "&str", false),
                prop("style", "TypedStyle", false),
                prop("test_id", "&str", false),
                prop("opacity", "f32", false),
            ],
        },
        ComponentCatalogEntry {
            name: "Text".to_owned(),
            source: "primitive".to_owned(),
            accepts_children: false,
            file: None,
            props: vec![
                prop("text", "&str", true),
                prop("class", "&str", false),
                prop("style", "TypedStyle", false),
                prop("color", "ColorRgba", false),
                prop("font_size", "f32", false),
            ],
        },
    ]
}

struct DiscoveredComponent {
    name: String,
    name_offset: usize,
}

fn extract_catalog_props(src: &str, name_offset: usize) -> (bool, Vec<ComponentCatalogProp>) {
    let raw = params(src, name_offset).unwrap_or_default();
    let accepts_children = raw.iter().any(|p| p.name == "children");
    let props = raw
        .into_iter()
        .filter(|p| p.name != "children")
        .map(|p| ComponentCatalogProp {
            name: p.name,
            ty: p.ty,
            required: !p.optional,
        })
        .collect();
    (accepts_children, props)
}

/// Scans `src` for real `#[component]` function definitions (skipping `macro_rules!` and macro
/// invocations). When `public_only` is `true`, only unrestricted `pub fn` items are included.
fn scan_components_in_source(src: &str, public_only: bool) -> Vec<DiscoveredComponent> {
    let Ok(tables) = LexTables::tokenize(src) else {
        return Vec::new();
    };
    let lex = tables.lex(src);
    let mut out = Vec::new();
    scan_range_for_components(&lex, 0, lex.len(), public_only, &mut out);
    out
}

fn scan_range_for_components(
    lex: &Lex<'_>,
    start: usize,
    end: usize,
    public_only: bool,
    out: &mut Vec<DiscoveredComponent>,
) {
    let mut i = start;
    while i < end {
        if let Some(behind) = is_macro_rules_at(lex, i, end) {
            i = behind;
            continue;
        }
        // Skip macro invocations (`foo!(...)`).
        if lex.ident(i).is_some() {
            let mut p = i + 1;
            while p + 2 < end
                && lex.is_punct(p, b':')
                && lex.is_punct(p + 1, b':')
                && lex.ident(p + 2).is_some()
            {
                p += 3;
            }
            if p + 1 < end
                && lex.is_punct(p, b'!')
                && matches!(lex.punct_byte(p + 1), Some(b'(' | b'[' | b'{'))
            {
                i = lex.close(p + 1) + 1;
                continue;
            }
        }
        // Recurse into inline `mod name { ... }` blocks (skipping `#[cfg(test)]` modules in lib scan).
        if lex.is_ident(i, "mod")
            && i + 2 < end
            && lex.ident(i + 1).is_some()
            && lex.is_punct(i + 2, b'{')
        {
            let close = lex.close(i + 2);
            scan_range_for_components(lex, i + 3, close, public_only, out);
            i = close + 1;
            continue;
        }
        if lex.is_punct(i, b'#') && lex.is_punct(i + 1, b'[') {
            let mut has_component = false;
            let mut is_cfg_test = false;
            let mut cur = i;
            while cur + 1 < end && lex.is_punct(cur, b'#') && lex.is_punct(cur + 1, b'[') {
                let close = lex.close(cur + 1);
                if nativeview_edit::is_component_attr(lex, cur + 2, close) {
                    has_component = true;
                }
                if is_cfg_test_attr(lex, cur + 2, close) {
                    is_cfg_test = true;
                }
                cur = close + 1;
            }
            if is_cfg_test {
                // Skip `#[cfg(test)] mod ... { ... }` or test functions cleanly.
                if let Some(next) = skip_item(lex, cur, end) {
                    i = next;
                    continue;
                }
            }
            if has_component
                && let Some((comp, body_end)) = parse_component_fn(lex, cur, end, public_only)
            {
                out.push(comp);
                i = body_end;
                continue;
            }
            i = cur;
            continue;
        }
        if matches!(lex.punct_byte(i), Some(b'(' | b'[' | b'{')) {
            i = lex.close(i) + 1;
        } else {
            i += 1;
        }
    }
}

fn is_cfg_test_attr(lex: &Lex<'_>, start: usize, end: usize) -> bool {
    if start + 2 >= end || !lex.is_ident(start, "cfg") || !lex.is_punct(start + 1, b'(') {
        return false;
    }
    let close = lex.close(start + 1);
    close < end && cfg_expr_contains_test(lex, start + 2, close)
}

/// Evaluates whether a `cfg(...)` predicate list includes a positive `test` condition
/// (`test`, `all(..., test, ...)`, `any(..., test, ...)`), ignoring anything inside `not(...)`
/// or key-value predicates like `feature = "test"`.
fn cfg_expr_contains_test(lex: &Lex<'_>, mut i: usize, end: usize) -> bool {
    while i < end {
        if lex.is_punct(i, b',') {
            i += 1;
            continue;
        }
        if let Some(ident) = lex.ident(i) {
            let next = i + 1;
            if next < end && lex.is_punct(next, b'(') {
                let close = lex.close(next);
                if matches!(ident, "all" | "any") && cfg_expr_contains_test(lex, next + 1, close) {
                    return true;
                }
                i = close + 1;
                continue;
            }
            if next < end && lex.is_punct(next, b'=') {
                i = next + 1;
                while i < end && !lex.is_punct(i, b',') {
                    i = lex.step_over(i);
                }
                continue;
            }
            if ident == "test" {
                return true;
            }
            i += 1;
            continue;
        }
        i = lex.step_over(i);
    }
    false
}

fn skip_item(lex: &Lex<'_>, mut cur: usize, end: usize) -> Option<usize> {
    let mut angle_depth = 0usize;
    while cur < end {
        if lex.is_punct(cur, b'<') {
            angle_depth += 1;
            cur += 1;
            continue;
        }
        if lex.is_punct(cur, b'>') {
            let preceded_by_arrow =
                cur > 0 && (lex.is_punct(cur - 1, b'-') || lex.is_punct(cur - 1, b'='));
            if !preceded_by_arrow {
                angle_depth = angle_depth.saturating_sub(1);
            }
            cur += 1;
            continue;
        }
        if lex.is_punct(cur, b'{') {
            let after = lex.close(cur) + 1;
            if angle_depth == 0 {
                return Some(after);
            }
            cur = after;
            continue;
        }
        if angle_depth == 0 && lex.is_punct(cur, b';') {
            return Some(cur + 1);
        }
        cur = lex.step_over(cur);
    }
    None
}

fn parse_component_fn(
    lex: &Lex<'_>,
    mut cur: usize,
    end: usize,
    public_only: bool,
) -> Option<(DiscoveredComponent, usize)> {
    let mut is_unrestricted_pub = false;
    if cur < end && lex.is_ident(cur, "pub") {
        cur += 1;
        if cur < end && lex.is_punct(cur, b'(') {
            cur = lex.close(cur) + 1;
        } else {
            is_unrestricted_pub = true;
        }
    }
    if public_only && !is_unrestricted_pub {
        return None;
    }
    while cur < end && matches!(lex.ident(cur), Some("async" | "unsafe" | "const")) {
        cur += 1;
    }
    if cur + 1 >= end || !lex.is_ident(cur, "fn") {
        return None;
    }
    let name_tok = cur + 1;
    let name = lex.ident(name_tok)?.to_owned();
    let name_offset = lex.tokens[name_tok].start;
    let body_end = skip_item(lex, name_tok + 1, end).unwrap_or(end);
    Some((DiscoveredComponent { name, name_offset }, body_end))
}
