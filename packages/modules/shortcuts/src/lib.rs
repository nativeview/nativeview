//! Declarative, priority-scoped keyboard shortcuts for
//! [Native View Engine](https://docs.rs/nativeview).
//!
//! `nativeview-shortcuts` provides a priority-scoped [`ShortcutRegistry`], cross-platform primary
//! modifier mapping (`⌘` on Apple platforms, `Ctrl` on Windows/Linux/Android), layout-independent
//! physical keys, text-input and IME composition guards, and [`ActiveShortcuts`] for synchronous
//! `preventDefault()` checks across native and web hosts.
//!
//! ![nativeview-shortcuts Scoped Keyboard Chords](https://nativeview.org/assets/docs/module-shortcuts.svg)
//!
//! ## Quick Start
//!
//! Register scoped shortcuts, format platform-appropriate hints (`⌘K` vs `Ctrl+K`), and resolve
//! key events:
//!
//! ```rust
//! use nativeview_shortcuts::{
//!     ModFlags, PhysicalKeyCode, PlatformKeyStyle, ShortcutInput, ShortcutRegistry, ShortcutSpec,
//! };
//!
//! let mut reg = ShortcutRegistry::new();
//! let global = reg.push_scope(0, true, false);
//! let cmd_k = ShortcutSpec::physical(ModFlags::PRIMARY, PhysicalKeyCode::KeyK)
//!     .allow_in_text_input();
//! let id = reg.register(global, cmd_k);
//!
//! let mut hint = String::new();
//! cmd_k.format_into(PlatformKeyStyle::Apple, &mut hint);
//! assert_eq!(hint, "⌘K");
//!
//! let input = ShortcutInput {
//!     key: "k",
//!     code: "KeyK",
//!     meta: true,
//!     in_text_input: true,
//!     ..ShortcutInput::default()
//! };
//! assert_eq!(reg.resolve(&input, PlatformKeyStyle::Apple), Some(id));
//! ```
//!
//! ## Feature Flags
//!
//! | Feature | Enables |
//! | :--- | :--- |
//! | `runtime` | `runtime_interceptor::ShortcutsRuntimeInterceptor` and `install_shortcuts_runtime` for `SurfaceRuntime`. |
//!
//! ## Key Types & Modules
//!
//! - [`ShortcutRegistry`], [`ShortcutSpec`], [`KeyTrigger`], and [`ShortcutInput`] — priority-scoped
//!   shortcut registry with modal barriers, text-input filtering, and IME suppression.
//! - [`keys`] ([`ModFlags`], [`PhysicalKeyCode`], [`NamedShortcutKey`], [`PlatformKeyStyle`]) —
//!   portable W3C key and modifier vocabulary.
//! - [`Shortcuts`] (`nv.shortcuts`), [`ShortcutBindings`], and [`ActiveShortcuts`] — store table,
//!   resource, and incremental cache for synchronous host `preventDefault()` checks.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

#[macro_use]
pub mod spec;

pub mod bindings;
#[cfg(all(feature = "cdylib", nv_runtime_module))]
mod cdylib_exports;
#[cfg(feature = "devtools")]
#[cfg_attr(docsrs, doc(cfg(feature = "devtools")))]
pub mod devtools;
pub mod direct;
pub mod held;
pub mod keys;
pub mod registry;
#[cfg(feature = "runtime")]
pub mod runtime_interceptor;
pub mod runtime_service;

