//! What the hosts show besides the build they run: the difference between the source of the build and
//! the source of now.
//!
//! It is always the whole difference ([`nativeview_edit::live_edits`]), however many saves came in
//! between. Undoing a change is then a save like any other, and what somebody only tries out takes the
//! place of the saved file until it ends. Nothing else is remembered.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use nativeview_abi::{FilePlaceRemap, PlaceHunk, PlaceMove, PlaceRemap, xxh64};
use nativeview_cargo::{canonicalize_preserving_missing, source_path};
use nativeview_codec::NvEncode;
use nativeview_edit::{ElementMap, Patch, compute_place_moves};
use nativeview_engine::HotPatchMsg;
use nativeview_style_live::Edit;

use crate::source::SharedSources;

/// The watched files as they were before a build started. Whatever is saved during the build differs
/// from it.
#[derive(Debug, Default)]
pub(crate) struct WatchSnapshot {
    /// The `.rs` files with their text.
    rs_files: HashMap<PathBuf, String>,
    /// Hash of the content of all files. `None`: it is gone.
    seen: HashMap<PathBuf, Option<u64>>,
    /// When the `.rs` files were last saved, and their length. The system's clock can be ahead of the
    /// times it gives to files, so these are only compared with each other.
    stamps: HashMap<PathBuf, Option<(SystemTime, u64)>>,
}

fn is_ignored_dir_name(name: &str) -> bool {
    matches!(name, "target" | ".git" | "dist" | "node_modules" | "pkg") || name.starts_with('.')
}

fn is_ignored_file_name(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return true;
    };
    name.starts_with('.') || name.ends_with('~') || name.ends_with(".swp") || name.ends_with(".tmp")
}

fn is_excluded_dir(path: &Path, excluded_dirs: &[PathBuf]) -> bool {
    if excluded_dirs.is_empty() {
        return false;
    }
    let canon = canonicalize_preserving_missing(path);
    excluded_dirs.iter().any(|ex| canon.starts_with(ex))
}

fn visit_files(
    path: &Path,
    excluded_dirs: &[PathBuf],
    rust_only: bool,
    f: &mut impl FnMut(PathBuf),
) {
    let matches_kind = |p: &Path| {
        let is_rs = p.extension().and_then(|e| e.to_str()) == Some("rs");
        if rust_only {
            is_rs
        } else {
            !is_rs && !is_ignored_file_name(p)
        }
    };
    if path.is_file() {
        if !rust_only && matches_kind(path) && !is_excluded_dir(path, excluded_dirs) {
            f(path.to_path_buf());
        }
        return;
    }
    if !path.is_dir() || is_excluded_dir(path, excluded_dirs) {
        return;
    }
    let Ok(entries) = std::fs::read_dir(path) else {
        return;
    };
    for entry in entries.flatten() {
        let child = entry.path();
        if child.is_dir() {
            if let Some(name) = child.file_name().and_then(|n| n.to_str())
                && is_ignored_dir_name(name)
            {
                continue;
            }
            visit_files(&child, excluded_dirs, rust_only, f);
        } else if matches_kind(&child) {
            f(child);
        }
    }
}

fn visit_rs_files(dir: &Path, excluded_dirs: &[PathBuf], f: &mut impl FnMut(PathBuf)) {
    visit_files(dir, excluded_dirs, true, f);
}

fn visit_asset_files(path: &Path, excluded_dirs: &[PathBuf], f: &mut impl FnMut(PathBuf)) {
    visit_files(path, excluded_dirs, false, f);
}

/// The edits of one file, by the lines of the build.
type Edits = Vec<Edit>;

/// Maximum number of published web bundle snapshots retained for per-`bundle_hash` remapping.
const MAX_WEB_BASES: usize = 8;

/// One published web bundle's source snapshot, keyed by its `bundle_hash` so `nv dev` can compute
/// an exact `PlaceRemap` for every connected browser tab regardless of whether it kept an older
/// bundle open across Tier-1 syncs or refreshed into a newer bundle.
#[derive(Debug, Clone)]
struct WebBuildBase {
    bundle_hash: String,
    files: HashMap<PathBuf, String>,
    unsure: HashSet<PathBuf>,
}

