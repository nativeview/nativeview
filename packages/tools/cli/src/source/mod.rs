//! The source of the running app: finds the places an app reports in the text of now, changes them,
//! and takes changes back.

mod cli;
pub(crate) mod commit;
#[cfg(test)]
mod commit_tests;
mod component;
mod editor;
pub(crate) mod library;
mod serve;
#[cfg(test)]
mod tests;
mod text;
#[cfg(test)]
mod variant_tests;

use std::collections::{HashMap, HashSet};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use nativeview_cargo::{canonicalize_preserving_missing, SourceRoots};
use nativeview_edit::{
    component, component_has_recipe, enclosing_component, made_by_position, params, shared_styles,
    DiskOp, Document, Patch, Project, RollbackOutcome, StepId, StepOp,
};
use nativeview_engine::devtools::{SourceAnswer, SourceEdit, SourcePlace};

pub(crate) use cli::{
    parse_component_query, parse_place, print_answer, print_component_info, SourceAction,
};
#[cfg(test)]
pub(crate) use serve::request_awaits_build_verify;
pub(crate) use serve::{
    effective_request_timeout_ms, Show, ShowReply, Started,
};
pub(crate) use text::{change_of, component_name_at_call, is_builtin_view_tag, required};

/// Result of rolling back one or more specific [`StepId`]s in [`Sources`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum RollbackReport {
    /// Rolled back the targeted step(s) on disk; lists restored file paths.
    Reverted(Vec<PathBuf>),
    /// Every targeted step had already been undone or dropped; no files changed.
    AlreadyUndone,
    /// Newer overlapping edits conflicted with the rollback; newer edits were preserved.
    Conflicted(Vec<PathBuf>),
}

/// Shared by the watch loop, which sees every save, and the DevTools requests.
#[derive(Debug, Clone, Default)]
pub(crate) struct SharedSources(Arc<Mutex<Sources>>);

impl SharedSources {
    #[cfg(test)]
    pub(crate) fn new(watched: &[PathBuf]) -> Self {
        let roots = SourceRoots::of_app(watched);
        Self(Arc::new(Mutex::new(Sources { roots, ..Sources::default() })))
    }

    /// Creates [`SharedSources`] watching `watched` while allowing read-only lookup of library
    /// files under `extra_roots` (e.g. non-watched path dependencies of a standalone app).
    #[cfg(test)]
    pub fn with_library_roots(watched: &[PathBuf], extra_roots: &[PathBuf]) -> Self {
        Self::with_library_roots_and_app(watched, extra_roots, None)
    }

    /// Creates [`SharedSources`] watching `watched`, allowing read-only lookup under `extra_roots`,
    /// and recording the active app crate's `app_root` (from `AppContext::manifest_dir`) so
    /// multi-crate workspaces always copy library items into the active app crate.
    pub(crate) fn with_library_roots_and_app(
        watched: &[PathBuf],
        extra_roots: &[PathBuf],
        app_root: Option<PathBuf>,
    ) -> Self {
        let roots = SourceRoots::of_app(watched).with_extra_roots(extra_roots.iter().cloned());
        let app_root = app_root.map(|p| canonicalize_preserving_missing(&p));
        Self(Arc::new(Mutex::new(Sources {
            roots,
            app_root,
            ..Sources::default()
        })))
    }

