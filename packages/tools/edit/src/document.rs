//! One source file while an app that was built from it runs.

use std::sync::{Arc, OnceLock};

use nativeview_view_syntax::ByteSpan;

use crate::change::{Patch, display_col_offset, display_position};
use crate::edit::{Edit, EditError, patch};
use crate::live::{LiveEdit, NeedsBuild, live_edits_with_elements};
use crate::structure::{
    ElementId, ElementMap, MovedRange, PlaceMove, Placement, StructuralEdit, compute_place_moves,
    plan_extract_component, plan_insert, plan_move, plan_remove, plan_unwrap, plan_wrap,
};

#[derive(Debug, Clone)]
struct PendingElementStep {
    patch: Patch,
    moves: Vec<MovedRange>,
    restored: Vec<(ByteSpan, ElementId)>,
    after_text: Arc<str>,
    /// True when a build snapshot was taken immediately after this step. Never coalesce a
    /// subsequent step across a barrier, or `build.elements` and `self.elements` would allocate
    /// different fresh `ElementId`s for nodes introduced before the barrier.
    barrier: bool,
}

/// Lazily materialized [`ElementMap`] so keystroke-level `Document::replace` / `apply` never
/// re-parses the `view!` AST until structural identities or `place_moves` are queried.
#[derive(Debug)]
struct LazyElementMap {
    cell: OnceLock<ElementMap>,
    /// Text corresponding to `base` (or initial `ElementMap::new(&base_text)` when `base` is
    /// `None`). Every `pending[0]` patch applies directly to `base_text`.
    base_text: Arc<str>,
    /// Latest text represented by this lazy map (equals `base_text` when `pending` is empty, or
    /// `pending.last().after_text` otherwise).
    current_text: Arc<str>,
    base: Option<ElementMap>,
    pending: Vec<PendingElementStep>,
}

impl Default for LazyElementMap {
    fn default() -> Self {
        Self::from_text(Arc::from(""))
    }
}

impl Clone for LazyElementMap {
    fn clone(&self) -> Self {
        if let Some(map) = self.cell.get() {
            let cell = OnceLock::new();
            let _ = cell.set(map.clone());
            Self {
                cell,
                base_text: self.current_text.clone(),
                current_text: self.current_text.clone(),
                base: Some(map.clone()),
                pending: Vec::new(),
            }
        } else {
            Self {
                cell: OnceLock::new(),
                base_text: self.base_text.clone(),
                current_text: self.current_text.clone(),
                base: self.base.clone(),
                pending: self.pending.clone(),
            }
        }
    }
}

impl LazyElementMap {
    fn from_text(text: Arc<str>) -> Self {
        Self {
            cell: OnceLock::new(),
            base_text: text.clone(),
            current_text: text,
            base: None,
            pending: Vec::new(),
        }
    }

    #[inline]
    fn is_materialized(&self) -> bool {
        self.cell.get().is_some() || self.base.is_some() || !self.pending.is_empty()
    }

    /// Marks the end of `pending` as a snapshot barrier so future edits never coalesce across a
    /// cloned build snapshot.
    #[inline]
    fn mark_barrier(&mut self) {
        if let Some(last) = self.pending.last_mut() {
            last.barrier = true;
        }
    }

    fn record_edit(
        &mut self,
        patch: &Patch,
        moves: &[MovedRange],
        restored: &[(ByteSpan, ElementId)],
        new_text: Arc<str>,
        anchor_needed: bool,
    ) {
        if let Some(prev) = self.cell.take() {
            self.base = Some(prev);
            self.base_text = self.current_text.clone();
            self.pending.clear();
        }
        self.current_text = new_text.clone();
        if self.base.is_some()
            || !self.pending.is_empty()
            || !moves.is_empty()
            || !restored.is_empty()
            || anchor_needed
        {
            self.pending.push(PendingElementStep {
                patch: patch.clone(),
                moves: moves.to_vec(),
                restored: restored.to_vec(),
                after_text: new_text,
                barrier: false,
            });
        } else {
            // Unparsed document with no builds/moves: advance anchor in O(1) with zero parsing.
            self.base_text = new_text;
        }
    }

