//! Binary persistence for Recent Apps, Recent Dev Pair Sessions, and Visited Origins via
//! `nativeview-storage` (`KvStoreManager`) and `nativeview-codec` (`#[derive(NvCodec)]`, zero
//! `serde_json`).

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use nativeview_codec::{NvCodec, NvDecode, NvEncode};
use nativeview_guest_wasm::TrustTier;
use nativeview_storage::KvStoreManager;

const NS_COMPANION_SHELL: &str = "nv_companion_shell";
const KEY_RECENT_APPS: &[u8] = b"recent_apps_v1";
const KEY_RECENT_PAIRS: &[u8] = b"recent_pairs_v1";
const KEY_KNOWN_ORIGINS: &[u8] = b"known_origins_v1";

/// Maximum recent WASM apps retained in persistence.
pub const MAX_RECENT_APPS: usize = 32;

/// Maximum recent `nv://pair` dev sessions retained in persistence.
pub const MAX_RECENT_PAIRS: usize = 16;

/// Maximum visited origin metadata entries retained for the Permissions & Storage Inspector.
pub const MAX_KNOWN_ORIGINS: usize = 128;

/// Persisted metadata for one recently opened guest URL.
#[derive(Debug, Clone, PartialEq, Eq, NvCodec)]
pub struct RecentAppEntry {
    /// Full normalized URL (e.g. `https://nativeview.org/docs/modules/camera`).
    pub url: String,
    /// Canonical origin string (`https://nativeview.org`).
    pub canonical_origin: String,
    /// 128-bit cryptographic SHA-256 origin hex ID (32 lowercase hex chars).
    pub origin_id: String,
    /// Human-readable application name from the manifest.
    pub name: String,
    /// Route path opened (e.g. `/docs/modules/camera`).
    pub route: String,
    /// Wall-clock milliseconds (Unix epoch) when last opened.
    pub last_opened_ms: u64,
    /// Size in bytes of the verified `.wasm` binary.
    pub wasm_size_bytes: u64,
    /// Trust tier discriminant (`0 = VerifiedOfficial`, `1 = ThirdPartyHttps`, `2 = LocalDev`).
    pub trust_tier: u8,
}

impl RecentAppEntry {
    /// Converts the encoded `trust_tier` byte into [`TrustTier`].
    #[must_use]
    pub const fn trust(&self) -> TrustTier {
        trust_tier_from_u8(self.trust_tier)
    }
}

/// Persisted metadata for one recently connected `nv://pair` workstation session.
#[derive(Debug, Clone, PartialEq, Eq, NvCodec)]
pub struct RecentPairEntry {
    /// Full `nv://pair?...` URI (without secrets stripped so one-tap reconnect works locally).
    pub uri: String,
    /// Target workstation hostname or IP literal.
    pub host: String,
    /// QUIC UDP port (0 if unspecified).
    pub quic_port: u16,
    /// WSS TCP port (0 if unspecified).
    pub wss_port: u16,
    /// Display label (e.g. `192.168.1.42:8091`).
    pub label: String,
    /// Wall-clock milliseconds (Unix epoch) when last connected.
    pub last_connected_ms: u64,
}

/// Persisted per-origin inspector record tracking visited origins and cached `.wasm` footprint.
#[derive(Debug, Clone, PartialEq, Eq, NvCodec)]
pub struct OriginRecord {
    /// 128-bit cryptographic SHA-256 origin hex ID.
    pub origin_id: String,
    /// Canonical origin string (`https://nativeview.org`).
    pub canonical_origin: String,
    /// Latest manifest display name observed for this origin.
    pub name: String,
    /// Latest verified `.wasm` binary size in bytes.
    pub cached_wasm_bytes: u64,
    /// Wall-clock milliseconds (Unix epoch) when last visited.
    pub last_visited_ms: u64,
}

#[derive(Debug, Clone, Default, NvCodec)]
struct RecentAppList {
    items: Vec<RecentAppEntry>,
}