    pub(crate) fn lock(&self) -> MutexGuard<'_, Sources> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Every watched Rust file, from the last build until now, backed by a single unified
/// [`nativeview_edit::Project`].
#[derive(Debug, Default)]
pub(crate) struct Sources {
    roots: SourceRoots,
    /// Owning app crate directory when started from `nv dev` (`AppContext::manifest_dir`).
    pub(super) app_root: Option<PathBuf>,
    project: Project,
    /// Parent directories newly created when a `StepOp::Created` file was committed (child-before-parent),
    /// so undoing that creation removes empty directories we created without touching pre-existing ones.
    created_dirs: HashMap<PathBuf, Vec<PathBuf>>,
    /// Number of the build that the hosts run.
    build: u64,
}

/// A place in the text of now.
pub(super) struct Found {
    pub(super) path: PathBuf,
    pub(super) offset: usize,
}

impl Sources {
    /// The hosts run a build that was made from `files`. Somebody may have saved since it started.
    pub(crate) fn adopt_build<'a>(&mut self, files: impl IntoIterator<Item = (&'a PathBuf, &'a String)>) {
        self.build += 1;
        let build = self.build;
        for (path, text) in files {
            if library::is_nativeview_metadata_path(path) {
                continue;
            }
            if !self.project.contains(path) {
                self.project.insert(path.clone(), text.as_str());
            }
            if let Ok(saved) = std::fs::read_to_string(path) {
                self.project.external_save(path, &saved);
            }
            self.project.built_from(path.clone(), build, text);
        }
        let retained: HashSet<PathBuf> = self
            .project
            .documents()
            .filter(|(_, doc)| doc.text_of(build).is_some())
            .map(|(path, _)| path.clone())
            .collect();
        // Retain files present in the build snapshot OR still present on disk (e.g. a `Created`
        // file written while the build was running must keep its undo history).
        self.project.retain_files(|path| retained.contains(path) || path.exists());
    }

    /// Somebody saved `text` in the file `path`.
    pub(crate) fn saved(&mut self, path: &Path, text: &str) {
        if library::is_nativeview_metadata_path(path) {
            return;
        }
        self.project.external_save(path, text);
    }

    /// Number of files.
    pub(crate) fn len(&self) -> usize {
        self.project.len()
    }

    /// The text of `path` that the hosts were built from.
    pub(crate) fn built(&self, path: &Path) -> Option<&str> {
        self.project.document(path)?.text_of(self.build)
    }

    /// Exact composed patch of `path` from the running build to `text` (when `path`'s current
    /// tracked text matches `text`), or `None` otherwise.
    pub(crate) fn patch_since_build(&self, path: &Path, text: &str) -> Option<Patch> {
        let doc = self.project.document(path)?;
        if doc.text() != text {
            return None;
        }
        doc.patch_since(self.build)
    }

    /// Line-level [`nativeview_edit::PlaceMove`] segments since the running build (when `path`'s
    /// tracked text matches `text`), or `None` otherwise.
    pub(crate) fn place_moves_since_build(
        &self,
        path: &Path,
        text: &str,
    ) -> Option<Vec<nativeview_edit::PlaceMove>> {
        let doc = self.project.document(path)?;
        (doc.text() == text)
            .then(|| doc.place_moves_since(self.build))
            .flatten()
    }

    /// The watched file of `place`.
    pub(super) fn file_of(&self, place: &SourcePlace) -> Result<PathBuf, String> {
        let path = self
            .roots
            .find(&place.file)
            .ok_or_else(|| format!("{} is not in the source of this app", place.file))?;
        let path = canonicalize_preserving_missing(&path);
        if self.project.contains(&path) {
            return Ok(path);
        }
        Err(format!("{} belongs to a library. Copy the component into the app to change it", place.file))
    }

    pub(super) fn find(&self, place: &SourcePlace) -> Result<Found, String> {
        let path = self.file_of(place)?;
        let document = self.project.document(&path).expect("validated tracked file");
        // Without a line of the build it is the place in the text of now.
        let offset = match place.now.filter(|_| place.line == 0) {
            Some((line, col)) => document.offset(line, col).ok_or_else(|| format!("there is no {place}"))?,
            None => document
                .find(self.build, place.line, place.col)
                .ok_or_else(|| format!("the code of {place} is gone since the last build"))?,
        };
        Ok(Found { path, offset })
    }

    /// Computes the [`Patch`] for `edit` on `document` without mutating `self`.
    fn compute_patch(&self, edit: &SourceEdit, document: &Document, offset: usize) -> Result<Patch, String> {
        // Whoever edits saw this code. After a build, or when somebody else was faster, something else
        // can stand at the place.
        if edit.place.code.is_some() && edit.place.code != text::code_at(document, offset) {
            return Err(format!("the code of {} changed in the meantime", edit.place));
        }
        let (change, input) = change_of(&edit.change)
            .ok_or_else(|| "adding a variant cannot be previewed; save to build it".to_owned())?;
        // `Card::new(title)` takes what every card needs by position.
        let required = match (&edit.component, input) {
            (Some(component), Some(_)) => self.required_inputs(component),
            // A command line only names the place.
            (None, Some(input)) => match made_by_position(document.text(), offset, input) {
                Some(name) => self.required_by(&name, input)?,
                None => Vec::new(),
            },
            _ => Vec::new(),
        };
        document.patch(offset, &required, &change).map_err(|e| e.to_string())
    }

