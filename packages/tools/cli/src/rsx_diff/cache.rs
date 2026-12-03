//! Cached diff baselines: each watched file keeps its source, compact tokens and lazily built
//! [`RsxIndex`], so a save only lexes the new text.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use nve_abi::xxh64;

use super::DiffOutcome;
use super::lexer::{Lex, Tokens, tokenize};
use super::matcher::classify;
use super::parser::RsxIndex;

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
    #[allow(dead_code)] // Used by rsx_diff_bench and unit tests; `nve` binary uses two-phase `classify_batch`.
    pub fn diff(&mut self, template_id: &str, new_src: &str, generation: u64) -> DiffOutcome {
        let (outcome, new_tokens) = self.classify(template_id, new_src, generation);
        if matches!(outcome, DiffOutcome::NoOp | DiffOutcome::Tier1Patch { .. }) {
            self.apply_classified(new_src.to_owned(), new_tokens);
        }
        outcome
    }
}

/// Pre-build snapshot of watched `.rs` file contents so adopting baselines after a Tier-2 build
/// never swallows edits saved while Cargo was compiling.
pub type RsxSnapshot = HashMap<PathBuf, String>;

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

fn visit_rs_files(dir: &Path, f: &mut impl FnMut(PathBuf)) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if let Some(name) = path.file_name().and_then(|n| n.to_str())
                && (name == "target" || name.starts_with('.'))
            {
                continue;
            }
            visit_rs_files(&path, f);
        } else if path.extension().and_then(|e| e.to_str()) == Some("rs") {
            f(path);
        }
    }
}

/// Baselines of every watched `.rs` file plus per-path hashes of the last attempted build so
/// failed Tier-2 builds don't loop on unchanged broken files.
#[derive(Debug, Default)]
pub struct RsxWatchCache {
    files: HashMap<PathBuf, Baseline>,
    last_attempted_hashes: HashMap<PathBuf, Option<u64>>,
}

impl RsxWatchCache {
    pub fn new() -> Self {
        Self::default()
    }

    /// Reads all `.rs` files under `roots` into an in-memory snapshot BEFORE starting `cargo build`.
    pub fn snapshot_roots(roots: &[PathBuf]) -> RsxSnapshot {
        let mut snap = HashMap::new();
        for root in roots {
            visit_rs_files(root, &mut |path| {
                if let Ok(src) = std::fs::read_to_string(&path) {
                    snap.insert(normalize_cache_key(&path), src);
                }
            });
        }
        snap
    }

    /// Adopts a pre-build snapshot as the new Tier-1 good baseline after a successful Tier-2 build.
    pub fn adopt_snapshot(&mut self, snap: RsxSnapshot) {
        self.files.clear();
        self.last_attempted_hashes.clear();
        for (key, src) in snap {
            let hash = xxh64(src.as_bytes(), 0);
            self.last_attempted_hashes.insert(key.clone(), Some(hash));
            self.files.insert(key, Baseline::new(src));
        }
    }

    /// Records the exact content hashes attempted in a failed Tier-2 build (without clobbering the
    /// last good Tier-1 RSX baselines) so repeated `nve dev wait` calls don't re-run Cargo on the
    /// same unchanged broken file.
    pub fn record_attempted_snapshot(&mut self, snap: &RsxSnapshot, extra_paths: &[PathBuf]) {
        for (key, src) in snap {
            self.last_attempted_hashes
                .insert(key.clone(), Some(xxh64(src.as_bytes(), 0)));
        }
        for p in extra_paths {
            let key = normalize_cache_key(p);
            let h = std::fs::read(&key).ok().map(|b| xxh64(&b, 0));
            self.last_attempted_hashes.insert(key, h);
        }
    }