    fn get(&self) -> &ElementMap {
        self.cell.get_or_init(|| {
            let mut cur = match &self.base {
                Some(m) => m.clone(),
                None => ElementMap::new(&self.base_text),
            };
            let mut cur_text: &str = &self.base_text;
            let mut i = 0usize;
            while i < self.pending.len() {
                let step = &self.pending[i];
                if !step.moves.is_empty() || !step.restored.is_empty() {
                    cur = cur.update_with_restored(
                        &step.after_text,
                        &step.patch,
                        &step.moves,
                        &step.restored,
                    );
                    cur_text = &step.after_text;
                    i += 1;
                } else {
                    // Coalesce consecutive move/restore-free patches between barriers so N
                    // keystrokes parse ONCE while preserving exact ElementId sync at build bounds!
                    let start_text = cur_text;
                    let mut composed = step.patch.clone();
                    let mut mid_text: &str = &step.after_text;
                    let mut j = i + 1;
                    while j < self.pending.len()
                        && !self.pending[j - 1].barrier
                        && self.pending[j].moves.is_empty()
                        && self.pending[j].restored.is_empty()
                    {
                        composed = composed.compose(&self.pending[j].patch, start_text, mid_text);
                        mid_text = &self.pending[j].after_text;
                        j += 1;
                    }
                    cur = cur.update(mid_text, &composed, &[]);
                    cur_text = mid_text;
                    i = j;
                }
            }
            cur
        })
    }
}

/// A source file that is edited by tools and by a text editor, while places of older builds still
/// come in.
///
/// A place from a running app is a line and a column in the source it was built from. The document
/// knows every change since, so it finds the same thing in the text of now, or says that it is
/// gone. Persistent [`ElementId`]s track `view!` nodes lazily across edits and derive exact
/// line-level [`PlaceMove`] segments for Tier-2 state preservation. Cross-file undo/redo history
/// lives on [`Project`](crate::Project).
#[derive(Debug, Clone, Default)]
pub struct Document {
    text: Arc<str>,
    elements: LazyElementMap,
    builds: Vec<Build>,
}

/// The text one build was made from, its lazy element identity snapshot, and what happened to it.
#[derive(Debug, Clone)]
struct Build {
    id: u64,
    text: Arc<str>,
    elements: LazyElementMap,
    since: Vec<Patch>,
}

/// Builds that are remembered. An app reports places of the one it runs.
const MAX_BUILDS: usize = 8;

impl Document {
    /// A document with `text` (parses `view!` AST lazily on first structural/identity query).
    pub fn new(text: impl Into<Arc<str>>) -> Self {
        let text: Arc<str> = text.into();
        let elements = LazyElementMap::from_text(text.clone());
        Self {
            text,
            elements,
            builds: Vec::new(),
        }
    }

    /// The text of now.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Persistent `view!` AST forest and [`ElementId`] map for the current text.
    #[inline]
    pub fn elements(&self) -> &ElementMap {
        self.elements.get()
    }

    /// Returns the persistent [`ElementId`] of the innermost `view!` node covering `offset`.
    #[inline]
    pub fn element_at(&self, offset: usize) -> Option<ElementId> {
        self.elements().id_at_offset(offset)
    }

    /// Returns `true` when element identities have been queried or a build snapshot is anchored.
    #[inline]
    pub(crate) fn is_tracking_elements(&self) -> bool {
        self.elements.is_materialized() || !self.builds.is_empty()
    }

    /// Returns `(span, ElementId)` for every node deleted or modified by `patch` (empty if
    /// element identities are not being tracked on this document yet).
    pub(crate) fn affected_identities(&self, patch: &Patch) -> Vec<(ByteSpan, ElementId)> {
        if !self.is_tracking_elements() || patch.is_empty() {
            return Vec::new();
        }
        self.elements().affected_identities(patch)
    }

    /// Build `id` is made from the text of now.
    pub fn built(&mut self, id: u64) {
        self.built_from(id, &self.text.clone());
    }

    /// Build `id` was made from `text`, which may be older than the text of now: somebody can save
    /// while a build runs.
    pub fn built_from(&mut self, id: u64, text: &str) {
        let since = Patch::between(text, &self.text);
        self.elements.mark_barrier();
        let (text, elements, since) = match since.is_empty() {
            true => (self.text.clone(), self.elements.clone(), Vec::new()),
            false => {
                // Lazily derive build identities backward from `self.elements` so surviving nodes
                // share identical `ElementId`s without forcing an eager parse on build adoption.
                let build_text: Arc<str> = text.into();
                let back_patch = Patch::between(&self.text, &build_text);
                let mut build_elements = self.elements.clone();
                build_elements.record_edit(&back_patch, &[], &[], build_text.clone(), true);
                (build_text, build_elements, vec![since])
            }
        };
        self.builds.retain(|b| b.id != id);
        self.builds.push(Build {
            id,
            text,
            elements,
            since,
        });
        if self.builds.len() > MAX_BUILDS {
            self.builds.remove(0);
        }
    }

    /// The text that build `id` was made from.
    pub fn text_of(&self, id: u64) -> Option<&str> {
        self.builds.iter().find(|b| b.id == id).map(|b| &*b.text)
    }