/// What differs from the last build.
#[derive(Debug, Default)]
pub(crate) struct Live {
    workspace_root: Option<PathBuf>,
    /// Among others the source that the running app was built from.
    sources: SharedSources,
    /// Generation of the native build currently running on native hosts (`0` before first build).
    native_base_gen: u64,
    /// Bounded LRU of published web build snapshots keyed by `bundle_hash` (up to `MAX_WEB_BASES`).
    web_bases: VecDeque<WebBuildBase>,
    /// The edits of each saved file that differs from the build.
    saved: BTreeMap<PathBuf, Edits>,
    /// A file as somebody tries it out.
    preview: Option<(PathBuf, Edits)>,
    /// Hash of the content of each file when it was last built or shown, whether that worked or not.
    /// `None`: it was gone.
    seen: HashMap<PathBuf, Option<u64>>,
    /// Hash of each file as of the last **successful** build or Tier-1 live apply. Restored into
    /// `seen` after an automatic rollback of a failed build so pre-existing valid saves are never
    /// silently dropped.
    clean_seen: HashMap<PathBuf, Option<u64>>,
    /// Files that were saved while the app was built. The compiler read them before or after that, so
    /// nobody knows where the build has its places.
    unsure: HashSet<PathBuf>,
    /// The last build failed, and nothing was shown since.
    has_failed: bool,
}

impl Live {
    /// Files of `workspace_root` are named as the compiler names them there. `sources` is kept up to
    /// date with what is built and saved.
    pub(crate) fn new(workspace_root: &Path, sources: SharedSources) -> Self {
        Self {
            workspace_root: Some(canonicalize_preserving_missing(workspace_root)),
            sources,
            ..Self::default()
        }
    }

    /// Reads all `.rs` files under `roots`, and the hashes of all other files under `asset_paths` and of
    /// the `changed` ones, before a build starts.
    pub(crate) fn snapshot(
        roots: &[PathBuf],
        asset_paths: &[PathBuf],
        excluded_dirs: &[PathBuf],
        changed: &[PathBuf],
    ) -> WatchSnapshot {
        let mut snap = WatchSnapshot::default();
        for root in roots {
            visit_rs_files(root, excluded_dirs, &mut |path| {
                // Before reading: what is saved in between counts as saved since.
                let stamp = stamp_of(&path);
                if let Ok(src) = std::fs::read_to_string(&path) {
                    let key = canonicalize_preserving_missing(&path);
                    snap.stamps.insert(key.clone(), stamp);
                    snap.seen
                        .insert(key.clone(), Some(xxh64(src.as_bytes(), 0)));
                    snap.rs_files.insert(key, src);
                }
            });
        }
        let mut hash = |path: PathBuf| {
            let key = canonicalize_preserving_missing(&path);
            snap.seen
                .entry(key)
                .or_insert_with_key(|key| std::fs::read(key).ok().map(|bytes| xxh64(&bytes, 0)));
        };
        for asset in asset_paths {
            visit_asset_files(asset, excluded_dirs, &mut hash);
        }
        changed.iter().cloned().for_each(hash);
        snap
    }

    fn remap_file_entry(
        &self,
        sources: &crate::source::Sources,
        path: &Path,
        old_text: &str,
        new_text: &str,
        use_sources_build: bool,
    ) -> Option<FilePlaceRemap> {
        if old_text == new_text {
            return None;
        }
        let patch = if use_sources_build {
            sources
                .patch_since_build(path, new_text)
                .unwrap_or_else(|| Patch::between(old_text, new_text))
        } else {
            Patch::between(old_text, new_text)
        };
        let hunks = hunks_of(&patch, old_text);
        let moves = if use_sources_build {
            sources
                .place_moves_since_build(path, new_text)
                .map(moves_to_abi)
                .unwrap_or_else(|| moves_between(old_text, new_text, &patch))
        } else {
            moves_between(old_text, new_text, &patch)
        };
        (!hunks.is_empty() || !moves.is_empty()).then(|| FilePlaceRemap {
            file: self.compiled_name(path),
            hunks,
            moves,
            ambiguous: false,
        })
    }