#[derive(Debug, Clone, Default, NvCodec)]
struct RecentPairList {
    items: Vec<RecentPairEntry>,
}

#[derive(Debug, Clone, Default, NvCodec)]
struct KnownOriginList {
    items: Vec<OriginRecord>,
}

/// Converts a [`TrustTier`] to its compact binary discriminant.
#[must_use]
#[inline]
pub const fn trust_tier_to_u8(tier: TrustTier) -> u8 {
    tier as u8
}

/// Converts a binary discriminant back to [`TrustTier`].
#[must_use]
#[inline]
pub const fn trust_tier_from_u8(raw: u8) -> TrustTier {
    match TrustTier::try_from_u8(raw) {
        Some(tier) => tier,
        None => TrustTier::ThirdPartyHttps,
    }
}

/// Persistent binary store for Companion recent apps, pair sessions, and visited origin records.
pub struct CompanionStore {
    kv: Mutex<KvStoreManager>,
    data_root: Option<PathBuf>,
}

impl CompanionStore {
    /// Creates an in-memory store (for tests and ephemeral sessions).
    #[must_use]
    pub fn in_memory() -> Self {
        Self {
            kv: Mutex::new(KvStoreManager::in_memory()),
            data_root: None,
        }
    }

    /// Opens or creates a disk-persisted store under `<data_root>/companion_shell`.
    #[must_use]
    pub fn with_data_root(data_root: impl Into<PathBuf>) -> Self {
        let root = data_root.into();
        let shell_dir = root.join("companion_shell");
        Self {
            kv: Mutex::new(KvStoreManager::with_root_dir(shell_dir)),
            data_root: Some(root),
        }
    }

    /// Configured data root directory, if disk-backed.
    #[must_use]
    pub fn data_root(&self) -> Option<&Path> {
        self.data_root.as_deref()
    }

    /// Returns all persisted recent apps ordered most-recent first.
    #[must_use]
    pub fn recent_apps(&self) -> Vec<RecentAppEntry> {
        self.load_list::<RecentAppList>(KEY_RECENT_APPS).items
    }

    /// Inserts or promotes `entry` to the front of recent apps (deduplicating by `url`).
    pub fn record_recent_app(&self, entry: RecentAppEntry) {
        let mut list = self.load_list::<RecentAppList>(KEY_RECENT_APPS);
        list.items.retain(|e| e.url != entry.url);
        list.items.insert(0, entry);
        list.items.truncate(MAX_RECENT_APPS);
        self.save_list(KEY_RECENT_APPS, &list);
    }

    /// Removes the recent app matching `url`, returning `true` if an entry was removed.
    pub fn remove_recent_app(&self, url: &str) -> bool {
        let mut list = self.load_list::<RecentAppList>(KEY_RECENT_APPS);
        let before = list.items.len();
        list.items.retain(|e| e.url != url);
        let removed = list.items.len() != before;
        if removed {
            self.save_list(KEY_RECENT_APPS, &list);
        }
        removed
    }

    /// Returns all persisted recent dev pair sessions ordered most-recent first.
    #[must_use]
    pub fn recent_pairs(&self) -> Vec<RecentPairEntry> {
        self.load_list::<RecentPairList>(KEY_RECENT_PAIRS).items
    }

    /// Inserts or promotes `entry` to the front of recent pair sessions (deduplicating by
    /// `(host, quic_port, wss_port)`).
    pub fn record_recent_pair(&self, entry: RecentPairEntry) {
        let mut list = self.load_list::<RecentPairList>(KEY_RECENT_PAIRS);
        list.items.retain(|e| {
            !(e.host == entry.host
                && e.quic_port == entry.quic_port
                && e.wss_port == entry.wss_port)
        });
        list.items.insert(0, entry);
        list.items.truncate(MAX_RECENT_PAIRS);
        self.save_list(KEY_RECENT_PAIRS, &list);
    }

