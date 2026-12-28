//! Runtime [`IconRegistry`] combining zero-alloc static [`IconDef`]s, zero-alloc
//! [`StaticIconPack`]s, runtime [`OwnedIconPack`]s, and lazy `AssetSourceChain` pack loading.

use std::sync::{Arc, OnceLock};

use nativeview_abi::MemoryPressureLevel;
use nativeview_hash::Key64;
use nativeview_resources::word_pack::{
    OwnedPackSourceItem, PackDefItem, PackSourceItem, WordPackRegistry,
};
use nativeview_resources::{MemoryPressureHub, MemoryTrimOutcome, MemoryTrimParticipant};

use crate::def::{IconDef, ResolvedIcon};
use crate::pack::{OwnedIconPack, StaticIconPack};

/// Default bundled asset directory searched for lazy `.nvpack` loads (`asset://icons/<prefix>.nvpack`).
pub const DEFAULT_ICON_ASSET_DIR: &str = "icons";

impl PackDefItem for IconDef {
    type Resolved = ResolvedIcon;

    #[inline]
    fn key(&self) -> Key64 {
        IconDef::key(*self)
    }

    #[inline]
    fn resolve(&self) -> Self::Resolved {
        IconDef::resolve(*self)
    }
}

impl PackSourceItem for StaticIconPack {
    type Resolved = ResolvedIcon;

    #[inline]
    fn prefix(&self) -> &str {
        StaticIconPack::prefix(*self)
    }

    #[inline]
    fn get_key(&self, key: Key64) -> Option<Self::Resolved> {
        StaticIconPack::get_key(*self, key)
    }
}

impl PackSourceItem for OwnedIconPack {
    type Resolved = ResolvedIcon;

    #[inline]
    fn prefix(&self) -> &str {
        OwnedIconPack::prefix(self)
    }

    #[inline]
    fn get_key(&self, key: Key64) -> Option<Self::Resolved> {
        OwnedIconPack::get_key(self, key)
    }
}

impl OwnedPackSourceItem for OwnedIconPack {
    fn from_bytes_arc(bytes: Arc<[u8]>) -> Option<Self> {
        Self::from_bytes(bytes).ok()
    }

    #[inline]
    fn byte_len(&self) -> usize {
        OwnedIconPack::byte_len(self)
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

/// Thread-safe icon resolver supporting static [`IconDef`]s, zero-allocation [`StaticIconPack`]s,
/// runtime [`OwnedIconPack`]s, and optional lazy loading via `AssetSourceChain`.
#[derive(Default)]
pub struct IconRegistry {
    inner: WordPackRegistry<IconDef, StaticIconPack, OwnedIconPack>,
}

impl IconRegistry {
    /// Creates an empty scoped registry (no lazy asset loading until enabled).
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a registry that lazily loads `<prefix>.nvpack` from `asset://<dir>/<prefix>.nvpack`
    /// through `AssetSourceChain::global` when a prefix is not yet mounted.
    pub fn with_asset_dir(dir: impl Into<String>) -> Self {
        Self {
            inner: WordPackRegistry::with_asset_dir(dir),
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
        self.inner.register_def(def);
    }

    /// Mounts a zero-allocation word-aligned [`StaticIconPack`] under its prefix.
    pub fn mount_static_pack(&self, pack: StaticIconPack) {
        self.inner.mount_static_pack(pack);
    }

    /// Mounts a runtime [`OwnedIconPack`] under its prefix.
    pub fn mount_pack(&self, pack: OwnedIconPack) {
        self.inner.mount_pack(pack);
    }

    /// Unmounts a dynamically mounted [`OwnedIconPack`] for `prefix`, returning `true` if one was
    /// present.
    pub fn unmount_pack(&self, prefix: &str) -> bool {
        self.inner.unmount_pack(prefix)
    }

    /// Returns all short icon names stored in the mounted [`OwnedIconPack`] for `prefix`.
    /// Returns an empty list if `prefix` is not mounted or was built without a name table.
    pub fn list_pack_names(&self, prefix: &str) -> Vec<String> {
        self.inner.list_pack_names(prefix)
    }

    /// Returns up to `limit` closest short icon names to `query` (Levenshtein distance <= 3) from
    /// the mounted [`OwnedIconPack`] for `prefix`.
    pub fn suggest(&self, prefix: &str, query: &str, limit: usize) -> Vec<String> {
        self.inner.suggest(prefix, query, limit)
    }

    /// Resolves `"<prefix>:<name>"` across static defs → static packs → owned packs → lazy asset
    /// pack loading.
    pub fn resolve(&self, full_id: &str) -> Option<ResolvedIcon> {
        self.inner.resolve(full_id, "nvpack")
    }

    /// Trims dynamically mounted [`OwnedIconPack`]s on OS memory pressure (`Background` /
    /// `Critical` drops dynamic packs; static defs and static packs occupy zero heap memory).
    pub fn trim_memory(&self, level: MemoryPressureLevel) -> MemoryTrimOutcome {
        self.inner.trim_memory(level)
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
