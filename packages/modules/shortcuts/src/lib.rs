#![cfg_attr(doctest, doc = include_str!("../README.md"))]
//! Standalone declarative keyboard shortcuts capability module (`nv.shortcuts`).
//!
//! Owns the sparse 1-word [`Shortcuts`] table, the flat-buffer [`ShortcutBindings`] resource
//! (`nv.res.shortcut_bindings`), the zero-allocation priority-scoped [`ShortcutRegistry`], and
//! the [`ActiveShortcuts`] store-synced `preventDefault()` cache.

pub mod bindings;
pub mod keys;
pub mod registry;
#[cfg(feature = "runtime")]
pub mod runtime_interceptor;

pub use bindings::{
    ShortcutBindings, ShortcutBindingsIter, ShortcutBindingsView, MAX_SHORTCUT_BINDINGS,
};
pub use keys::{
    KeyMatchKind, ModFlags, NamedShortcutKey, PhysicalKeyCode, PlatformKeyStyle, ResolvedMods,
};
pub use registry::{
    KeyTrigger, PackedShortcutRule, ShortcutId, ShortcutInput, ShortcutInputPolicy,
    ShortcutRegistry, ShortcutScopeId, ShortcutSpec,
};
#[cfg(feature = "runtime")]
pub use runtime_interceptor::{install_shortcuts_runtime, ShortcutsRuntimeInterceptor};

use nativeview_store::{ChangeSet, NodeStore, NvTable, Res, TableStorage};

/// Sparse 1-word declarative keyboard shortcut binding table (`nv.shortcuts`).
///
/// Attached strictly on the root `ShortcutProvider` node (0 bytes on all other nodes).
#[derive(NvTable)]
#[nv_table(name = "nv.shortcuts", storage = "sparse", flags = "publish")]
pub struct Shortcuts {
    #[effect(events)]
    pub bindings: Res<ShortcutBindings>,
}

const _: () = {
    assert!(Shortcuts::DESC.defaults.len() == 1);
};

/// Registers `nv.shortcuts` in the process-global table registry so wire replicas can decode
/// [`Shortcuts`] explicitly without calling `install_shortcuts_web`.
pub fn register_shortcuts_tables() {
    let _ = Shortcuts::slot();
}

/// Flat cache of active [`PackedShortcutRule`]s synced incrementally from committed [`Shortcuts`]
/// rows for zero-allocation synchronous `preventDefault()` queries.
#[derive(Debug, Default, Clone)]
pub struct ActiveShortcuts {
    rules: Vec<PackedShortcutRule>,
}

impl ActiveShortcuts {
    #[inline]
    pub fn new() -> Self {
        Self::default()
    }

    #[inline]
    pub fn rules(&self) -> &[PackedShortcutRule] {
        &self.rules
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.rules.is_empty()
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.rules.len()
    }

    #[inline]
    pub fn clear(&mut self) {
        self.rules.clear();
    }

    /// Replaces the cached rules with `rules`.
    #[inline]
    pub fn set_rules(&mut self, rules: impl IntoIterator<Item = PackedShortcutRule>) {
        self.rules.clear();
        self.rules.extend(rules);
    }

    /// Incrementally refreshes active rules from `store` when `changes` touched [`Shortcuts`],
    /// removed nodes, defined/released resources, or reparented children while [`Shortcuts`] rows
    /// exist.
    pub fn sync(&mut self, store: &NodeStore, changes: &ChangeSet) {
        let should_refresh = changes.table(Shortcuts::slot()).is_some()
            || !changes.removed.is_empty()
            || !changes.resources_defined.is_empty()
            || !changes.resources_released.is_empty()
            || (!changes.children.is_empty()
                && store
                    .table_storage(Shortcuts::slot())
                    .is_some_and(|s| s.row_count > 0));
        if !should_refresh {
            return;
        }
        self.refresh_from_store(store);
    }

    /// Rebuilds the cached rules directly from all connected [`Shortcuts`] rows in `store`.
    pub fn refresh_from_store(&mut self, store: &NodeStore) {
        self.rules.clear();
        let Some(TableStorage {
            owners, row_count, ..
        }) = store.table_storage(Shortcuts::slot())
        else {
            return;
        };
        for &nid in owners.iter().take(row_count) {
            if nid.is_null() || !store.is_connected(nid) {
                continue;
            }
            if let Some(row) = store.try_row::<Shortcuts>(nid)
                && let Some(view) = store.resource::<ShortcutBindings>(row.bindings())
            {
                self.rules.extend(view.iter());
            }
        }
    }

    /// Returns `true` if the highest-priority rule in `rules` matching `input` requests
    /// `preventDefault()` (matching [`ShortcutRegistry::resolve`] priority shadowing).
    #[inline]
    pub fn slice_matches_prevent_default(
        rules: &[PackedShortcutRule],
        input: &ShortcutInput<'_>,
        platform: PlatformKeyStyle,
    ) -> bool {
        if rules.is_empty() || input.is_ime_composition() {
            return false;
        }
        rules
            .iter()
            .find(|rule| rule.matches_non_ime(input, platform))
            .is_some_and(|rule| rule.prevent_default())
    }

    /// Returns `true` if the highest-priority active shortcut rule matching `input` requests
    /// `preventDefault()` (matching [`ShortcutRegistry::resolve`] priority shadowing).
    #[inline]
    pub fn matches_prevent_default(
        &self,
        input: &ShortcutInput<'_>,
        platform: PlatformKeyStyle,
    ) -> bool {
        Self::slice_matches_prevent_default(&self.rules, input, platform)
    }
}