    fn required_inputs(&self, component: &SourcePlace) -> Vec<String> {
        let Ok(found) = self.find(component) else { return Vec::new() };
        let Some(doc) = self.project.document(&found.path) else { return Vec::new() };
        required(doc.text(), found.offset)
    }

    /// The inputs that the component `name` needs, for a use of it that gives some by position.
    fn required_by(&self, name: &str, input: &str) -> Result<Vec<String>, String> {
        let defined = self
            .project
            .documents()
            .filter(|(p, _)| library::is_app_rust_file(p))
            .filter_map(|(_, d)| Some(required(d.text(), component(d.text(), name)?)));
        match defined.collect::<Vec<_>>().as_slice() {
            [required] => Ok(required.clone()),
            _ => Err(format!("`{input}` may be given by position here. Change the argument by its number")),
        }
    }

    /// The file and its text with `edit`, which is not saved.
    pub(crate) fn preview(&self, edit: &SourceEdit) -> Result<(PathBuf, String), String> {
        if library::resolve_library_file(self, &edit.place.file).is_some() {
            return Err(format!(
                "{} belongs to `nativeview-ui` and cannot be live-previewed before copying; save the edit to copy it into the app",
                edit.place.file
            ));
        }
        let found = self.find(&edit.place)?;
        let document = self.project.document(&found.path).expect("validated tracked file");
        let patch = self.compute_patch(edit, document, found.offset)?;
        Ok((found.path, patch.apply(document.text())))
    }

    /// Atomically applies a multi-file [`StepOp`] list to disk and updates in-memory [`Project`]
    /// only after every target file commits cleanly.
    pub(crate) fn apply_step(&mut self, ops: Vec<StepOp>) -> Result<Vec<PathBuf>, String> {
        let mut next = self.project.clone();
        let (_, disk_ops) = next.apply_step(ops).map_err(|e| e.to_string())?;
        if disk_ops.is_empty() {
            return Ok(Vec::new());
        }
        let outcome = self.commit_checked(&disk_ops)?;
        for (path, dirs) in outcome.created_dirs {
            self.created_dirs.insert(path, dirs);
        }
        let paths: Vec<PathBuf> = disk_ops.into_iter().map(|op| op.path().to_path_buf()).collect();
        self.project = next;
        Ok(paths)
    }

    /// Derives a first variant or adds another variant to an existing `recipe!`, applying all
    /// affected files in one atomic [`Project`] step and committing them to disk.
    /// Returns `(step_id, saved_paths, shared_style_places)`.
    pub(crate) fn add_variant(
        &mut self,
        edit: &SourceEdit,
        variant_name: &str,
    ) -> Result<(StepId, Vec<PathBuf>, Vec<SourcePlace>), String> {
        for place in core::iter::once(&edit.place).chain(&edit.component) {
            if let Ok(path) = self.file_of(place) {
                self.read(&path)?;
            }
        }
        let (def_path, def_offset, def_file_label, call_site) =
            self.resolve_variant_target(edit)?;

        let mut next = self.project.clone();
        let added = next
            .add_variant(
                &def_path,
                def_offset,
                call_site.as_ref().map(|(p, o)| (p.as_path(), *o)),
                variant_name,
            )
            .map_err(|e| e.to_string())?;
        if added.disk_ops.is_empty() {
            return Ok((added.step_id, Vec::new(), Vec::new()));
        }
        let outcome = self.commit_checked(&added.disk_ops)?;
        for (path, dirs) in outcome.created_dirs {
            self.created_dirs.insert(path, dirs);
        }
        let paths: Vec<PathBuf> = added.disk_ops.into_iter().map(|op| op.path().to_path_buf()).collect();
        self.project = next;

        let shared = added
            .shared
            .into_iter()
            .map(|s| SourcePlace {
                file: def_file_label.clone(),
                line: s.line,
                col: s.col,
                code: Some(s.code),
                now: None,
                value: None,
            })
            .collect();
        Ok((added.step_id, paths, shared))
    }

