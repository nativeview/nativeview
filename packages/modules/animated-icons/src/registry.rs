//! Runtime [`AnimatedIconRegistry`] combining zero-alloc static [`AnimatedIconDef`]s,
//! zero-alloc [`StaticAnimatedIconPack`]s, runtime [`OwnedAnimatedIconPack`]s, and lazy
//! `AssetSourceChain` `.nvapack` loading with OS memory-pressure trimming.

use std::collections::HashMap;
use std::sync::{Arc, OnceLock, RwLock};

use nativeview_abi::MemoryPressureLevel;
use nativeview_hash::Key64;
use nativeview_resources::{
    AssetSourceChain, MemoryPressureHub, MemoryTrimOutcome, MemoryTrimParticipant,
};

use crate::def::{AnimatedIconDef, ResolvedAnimatedIcon};
use crate::pack::OwnedAnimatedIconPack;
use crate::static_pack::StaticAnimatedIconPack;
use crate::{icon_key, split_icon_id};

/// Default bundled asset directory searched for lazy `.nvapack` loads
/// (`asset://animated-icons/<prefix>.nvapack`).
pub const DEFAULT_ANIMATED_ICON_ASSET_DIR: &str = "animated-icons";

#[derive(Default)]
struct RegistryInner {
    static_defs: HashMap<Key64, AnimatedIconDef>,
    static_packs: HashMap<Key64, StaticAnimatedIconPack>,
    owned_packs: HashMap<Key64, OwnedAnimatedIconPack>,
    asset_dir: Option<String>,
}

/// Thread-safe animated icon resolver supporting static [`AnimatedIconDef`]s, zero-allocation
/// [`StaticAnimatedIconPack`]s, runtime [`OwnedAnimatedIconPack`]s, and optional lazy loading via
/// [`AssetSourceChain`].
#[derive(Default)]
pub struct AnimatedIconRegistry {
    inner: RwLock<RegistryInner>,
}

impl AnimatedIconRegistry {
    /// Creates an empty scoped registry (lazy asset loading disabled until configured).
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a registry that lazily loads `<prefix>.nvapack` from
    /// `asset://<dir>/<prefix>.nvapack` through [`AssetSourceChain::global`] when a prefix is not
    /// yet mounted.
    #[must_use]
    pub fn with_asset_dir(dir: impl Into<String>) -> Self {
        Self {
            inner: RwLock::new(RegistryInner {
                asset_dir: Some(dir.into()),
                ..RegistryInner::default()
            }),
        }
    }

    /// Process-wide shared [`AnimatedIconRegistry`], automatically registered on
    /// [`MemoryPressureHub::global`] so background/critical memory pressure trims dynamic packs
    /// while leaving static defs and static packs intact.
    pub fn global() -> &'static Self {
        static GLOBAL: OnceLock<Arc<AnimatedIconRegistry>> = OnceLock::new();
        GLOBAL.get_or_init(|| {
            let reg = Arc::new(Self::with_asset_dir(DEFAULT_ANIMATED_ICON_ASSET_DIR));
            MemoryPressureHub::global().register_weak(
                Arc::downgrade(&reg) as std::sync::Weak<dyn MemoryTrimParticipant>,
            );
            reg
        })
    }

    /// Registers a compile-time [`AnimatedIconDef`] (highest precedence, zero runtime cost).
    pub fn register_def(&self, def: AnimatedIconDef) {
        if let Ok(mut g) = self.inner.write() {
            g.static_defs.insert(def.key(), def);
        }
    }

    /// Mounts a zero-allocation word-aligned [`StaticAnimatedIconPack`] under its prefix.
    pub fn mount_static_pack(&self, pack: StaticAnimatedIconPack) {
        if let Ok(mut g) = self.inner.write() {
            g.static_packs.insert(Key64::of(pack.prefix()), pack);
        }
    }

    /// Mounts a runtime [`OwnedAnimatedIconPack`] under its prefix.
    pub fn mount_pack(&self, pack: OwnedAnimatedIconPack) {
        let key = Key64::of(pack.prefix());
        if let Ok(mut g) = self.inner.write() {
            g.owned_packs.insert(key, pack);
        }
    }

    /// Unmounts a dynamically mounted [`OwnedAnimatedIconPack`] for `prefix`, returning `true` if
    /// one was present.
    pub fn unmount_pack(&self, prefix: &str) -> bool {
        let key = Key64::of(prefix);
        self.inner
            .write()
            .ok()
            .is_some_and(|mut g| g.owned_packs.remove(&key).is_some())
    }

    /// Returns all short icon names stored in the mounted static or owned pack for `prefix`.
    #[must_use]
    pub fn list_pack_names(&self, prefix: &str) -> Vec<String> {
        let key = Key64::of(prefix);
        let Ok(g) = self.inner.read() else {
            return Vec::new();
        };
        if let Some(pack) = g.static_packs.get(&key) {
            return pack.list_names();
        }
        let Some(pack) = g.owned_packs.get(&key) else {
            return Vec::new();
        };
        pack.as_pack()
            .iter_names()
            .map(|(name, _)| name.to_owned())
            .collect()
    }

    /// Returns up to `limit` closest short icon names to `query` from the mounted static or owned
    /// pack for `prefix`.
    #[must_use]
    pub fn suggest(&self, prefix: &str, query: &str, limit: usize) -> Vec<String> {
        let key = Key64::of(prefix);
        let Ok(g) = self.inner.read() else {
            return Vec::new();
        };
        if let Some(pack) = g.static_packs.get(&key) {
            return pack.suggest(query, limit);
        }
        let Some(pack) = g.owned_packs.get(&key) else {
            return Vec::new();
        };
        pack.as_pack()
            .suggest(query, limit)
            .into_iter()
            .map(str::to_owned)
            .collect()
    }

    /// Resolves `"<prefix>:<name>"` across static defs → static packs → owned packs → lazy
    /// `asset://animated-icons/<prefix>.nvapack`.
    #[must_use]
    pub fn resolve(&self, full_id: &str) -> Option<ResolvedAnimatedIcon> {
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
                .map(|dir| format!("asset://{dir}/{prefix}.nvapack"))
        }?;

        let payload = AssetSourceChain::global().load(&asset_uri)?.ok()?;
        let pack = OwnedAnimatedIconPack::from_bytes(payload.bytes.as_ref()).ok()?;
        if pack.prefix() != prefix {
            return None;
        }
        let resolved = pack.get_key(full_key);
        self.mount_pack(pack);
        resolved
    }

    /// Trims dynamically mounted [`OwnedAnimatedIconPack`]s on OS memory pressure (`Background` /
    /// `Critical` evicts owned packs while keeping static defs and static packs intact).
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
                    .map(OwnedAnimatedIconPack::byte_len)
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

impl MemoryTrimParticipant for AnimatedIconRegistry {
    fn name(&self) -> &'static str {
        "animated-icon-registry"
    }

    fn trim_memory(&self, level: MemoryPressureLevel) -> MemoryTrimOutcome {
        AnimatedIconRegistry::trim_memory(self, level)
    }
}