    /// Computes `(base_generation, encoded PlaceRemap)` mapping `next` back to the native build
    /// currently running on hosts. Files saved while the running build was in flight (`unsure`)
    /// are marked `ambiguous: true` so callsite-keyed signals reset cleanly instead of swapping.
    pub(crate) fn compute_place_remap(&self, next: &WatchSnapshot) -> (u64, Vec<u8>) {
        if self.native_base_gen == 0 {
            return (0, Vec::new());
        }
        let sources = self.sources.lock();
        let mut files = Vec::new();
        for (path, new_text) in &next.rs_files {
            if self.unsure.contains(path) {
                files.push(FilePlaceRemap {
                    file: self.compiled_name(path),
                    hunks: Vec::new(),
                    moves: Vec::new(),
                    ambiguous: true,
                });
            } else if let Some(old_text) = sources.built(path)
                && let Some(entry) = self.remap_file_entry(&sources, path, old_text, new_text, true)
            {
                files.push(entry);
            }
        }
        (self.native_base_gen, encode_remap_files(files))
    }

    /// Computes encoded `PlaceRemap` bytes per known published web `bundle_hash` mapping `next`
    /// back to each retained web build snapshot. When broadcasting a Tier-2 `DylibReload`, each
    /// web tab receives the remap matching its own `ClientHello.bundle_hash` (or fails safe with
    /// an empty remap when its hash is unknown).
    pub(crate) fn compute_web_place_remaps(
        &self,
        next: &WatchSnapshot,
    ) -> HashMap<String, Vec<u8>> {
        let sources = self.sources.lock();
        let mut out = HashMap::with_capacity(self.web_bases.len());
        for base in &self.web_bases {
            let mut files = Vec::new();
            for (path, new_text) in &next.rs_files {
                if base.unsure.contains(path) {
                    files.push(FilePlaceRemap {
                        file: self.compiled_name(path),
                        hunks: Vec::new(),
                        moves: Vec::new(),
                        ambiguous: true,
                    });
                } else if let Some(old_text) = base.files.get(path) {
                    let use_sources = sources.built(path) == Some(old_text.as_str());
                    if let Some(entry) =
                        self.remap_file_entry(&sources, path, old_text, new_text, use_sources)
                    {
                        files.push(entry);
                    }
                }
            }
            out.insert(base.bundle_hash.clone(), encode_remap_files(files));
        }
        out
    }

    /// Native host runs the initial build made from `snap` (generation 1).
    #[cfg(test)]
    pub(crate) fn adopt_snapshot(&mut self, snap: WatchSnapshot) {
        self.adopt_native_snapshot(1, snap);
    }

    /// Native hosts run a build of `generation` made from `snap`.
    pub(crate) fn adopt_native_snapshot(&mut self, generation: u64, snap: WatchSnapshot) {
        self.sources.lock().adopt_build(&snap.rs_files);
        self.native_base_gen = generation;
        self.saved.clear();
        self.preview = None;
        self.unsure = unsure_paths(&snap);
        self.seen = snap.seen;
        self.clean_seen = self.seen.clone();
        self.has_failed = false;
    }

    /// Records the source snapshot of a published web bundle identified by `bundle_hash`,
    /// retaining up to `MAX_WEB_BASES` recent bundles so both open tabs (older hash) and
    /// freshly refreshed tabs (newer hash) map cleanly on the next Tier-2 rebuild.
    pub(crate) fn adopt_web_snapshot(&mut self, bundle_hash: &str, snap: &WatchSnapshot) {
        if bundle_hash.is_empty() {
            return;
        }
        self.web_bases.retain(|b| b.bundle_hash != bundle_hash);
        self.web_bases.push_back(WebBuildBase {
            bundle_hash: bundle_hash.to_owned(),
            files: snap.rs_files.clone(),
            unsure: unsure_paths(snap),
        });
        while self.web_bases.len() > MAX_WEB_BASES {
            self.web_bases.pop_front();
        }
    }