    fn check_place_fresh(&self, place: &SourcePlace, found: &Found) -> Result<(), String> {
        if place.code.is_some() {
            let document = self.project.document(&found.path).expect("validated tracked file");
            if place.code != text::code_at(document, found.offset) {
                return Err(format!("the code of {place} changed in the meantime"));
            }
        }
        Ok(())
    }

    /// Resolves `(def_path, def_offset, def_file_label, optional_call_site)` for `AddVariant`.
    #[allow(clippy::type_complexity)]
    fn resolve_variant_target(
        &self,
        edit: &SourceEdit,
    ) -> Result<(PathBuf, usize, String, Option<(PathBuf, usize)>), String> {
        if let Some(comp_place) = &edit.component {
            let def_found = self.find(comp_place)?;
            self.check_place_fresh(comp_place, &def_found)?;
            let call_site = if edit.place.file != comp_place.file
                || edit.place.line != comp_place.line
                || edit.place.col != comp_place.col
                || edit.place.now != comp_place.now
            {
                let use_found = self.find(&edit.place)?;
                self.check_place_fresh(&edit.place, &use_found)?;
                Some((use_found.path, use_found.offset))
            } else {
                None
            };
            return Ok((def_found.path, def_found.offset, comp_place.file.clone(), call_site));
        }

        // CLI / MCP caller supplied only `edit.place`: it may point to a `#[component]` definition,
        // a call site (`Comp(...)` / `Comp::new(...)`), or a place inside a `#[component]` body.
        let found = self.find(&edit.place)?;
        self.check_place_fresh(&edit.place, &found)?;
        let doc = self.project.document(&found.path).expect("validated tracked file");
        let text = doc.text();

        // 1. Directly on a `#[component]` definition?
        if params(text, found.offset).is_some()
            && enclosing_component(text, found.offset) == Some(found.offset)
        {
            return Ok((found.path, found.offset, edit.place.file.clone(), None));
        }

        // 2. On a component call site (`Comp(...)` / `Comp::new(...)`)?
        // Check app-defined `#[component]` items FIRST so an app component named `Image` or `Slot`
        // is targeted directly rather than skipped to the enclosing page.
        if let Some(comp_name) = component_name_at_call(text, found.offset) {
            let mut matches: Vec<(PathBuf, usize)> = self
                .project
                .documents()
                .filter(|(p, _)| library::is_app_rust_file(p))
                .filter_map(|(p, d)| Some((p.clone(), component(d.text(), &comp_name)?)))
                .collect();
            if matches.len() == 1 {
                let (def_path, def_offset) = matches.remove(0);
                let label = self.display_file_label(&def_path, &edit.place.file);
                return Ok((def_path, def_offset, label, Some((found.path, found.offset))));
            }
            if matches.len() > 1 {
                return Err(format!(
                    "more than one component named `{comp_name}` exists; pass the component definition place"
                ));
            }
            if !is_builtin_view_tag(&comp_name) {
                return Err(format!(
                    "component `{comp_name}` is not defined in this app (external library or aliased component); copy it into the app or target its `#[component]` definition"
                ));
            }
        }

        // 3. Inside a `#[component]` body (e.g. a built-in `Node`/`Text` or class literal)?
        if let Some(def_offset) = enclosing_component(text, found.offset) {
            return Ok((found.path, def_offset, edit.place.file.clone(), None));
        }

        // Fall back to passing `found` directly so `Project::add_variant` produces the exact
        // refusal message (e.g. macro-generated component).
        Ok((found.path, found.offset, edit.place.file.clone(), None))
    }

    fn display_file_label(&self, path: &Path, fallback: &str) -> String {
        for (p, _) in self.project.documents() {
            if p == path {
                return path
                    .file_name()
                    .map(|_| {
                        if let Some(found) = self.roots.find(fallback)
                            && nativeview_cargo::canonicalize_preserving_missing(&found) == path
                        {
                            fallback.to_owned()
                        } else {
                            path.display().to_string()
                        }
                    })
                    .unwrap_or_else(|| fallback.to_owned());
            }
        }
        fallback.to_owned()
    }

