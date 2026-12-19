//! Runtime [`IconRegistry`] combining zero-alloc static [`IconDef`]s, zero-alloc
//! [`StaticIconPack`]s, runtime [`OwnedIconPack`]s, and lazy `AssetSourceChain` pack loading.

use std::collections::HashMap;
use std::sync::{Arc, OnceLock, RwLock};

use nativeview_abi::MemoryPressureLevel;
use nativeview_hash::Key64;
use nativeview_resources::{
    AssetSourceChain, MemoryPressureHub, MemoryTrimOutcome, MemoryTrimParticipant,
};

use crate::def::{IconDef, ResolvedIcon};
use crate::pack::{OwnedIconPack, StaticIconPack};
use crate::{icon_key, split_icon_id};

/// Default bundled asset directory searched for lazy `.nvpack` loads (`asset://icons/<prefix>.nvpack`).
pub const DEFAULT_ICON_ASSET_DIR: &str = "icons";

#[derive(Default)]
struct RegistryInner {
    static_defs: HashMap<Key64, IconDef>,
    static_packs: HashMap<Key64, StaticIconPack>,
    owned_packs: HashMap<Key64, OwnedIconPack>,
    asset_dir: Option<String>,
}

/// Thread-safe icon resolver supporting static [`IconDef`]s, zero-allocation [`StaticIconPack`]s,
/// runtime [`OwnedIconPack`]s, and optional lazy loading via [`AssetSourceChain`].
#[derive(Default)]
pub struct IconRegistry {
    inner: RwLock<RegistryInner>,
}

impl IconRegistry {
    /// Creates an empty scoped registry (no lazy asset loading until enabled).
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a registry that lazily loads `<prefix>.nvpack` from `asset://<dir>/<prefix>.nvpack`
    /// through [`AssetSourceChain::global`] when a prefix is not yet mounted.
    pub fn with_asset_dir(dir: impl Into<String>) -> Self {
        Self {
            inner: RwLock::new(RegistryInner {
                asset_dir: Some(dir.into()),
                ..RegistryInner::default()
            }),
        }
    }

    /// Process-wide shared [`IconRegistry`], automatically registered on
    /// [`MemoryPressureHub::global`] so background/critical pressure trims dynamically loaded packs
    /// while keeping static packs intact.
    pub fn global() -> &'static Self {
        static GLOBAL: OnceLock<Arc<IconRegistry>> = OnceLock::new();
        GLOBAL.get_or_init(|| {
            let reg = Arc::new(Self::with_asset_dir(DEFAULT_ICON_ASSET_DIR));
            MemoryPressureHub::global().register_weak(
                Arc::downgrade(&reg) as std::sync::Weak<dyn MemoryTrimParticipant>,
            );
            reg
        })
    }

    /// Registers a compile-time [`IconDef`] (zero runtime cost on lookup).
    pub fn register_def(&self, def: IconDef) {
        if let Ok(mut g) = self.inner.write() {
            g.static_defs.insert(def.key(), def);
        }
    }

    /// Mounts a zero-allocation word-aligned [`StaticIconPack`] under its prefix.
    pub fn mount_static_pack(&self, pack: StaticIconPack) {
        if let Ok(mut g) = self.inner.write() {
            g.static_packs.insert(Key64::of(pack.prefix()), pack);
        }
    }

    /// Mounts a runtime [`OwnedIconPack`] under its prefix.
    pub fn mount_pack(&self, pack: OwnedIconPack) {
        let key = Key64::of(pack.prefix());
        if let Ok(mut g) = self.inner.write() {
            g.owned_packs.insert(key, pack);
        }
    }

    /// Unmounts a dynamically mounted [`OwnedIconPack`] for `prefix`, returning `true` if one was
    /// present.
    pub fn unmount_pack(&self, prefix: &str) -> bool {
        let key = Key64::of(prefix);
        self.inner
            .write()
            .ok()
            .is_some_and(|mut g| g.owned_packs.remove(&key).is_some())
    }

    /// Returns all short icon names stored in the mounted [`OwnedIconPack`] for `prefix`.
    /// Returns an empty list if `prefix` is not mounted or was built without a name table.
    pub fn list_pack_names(&self, prefix: &str) -> Vec<String> {
        let key = Key64::of(prefix);
        let Ok(g) = self.inner.read() else {
            return Vec::new();
        };
        let Some(pack) = g.owned_packs.get(&key) else {
            return Vec::new();
        };
        pack.as_pack()
            .iter_names()
            .map(|(name, _)| name.to_owned())
            .collect()
    }

    /// Returns up to `limit` closest short icon names to `query` (Levenshtein distance <= 3) from
    /// the mounted [`OwnedIconPack`] for `prefix`.
    pub fn suggest(&self, prefix: &str, query: &str, limit: usize) -> Vec<String> {
        let key = Key64::of(prefix);
        let Ok(g) = self.inner.read() else {
            return Vec::new();
        };
        let Some(pack) = g.owned_packs.get(&key) else {
            return Vec::new();
        };
        pack.as_pack()
            .suggest(query, limit)
            .into_iter()
            .map(str::to_owned)
            .collect()
    }

    /// Resolves `"<prefix>:<name>"` across static defs → static packs → owned packs → lazy asset
    /// pack loading.
    pub fn resolve(&self, full_id: &str) -> Option<ResolvedIcon> {
        let (prefix, _name) = split_icon_id(full_id)?;
        let full_key = icon_key(full_id);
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
                .map(|dir| format!("asset://{dir}/{prefix}.nvpack"))
        }?;

        // Lazy load via the process-wide `AssetSourceChain`.
        let payload = AssetSourceChain::global().load(&asset_uri)?.ok()?;
        let pack = OwnedIconPack::from_bytes(payload.bytes.as_ref()).ok()?;
        if pack.prefix() != prefix {
            return None;
        }
        let resolved = pack.get_key(full_key);
        self.mount_pack(pack);
        resolved
    }

    /// Trims dynamically mounted [`OwnedIconPack`]s on OS memory pressure (`Background` /
    /// `Critical` drops dynamic packs; static defs and static packs occupy zero heap memory).
    pub fn trim_memory(&self, level: MemoryPressureLevel) -> MemoryTrimOutcome {
        let Ok(mut g) = self.inner.write() else {
            return MemoryTrimOutcome::default();
        };
        match level {
            MemoryPressureLevel::Moderate => MemoryTrimOutcome::default(),
            MemoryPressureLevel::Background | MemoryPressureLevel::Critical => {
                let entries_evicted = g.owned_packs.len();
                let bytes_freed: usize = g.owned_packs.values().map(OwnedIconPack::byte_len).sum();
                g.owned_packs.clear();
                MemoryTrimOutcome {
                    bytes_freed,
                    entries_evicted,
                }
            }
        }
    }
}

impl MemoryTrimParticipant for IconRegistry {
    fn name(&self) -> &'static str {
        "icon-registry"
    }

    fn trim_memory(&self, level: MemoryPressureLevel) -> MemoryTrimOutcome {
        IconRegistry::trim_memory(self, level)
    }
}
