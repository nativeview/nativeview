//! Binary persistence for Recent Apps, Recent Dev Pair Sessions, and Visited Origins via
//! `nativeview-storage` (`KvStoreManager`) and `nativeview-codec` (`#[derive(NvCodec)]`, zero
//! `serde_json`).

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Sender};
use std::sync::Mutex;
use std::thread::{self, JoinHandle};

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

#[derive(Default)]
struct StoreCache {
    recent_apps: RecentAppList,
    recent_pairs: RecentPairList,
    known_origins: KnownOriginList,
}

struct PersistMsg {
    key: &'static [u8],
    bytes: Vec<u8>,
}

/// Persistent binary store for Companion recent apps, pair sessions, and visited origin records.
/// Reads serve from an in-memory mirror with zero disk I/O; disk writes flush asynchronously on a
/// single background thread (and drain cleanly on [`Drop`]) so UI-thread attaches never stall.
pub struct CompanionStore {
    cache: Mutex<StoreCache>,
    writer_tx: Option<Sender<PersistMsg>>,
    writer_thread: Option<JoinHandle<()>>,
    data_root: Option<PathBuf>,
}

impl Drop for CompanionStore {
    fn drop(&mut self) {
        // Close the channel first so the writer drains all queued persists and exits cleanly.
        self.writer_tx.take();
        if let Some(handle) = self.writer_thread.take() {
            let _ = handle.join();
        }
    }
}

impl CompanionStore {
    /// Creates an in-memory store (for tests and ephemeral sessions).
    #[must_use]
    pub fn in_memory() -> Self {
        Self {
            cache: Mutex::new(StoreCache::default()),
            writer_tx: None,
            writer_thread: None,
            data_root: None,
        }
    }