    /// Recursively loads all `.rs` files under `dir` as Tier-1 diff baselines (lexed lazily).
    #[cfg(test)]
    pub fn seed_dir(&mut self, dir: &Path) {
        visit_rs_files(dir, &mut |path| {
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

    fn disk_differs_from_attempted(&self, key: &Path, disk_bytes: Option<&[u8]>) -> bool {
        let disk_hash = disk_bytes.map(|b| xxh64(b, 0));
        if let Some(attempted) = self.last_attempted_hashes.get(key) {
            return *attempted != disk_hash;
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
        let mut changed = Vec::new();
        let mut check_single = |path: &Path| {
            let key = normalize_cache_key(path);
            let is_rs = key.extension().and_then(|e| e.to_str()) == Some("rs");
            if !key.exists() {
                if (self.files.contains_key(&key) || self.last_attempted_hashes.contains_key(&key))
                    && self.disk_differs_from_attempted(&key, None)
                    && !changed.contains(&key)
                {
                    changed.push(key);
                }
                return;
            }
            if !key.is_file() {
                return;
            }
            if !is_rs && filter.is_empty() {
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
                    visit_rs_files(&dir_key, &mut |f| check_single(&f));
                    for cached_key in self.files.keys() {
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
            visit_rs_files(root, &mut |f| check_single(&f));
        }
        for cached_key in self.files.keys() {
            if !cached_key.exists() {
                check_single(cached_key);
            }
        }
        changed
    }

    /// Atomic two-phase batch classification: classifies every path WITHOUT mutating any baseline
    /// first, and only commits updated baselines when every file resolves as `NoOp` or `Tier1Patch`
    /// (preventing a failing sibling Tier-2 file from poisoning Tier-1 baselines).
    pub fn classify_batch(
        &mut self,
        paths: &[PathBuf],
        generation: u64,
    ) -> Result<Vec<(PathBuf, super::patch::TypedRsxPatch, Vec<nve_engine::HotPatchMsg>)>, String> {
        struct StagedClassification {
            key: PathBuf,
            new_src: String,
            new_tokens: Option<Tokens>,
            patch: Option<(super::patch::TypedRsxPatch, Vec<nve_engine::HotPatchMsg>)>,
        }
        let mut staged: Vec<StagedClassification> = Vec::with_capacity(paths.len());

        for path in paths {
            if path.extension().and_then(|e| e.to_str()) != Some("rs") {
                return Err(format!("non-Rust file changed: {}", path.display()));
            }
            let key = normalize_cache_key(path);
            let new_src = std::fs::read_to_string(&key)
                .map_err(|err| format!("could not read {}: {err}", path.display()))?;
            let Some(baseline) = self.files.get_mut(&key) else {
                return Err(format!("new uncached Rust file: {}", path.display()));
            };
            let rel_file = workspace_relative_path(&key);
            let (outcome, new_tokens) = baseline.classify(&rel_file, &new_src, generation);
            match outcome {
                DiffOutcome::NoOp => staged.push(StagedClassification {
                    key,
                    new_src,
                    new_tokens,
                    patch: None,
                }),
                DiffOutcome::Tier1Patch { patch, messages } => staged.push(StagedClassification {
                    key,
                    new_src,
                    new_tokens,
                    patch: Some((patch, messages)),
                }),
                DiffOutcome::RequireTier2Rebuild { reason } => return Err(reason),
            }
        }

        let mut patches = Vec::new();
        for item in staged {
            let hash = xxh64(item.new_src.as_bytes(), 0);
            if let Some(baseline) = self.files.get_mut(&item.key) {
                baseline.apply_classified(item.new_src, item.new_tokens);
            }
            self.last_attempted_hashes.insert(item.key.clone(), Some(hash));
            if let Some((patch, messages)) = item.patch {
                patches.push((item.key, patch, messages));
            }
        }
        Ok(patches)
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
        let rel_file = workspace_relative_path(&key);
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

/// Normalizes `path` to a workspace-relative POSIX path matching `Span::call_site().file()` in
/// `nve-dioxus-macros` so `hot_patch_template_key(rel_file, ordinal)` hashes identically in
/// `nve dev` (which receives absolute paths from `notify`) and the compiled app.
fn workspace_relative_path(path: &Path) -> String {
    let canon = normalize_cache_key(path);
    let candidate = if let Some(root) = find_workspace_root(&canon)
        && let Ok(stripped) = canon.strip_prefix(&root)
    {
        stripped.to_string_lossy().into_owned()
    } else {
        path.to_string_lossy().into_owned()
    };
    let mut norm = candidate.replace('\\', "/");
    while let Some(rest) = norm.strip_prefix("./") {
        norm = rest.to_owned();
    }
    norm
}

fn find_workspace_root(path: &Path) -> Option<PathBuf> {
    let mut cur = path.parent();
    while let Some(dir) = cur {
        let manifest = dir.join("Cargo.toml");
        if manifest.is_file()
            && let Ok(text) = std::fs::read_to_string(&manifest)
            && text.contains("[workspace]")
        {
            return Some(dir.to_path_buf());
        }
        cur = dir.parent();
    }
    None
}
