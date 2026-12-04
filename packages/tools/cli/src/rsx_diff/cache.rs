//! Cached diff baselines: each watched file keeps its source, compact tokens and lazily built
//! [`RsxIndex`], so a save only lexes the new text.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use nativeview_abi::xxh64;

use super::DiffOutcome;
use super::lexer::{Lex, Tokens, tokenize};
use super::matcher::classify;
use super::parser::RsxIndex;
pub use super::workspace::workspace_relative_path;
use super::workspace::workspace_relative_path_in;

/// The last accepted source of one file with its cached tokens and patch index.
#[derive(Debug)]
pub struct Baseline {
    src: String,
    tokens: Option<Tokens>,
    index: Option<RsxIndex>,
}

impl Baseline {
    pub fn new(src: String) -> Self {
        Self {
            src,
            tokens: None,
            index: None,
        }
    }

    /// Returns the currently accepted baseline source text.
    #[inline]
    pub fn source(&self) -> &str {
        &self.src
    }

    /// Classifies `new_src` against this baseline without advancing it (caches fill lazily).
    /// Also returns the new source's tokens so an accepted save can adopt them.
    pub fn classify(
        &mut self,
        template_id: &str,
        new_src: &str,
        generation: u64,
    ) -> (DiffOutcome, Option<Tokens>) {
        if self.src == new_src {
            return (DiffOutcome::NoOp, None);
        }
        if self.tokens.is_none() {
            match tokenize(&self.src) {
                Ok(tokens) => self.tokens = Some(tokens),
                Err(e) => {
                    let reason = format!("baseline lex error: {}", e.as_str());
                    return (DiffOutcome::RequireTier2Rebuild { reason }, None);
                }
            }
        }
        let new_tokens = match tokenize(new_src) {
            Ok(tokens) => tokens,
            Err(e) => {
                let reason = format!("syntax error: {}", e.as_str());
                return (DiffOutcome::RequireTier2Rebuild { reason }, None);
            }
        };
        let Some(old_tokens) = self.tokens.as_ref() else {
            return (DiffOutcome::NoOp, None);
        };
        let outcome = classify(
            template_id,
            Lex::new(&self.src, old_tokens),
            &mut self.index,
            Lex::new(new_src, &new_tokens),
            generation,
        );
        (outcome, Some(new_tokens))
    }

    /// Commits a classified `NoOp`/`Tier1Patch` update into this baseline, preserving the parsed
    /// index when the token stream is unchanged.
    fn apply_classified(&mut self, new_src: String, new_tokens: Option<Tokens>) {
        if self.src == new_src {
            return;
        }
        let same_tokens = match (&self.tokens, &new_tokens) {
            (Some(old), Some(new)) => {
                let (old, new) = (Lex::new(&self.src, old), Lex::new(&new_src, new));
                old.len() == new.len() && old.same_range(0, old.len(), new, 0)
            }
            _ => false,
        };
        if !same_tokens {
            self.index = None;
        }
        self.src = new_src;
        self.tokens = new_tokens;
    }

    /// Classifies `new_src` and, on [`DiffOutcome::NoOp`] / [`DiffOutcome::Tier1Patch`], makes it
    /// the new baseline (reusing its tokens). [`DiffOutcome::RequireTier2Rebuild`] keeps the old
    /// baseline so broken intermediate syntax never poisons it.
    #[allow(dead_code)] // Used by rsx_diff_bench and unit tests; `nv` binary uses two-phase `classify_batch`.
    pub fn diff(&mut self, template_id: &str, new_src: &str, generation: u64) -> DiffOutcome {
        let (outcome, new_tokens) = self.classify(template_id, new_src, generation);
        if matches!(outcome, DiffOutcome::NoOp | DiffOutcome::Tier1Patch { .. }) {
            self.apply_classified(new_src.to_owned(), new_tokens);
        }
        outcome
    }
}

/// Pre-build snapshot of watched `.rs` file contents and non-`.rs` web asset content hashes so
/// adopting baselines after a Tier-2 build never swallows mid-build edits and never redundantly
/// rebuilds unchanged non-`.rs` web assets on `ForceScan`.
#[derive(Debug, Default)]
pub struct RsxSnapshot {
    rs_files: HashMap<PathBuf, String>,
    asset_hashes: HashMap<PathBuf, u64>,
}

