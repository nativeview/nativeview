//! Runtime [`AnimatedIconRegistry`] combining zero-alloc static [`AnimatedIconDef`]s,
//! zero-alloc [`StaticAnimatedIconPack`]s, runtime [`OwnedAnimatedIconPack`]s, and lazy
//! `AssetSourceChain` `.nvapack` loading with OS memory-pressure trimming.

use std::sync::{Arc, OnceLock};

use nativeview_abi::MemoryPressureLevel;
use nativeview_hash::Key64;
use nativeview_resources::word_pack::{
    OwnedPackSourceItem, PackDefItem, PackSourceItem, WordPackRegistry,
};
use nativeview_resources::{MemoryPressureHub, MemoryTrimOutcome, MemoryTrimParticipant};

use crate::def::{AnimatedIconDef, ResolvedAnimatedIcon};
use crate::pack::OwnedAnimatedIconPack;
use crate::static_pack::StaticAnimatedIconPack;

/// Default bundled asset directory searched for lazy `.nvapack` loads
/// (`asset://animated-icons/<prefix>.nvapack`).
pub const DEFAULT_ANIMATED_ICON_ASSET_DIR: &str = "animated-icons";

impl PackDefItem for AnimatedIconDef {
    type Resolved = ResolvedAnimatedIcon;

    #[inline]
    fn key(&self) -> Key64 {
        AnimatedIconDef::key(*self)
    }

    #[inline]
    fn resolve(&self) -> Self::Resolved {
        AnimatedIconDef::resolve(*self)
    }
}

impl PackSourceItem for StaticAnimatedIconPack {
    type Resolved = ResolvedAnimatedIcon;

    #[inline]
    fn prefix(&self) -> &str {
        StaticAnimatedIconPack::prefix(*self)
    }

    #[inline]
    fn get_key(&self, key: Key64) -> Option<Self::Resolved> {
        StaticAnimatedIconPack::get_key(*self, key)
    }

    fn list_names_opt(&self) -> Option<Vec<String>> {
        Some(self.list_names())
    }

    fn suggest_opt(&self, query: &str, limit: usize) -> Option<Vec<String>> {
        Some(self.suggest(query, limit))
    }
}

impl PackSourceItem for OwnedAnimatedIconPack {
    type Resolved = ResolvedAnimatedIcon;

    #[inline]
    fn prefix(&self) -> &str {
        OwnedAnimatedIconPack::prefix(self)
    }

    #[inline]
    fn get_key(&self, key: Key64) -> Option<Self::Resolved> {
        OwnedAnimatedIconPack::get_key(self, key)
    }
}

impl OwnedPackSourceItem for OwnedAnimatedIconPack {
    fn from_bytes_arc(bytes: Arc<[u8]>) -> Option<Self> {
        Self::from_bytes(bytes).ok()
    }

    #[inline]
    fn byte_len(&self) -> usize {
        OwnedAnimatedIconPack::byte_len(self)
    }

    fn list_names_vec(&self) -> Vec<String> {
        nativeview_resources::word_pack::collect_pack_names(self.as_pack().iter_names())
    }

    fn suggest_vec(&self, query: &str, limit: usize) -> Vec<String> {
        self.as_pack()
            .suggest(query, limit)
            .into_iter()
            .map(str::to_owned)
            .collect()
    }
}

/// Thread-safe animated icon resolver supporting static [`AnimatedIconDef`]s, zero-allocation
/// [`StaticAnimatedIconPack`]s, runtime [`OwnedAnimatedIconPack`]s, and optional lazy loading via
/// `AssetSourceChain`.
#[derive(Default)]
pub struct AnimatedIconRegistry {
    inner: WordPackRegistry<AnimatedIconDef, StaticAnimatedIconPack, OwnedAnimatedIconPack>,
}

impl AnimatedIconRegistry {
    /// Creates an empty scoped registry (lazy asset loading disabled until configured).
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a registry that lazily loads `<prefix>.nvapack` from
    /// `asset://<dir>/<prefix>.nvapack` through `AssetSourceChain::global` when a prefix is not
    /// yet mounted.
    #[must_use]
    pub fn with_asset_dir(dir: impl Into<String>) -> Self {
        Self {
            inner: WordPackRegistry::with_asset_dir(dir),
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
        self.inner.register_def(def);
    }

    /// Mounts a zero-allocation word-aligned [`StaticAnimatedIconPack`] under its prefix.
    pub fn mount_static_pack(&self, pack: StaticAnimatedIconPack) {
        self.inner.mount_static_pack(pack);
    }

    /// Mounts a runtime [`OwnedAnimatedIconPack`] under its prefix.
    pub fn mount_pack(&self, pack: OwnedAnimatedIconPack) {
        self.inner.mount_pack(pack);
    }

    /// Unmounts a dynamically mounted [`OwnedAnimatedIconPack`] for `prefix`, returning `true` if
    /// one was present.
    pub fn unmount_pack(&self, prefix: &str) -> bool {
        self.inner.unmount_pack(prefix)
    }

    /// Returns all short icon names stored in the mounted static or owned pack for `prefix`.
    #[must_use]
    pub fn list_pack_names(&self, prefix: &str) -> Vec<String> {
        self.inner.list_pack_names(prefix)
    }

    /// Returns up to `limit` closest short icon names to `query` from the mounted static or owned
    /// pack for `prefix`.
    #[must_use]
    pub fn suggest(&self, prefix: &str, query: &str, limit: usize) -> Vec<String> {
        self.inner.suggest(prefix, query, limit)
    }

    /// Resolves `"<prefix>:<name>"` across static defs → static packs → owned packs → lazy
    /// `asset://animated-icons/<prefix>.nvapack`.
    #[must_use]
    pub fn resolve(&self, full_id: &str) -> Option<ResolvedAnimatedIcon> {
        self.inner.resolve(full_id, "nvapack")
    }

    /// Trims dynamically mounted [`OwnedAnimatedIconPack`]s on OS memory pressure (`Background` /
    /// `Critical` evicts owned packs while keeping static defs and static packs intact).
    pub fn trim_memory(&self, level: MemoryPressureLevel) -> MemoryTrimOutcome {
        self.inner.trim_memory(level)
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