    /// `path` as `core::panic::Location` names it in the app: relative to the workspace, or in full
    /// for a crate outside of it.
    fn compiled_name(&self, path: &Path) -> String {
        match self
            .workspace_root
            .as_deref()
            .and_then(|root| path.strip_prefix(root).ok())
        {
            Some(inside) => inside.to_string_lossy().replace('\\', "/"),
            None if self.workspace_root.is_some() => path.to_string_lossy().replace('\\', "/"),
            None => source_path(path, None),
        }
    }

    /// A build of `snap` failed. The hosts show what they did, and nothing is built again before a file
    /// changes.
    pub(crate) fn record_failed(&mut self, snap: WatchSnapshot) {
        self.seen.extend(snap.seen);
        self.has_failed = true;
    }

    /// Whether what is saved was built without success.
    pub(crate) fn has_failed(&self) -> bool {
        self.has_failed
    }

    /// Restores `seen` (and `saved` if native had already adopted the rolled-back build) after an
    /// automatic rollback of a failed variant build.
    ///
    /// - When `native_succeeded` is `false` (the native build failed), restores `seen` back to the
    ///   last successful `clean_seen` snapshot and leaves `saved` untouched. A failed Tier-2 build
    ///   never modified `saved`, so `saved` still matches what the running app shows: prior Tier-1
    ///   edits stay intact, while any new class edit saved during the failing build differs from
    ///   `saved` and is broadcast by the follow-up scan.
    /// - When `native_succeeded` is `true` (e.g. web failed while native adopted the variant),
    ///   leaves `seen` at the adopted native hash and clears `saved` for the rolled-back paths so
    ///   native + web rebuild back into sync.
    pub(crate) fn mark_rolled_back(&mut self, paths: &[PathBuf], native_succeeded: bool) {
        if !native_succeeded {
            self.seen = self.clean_seen.clone();
        } else {
            for path in paths {
                let key = canonicalize_preserving_missing(path);
                self.saved.remove(&key);
            }
        }
        self.has_failed = false;
    }

    /// Number of `.rs` files that the hosts were built from.
    pub(crate) fn len(&self) -> usize {
        self.sources.lock().len()
    }

    fn differs(&self, key: &Path, content: Option<&[u8]>) -> bool {
        self.seen.get(key).copied().flatten() != content.map(|bytes| xxh64(bytes, 0))
    }

    /// Scans `.rs` files under `roots` and non-`.rs` web assets under `asset_paths` (or `filter`
    /// paths/directories when non-empty) on disk and returns every changed/deleted file.
    pub(crate) fn disk_changed_paths(
        &self,
        roots: &[PathBuf],
        asset_paths: &[PathBuf],
        excluded_dirs: &[PathBuf],
        filter: &[PathBuf],
    ) -> Vec<PathBuf> {
        let mut changed = Vec::new();
        let mut check_single = |path: &Path| {
            let key = canonicalize_preserving_missing(path);
            if !key.exists() {
                if self.differs(&key, None) && !changed.contains(&key) {
                    changed.push(key);
                }
                return;
            }
            if !key.is_file() || is_excluded_dir(&key, excluded_dirs) {
                return;
            }
            let Ok(bytes) = std::fs::read(&key) else {
                return;
            };
            if self.differs(&key, Some(&bytes)) && !changed.contains(&key) {
                changed.push(key);
            }
        };

        if !filter.is_empty() {
            for p in filter {
                if p.is_dir() {
                    let dir_key = canonicalize_preserving_missing(p);
                    visit_rs_files(&dir_key, excluded_dirs, &mut |f| check_single(&f));
                    visit_asset_files(&dir_key, excluded_dirs, &mut |f| check_single(&f));
                    for cached_key in self.seen.keys() {
                        if cached_key.starts_with(&dir_key) && !cached_key.exists() {
                            check_single(cached_key);
                        }
                    }
                } else {
                    check_single(p);
                }
            }
            return changed;
        }

        for root in roots {
            visit_rs_files(root, excluded_dirs, &mut |f| check_single(&f));
        }
        for asset in asset_paths {
            visit_asset_files(asset, excluded_dirs, &mut |f| check_single(&f));
        }
        for cached_key in self.seen.keys() {
            if !cached_key.exists() {
                check_single(cached_key);
            }
        }
        changed
    }

