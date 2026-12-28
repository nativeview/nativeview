//! Generic thread-safe, memory-pressure-aware registry combining compile-time defs, static packs,
//! dynamic owned packs, and lazy `AssetSourceChain` loading.

use std::collections::HashMap;
use std::sync::{Arc, RwLock};

use nativeview_abi::{Key64, MemoryPressureLevel};

use crate::{AssetSourceChain, MemoryTrimOutcome};

use super::{pack_key, split_pack_id};

/// Compile-time single-item definition stored inside [`WordPackRegistry`].
pub trait PackDefItem {
    /// Resolved runtime handle produced by this definition.
    type Resolved;

    /// Canonical `Key64("prefix:name")` key of this definition.
    fn key(&self) -> Key64;

    /// Resolves this definition with zero heap allocations.
    fn resolve(&self) -> Self::Resolved;
}

/// Read-only static or owned word-pack source mounted inside [`WordPackRegistry`].
pub trait PackSourceItem {
    /// Resolved runtime handle produced on lookup.
    type Resolved;

    /// Collection prefix (e.g. `"lucide"`, `"signature"`).
    fn prefix(&self) -> &str;

    /// Looks up `key` inside this pack.
    fn get_key(&self, key: Key64) -> Option<Self::Resolved>;

    /// Optional short-name listing for static packs that support name-table iteration.
    fn list_names_opt(&self) -> Option<Vec<String>> {
        None
    }

    /// Optional typo suggestions for static packs that support name-table search.
    fn suggest_opt(&self, _query: &str, _limit: usize) -> Option<Vec<String>> {
        None
    }
}

/// Dynamically mounted, trimmable owned word-pack source loaded from bytes or `AssetSourceChain`.
pub trait OwnedPackSourceItem: PackSourceItem + Sized {
    /// Validates and constructs an owned pack from `bytes`, returning `None` on invalid input.
    fn from_bytes_arc(bytes: Arc<[u8]>) -> Option<Self>;

    /// Returns the backing byte buffer length for memory-pressure accounting.
    fn byte_len(&self) -> usize;

    /// Returns all short names stored in this owned pack.
    fn list_names_vec(&self) -> Vec<String>;

    /// Returns up to `limit` typo suggestions for `query`.
    fn suggest_vec(&self, query: &str, limit: usize) -> Vec<String>;
}

struct RegistryInner<D, S, O> {
    static_defs: HashMap<Key64, D>,
    static_packs: HashMap<Key64, S>,
    owned_packs: HashMap<Key64, O>,
    asset_dir: Option<String>,
}

impl<D, S, O> Default for RegistryInner<D, S, O> {
    fn default() -> Self {
        Self {
            static_defs: HashMap::new(),
            static_packs: HashMap::new(),
            owned_packs: HashMap::new(),
            asset_dir: None,
        }
    }
}

/// Thread-safe generic pack resolver supporting static defs, static packs, owned packs, lazy
/// `AssetSourceChain` loading, and OS memory-pressure trimming.
pub struct WordPackRegistry<D, S, O> {
    inner: RwLock<RegistryInner<D, S, O>>,
}

impl<D, S, O> Default for WordPackRegistry<D, S, O> {
    fn default() -> Self {
        Self {
            inner: RwLock::new(RegistryInner::default()),
        }
    }
}