    /// The [`ElementMap`] snapshot recorded for build `id`, if tracked.
    pub fn elements_of(&self, id: u64) -> Option<&ElementMap> {
        self.builds
            .iter()
            .find(|b| b.id == id)
            .map(|b| b.elements.get())
    }

    /// Composes every recorded change since build `id` into one exact [`Patch`] from that build's
    /// text to `self.text()`.
    pub fn patch_since(&self, id: u64) -> Option<Patch> {
        let build = self.builds.iter().find(|b| b.id == id)?;
        let mut combined = Patch::default();
        let mut current = build.text.to_string();
        for next in &build.since {
            if next.is_empty() {
                continue;
            }
            let after = next.apply(&current);
            combined = combined.compose(next, &build.text, &current);
            current = after;
        }
        Some(combined)
    }

    /// Derives exact line-level [`PlaceMove`] segments mapping surviving `view!` elements in
    /// `self.text()` back to their coordinates in build `id` (`None` if build `id` is unknown).
    pub fn place_moves_since(&self, id: u64) -> Option<Vec<PlaceMove>> {
        let build = self.builds.iter().find(|b| b.id == id)?;
        if *build.text == *self.text {
            return Some(Vec::new());
        }
        let pairs = self.elements().matched_span_pairs(build.elements.get());
        Some(compute_place_moves(&build.text, &self.text, &pairs))
    }

    /// Derives exact line-level [`PlaceMove`] segments since build `id`, returning an empty `Vec`
    /// when `id` is unknown or the text is unchanged.
    pub fn place_moves(&self, id: u64) -> Vec<PlaceMove> {
        self.place_moves_since(id).unwrap_or_default()
    }

    /// Where the thing is now that build `id` had at `line` and `column` (both from 1, column in
    /// rustc display width matching [`core::panic::Location::column`]). `None` when it is gone, or
    /// the build is not known.
    pub fn find(&self, id: u64, line: u32, column: u32) -> Option<usize> {
        let build = self.builds.iter().find(|b| b.id == id)?;
        let offset = offset(&build.text, line, column)?;
        build
            .since
            .iter()
            .try_fold(offset, |at, change| change.map(at))
    }

    /// Where `line` and `column` are in the text of now, both from 1 (rustc display width).
    pub fn offset(&self, line: u32, column: u32) -> Option<usize> {
        offset(&self.text, line, column)
    }

    /// Line and column of `offset` in the text of now, both from 1 (rustc display width).
    pub fn position(&self, offset: usize) -> (u32, u32) {
        display_position(&self.text, offset)
    }

    /// Line and 1-based Unicode character column of `offset` in the text of now (for launching
    /// external editors such as VS Code or Zed whose `--goto file:line:col` counts characters).
    pub fn char_position(&self, offset: usize) -> (u32, u32) {
        let before = self.text[..offset].trim_start_matches('\u{feff}');
        let line = before.matches('\n').count() + 1;
        let line_start = before.rfind('\n').map_or(0, |i| i + 1);
        let col = before[line_start..].chars().count() + 1;
        (line as u32, col as u32)
    }

    /// Computes the [`Patch`] that `edit` would make at `offset` without mutating this document.
    /// `required` names the inputs that the component at `offset` takes by position.
    ///
    /// # Errors
    /// When the edit does not fit what is there.
    pub fn patch(
        &self,
        offset: usize,
        required: &[String],
        edit: &Edit,
    ) -> Result<Patch, EditError> {
        patch(&self.text, offset, required, edit)
    }

    /// Applies an already-computed `patch` to this document, carrying [`ElementId`]s forward lazily
    /// and recording the patch for tracked builds.
    pub fn apply(&mut self, patch: &Patch) {
        self.apply_with_moves(patch, &[]);
    }

    /// Applies `patch` alongside explicit Studio [`MovedRange`]s so moved subtrees preserve exact
    /// [`ElementId`]s without guessing.
    pub fn apply_with_moves(&mut self, patch: &Patch, moves: &[MovedRange]) {
        self.apply_with_moves_and_restore(patch, moves, &[]);
    }

    /// Applies `patch` alongside explicit [`MovedRange`]s and restored `(ByteSpan, ElementId)`
    /// pairs (used by undo/redo to resurrect deleted elements with their original identities).
    pub(crate) fn apply_with_moves_and_restore(
        &mut self,
        patch: &Patch,
        moves: &[MovedRange],
        restored: &[(ByteSpan, ElementId)],
    ) {
        if !patch.is_empty() {
            let new_text: Arc<str> = patch.apply(&self.text).into();
            let anchor_needed = !self.builds.is_empty();
            self.elements
                .record_edit(patch, moves, restored, new_text.clone(), anchor_needed);
            self.text = new_text;
            for build in &mut self.builds {
                build.since.push(patch.clone());
            }
        }
    }