    /// Rolls back the specified [`StepId`]s on disk (syncing targeted files from disk first so
    /// non-overlapping editor saves made during the build are preserved while overlapping edits
    /// report a clean conflict instead of half-reverting).
    pub(crate) fn rollback_steps(&mut self, ids: &[StepId]) -> Result<RollbackReport, String> {
        let active_ids: Vec<StepId> =
            ids.iter().copied().filter(|&id| self.project.has_undo_step(id)).collect();
        let target_paths = self.project.step_paths_for(&active_ids);
        let mut conflicted_paths: Vec<PathBuf> = Vec::new();
        for path in &target_paths {
            self.sync_from_disk(path)?;
            if active_ids.iter().any(|&id| !self.project.has_undo_step(id))
                && !conflicted_paths.contains(path)
            {
                conflicted_paths.push(path.clone());
            }
        }
        if !conflicted_paths.is_empty() {
            return Ok(RollbackReport::Conflicted(conflicted_paths));
        }

        let mut next = self.project.clone();
        match next.rollback_steps(ids) {
            RollbackOutcome::Reverted(disk_ops) => {
                let outcome = self.commit_checked(&disk_ops)?;
                for op in &disk_ops {
                    if let DiskOp::Delete { path, .. } = op {
                        self.created_dirs.remove(path);
                    }
                }
                for (path, dirs) in outcome.created_dirs {
                    self.created_dirs.insert(path, dirs);
                }
                let paths: Vec<PathBuf> =
                    disk_ops.into_iter().map(|op| op.path().to_path_buf()).collect();
                self.project = next;
                Ok(RollbackReport::Reverted(paths))
            }
            RollbackOutcome::AlreadyUndone => {
                self.project = next;
                Ok(RollbackReport::AlreadyUndone)
            }
            RollbackOutcome::Conflicted(paths) => Ok(RollbackReport::Conflicted(paths)),
        }
    }

    /// Saves `edit`, and returns the changed files (empty when it says what the source says already).
    pub(crate) fn edit(&mut self, edit: &SourceEdit) -> Result<Vec<PathBuf>, String> {
        // What is on disk counts, also when nobody has seen it yet.
        for place in core::iter::once(&edit.place).chain(&edit.component) {
            if let Ok(path) = self.file_of(place) {
                self.read(&path)?;
            }
        }
        let Found { path, offset } = self.find(&edit.place)?;
        let document = self.project.document(&path).expect("validated tracked file");
        let patch = self.compute_patch(edit, document, offset)?;
        if patch.is_empty() {
            return Ok(Vec::new());
        }
        self.apply_step(vec![StepOp::Edited { path, patch }])
    }

    /// Takes the last saved step back, or with `again` makes the last one again that was taken back.
    pub(crate) fn step_back(&mut self, again: bool) -> Result<Vec<PathBuf>, String> {
        loop {
            let Some(paths) = self.project.next_step_paths(again) else {
                return Err(format!("there is nothing to {}", if again { "redo" } else { "undo" }));
            };
            // Sync every file touched by the candidate step from disk before undoing/redoing.
            let mut invalidated = false;
            for path in &paths {
                let before = self.project.step_count(again);
                self.sync_from_disk(path)?;
                if self.project.step_count(again) != before {
                    invalidated = true;
                    break;
                }
            }
            if invalidated {
                continue;
            }
            let mut next = self.project.clone();
            let Some(disk_ops) = (if again { next.redo() } else { next.undo() }) else {
                self.project = next;
                continue;
            };
            let outcome = self.commit_checked(&disk_ops)?;
            for op in &disk_ops {
                if let DiskOp::Delete { path, .. } = op {
                    self.created_dirs.remove(path);
                }
            }
            for (path, dirs) in outcome.created_dirs {
                self.created_dirs.insert(path, dirs);
            }
            let changed: Vec<PathBuf> = disk_ops.into_iter().map(|op| op.path().to_path_buf()).collect();
            self.project = next;
            return Ok(changed);
        }
    }