pub use bindings::{
    ShortcutBindings, ShortcutBindingsIter, ShortcutBindingsView, MAX_SHORTCUT_BINDINGS,
};
#[cfg(feature = "devtools")]
pub use devtools::{
    inspect_shortcuts_store, shortcuts_devtools_plugin, ShortcutBindingInfo,
    ShortcutRegistryAccess, ShortcutScopeInfo, ShortcutStoreNodeInfo, SimulatedKeyResult,
};
pub use held::HeldModifiersState;
pub use keys::{
    KeyMatchKind, ModFlags, NamedShortcutKey, PhysicalKeyCode, PlatformKeyStyle, ResolvedMods,
};
pub use registry::{
    detect_shortcut_conflicts, ActiveShortcutInfo, KeyTrigger, PackedChord, PackedShortcutRule,
    ShortcutConflict, ShortcutControlPolicy, ShortcutId, ShortcutInput, ShortcutInputPolicy,
    ShortcutRegistration, ShortcutRegistry, ShortcutResolution, ShortcutScopeId, ShortcutSequence,
    ShortcutSpec, DEFAULT_CHORD_TIMEOUT_MS, MAX_CHORD_STEPS,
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
    /// Flat resource handle listing currently active [`PackedShortcutRule`]s in dispatch order.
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
    /// Optional per-rule expiration timestamp in ms (`0` = no expiry); empty when no pending chords.
    deadlines: Vec<u64>,
}

impl ActiveShortcuts {
    /// Creates an empty [`ActiveShortcuts`] cache.
    #[inline]
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns the cached active rules in priority dispatch order.
    #[inline]
    pub fn rules(&self) -> &[PackedShortcutRule] {
        &self.rules
    }

    /// Returns `true` when no active shortcut rules are cached.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.rules.is_empty()
    }

    /// Returns the number of cached active shortcut rules.
    #[inline]
    pub fn len(&self) -> usize {
        self.rules.len()
    }

    /// Clears all cached rules while retaining allocated capacity.
    #[inline]
    pub fn clear(&mut self) {
        self.rules.clear();
        self.deadlines.clear();
    }

    /// Replaces the cached rules with `rules`.
    #[inline]
    pub fn set_rules(&mut self, rules: impl IntoIterator<Item = PackedShortcutRule>) {
        self.rules.clear();
        self.deadlines.clear();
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
        self.deadlines.clear();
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
                let pending = view.pending_chord_count();
                if pending > 0 {
                    if self.deadlines.len() < self.rules.len() {
                        self.deadlines.resize(self.rules.len(), 0);
                    }
                    for (idx, rule) in view.iter().enumerate() {
                        self.rules.push(rule);
                        self.deadlines.push(view.pending_deadline_at(idx));
                    }
                } else {
                    self.rules.extend(view.iter());
                    if !self.deadlines.is_empty() {
                        self.deadlines.resize(self.rules.len(), 0);
                    }
                }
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

    /// Like [`Self::slice_matches_prevent_default`], skipping any rule whose parallel deadline
    /// (`> 0`) has already expired relative to `now_ms`.
    #[inline]
    pub fn slice_matches_prevent_default_at(
        rules: &[PackedShortcutRule],
        deadlines: &[u64],
        input: &ShortcutInput<'_>,
        platform: PlatformKeyStyle,
        now_ms: u64,
    ) -> bool {
        if rules.is_empty() || input.is_ime_composition() {
            return false;
        }
        if deadlines.is_empty() || now_ms == 0 {
            return Self::slice_matches_prevent_default(rules, input, platform);
        }
        for (idx, rule) in rules.iter().enumerate() {
            let exp = deadlines.get(idx).copied().unwrap_or(0);
            if exp > 0 && now_ms > exp {
                continue;
            }
            if rule.matches_non_ime(input, platform) {
                return rule.prevent_default();
            }
        }
        false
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

    /// Like [`Self::matches_prevent_default`], ignoring any pending chord continuations whose
    /// deadline has already passed at `now_ms`.
    #[inline]
    pub fn matches_prevent_default_at(
        &self,
        input: &ShortcutInput<'_>,
        platform: PlatformKeyStyle,
        now_ms: u64,
    ) -> bool {
        Self::slice_matches_prevent_default_at(
            &self.rules,
            &self.deadlines,
            input,
            platform,
            now_ms,
        )
    }
}

#[cfg(doctest)]
mod mdx_doctests {
    #[doc = include_str!("../docs/index.mdx")]
    mod index {}

    #[doc = include_str!("../docs/getting-started.mdx")]
    mod getting_started {}

    #[doc = include_str!("../docs/testing-and-platforms.mdx")]
    mod testing_and_platforms {}
}