    /// Computes live edits (value edits + Tier-1 `Code::Template` structural diffs) from build
    /// `id` to `self.text()` using the tracked [`ElementMap`]s for exact duplicate-sibling
    /// identity matching. Returns `None` if build `id` is unknown.
    pub fn live_edits_since(&self, id: u64) -> Option<Result<Vec<LiveEdit>, NeedsBuild>> {
        let build = self.builds.iter().find(|b| b.id == id)?;
        Some(live_edits_with_elements(
            &build.text,
            &self.text,
            build.elements.get(),
            self.elements(),
        ))
    }

    /// Applies an already-planned [`StructuralEdit`] to this document, preserving exact
    /// [`ElementId`]s through `edit.moves`.
    pub fn apply_structural(&mut self, edit: &StructuralEdit) {
        self.apply_with_moves(&edit.patch, &edit.moves);
    }

    /// Plans and applies structural `Insert` on this document.
    pub fn insert_node(
        &mut self,
        target_offset: usize,
        placement: Placement,
        tag: &str,
        props: &[(String, String)],
        text: Option<&str>,
    ) -> Result<StructuralEdit, EditError> {
        let edit = plan_insert(&self.text, target_offset, placement, tag, props, text)?;
        self.apply_structural(&edit);
        Ok(edit)
    }

    /// Plans and applies structural `Remove` on this document.
    pub fn remove_node(&mut self, target_offset: usize) -> Result<StructuralEdit, EditError> {
        let edit = plan_remove(&self.text, target_offset)?;
        self.apply_structural(&edit);
        Ok(edit)
    }

    /// Plans and applies structural `Move` on this document.
    pub fn move_node(
        &mut self,
        source_offset: usize,
        dest_offset: usize,
        placement: Placement,
    ) -> Result<StructuralEdit, EditError> {
        let edit = plan_move(&self.text, source_offset, dest_offset, placement)?;
        self.apply_structural(&edit);
        Ok(edit)
    }

    /// Plans and applies structural `Wrap` on this document.
    pub fn wrap_node(
        &mut self,
        target_offset: usize,
        tag: &str,
        props: &[(String, String)],
    ) -> Result<StructuralEdit, EditError> {
        let edit = plan_wrap(&self.text, target_offset, tag, props)?;
        self.apply_structural(&edit);
        Ok(edit)
    }

    /// Plans and applies structural `Unwrap` on this document.
    pub fn unwrap_node(
        &mut self,
        target_offset: usize,
        force: bool,
    ) -> Result<StructuralEdit, EditError> {
        let edit = plan_unwrap(&self.text, target_offset, force)?;
        self.apply_structural(&edit);
        Ok(edit)
    }

    /// Plans and applies structural `ExtractComponent` on this document.
    pub fn extract_component(
        &mut self,
        target_offset: usize,
        name: &str,
    ) -> Result<StructuralEdit, EditError> {
        let edit = plan_extract_component(&self.text, target_offset, name)?;
        self.apply_structural(&edit);
        Ok(edit)
    }

    /// Changes the thing at `offset`, and returns the changed bytes. `required` names the inputs
    /// that the component at `offset` takes by position (`Card::new(title)`).
    ///
    /// # Errors
    /// When the edit does not fit what is there. The text is unchanged then.
    pub fn edit(
        &mut self,
        offset: usize,
        required: &[String],
        edit: &Edit,
    ) -> Result<Patch, EditError> {
        let patch = self.patch(offset, required, edit)?;
        self.apply(&patch);
        Ok(patch)
    }

    /// Takes over the text that somebody else saved, carrying unambiguous [`ElementId`]s over
    /// lazily, and returns what is different.
    pub fn replace(&mut self, text: &str) -> Patch {
        let patch = Patch::between(&self.text, text);
        self.apply(&patch);
        patch
    }
}

/// Byte offset of a 1-based line and rustc display-width column.
fn offset(text: &str, line: u32, column: u32) -> Option<usize> {
    let line_idx = line.checked_sub(1)? as usize;
    let start: usize = text
        .split_inclusive('\n')
        .take(line_idx)
        .map(str::len)
        .sum();
    if text.split_inclusive('\n').count() < line_idx {
        return None;
    }
    // The compiler does not count a byte order mark.
    let start = if start == 0 && text.starts_with('\u{feff}') {
        3
    } else {
        start
    };
    let line_text = text[start..].split('\n').next()?;
    display_col_offset(line_text, column).map(|i| start + i)
}