/// Canonicalizes `path`, falling back to canonicalizing the nearest existing ancestor when
/// `path` was deleted (fixes macOS `/var` vs `/private/var` mismatches on deleted files).
pub fn canonicalize_preserving_missing(path: &Path) -> PathBuf {
    if let Ok(c) = std::fs::canonicalize(path) {
        return c;
    }
    let mut tail = Vec::new();
    let mut cur = path;
    while let Some(name) = cur.file_name() {
        tail.push(name.to_os_string());
        let Some(parent) = cur.parent() else {
            break;
        };
        cur = parent;
        if let Ok(mut base) = std::fs::canonicalize(cur) {
            for part in tail.into_iter().rev() {
                base.push(part);
            }
            return base;
        }
    }
    path.to_path_buf()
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

fn visit_rs_files(dir: &Path, excluded_dirs: &[PathBuf], f: &mut impl FnMut(PathBuf)) {
    if is_excluded_dir(dir, excluded_dirs) {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if let Some(name) = path.file_name().and_then(|n| n.to_str())
                && is_ignored_dir_name(name)
            {
                continue;
            }
            visit_rs_files(&path, excluded_dirs, f);
        } else if path.extension().and_then(|e| e.to_str()) == Some("rs") {
            f(path);
        }
    }
}

fn visit_asset_files(path: &Path, excluded_dirs: &[PathBuf], f: &mut impl FnMut(PathBuf)) {
    if path.is_file() {
        if path.extension().and_then(|e| e.to_str()) != Some("rs")
            && !is_ignored_file_name(path)
            && !is_excluded_dir(path, excluded_dirs)
        {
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
            visit_asset_files(&child, excluded_dirs, f);
        } else if child.extension().and_then(|e| e.to_str()) != Some("rs")
            && !is_ignored_file_name(&child)
        {
            f(child);
        }
    }
}

/// Classified Tier-1 hot-patch output for one watched `.rs` file.
#[derive(Debug, Clone, PartialEq)]
pub struct ClassifiedFilePatch {
    pub path: PathBuf,
    pub logs: Vec<String>,
    pub messages: Vec<nativeview_engine::HotPatchMsg>,
}

/// Outcome of an optional pluggable `.rs` file classifier invoked before `rsx_diff` inside
/// [`RsxWatchCache::classify_batch_with`].
pub enum CustomFileDiff {
    /// Delegate this file to the built-in `rsx_diff` classifier.
    UseRsx,
    /// Delegate a hybrid `view!` + `rsx!` file to `rsx_diff`, preserving this more specific
    /// `view_diff` Tier-2 reason if `rsx_diff` also falls back to a Tier-2 rebuild.
    UseRsxOrTier2(String),
    /// Comment/whitespace-only or semantically identical save.
    NoOp,
    /// Tier-1 hot-patch messages plus formatted log lines for watch output.
    Tier1 {
        logs: Vec<String>,
        messages: Vec<nativeview_engine::HotPatchMsg>,
    },
    /// Structural/logic edit requiring a Tier-2 rebuild.
    Tier2(String),
}

/// Baselines of every watched `.rs` file, content hashes of watched non-`.rs` web assets, and
/// per-path hashes of the last attempted build so failed Tier-2 builds and repeated `ForceScan`
/// calls don't loop on unchanged files.
#[derive(Debug, Default)]
pub struct RsxWatchCache {
    workspace_root: Option<PathBuf>,
    files: HashMap<PathBuf, Baseline>,
    asset_hashes: HashMap<PathBuf, u64>,
    last_attempted_hashes: HashMap<PathBuf, Option<u64>>,
}

impl RsxWatchCache {
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a watch cache bound to an explicit Cargo `workspace_root` (from `AppContext`) so
    /// workspace-relative `AnchorKey` paths match `view-macros` without manifest heuristics.
    pub fn with_workspace_root(root: impl Into<PathBuf>) -> Self {
        Self {
            workspace_root: Some(normalize_cache_key(&root.into())),
            ..Self::default()
        }
    }