impl<D, S, O, R> WordPackRegistry<D, S, O>
where
    D: PackDefItem<Resolved = R>,
    S: PackSourceItem<Resolved = R>,
    O: OwnedPackSourceItem<Resolved = R>,
{
    /// Creates an empty scoped registry with lazy asset loading disabled.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a registry that lazily loads `<prefix>.<ext>` from `asset://<dir>/<prefix>.<ext>`
    /// through [`AssetSourceChain::global`].
    #[must_use]
    pub fn with_asset_dir(dir: impl Into<String>) -> Self {
        Self {
            inner: RwLock::new(RegistryInner {
                asset_dir: Some(dir.into()),
                ..RegistryInner::default()
            }),
        }
    }

    /// Registers a compile-time definition (highest precedence).
    pub fn register_def(&self, def: D) {
        if let Ok(mut g) = self.inner.write() {
            g.static_defs.insert(def.key(), def);
        }
    }

    /// Mounts a zero-allocation static pack under its prefix.
    pub fn mount_static_pack(&self, pack: S) {
        let key = Key64::of(pack.prefix());
        if let Ok(mut g) = self.inner.write() {
            g.static_packs.insert(key, pack);
        }
    }

    /// Mounts a dynamic owned pack under its prefix.
    pub fn mount_pack(&self, pack: O) {
        let key = Key64::of(pack.prefix());
        if let Ok(mut g) = self.inner.write() {
            g.owned_packs.insert(key, pack);
        }
    }

    /// Unmounts a dynamically mounted owned pack for `prefix`, returning `true` if present.
    pub fn unmount_pack(&self, prefix: &str) -> bool {
        let key = Key64::of(prefix);
        self.inner
            .write()
            .ok()
            .is_some_and(|mut g| g.owned_packs.remove(&key).is_some())
    }

    /// Returns all short names stored in the mounted static or owned pack for `prefix`.
    #[must_use]
    pub fn list_pack_names(&self, prefix: &str) -> Vec<String> {
        let key = Key64::of(prefix);
        let Ok(g) = self.inner.read() else {
            return Vec::new();
        };
        if let Some(pack) = g.static_packs.get(&key)
            && let Some(names) = pack.list_names_opt()
        {
            return names;
        }
        g.owned_packs
            .get(&key)
            .map_or_else(Vec::new, OwnedPackSourceItem::list_names_vec)
    }

    /// Returns up to `limit` closest short names to `query` from the mounted pack for `prefix`.
    #[must_use]
    pub fn suggest(&self, prefix: &str, query: &str, limit: usize) -> Vec<String> {
        let key = Key64::of(prefix);
        let Ok(g) = self.inner.read() else {
            return Vec::new();
        };
        if let Some(pack) = g.static_packs.get(&key)
            && let Some(suggestions) = pack.suggest_opt(query, limit)
        {
            return suggestions;
        }
        g.owned_packs
            .get(&key)
            .map_or_else(Vec::new, |p| p.suggest_vec(query, limit))
    }

    /// Resolves `"<prefix>:<name>"` across static defs → static packs → owned packs → lazy
    /// `asset://<dir>/<prefix>.<ext>`.
    #[must_use]
    pub fn resolve(&self, full_id: &str, ext: &str) -> Option<R> {
        let (prefix, _name) = split_pack_id(full_id)?;
        let full_key = pack_key(full_id);
        let prefix_key = Key64::of(prefix);

        let asset_uri = {
            let g = self.inner.read().ok()?;
            if let Some(def) = g.static_defs.get(&full_key) {
                return Some(def.resolve());
            }
            if let Some(pack) = g.static_packs.get(&prefix_key) {
                return pack.get_key(full_key);
            }
            if let Some(pack) = g.owned_packs.get(&prefix_key) {
                return pack.get_key(full_key);
            }
            g.asset_dir
                .as_ref()
                .map(|dir| format!("asset://{dir}/{prefix}.{ext}"))
        }?;

        let payload = AssetSourceChain::global().load(&asset_uri)?.ok()?;
        let pack = O::from_bytes_arc(Arc::from(payload.bytes.as_ref()))?;
        if pack.prefix() != prefix {
            return None;
        }
        let resolved = pack.get_key(full_key);
        self.mount_pack(pack);
        resolved
    }

    /// Trims dynamically mounted owned packs on `Background` / `Critical` memory pressure while
    /// leaving static defs and static packs intact.
    pub fn trim_memory(&self, level: MemoryPressureLevel) -> MemoryTrimOutcome {
        let Ok(mut g) = self.inner.write() else {
            return MemoryTrimOutcome::default();
        };
        match level {
            MemoryPressureLevel::Moderate => MemoryTrimOutcome::default(),
            MemoryPressureLevel::Background | MemoryPressureLevel::Critical => {
                let entries_evicted = g.owned_packs.len();
                let bytes_freed: usize = g
                    .owned_packs
                    .values()
                    .map(OwnedPackSourceItem::byte_len)
                    .sum();
                g.owned_packs.clear();
                MemoryTrimOutcome {
                    bytes_freed,
                    entries_evicted,
                }
            }
        }
    }
}