    /// Whether `path` has another content than when it was last looked at. A file that a tool saved is
    /// seen twice: when the tool says so, and when the system does.
    pub(crate) fn is_new(&self, path: &Path) -> bool {
        let key = canonicalize_preserving_missing(path);
        self.differs(&key, std::fs::read(&key).ok().as_deref())
    }

    /// Reads the saved `paths`, and returns what the log says about each file that looks different
    /// now.
    ///
    /// # Errors
    /// Why the hosts have to be built. They go on showing what they did.
    pub(crate) fn save(&mut self, paths: &[PathBuf]) -> Result<Vec<(PathBuf, String)>, String> {
        let mut read = Vec::with_capacity(paths.len());
        for path in paths {
            if path.extension().and_then(|e| e.to_str()) != Some("rs") {
                return Err(format!("non-Rust file changed: {}", path.display()));
            }
            let key = canonicalize_preserving_missing(path);
            let text = std::fs::read_to_string(&key)
                .map_err(|err| format!("could not read {}: {err}", path.display()))?;
            self.sources.lock().saved(&key, &text);
            read.push((key, text));
        }
        let edits = read
            .iter()
            .map(|(key, text)| self.edits_of(key, text))
            .collect::<Result<Vec<_>, _>>()?;
        let mut changed = Vec::new();
        for ((key, text), edits) in read.into_iter().zip(edits) {
            let h = Some(xxh64(text.as_bytes(), 0));
            self.seen.insert(key.clone(), h);
            self.clean_seen.insert(key.clone(), h);
            let log = log_line(&edits);
            let before = match edits.is_empty() {
                true => self.saved.remove(&key).unwrap_or_default(),
                false => self
                    .saved
                    .insert(key.clone(), edits.clone())
                    .unwrap_or_default(),
            };
            if before != edits {
                changed.push((key, log));
            }
        }
        self.has_failed = false;
        Ok(changed)
    }

    /// Shows `path` with `text`, which is not saved.
    #[cfg(test)]
    pub(crate) fn preview(&mut self, path: PathBuf, text: &str) -> Result<(), String> {
        self.preview_with_edits(path, text, None)
    }

    /// Shows `path` with `text` (using precomputed tracked `LiveEdit`s for structural previews
    /// so duplicate-sibling `Move` preserves exact `ElementId`s).
    pub(crate) fn preview_with_edits(
        &mut self,
        path: PathBuf,
        text: &str,
        precomputed: Option<Result<Vec<nativeview_edit::LiveEdit>, String>>,
    ) -> Result<(), String> {
        let edits = match precomputed {
            Some(res) => {
                if self.unsure.contains(&path) {
                    return Err(format!(
                        "{} was saved while the app was built",
                        path.display()
                    ));
                }
                self.wire_edits(&path, res?)
            }
            None => self.edits_of(&path, text)?,
        };
        self.preview = Some((path, edits));
        Ok(())
    }

    /// Shows what is saved again. `false`: it is what is shown.
    pub(crate) fn end_preview(&mut self) -> bool {
        self.preview.take().is_some()
    }

    fn wire_edits(&self, path: &Path, edits: Vec<nativeview_edit::LiveEdit>) -> Edits {
        let file = self.compiled_name(path);
        edits
            .into_iter()
            .map(|e| Edit {
                file: file.clone(),
                line: e.line,
                column: e.column,
                code: e.code,
            })
            .collect()
    }