    /// Reads all `.rs` files under `roots` into an in-memory snapshot BEFORE starting `cargo build`.
    pub fn snapshot_roots(roots: &[PathBuf]) -> RsxSnapshot {
        Self::snapshot_roots_with_assets(roots, &[], &[])
    }

    /// Reads all `.rs` files under `roots` and hashes all non-`.rs` asset files under
    /// `asset_paths` (skipping ignored dirs and `excluded_dirs`) BEFORE starting a build.
    pub fn snapshot_roots_with_assets(
        roots: &[PathBuf],
        asset_paths: &[PathBuf],
        excluded_dirs: &[PathBuf],
    ) -> RsxSnapshot {
        let mut snap = RsxSnapshot::default();
        for root in roots {
            visit_rs_files(root, excluded_dirs, &mut |path| {
                if let Ok(src) = std::fs::read_to_string(&path) {
                    snap.rs_files.insert(normalize_cache_key(&path), src);
                }
            });
        }
        for asset in asset_paths {
            visit_asset_files(asset, excluded_dirs, &mut |path| {
                if let Ok(bytes) = std::fs::read(&path) {
                    snap.asset_hashes
                        .insert(normalize_cache_key(&path), xxh64(&bytes, 0));
                }
            });
        }
        snap
    }

    /// Adopts a pre-build snapshot as the new Tier-1 good baseline after a successful Tier-2 build.
    pub fn adopt_snapshot(&mut self, snap: RsxSnapshot) {
        self.files.clear();
        self.asset_hashes.clear();
        self.last_attempted_hashes.clear();
        for (key, src) in snap.rs_files {
            let hash = xxh64(src.as_bytes(), 0);
            self.last_attempted_hashes.insert(key.clone(), Some(hash));
            self.files.insert(key, Baseline::new(src));
        }
        for (key, hash) in snap.asset_hashes {
            self.last_attempted_hashes.insert(key.clone(), Some(hash));
            self.asset_hashes.insert(key, hash);
        }
    }

    /// Records the exact content hashes attempted in a failed Tier-2 build (without clobbering the
    /// last good Tier-1 RSX baselines) so repeated `nv dev wait` calls don't re-run Cargo on the
    /// same unchanged broken file.
    pub fn record_attempted_snapshot(&mut self, snap: &RsxSnapshot, extra_paths: &[PathBuf]) {
        for (key, src) in &snap.rs_files {
            self.last_attempted_hashes
                .insert(key.clone(), Some(xxh64(src.as_bytes(), 0)));
        }
        for (key, &hash) in &snap.asset_hashes {
            self.last_attempted_hashes.insert(key.clone(), Some(hash));
        }
        for p in extra_paths {
            let key = normalize_cache_key(p);
            let h = std::fs::read(&key).ok().map(|b| xxh64(&b, 0));
            self.last_attempted_hashes.insert(key, h);
        }
    }

    /// Recursively loads all `.rs` files under `dir` as Tier-1 diff baselines (lexed lazily).
    pub fn seed_dir(&mut self, dir: &Path) {
        visit_rs_files(dir, &[], &mut |path| {
            if let Ok(src) = std::fs::read_to_string(&path) {
                let key = normalize_cache_key(&path);
                let hash = xxh64(src.as_bytes(), 0);
                self.last_attempted_hashes.insert(key.clone(), Some(hash));
                self.files.insert(key, Baseline::new(src));
            }
        });
    }

    /// Records or replaces the baseline source text for a single file.
    #[cfg(test)]
    pub fn update_file(&mut self, path: impl AsRef<Path>, source: String) {
        let key = normalize_cache_key(path.as_ref());
        let hash = xxh64(source.as_bytes(), 0);
        self.last_attempted_hashes.insert(key.clone(), Some(hash));
        self.files.insert(key, Baseline::new(source));
    }

    /// Returns the cached baseline source for `path`, if present.
    #[cfg(test)]
    pub fn cached_source(&self, path: &Path) -> Option<&str> {
        self.files
            .get(&normalize_cache_key(path))
            .map(|b| b.src.as_str())
    }

    /// Number of `.rs` files currently cached.
    pub fn len(&self) -> usize {
        self.files.len()
    }

