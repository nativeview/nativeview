//! Cached diff baselines: each watched file keeps its source, compact tokens and patch index.
//! The index is built from the last Tier-2-built source and then shifted across accepted saves,
//! so template coordinates keep matching the running binary.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use super::DiffOutcome;
use super::lexer::{Lex, Tokens, tokenize};
use super::matcher::{Shifts, classify};
use super::parser::RsxIndex;

/// What an accepted save needs to become the new baseline (from [`Baseline::classify`]).
#[derive(Debug)]
pub struct Advance {
    tokens: Tokens,
    shifts: Shifts,
}

/// The last accepted source of one file with its cached tokens and patch index.
#[derive(Debug)]
pub struct Baseline {
    src: String,
    tokens: Option<Tokens>,
    index: Option<RsxIndex>,
}

impl Baseline {
    /// A baseline for a freshly built `src` (lexed and indexed lazily).
    pub fn new(src: String) -> Self {
        Self {
            src,
            tokens: None,
            index: None,
        }
    }

    /// Classifies `new_src` without advancing. `Some(advance)` for accepted saves
    /// ([`DiffOutcome::NoOp`] / [`DiffOutcome::Tier1Patch`]) whose source differs.
    pub fn classify(
        &mut self,
        template_id: &str,
        new_src: &str,
        generation: u64,
    ) -> (DiffOutcome, Option<Advance>) {
        if self.src == new_src {
            return (DiffOutcome::NoOp, None);
        }
        let old_tokens = match self.tokens.take() {
            Some(tokens) => tokens,
            None => match tokenize(&self.src) {
                Ok(tokens) => tokens,
                Err(e) => {
                    let reason = format!("baseline lex error: {}", e.as_str());
                    return (DiffOutcome::RequireTier2Rebuild { reason }, None);
                }
            },
        };
        let old = Lex::new(&self.src, self.tokens.insert(old_tokens));
        let new_tokens = match tokenize(new_src) {
            Ok(tokens) => tokens,
            Err(e) => {
                let reason = format!("syntax error: {}", e.as_str());
                return (DiffOutcome::RequireTier2Rebuild { reason }, None);
            }
        };
        let new = Lex::new(new_src, &new_tokens);
        // Built eagerly from the baseline so coordinates stay those of the built source.
        let index = self.index.get_or_insert_with(|| RsxIndex::build(old));
        let (outcome, shifts) = if old.len() == new.len() && old.same_range(0, old.len(), new, 0) {
            (DiffOutcome::NoOp, Vec::new())
        } else {
            classify(template_id, old, index, new, generation)
        };
        let accepted = matches!(outcome, DiffOutcome::NoOp | DiffOutcome::Tier1Patch { .. });
        let advance = accepted.then_some(Advance {
            tokens: new_tokens,
            shifts,
        });
        (outcome, advance)
    }

    /// Makes `new_src` (classified into `advance`) the baseline, shifting the cached index.
    pub fn advance(&mut self, new_src: String, advance: Advance) {
        if let Some(index) = &mut self.index {
            index.shift(&advance.shifts);
        }
        self.src = new_src;
        self.tokens = Some(advance.tokens);
    }

    /// [`Self::classify`] then [`Self::advance`] when accepted. A Tier-2 outcome keeps the old
    /// baseline so broken intermediate syntax never poisons it.
    #[cfg(test)]
    pub fn diff(&mut self, template_id: &str, new_src: &str, generation: u64) -> DiffOutcome {
        let (outcome, advance) = self.classify(template_id, new_src, generation);
        if let Some(advance) = advance {
            self.advance(new_src.to_owned(), advance);
        }
        outcome
    }

    #[cfg(test)]
    pub(super) fn has_index(&self) -> bool {
        self.index.is_some()
    }
}

/// Baselines of every watched `.rs` file.
#[derive(Debug, Default)]
pub struct RsxWatchCache {
    files: HashMap<PathBuf, Baseline>,
}

impl RsxWatchCache {
    pub fn new() -> Self {
        Self::default()
    }

    /// Recursively loads all `.rs` files under `dir` as baselines (call after a successful
    /// build: the index coordinates come from these sources).
    pub fn seed_dir(&mut self, dir: &Path) {
        fn walk(dir: &Path, out: &mut HashMap<PathBuf, Baseline>) {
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
                    walk(&path, out);
                } else if path.extension().and_then(|e| e.to_str()) == Some("rs")
                    && let Ok(src) = std::fs::read_to_string(&path)
                {
                    out.insert(normalize_cache_key(&path), Baseline::new(src));
                }
            }
        }
        walk(dir, &mut self.files);
    }

    /// Records or replaces the baseline source text for a single file.
    #[cfg(test)]
    pub fn update_file(&mut self, path: impl AsRef<Path>, source: String) {
        self.files
            .insert(normalize_cache_key(path.as_ref()), Baseline::new(source));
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

    /// Classifies a saved file against its baseline without advancing it (see
    /// [`Baseline::classify`]); commit accepted saves with [`Self::commit_file`] once the whole
    /// batch is known to stay Tier-1.
    pub fn classify_file(
        &mut self,
        path: &Path,
        new_source: &str,
        generation: u64,
    ) -> (DiffOutcome, Option<Advance>) {
        if path.extension().and_then(|e| e.to_str()) != Some("rs") {
            let reason = format!("non-Rust file changed: {}", path.display());
            return (DiffOutcome::RequireTier2Rebuild { reason }, None);
        }
        let Some(baseline) = self.files.get_mut(&normalize_cache_key(path)) else {
            let reason = format!("new uncached Rust file: {}", path.display());
            return (DiffOutcome::RequireTier2Rebuild { reason }, None);
        };
        baseline.classify(&path.to_string_lossy(), new_source, generation)
    }

    /// Advances `path`'s baseline to `new_source` (classified into `advance`).
    pub fn commit_file(&mut self, path: &Path, new_source: String, advance: Advance) {
        if let Some(baseline) = self.files.get_mut(&normalize_cache_key(path)) {
            baseline.advance(new_source, advance);
        }
    }

    /// Classifies and, when accepted, commits one file.
    #[cfg(test)]
    pub fn diff_file(&mut self, path: &Path, new_source: &str, generation: u64) -> DiffOutcome {
        let (outcome, advance) = self.classify_file(path, new_source, generation);
        if let Some(advance) = advance {
            self.commit_file(path, new_source.to_owned(), advance);
        }
        outcome
    }
}

fn normalize_cache_key(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}