    fn edits_of(&self, path: &Path, text: &str) -> Result<Edits, String> {
        if self.unsure.contains(path) {
            return Err(format!(
                "{} was saved while the app was built",
                path.display()
            ));
        }
        let edits = self.sources.lock().live_edits_since_build(path, text)?;
        Ok(self.wire_edits(path, edits))
    }

    /// Everything the hosts show besides their build.
    pub(crate) fn message(&self, generation: u64) -> Result<HotPatchMsg, String> {
        let shown = self.preview.as_ref();
        let saved = self
            .saved
            .iter()
            .filter(|(path, _)| shown.is_none_or(|(preview, _)| preview != *path));
        let edits = saved
            .map(|(_, edits)| edits)
            .chain(shown.map(|(_, edits)| edits));
        let edits: Edits = edits.flatten().cloned().collect();
        let edits = edits.encode_to_vec().map_err(|e| e.to_string())?;
        Ok(HotPatchMsg::SourceEdits { generation, edits })
    }
}

fn hunks_of(patch: &Patch, old_text: &str) -> Vec<PlaceHunk> {
    patch
        .hunks(old_text)
        .into_iter()
        .map(|h| PlaceHunk {
            new_start_line: h.new_start.0,
            new_start_col: h.new_start.1,
            new_end_line: h.new_end.0,
            new_end_col: h.new_end.1,
            old_start_line: h.old_start.0,
            old_start_col: h.old_start.1,
            old_end_line: h.old_end.0,
            old_end_col: h.old_end.1,
        })
        .collect()
}

fn moves_to_abi(moves: Vec<nativeview_edit::PlaceMove>) -> Vec<PlaceMove> {
    moves
        .into_iter()
        .map(|m| PlaceMove {
            new_line: m.new_line,
            new_col_from: m.new_col_from,
            new_col_to: m.new_col_to,
            old_line: m.old_line,
            col_delta: m.col_delta,
        })
        .collect()
}

fn moves_between(old_text: &str, new_text: &str, patch: &Patch) -> Vec<PlaceMove> {
    let old_map = ElementMap::new(old_text);
    let new_map = old_map.update(new_text, patch, &[]);
    let pairs = new_map.matched_span_pairs(&old_map);
    moves_to_abi(compute_place_moves(old_text, new_text, &pairs))
}

fn encode_remap_files(mut files: Vec<FilePlaceRemap>) -> Vec<u8> {
    if files.is_empty() {
        return Vec::new();
    }
    files.sort_by(|a, b| a.file.cmp(&b.file));
    PlaceRemap { files }.encode_to_vec().unwrap_or_default()
}

fn stamp_of(path: &Path) -> Option<(SystemTime, u64)> {
    let file = std::fs::metadata(path).ok()?;
    Some((file.modified().ok()?, file.len()))
}

/// The files that were saved since `snap`. Nobody knows which text of them the compiler read.
fn unsure_paths(snap: &WatchSnapshot) -> HashSet<PathBuf> {
    snap.stamps
        .iter()
        .filter(|(path, stamp)| {
            stamp_of(path) != **stamp
                || std::fs::read(path).ok().map(|bytes| xxh64(&bytes, 0))
                    != snap.seen.get(*path).copied().flatten()
        })
        .map(|(path, _)| path.clone())
        .collect()
}

fn log_line(edits: &[Edit]) -> String {
    let mut lines: Vec<u32> = edits.iter().map(|e| e.line).collect();
    lines.sort_unstable();
    lines.dedup();
    let lines: Vec<String> = lines.iter().map(u32::to_string).collect();
    match lines.as_slice() {
        [] => "as it was built".to_owned(),
        [line] => format!("line {line}"),
        lines => format!("lines {}", lines.join(", ")),
    }
}

#[cfg(test)]
impl Live {
    /// The hosts run a build of what is under `dir` now.
    pub(crate) fn built_from(dir: &Path) -> Self {
        let mut live = Self::default();
        live.adopt_snapshot(Self::snapshot(&[dir.to_path_buf()], &[], &[], &[]));
        live
    }
}