    /// Opens or creates a disk-persisted store under `<data_root>/companion_shell`.
    #[must_use]
    pub fn with_data_root(data_root: impl Into<PathBuf>) -> Self {
        let root = data_root.into();
        let shell_dir = root.join("companion_shell");
        let mut kv = KvStoreManager::with_root_dir(shell_dir);
        let initial = StoreCache {
            recent_apps: load_kv_list(&mut kv, KEY_RECENT_APPS),
            recent_pairs: load_kv_list(&mut kv, KEY_RECENT_PAIRS),
            known_origins: load_kv_list(&mut kv, KEY_KNOWN_ORIGINS),
        };
        let (tx, rx) = mpsc::channel::<PersistMsg>();
        let writer_thread = thread::Builder::new()
            .name("nv-companion-kv".into())
            .spawn(move || {
                while let Ok(msg) = rx.recv() {
                    if let Ok(store) = kv.get_or_open(NS_COMPANION_SHELL) {
                        let _ = store.put(msg.key, &msg.bytes);
                    }
                }
            })
            .ok();
        Self {
            cache: Mutex::new(initial),
            writer_tx: writer_thread.as_ref().map(|_| tx),
            writer_thread,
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
        self.cache
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .recent_apps
            .items
            .clone()
    }

    /// Inserts or promotes `entry` to the front of recent apps (deduplicating by `url`).
    pub fn record_recent_app(&self, entry: RecentAppEntry) {
        let encoded = {
            let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
            cache.recent_apps.items.retain(|e| e.url != entry.url);
            cache.recent_apps.items.insert(0, entry);
            cache.recent_apps.items.truncate(MAX_RECENT_APPS);
            cache.recent_apps.encode_to_vec().ok()
        };
        self.enqueue_persist(KEY_RECENT_APPS, encoded);
    }

    /// Removes the recent app matching `url`, returning `true` if an entry was removed.
    pub fn remove_recent_app(&self, url: &str) -> bool {
        let (removed, encoded) = {
            let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
            let before = cache.recent_apps.items.len();
            cache.recent_apps.items.retain(|e| e.url != url);
            let removed = cache.recent_apps.items.len() != before;
            let encoded = if removed {
                cache.recent_apps.encode_to_vec().ok()
            } else {
                None
            };
            (removed, encoded)
        };
        self.enqueue_persist(KEY_RECENT_APPS, encoded);
        removed
    }

    /// Returns all persisted recent dev pair sessions ordered most-recent first.
    #[must_use]
    pub fn recent_pairs(&self) -> Vec<RecentPairEntry> {
        self.cache
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .recent_pairs
            .items
            .clone()
    }

    /// Inserts or promotes `entry` to the front of recent pair sessions (deduplicating by
    /// `(host, quic_port, wss_port)`).
    pub fn record_recent_pair(&self, entry: RecentPairEntry) {
        let encoded = {
            let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
            cache.recent_pairs.items.retain(|e| {
                !(e.host == entry.host
                    && e.quic_port == entry.quic_port
                    && e.wss_port == entry.wss_port)
            });
            cache.recent_pairs.items.insert(0, entry);
            cache.recent_pairs.items.truncate(MAX_RECENT_PAIRS);
            cache.recent_pairs.encode_to_vec().ok()
        };
        self.enqueue_persist(KEY_RECENT_PAIRS, encoded);
    }

    /// Removes the recent pair session matching `uri`, returning `true` if removed.
    pub fn remove_recent_pair(&self, uri: &str) -> bool {
        let (removed, encoded) = {
            let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
            let before = cache.recent_pairs.items.len();
            cache.recent_pairs.items.retain(|e| e.uri != uri);
            let removed = cache.recent_pairs.items.len() != before;
            let encoded = if removed {
                cache.recent_pairs.encode_to_vec().ok()
            } else {
                None
            };
            (removed, encoded)
        };
        self.enqueue_persist(KEY_RECENT_PAIRS, encoded);
        removed
    }

    /// Returns all known visited origins ordered most-recent first.
    #[must_use]
    pub fn known_origins(&self) -> Vec<OriginRecord> {
        self.cache
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .known_origins
            .items
            .clone()
    }

    /// Records or updates metadata for a visited origin (deduplicating by `origin_id`).
    pub fn record_known_origin(&self, record: OriginRecord) {
        let encoded = {
            let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
            cache
                .known_origins
                .items
                .retain(|o| o.origin_id != record.origin_id);
            cache.known_origins.items.insert(0, record);
            cache.known_origins.items.truncate(MAX_KNOWN_ORIGINS);
            cache.known_origins.encode_to_vec().ok()
        };
        self.enqueue_persist(KEY_KNOWN_ORIGINS, encoded);
    }

    /// Removes an origin from the known-origins table and recent apps (called on Clear Origin Data).
    pub fn remove_origin(&self, origin_id: &str) {
        let (enc_origins, enc_apps) = {
            let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
            let before_o = cache.known_origins.items.len();
            cache
                .known_origins
                .items
                .retain(|o| o.origin_id != origin_id);
            let enc_origins = if cache.known_origins.items.len() != before_o {
                cache.known_origins.encode_to_vec().ok()
            } else {
                None
            };

            let before_a = cache.recent_apps.items.len();
            cache
                .recent_apps
                .items
                .retain(|a| a.origin_id != origin_id);
            let enc_apps = if cache.recent_apps.items.len() != before_a {
                cache.recent_apps.encode_to_vec().ok()
            } else {
                None
            };
            (enc_origins, enc_apps)
        };
        self.enqueue_persist(KEY_KNOWN_ORIGINS, enc_origins);
        self.enqueue_persist(KEY_RECENT_APPS, enc_apps);
    }

    #[inline]
    fn enqueue_persist(&self, key: &'static [u8], encoded: Option<Vec<u8>>) {
        if let (Some(tx), Some(bytes)) = (&self.writer_tx, encoded) {
            let _ = tx.send(PersistMsg { key, bytes });
        }
    }
}

fn load_kv_list<T: NvDecode + Default>(kv: &mut KvStoreManager, key: &[u8]) -> T {
    let Ok(store) = kv.get_or_open(NS_COMPANION_SHELL) else {
        return T::default();
    };
    let Ok(Some(bytes)) = store.get_ref(key) else {
        return T::default();
    };
    T::decode_exact(bytes).unwrap_or_default()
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
