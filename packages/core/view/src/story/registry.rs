//! Portable, zero-`unsafe`, zero-linker story registry mirroring `dev_registry`.
//!
//! Works identically across native desktop/mobile and `wasm32` without linker sections or
//! `.rlib` dead-stripping. Stories register lazily on first call in dev/test builds or
//! explicitly via [`register_story`] / [`StoryRegistry::register`].

use std::sync::{LazyLock, PoisonError, RwLock};

use rustc_hash::FxHashMap;

use super::{StoryId, StorySpec};

/// In-memory collection of [`StorySpec`] descriptors indexed by [`StoryId`].
///
/// Can be instantiated locally for isolated tests or accessed process-wide via
/// [`register_story`], [`lookup_story`], [`lookup_story_by_id`], [`list_stories`], and
/// [`stories_in_group`].
#[derive(Default, Debug)]
pub struct StoryRegistry {
    by_id: FxHashMap<StoryId, StorySpec>,
}

impl StoryRegistry {
    /// Creates an empty [`StoryRegistry`].
    #[inline]
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers `spec`, replacing any prior entry with the same [`StoryId`] or identical
    /// `(module_path, fn_name, file, line, column)`.
    pub fn register(&mut self, spec: StorySpec) {
        self.by_id.retain(|_, existing| {
            !(existing.module_path == spec.module_path
                && existing.fn_name == spec.fn_name
                && existing.file == spec.file
                && existing.line == spec.line
                && existing.column == spec.column)
        });
        self.by_id.insert(spec.id, spec);
    }

    /// Registers a slice of [`StorySpec`] entries in order.
    pub fn register_all(&mut self, specs: &[StorySpec]) {
        for &spec in specs {
            self.register(spec);
        }
    }

    /// Looks up a story by its deterministic [`StoryId`].
    #[inline]
    pub fn get(&self, id: StoryId) -> Option<StorySpec> {
        self.by_id.get(&id).copied()
    }

    /// Looks up a story by display `name`, `fn_name`, or `"group/name"` path.
    ///
    /// When multiple stories match, prefers deterministic `(group, name, module_path, fn_name)`
    /// ordering.
    pub fn find_by_name(&self, query: &str) -> Option<StorySpec> {
        let mut matches: Vec<StorySpec> = self
            .by_id
            .values()
            .copied()
            .filter(|s| {
                s.name == query
                    || s.fn_name == query
                    || (!s.group.is_empty()
                        && query
                            .strip_prefix(s.group)
                            .and_then(|rest| rest.strip_prefix('/'))
                            .is_some_and(|rest| rest == s.name || rest == s.fn_name))
            })
            .collect();
        matches.sort_by_key(|s| (s.group, s.name, s.module_path, s.fn_name));
        matches.first().copied()
    }

    /// Returns all stories in `group`, sorted deterministically by `(name, module_path, fn_name)`.
    pub fn in_group(&self, group: &str) -> Vec<StorySpec> {
        let mut out: Vec<StorySpec> = self
            .by_id
            .values()
            .copied()
            .filter(|s| s.group == group)
            .collect();
        out.sort_by_key(|s| (s.name, s.module_path, s.fn_name));
        out
    }

    /// Returns all registered stories sorted deterministically by
    /// `(group, name, module_path, fn_name)`.
    pub fn list(&self) -> Vec<StorySpec> {
        let mut out: Vec<StorySpec> = self.by_id.values().copied().collect();
        out.sort_by_key(|s| (s.group, s.name, s.module_path, s.fn_name));
        out
    }

    /// Number of registered stories.
    #[inline]
    pub fn len(&self) -> usize {
        self.by_id.len()
    }

    /// Returns `true` when no stories are registered.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.by_id.is_empty()
    }

    /// Removes all entries from this registry.
    #[inline]
    pub fn clear(&mut self) {
        self.by_id.clear();
    }
}

static GLOBAL_STORIES: LazyLock<RwLock<StoryRegistry>> =
    LazyLock::new(|| RwLock::new(StoryRegistry::new()));

/// Registers `spec` in the process-wide zero-linker story registry.
pub fn register_story(spec: StorySpec) {
    let mut guard = GLOBAL_STORIES
        .write()
        .unwrap_or_else(PoisonError::into_inner);
    guard.register(spec);
}

/// Looks up a story in the global registry by display `name`, `fn_name`, or `"group/name"`.
pub fn lookup_story(name: &str) -> Option<StorySpec> {
    let guard = GLOBAL_STORIES
        .read()
        .unwrap_or_else(PoisonError::into_inner);
    guard.find_by_name(name)
}

/// Looks up a story in the global registry by [`StoryId`].
pub fn lookup_story_by_id(id: StoryId) -> Option<StorySpec> {
    let guard = GLOBAL_STORIES
        .read()
        .unwrap_or_else(PoisonError::into_inner);
    guard.get(id)
}

/// Returns all stories in the global registry, sorted deterministically.
pub fn list_stories() -> Vec<StorySpec> {
    let guard = GLOBAL_STORIES
        .read()
        .unwrap_or_else(PoisonError::into_inner);
    guard.list()
}

/// Returns all stories belonging to `group` from the global registry, sorted deterministically.
pub fn stories_in_group(group: &str) -> Vec<StorySpec> {
    let guard = GLOBAL_STORIES
        .read()
        .unwrap_or_else(PoisonError::into_inner);
    guard.in_group(group)
}