    /// Returns `true` when no `.rs` files are cached.
    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    fn disk_differs_from_attempted(&self, key: &Path, disk_bytes: Option<&[u8]>) -> bool {
        let disk_hash = disk_bytes.map(|b| xxh64(b, 0));
        if let Some(attempted) = self.last_attempted_hashes.get(key) {
            return *attempted != disk_hash;
        }
        if let Some(&asset_hash) = self.asset_hashes.get(key) {
            return Some(asset_hash) != disk_hash;
        }
        match (self.files.get(key), disk_bytes) {
            (Some(b), Some(bytes)) => b.src.as_bytes() != bytes,
            (Some(_), None) => true,
            (None, Some(_)) => true,
            (None, None) => false,
        }
    }

    /// Scans `roots` (or `filter` paths/directories when non-empty) on disk and returns every
    /// watched file whose content changed (or was deleted) since the last attempted cycle.
    pub fn disk_changed_paths(&self, roots: &[PathBuf], filter: &[PathBuf]) -> Vec<PathBuf> {
        self.disk_changed_paths_with_assets(roots, &[], &[], filter)
    }

    /// Scans `.rs` files under `roots` and non-`.rs` web assets under `asset_paths` (or `filter`
    /// paths/directories when non-empty) on disk and returns every changed/deleted file.
    pub fn disk_changed_paths_with_assets(
        &self,
        roots: &[PathBuf],
        asset_paths: &[PathBuf],
        excluded_dirs: &[PathBuf],
        filter: &[PathBuf],
    ) -> Vec<PathBuf> {
        let mut changed = Vec::new();
        let mut check_single = |path: &Path| {
            let key = normalize_cache_key(path);
            if !key.exists() {
                if (self.files.contains_key(&key)
                    || self.asset_hashes.contains_key(&key)
                    || self.last_attempted_hashes.contains_key(&key))
                    && self.disk_differs_from_attempted(&key, None)
                    && !changed.contains(&key)
                {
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
            if self.disk_differs_from_attempted(&key, Some(&bytes)) && !changed.contains(&key) {
                changed.push(key);
            }
        };

        if !filter.is_empty() {
            for p in filter {
                if p.is_dir() {
                    let dir_key = normalize_cache_key(p);
                    visit_rs_files(&dir_key, excluded_dirs, &mut |f| check_single(&f));
                    visit_asset_files(&dir_key, excluded_dirs, &mut |f| check_single(&f));
                    for cached_key in self.files.keys().chain(self.asset_hashes.keys()) {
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
        for cached_key in self.files.keys().chain(self.asset_hashes.keys()) {
            if !cached_key.exists() {
                check_single(cached_key);
            }
        }
        changed
    }

    /// Atomic two-phase batch classification using an optional pluggable classifier (e.g.
    /// `view_diff`) with `rsx_diff` fallback: classifies every path WITHOUT mutating any baseline
    /// first, and only commits updated baselines when every file resolves as `NoOp` or `Tier1`.
    pub fn classify_batch_with<F>(
        &mut self,
        paths: &[PathBuf],
        generation: u64,
        mut custom: F,
    ) -> Result<Vec<ClassifiedFilePatch>, String>
    where
        F: FnMut(&str, &str, &str, u64) -> CustomFileDiff,
    {
        struct StagedClassification {
            key: PathBuf,
            new_src: String,
            new_tokens: Option<Tokens>,
            patch: Option<(Vec<String>, Vec<nativeview_engine::HotPatchMsg>)>,
        }
        let mut staged: Vec<StagedClassification> = Vec::with_capacity(paths.len());
        let mut seen_keys: HashSet<PathBuf> = HashSet::with_capacity(paths.len());

        for path in paths {
            if path.extension().and_then(|e| e.to_str()) != Some("rs") {
                return Err(format!("non-Rust file changed: {}", path.display()));
            }
            let key = normalize_cache_key(path);
            if !seen_keys.insert(key.clone()) {
                continue;
            }
            let new_src = std::fs::read_to_string(&key)
                .map_err(|err| format!("could not read {}: {err}", path.display()))?;
            let Some(baseline) = self.files.get_mut(&key) else {
                return Err(format!("new uncached Rust file: {}", path.display()));
            };
            let rel_file = workspace_relative_path_in(&key, self.workspace_root.as_deref());
            let fallback_reason = match custom(&rel_file, baseline.source(), &new_src, generation) {
                CustomFileDiff::NoOp => {
                    staged.push(StagedClassification {
                        key,
                        new_src,
                        new_tokens: None,
                        patch: None,
                    });
                    continue;
                }
                CustomFileDiff::Tier1 { logs, messages } => {
                    staged.push(StagedClassification {
                        key,
                        new_src,
                        new_tokens: None,
                        patch: Some((logs, messages)),
                    });
                    continue;
                }
                CustomFileDiff::Tier2(reason) => return Err(reason),
                CustomFileDiff::UseRsx => None,
                CustomFileDiff::UseRsxOrTier2(reason) => Some(reason),
            };

            let (outcome, new_tokens) = baseline.classify(&rel_file, &new_src, generation);
            match outcome {
                DiffOutcome::NoOp => staged.push(StagedClassification {
                    key,
                    new_src,
                    new_tokens,
                    patch: None,
                }),
                DiffOutcome::Tier1Patch { patch, messages } => {
                    let mut logs = Vec::with_capacity(
                        patch.attr_changes.len() + patch.text_changes.len(),
                    );
                    for c in &patch.attr_changes {
                        logs.push(c.to_string());
                    }
                    for c in &patch.text_changes {
                        logs.push(c.to_string());
                    }
                    staged.push(StagedClassification {
                        key,
                        new_src,
                        new_tokens,
                        patch: Some((logs, messages)),
                    });
                }
                DiffOutcome::RequireTier2Rebuild { reason } => {
                    if let Some(view_reason) = fallback_reason {
                        let view_is_generic_outside = view_reason
                            .starts_with("Rust code outside patchable view!");
                        let rsx_is_generic_outside = reason.contains("outside rsx");
                        if !view_is_generic_outside || rsx_is_generic_outside {
                            return Err(view_reason);
                        }
                    }
                    return Err(reason);
                }
            }
        }

        let mut patches = Vec::new();
        for item in staged {
            let hash = xxh64(item.new_src.as_bytes(), 0);
            if let Some(baseline) = self.files.get_mut(&item.key) {
                baseline.apply_classified(item.new_src, item.new_tokens);
            }
            self.last_attempted_hashes.insert(item.key.clone(), Some(hash));
            if let Some((logs, messages)) = item.patch {
                patches.push(ClassifiedFilePatch {
                    path: item.key,
                    logs,
                    messages,
                });
            }
        }
        Ok(patches)
    }

    /// Atomic two-phase RSX-only batch classification (kept for compatibility with `rsx_diff`
    /// callers).
    #[allow(dead_code)]
    pub fn classify_batch(
        &mut self,
        paths: &[PathBuf],
        generation: u64,
    ) -> Result<Vec<ClassifiedFilePatch>, String> {
        self.classify_batch_with(paths, generation, |_, _, _, _| CustomFileDiff::UseRsx)
    }

    /// Diffs a single saved file against its cached baseline (used by unit tests).
    #[cfg(test)]
    pub fn diff_file(&mut self, path: &Path, new_source: &str, generation: u64) -> DiffOutcome {
        if path.extension().and_then(|e| e.to_str()) != Some("rs") {
            return DiffOutcome::RequireTier2Rebuild {
                reason: format!("non-Rust file changed: {}", path.display()),
            };
        }
        let key = normalize_cache_key(path);
        let Some(baseline) = self.files.get_mut(&key) else {
            return DiffOutcome::RequireTier2Rebuild {
                reason: format!("new uncached Rust file: {}", path.display()),
            };
        };
        let rel_file = workspace_relative_path_in(&key, self.workspace_root.as_deref());
        let out = baseline.diff(&rel_file, new_source, generation);
        if matches!(out, DiffOutcome::NoOp | DiffOutcome::Tier1Patch { .. }) {
            self.last_attempted_hashes
                .insert(key, Some(xxh64(new_source.as_bytes(), 0)));
        }
        out
    }
}

fn normalize_cache_key(path: &Path) -> PathBuf {
    canonicalize_preserving_missing(path)
}