    pub(super) fn commit_checked(&mut self, disk_ops: &[DiskOp]) -> Result<commit::CommitOutcome, String> {
        match commit::commit_disk_ops(disk_ops, &self.created_dirs) {
            Ok(outcome) => Ok(outcome),
            Err(commit::CommitError::ConcurrentModification(path)) => {
                // Re-sync the concurrently modified file so in-memory state reflects disk.
                let _ = self.sync_from_disk(&path);
                Err(commit::CommitError::ConcurrentModification(path).to_string())
            }
            Err(err) => Err(err.to_string()),
        }
    }

    fn read(&mut self, path: &Path) -> Result<(), String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        self.saved(path, &text);
        Ok(())
    }

    pub(super) fn sync_from_disk(&mut self, path: &Path) -> Result<(), String> {
        match std::fs::read_to_string(path) {
            Ok(text) => {
                self.project.external_save(path, &text);
                Ok(())
            }
            Err(e) if e.kind() == ErrorKind::NotFound => {
                if self.project.contains(path) {
                    self.project.external_delete(path);
                }
                Ok(())
            }
            Err(e) => Err(format!("cannot read {}: {e}", path.display())),
        }
    }

    /// Opens `place` in the editor of the developer, converting rustc display-width columns to
    /// 1-based Unicode character columns expected by external editors (`code`, `zed`, etc.).
    pub(crate) fn open(&self, place: &SourcePlace) -> Result<(), String> {
        let path = self
            .roots
            .find(&place.file)
            .ok_or_else(|| format!("{} is not in the source of this app", place.file))?;
        let (line, col) = self.editor_position(place, &path).unwrap_or((place.line, place.col));
        editor::open(&path, line, col)
    }

    /// 1-based `(line, character column)` where `place` stands now for external editors.
    pub(crate) fn editor_position(&self, place: &SourcePlace, path: &Path) -> Option<(u32, u32)> {
        if let Ok(found) = self.find(place)
            && let Some(doc) = self.project.document(&found.path)
        {
            return Some(doc.char_position(found.offset));
        }
        let text = std::fs::read_to_string(path).ok()?;
        let doc = Document::new(text);
        let off = doc.offset(place.line, place.col)?;
        Some(doc.char_position(off))
    }

    /// What a client is told after a request.
    pub(crate) fn answer(&self, saved: &[PathBuf], needs_build: Option<String>) -> SourceAnswer {
        self.answer_with_shared(saved, needs_build, Vec::new())
    }

    /// What a client is told after a request, including any shared styles reported for a component.
    pub(crate) fn answer_with_shared(
        &self,
        saved: &[PathBuf],
        needs_build: Option<String>,
        shared: Vec<SourcePlace>,
    ) -> SourceAnswer {
        SourceAnswer {
            places: Vec::new(),
            saved: saved.iter().map(|path| path.display().to_string()).collect(),
            needs_build,
            can_undo: self.project.can_undo(),
            can_redo: self.project.can_redo(),
            shared,
            customized: None,
        }
    }

    /// Returns a customized-origin label when the inspected component/recipe in `asked` is
    /// recorded under `[ui.copied.*]` in the app's `nativeview.toml`.
    pub(crate) fn customized_for(
        &self,
        asked: &[nativeview_engine::devtools::SourceQuestion],
    ) -> Option<String> {
        library::customized_label_for(self, asked)
    }

    /// Collects shared styles for the innermost component referenced in `asked` (matching the
    /// DevTools `Source` pane's component selection), only when that component uses a `recipe!`.
    pub(crate) fn shared_styles_for(&self, asked: &[nativeview_engine::devtools::SourceQuestion]) -> Vec<SourcePlace> {
        let comp_place = asked.iter().rev().find_map(|q| q.component.as_ref());
        let Some(comp_place) = comp_place else { return Vec::new() };
        let Ok(found) = self.find(comp_place) else { return Vec::new() };
        if !component_has_recipe(&self.project, &found.path, found.offset) {
            return Vec::new();
        }
        let Some(doc) = self.project.document(&found.path) else { return Vec::new() };
        shared_styles(doc.text(), found.offset)
            .into_iter()
            .map(|s| SourcePlace {
                file: comp_place.file.clone(),
                line: s.line,
                col: s.col,
                code: Some(s.code),
                now: None,
                value: None,
            })
            .collect()
    }
}