    /// Removes the recent pair session matching `uri`, returning `true` if removed.
    pub fn remove_recent_pair(&self, uri: &str) -> bool {
        let mut list = self.load_list::<RecentPairList>(KEY_RECENT_PAIRS);
        let before = list.items.len();
        list.items.retain(|e| e.uri != uri);
        let removed = list.items.len() != before;
        if removed {
            self.save_list(KEY_RECENT_PAIRS, &list);
        }
        removed
    }

    /// Returns all known visited origins ordered most-recent first.
    #[must_use]
    pub fn known_origins(&self) -> Vec<OriginRecord> {
        self.load_list::<KnownOriginList>(KEY_KNOWN_ORIGINS).items
    }

    /// Records or updates metadata for a visited origin (deduplicating by `origin_id`).
    pub fn record_known_origin(&self, record: OriginRecord) {
        let mut list = self.load_list::<KnownOriginList>(KEY_KNOWN_ORIGINS);
        list.items.retain(|o| o.origin_id != record.origin_id);
        list.items.insert(0, record);
        list.items.truncate(MAX_KNOWN_ORIGINS);
        self.save_list(KEY_KNOWN_ORIGINS, &list);
    }

    /// Removes an origin from the known-origins table and recent apps (called on Clear Origin Data).
    pub fn remove_origin(&self, origin_id: &str) {
        let mut origins = self.load_list::<KnownOriginList>(KEY_KNOWN_ORIGINS);
        let before_o = origins.items.len();
        origins.items.retain(|o| o.origin_id != origin_id);
        if origins.items.len() != before_o {
            self.save_list(KEY_KNOWN_ORIGINS, &origins);
        }

        let mut apps = self.load_list::<RecentAppList>(KEY_RECENT_APPS);
        let before_a = apps.items.len();
        apps.items.retain(|a| a.origin_id != origin_id);
        if apps.items.len() != before_a {
            self.save_list(KEY_RECENT_APPS, &apps);
        }
    }

    fn load_list<T: NvDecode + Default>(&self, key: &[u8]) -> T {
        let mut guard = self.kv.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(store) = guard.get_or_open(NS_COMPANION_SHELL) else {
            return T::default();
        };
        let Ok(Some(bytes)) = store.get_ref(key) else {
            return T::default();
        };
        T::decode_exact(bytes).unwrap_or_default()
    }

    fn save_list<T: NvEncode>(&self, key: &[u8], value: &T) {
        let Ok(bytes) = value.encode_to_vec() else {
            return;
        };
        let mut guard = self.kv.lock().unwrap_or_else(|e| e.into_inner());
        if let Ok(store) = guard.get_or_open(NS_COMPANION_SHELL) {
            let _ = store.put(key, &bytes);
        }
    }
}

/// Recursively sums file sizes inside `dir` (returns `0` when the directory does not exist).
#[must_use]
pub fn dir_size_bytes(dir: &Path) -> u64 {
    let Ok(entries) = fs::read_dir(dir) else {
        return 0;
    };
    let mut total = 0u64;
    for entry in entries.flatten() {
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if meta.is_file() {
            total = total.saturating_add(meta.len());
        } else if meta.is_dir() {
            total = total.saturating_add(dir_size_bytes(&entry.path()));
        }
    }
    total
}

/// Formats a byte count cleanly as human-readable `B`, `KiB`, or `MiB`.
#[must_use]
pub fn format_byte_size(bytes: u64) -> String {
    const KIB: u64 = 1024;
    const MIB: u64 = 1024 * 1024;
    if bytes >= MIB {
        let whole = bytes / MIB;
        let tenths = ((bytes % MIB) * 10) / MIB;
        format!("{whole}.{tenths} MiB")
    } else if bytes >= KIB {
        let whole = bytes / KIB;
        let tenths = ((bytes % KIB) * 10) / KIB;
        format!("{whole}.{tenths} KiB")
    } else {
        format!("{bytes} B")
    }
}
