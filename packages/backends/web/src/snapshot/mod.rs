//! Reusable 0ms Web Instant Snapshot & State Restore primitive (`WebSnapshotPayload`,
//! `WebSnapshotStore`, UTF-16 length-prefixed `NV_WEB_SNAPSHOT` frame envelope, `NV_WEB_STATE`
//! binary state envelope, `< 900` byte synchronous `<script data-nv-snapshot-boot>`, and
//! build-time cold SSR shell HTML injection).
//!
//! Works identically in native unit tests ([`MemorySnapshotStorage`]) and browser `wasm32`
//! (`BrowserLocalStorage` backed by `window.localStorage`), with zero `ssr` or external `base64`
//! dependency under `feature = "hydrate"`.

pub(crate) mod codec;

use core::fmt;
use std::collections::BTreeMap;

use nativeview_abi::Xxh64Hasher;
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::tables::TextContent;

#[cfg(feature = "ssr")]
use crate::css::NV_BASE_RESET_CSS;
#[cfg(feature = "ssr")]
use crate::event_replay::{pre_hydration_replay_script_tag, ReplayScope};
#[cfg(feature = "ssr")]
use crate::ssr::SsrOutput;
use crate::WebBackend;
pub use codec::{decode_state_envelope, encode_state_envelope};

/// ASCII header magic for serialized 0ms frame snapshots in `localStorage`.
pub const SNAPSHOT_ENVELOPE_MAGIC: &str = "NV_WEB_SNAPSHOT";

/// ASCII header magic for base64-framed binary app-state blobs.
pub const STATE_ENVELOPE_MAGIC: &str = "NV_WEB_STATE";

/// Storage key prefix for cached frame snapshots (`nv:snap:<slug>:v<ver>`).
pub const SNAPSHOT_KEY_PREFIX: &str = "nv:snap:";

/// Storage key prefix for cached binary app state (`nv:state:<slug>:v<ver>`).
pub const STATE_KEY_PREFIX: &str = "nv:state:";

/// Storage key prefix recording the active schema version for an app (`nv:schema:<slug>`).
pub const SCHEMA_KEY_PREFIX: &str = "nv:schema:";

/// Default size guard (512 KiB) preventing `QuotaExceededError` crashes on frame snapshots.
pub const DEFAULT_MAX_SNAPSHOT_BYTES: usize = 512 * 1024;

/// Default size guard (512 KiB) preventing `QuotaExceededError` crashes on binary state blobs.
pub const DEFAULT_MAX_STATE_BYTES: usize = 512 * 1024;

/// Hard upper bound (in bytes) on the inline `<script data-nv-snapshot-boot>` tag.
pub const SNAPSHOT_BOOTSTRAP_MAX_BYTES: usize = 1024;

/// Which persisted app a mount's snapshot boot script restores.
#[cfg(feature = "ssr")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SnapshotApp<'a> {
    /// Known at build time.
    Static {
        /// Stable app persistence slug (e.g. `"studio"`).
        slug: &'a str,
        /// State/snapshot schema version number.
        schema_version: u32,
    },
    /// Chosen by the host page at load time: read from the mount element's `data-nv-app` and
    /// `data-nv-schema` attributes (set before this script runs). No attributes: no restore.
    FromMountAttributes,
}

#[cfg(feature = "ssr")]
const SNAPSHOT_BOOT_FN: &str = include_str!(concat!(env!("OUT_DIR"), "/snapshot_boot.min.js"));

/// Generates a deterministic synchronous `<script data-nv-snapshot-boot>` tag compiled from
/// `packages/backends/web/js/snapshot_boot.js` at build time via `oxc`, emitted right after the
/// mount element and BEFORE the module script fetches WASM:
/// 1. `?reset=1` clears stored snapshot + state keys and skips cached paint.
/// 2. Reads `nv:snap:<app>:v<ver>` synchronously from `localStorage` (only when matching
///    `nv:state:<app>:v<ver>` exists and header/UTF-16 slice lengths validate exactly).
/// 3. Injects `<style data-nv-base>` and `<style data-nv-ssr data-nv-hashes="...">`, sets the
///    mount's `innerHTML`, marks `data-nv-restored="1"`, and restores `.nv-s` scroll offsets.
#[cfg(feature = "ssr")]
pub fn snapshot_bootstrap_script_tag(mount_id: &str, app: SnapshotApp<'_>) -> String {
    let mount = sanitize_js_single_quoted(mount_id);
    let (slug, ver) = match app {
        SnapshotApp::Static {
            slug,
            schema_version,
        } => (
            format!("'{}'", sanitize_js_single_quoted(slug)),
            format!("'{schema_version}'"),
        ),
        SnapshotApp::FromMountAttributes => ("''".to_owned(), "''".to_owned()),
    };
    format!(
        "<script data-nv-snapshot-boot>({SNAPSHOT_BOOT_FN})('{mount}','{magic}',{slug},{ver});</script>",
        magic = SNAPSHOT_ENVELOPE_MAGIC,
    )
}

/// Emits both `<script data-nv-snapshot-boot>` and the page-scope `<script data-nv-replay>`
/// bound to `mount_id`, so a page's root NV app gets 0ms cached snapshot paint AND
/// pre-hydration event capture.
#[cfg(feature = "ssr")]
pub fn snapshot_and_replay_script_tags(mount_id: &str, app: SnapshotApp<'_>) -> String {
    let boot = snapshot_bootstrap_script_tag(mount_id, app);
    let replay = pre_hydration_replay_script_tag(mount_id, ReplayScope::Page);
    format!("{boot}\n{replay}")
}

#[cfg(feature = "ssr")]
fn sanitize_js_single_quoted(raw: &str) -> String {
    raw.chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        .collect()
}

/// Returns the versioned `localStorage` key for an app's frame snapshot.
pub fn snapshot_storage_key(app_slug: &str, schema_version: u32) -> String {
    format!("{SNAPSHOT_KEY_PREFIX}{app_slug}:v{schema_version}")
}

/// Returns the versioned `localStorage` key for an app's binary state blob.
pub fn state_storage_key(app_slug: &str, schema_version: u32) -> String {
    format!("{STATE_KEY_PREFIX}{app_slug}:v{schema_version}")
}

/// Returns the `localStorage` key tracking the active schema version for `app_slug`.
pub fn schema_version_key(app_slug: &str) -> String {
    format!("{SCHEMA_KEY_PREFIX}{app_slug}")
}

/// Returns `true` if a URL query string (with or without leading `?`) contains `reset=1`.
pub fn query_has_reset_param(search: &str) -> bool {
    let trimmed = search.trim_start_matches('?');
    trimmed.split('&').any(|pair| {
        pair.split_once('=')
            .is_some_and(|(k, v)| k == "reset" && v == "1")
    })
}

/// Errors returned by [`WebSnapshotStore`] write operations (never panics on quota exhaustion).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SnapshotError {
    /// Encoded snapshot or state payload exceeded the configured byte limit.
    SizeLimitExceeded {
        /// Actual encoded byte length.
        bytes: usize,
        /// Configured maximum byte limit.
        limit: usize,
    },
    /// Backing storage rejected the write due to quota exhaustion.
    StorageQuotaExceeded,
    /// Backing storage API is unavailable in the current environment.
    StorageUnavailable,
}

impl fmt::Display for SnapshotError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SizeLimitExceeded { bytes, limit } => {
                write!(f, "snapshot size {bytes} exceeds limit {limit}")
            }
            Self::StorageQuotaExceeded => write!(f, "browser storage quota exceeded"),
            Self::StorageUnavailable => write!(f, "browser storage unavailable"),
        }
    }
}

impl std::error::Error for SnapshotError {}

/// Cached Frame-0 HTML/CSS + optional `.nv-s` scroll offsets persisted for 0ms pre-WASM paint.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebSnapshotPayload {
    /// Persisted schema version number.
    pub schema_version: u32,
    /// Deterministic XXH64 structural tree hash (`data-nv-ssr-hash`).
    pub root_hash: u64,
    /// Base reset CSS emitted into `<style data-nv-base>`.
    pub base_css: String,
    /// Structural/state/media CSS emitted into `<style data-nv-ssr>`.
    pub style_css: String,
    /// Deduplicated CSS rule class hashes for hydration seeding.
    pub rule_hashes: Vec<String>,
    /// Pre-rendered HTML body fragment.
    pub html: String,
    /// Optional `(scroll_view_index, scroll_top_px)` pairs for `.nv-s` containers in DOM order.
    pub scroll_offsets: Vec<(u32, u32)>,
}

#[cfg(feature = "ssr")]
impl WebSnapshotPayload {
    /// Builds a persistable snapshot payload from an [`SsrOutput`].
    pub fn from_ssr(
        ssr: &SsrOutput,
        schema_version: u32,
        scroll_offsets: Vec<(u32, u32)>,
    ) -> Self {
        Self {
            schema_version,
            root_hash: ssr.root_hash,
            base_css: ssr.base_css.to_owned(),
            style_css: ssr.style_css.clone(),
            rule_hashes: ssr.rule_hashes.clone(),
            html: ssr.html.clone(),
            scroll_offsets,
        }
    }

    /// Converts this snapshot back into an [`SsrOutput`] for headless native hydration tests.
    pub fn to_ssr_output(&self) -> SsrOutput {
        SsrOutput {
            base_css: NV_BASE_RESET_CSS,
            style_css: self.style_css.clone(),
            rule_hashes: self.rule_hashes.clone(),
            html: self.html.clone(),
            root_hash: self.root_hash,
            discovered_islands: Vec::new(),
        }
    }
}

impl WebBackend {
    /// Computes a deterministic XXH64 structural hash of `store` for `data-nv-ssr-hash`.
    pub fn compute_ssr_tree_hash(&self, store: &NodeStore) -> u64 {
        let mut hash = Xxh64Hasher::new(0);
        let mut stack: Vec<(NodeId, bool)> = vec![(NodeId::ROOT, true)];
        while let Some((id, enter)) = stack.pop() {
            if !enter {
                hash.update(&[0xFF]);
                continue;
            }
            if !store.is_live(id) {
                continue;
            }
            let (tag, _) = self.renderer.registry().resolve_tag(store, id);
            hash.update(&id.raw().to_le_bytes());
            hash.update(tag.as_bytes());
            if let Some(t) = store.try_row::<TextContent>(id) {
                hash.update(t.text().as_bytes());
            }
            stack.push((id, false));
            for &cid in store.children(id).iter().rev() {
                stack.push((cid, true));
            }
        }
        hash.digest()
    }
}

/// Abstract key-value backing store for [`WebSnapshotStore`] (`localStorage` on `wasm32`,
/// [`MemorySnapshotStorage`] in native tests).
pub trait SnapshotStorage {
    /// Reads the stored string value for `key`, if present.
    fn get(&self, key: &str) -> Option<String>;
    /// Writes `value` under `key`, returning an error on quota exhaustion.
    fn set(&mut self, key: &str, value: &str) -> Result<(), SnapshotError>;
    /// Deletes the entry at `key` if present.
    fn remove(&mut self, key: &str);
    /// Deletes all entries whose keys begin with `prefix`.
    fn remove_prefix(&mut self, prefix: &str);
    /// Deletes all entries beginning with `prefix` except `keep_key`.
    fn remove_prefix_except(&mut self, _prefix: &str, _keep_key: &str) {}
}

/// Deterministic in-memory [`SnapshotStorage`] with optional total byte quota for unit tests.
#[derive(Debug, Clone, Default)]
pub struct MemorySnapshotStorage {
    entries: BTreeMap<String, String>,
    quota_bytes: Option<usize>,
}

impl MemorySnapshotStorage {
    /// Creates an unbounded in-memory snapshot storage.
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates an in-memory snapshot storage enforcing a total `quota_bytes` ceiling.
    pub fn with_quota_bytes(quota_bytes: usize) -> Self {
        Self {
            entries: BTreeMap::new(),
            quota_bytes: Some(quota_bytes),
        }
    }

    /// Returns the number of stored key-value entries.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` when no entries are stored.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Iterates over all stored keys in sorted order.
    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.entries.keys().map(String::as_str)
    }

    /// Returns a reference to the underlying map of stored entries.
    pub fn raw_entries(&self) -> &BTreeMap<String, String> {
        &self.entries
    }
}

impl SnapshotStorage for MemorySnapshotStorage {
    fn get(&self, key: &str) -> Option<String> {
        self.entries.get(key).cloned()
    }

    fn set(&mut self, key: &str, value: &str) -> Result<(), SnapshotError> {
        if let Some(quota) = self.quota_bytes {
            let current: usize = self
                .entries
                .iter()
                .filter(|(k, _)| k.as_str() != key)
                .map(|(k, v)| k.len() + v.len())
                .sum();
            if current + key.len() + value.len() > quota {
                return Err(SnapshotError::StorageQuotaExceeded);
            }
        }
        self.entries.insert(key.to_owned(), value.to_owned());
        Ok(())
    }

    fn remove(&mut self, key: &str) {
        self.entries.remove(key);
    }

    fn remove_prefix(&mut self, prefix: &str) {
        self.entries.retain(|k, _| !k.starts_with(prefix));
    }

    fn remove_prefix_except(&mut self, prefix: &str, keep_key: &str) {
        self.entries
            .retain(|k, _| !k.starts_with(prefix) || k.as_str() == keep_key);
    }
}

/// Browser `window.localStorage` adapter for `wasm32`, catching `QuotaExceededError` cleanly.
#[cfg(target_arch = "wasm32")]
pub struct BrowserLocalStorage {
    storage: web_sys::Storage,
}

#[cfg(target_arch = "wasm32")]
impl BrowserLocalStorage {
    /// Opens `window.localStorage` if accessible in the current browser context.
    pub fn open() -> Option<Self> {
        let storage = web_sys::window()?.local_storage().ok()??;
        Some(Self { storage })
    }
}

#[cfg(target_arch = "wasm32")]
impl SnapshotStorage for BrowserLocalStorage {
    fn get(&self, key: &str) -> Option<String> {
        self.storage.get_item(key).ok().flatten()
    }

    fn set(&mut self, key: &str, value: &str) -> Result<(), SnapshotError> {
        self.storage
            .set_item(key, value)
            .map_err(|_| SnapshotError::StorageQuotaExceeded)
    }

    fn remove(&mut self, key: &str) {
        let _ = self.storage.remove_item(key);
    }

    fn remove_prefix(&mut self, prefix: &str) {
        self.remove_prefix_except(prefix, "");
    }

    fn remove_prefix_except(&mut self, prefix: &str, keep_key: &str) {
        let len = self.storage.length().unwrap_or(0);
        let mut to_remove = Vec::new();
        for i in 0..len {
            if let Ok(Some(k)) = self.storage.key(i)
                && k.starts_with(prefix)
                && k != keep_key
            {
                to_remove.push(k);
            }
        }
        for k in to_remove {
            let _ = self.storage.remove_item(&k);
        }
    }
}

/// Versioned, quota-safe 0ms snapshot + binary state store keyed by `(app_slug, schema_version)`.
pub struct WebSnapshotStore<S: SnapshotStorage> {
    app_slug: String,
    schema_version: u32,
    max_snapshot_bytes: usize,
    max_state_bytes: usize,
    storage: S,
}

impl<S: SnapshotStorage> WebSnapshotStore<S> {
    /// Creates a new snapshot store for `(app_slug, schema_version)` using default size limits.
    pub fn new(storage: S, app_slug: impl Into<String>, schema_version: u32) -> Self {
        Self {
            app_slug: app_slug.into(),
            schema_version,
            max_snapshot_bytes: DEFAULT_MAX_SNAPSHOT_BYTES,
            max_state_bytes: DEFAULT_MAX_STATE_BYTES,
            storage,
        }
    }

    /// Overrides the maximum permitted encoded byte sizes for frame snapshots and binary state.
    pub fn with_limits(mut self, max_snapshot_bytes: usize, max_state_bytes: usize) -> Self {
        self.max_snapshot_bytes = max_snapshot_bytes;
        self.max_state_bytes = max_state_bytes;
        self
    }

    /// Returns the configured app persistence slug.
    #[inline]
    pub fn app_slug(&self) -> &str {
        &self.app_slug
    }

    /// Returns the active schema version number.
    #[inline]
    pub fn schema_version(&self) -> u32 {
        self.schema_version
    }

    /// Returns a shared reference to the backing [`SnapshotStorage`].
    #[inline]
    pub fn storage(&self) -> &S {
        &self.storage
    }

    /// Returns a mutable reference to the backing [`SnapshotStorage`].
    #[inline]
    pub fn storage_mut(&mut self) -> &mut S {
        &mut self.storage
    }

    /// Returns the storage key used for this store's Frame-0 HTML/CSS snapshot.
    pub fn frame_key(&self) -> String {
        snapshot_storage_key(&self.app_slug, self.schema_version)
    }

    /// Returns the storage key used for this store's binary state blob.
    pub fn state_key(&self) -> String {
        state_storage_key(&self.app_slug, self.schema_version)
    }

    /// Returns the storage key recording the active schema version for `app_slug`.
    pub fn schema_key(&self) -> String {
        schema_version_key(&self.app_slug)
    }

    /// Persists a Frame-0 [`WebSnapshotPayload`] with size and quota guards, pruning stale schema
    /// versions for `app_slug` and recording the active `nv:schema:<slug>` version marker.
    pub fn save_frame(&mut self, payload: &WebSnapshotPayload) -> Result<usize, SnapshotError> {
        let encoded = payload.encode_envelope();
        if encoded.len() > self.max_snapshot_bytes {
            return Err(SnapshotError::SizeLimitExceeded {
                bytes: encoded.len(),
                limit: self.max_snapshot_bytes,
            });
        }
        let key = self.frame_key();
        let snap_prefix = format!("{SNAPSHOT_KEY_PREFIX}{}:", self.app_slug);
        self.storage.remove_prefix_except(&snap_prefix, &key);
        self.storage.set(&key, &encoded)?;
        let _ = self
            .storage
            .set(&self.schema_key(), &self.schema_version.to_string());
        Ok(encoded.len())
    }

    /// Loads and validates the stored Frame-0 [`WebSnapshotPayload`]; returns `None` on missing,
    /// corrupt, truncated, or schema-mismatched data.
    pub fn load_frame(&self) -> Option<WebSnapshotPayload> {
        let raw = self.storage.get(&self.frame_key())?;
        WebSnapshotPayload::decode_envelope(&raw, self.schema_version)
    }

    /// Persists binary application state bytes wrapped in a versioned `NV_WEB_STATE` base64
    /// envelope, pruning stale schema versions and updating the active `nv:schema:<slug>` marker.
    pub fn save_state(&mut self, state_bytes: &[u8]) -> Result<usize, SnapshotError> {
        let encoded = encode_state_envelope(self.schema_version, state_bytes);
        if encoded.len() > self.max_state_bytes {
            return Err(SnapshotError::SizeLimitExceeded {
                bytes: encoded.len(),
                limit: self.max_state_bytes,
            });
        }
        let key = self.state_key();
        let state_prefix = format!("{STATE_KEY_PREFIX}{}:", self.app_slug);
        self.storage.remove_prefix_except(&state_prefix, &key);
        self.storage.set(&key, &encoded)?;
        let _ = self
            .storage
            .set(&self.schema_key(), &self.schema_version.to_string());
        Ok(encoded.len())
    }

    /// Loads and validates persisted binary state bytes for `(app_slug, schema_version)`.
    pub fn load_state(&self) -> Option<Vec<u8>> {
        let raw = self.storage.get(&self.state_key())?;
        decode_state_envelope(&raw, self.schema_version)
    }

    /// Atomically persists both binary state and Frame-0 HTML/CSS snapshot.
    ///
    /// Writes state first and removes any stale frame snapshot if either write fails, guaranteeing
    /// Layer 1 never paints an HTML frame whose binary state failed to persist.
    pub fn save_all(
        &mut self,
        payload: &WebSnapshotPayload,
        state_bytes: &[u8],
    ) -> Result<(usize, usize), SnapshotError> {
        let state_len = match self.save_state(state_bytes) {
            Ok(len) => len,
            Err(err) => {
                self.storage.remove(&self.frame_key());
                return Err(err);
            }
        };
        match self.save_frame(payload) {
            Ok(frame_len) => Ok((frame_len, state_len)),
            Err(err) => {
                self.storage.remove(&self.frame_key());
                Err(err)
            }
        }
    }

    /// Clears every snapshot and state entry for `app_slug` across all schema versions.
    pub fn clear(&mut self) {
        let snap_prefix = format!("{SNAPSHOT_KEY_PREFIX}{}:", self.app_slug);
        let state_prefix = format!("{STATE_KEY_PREFIX}{}:", self.app_slug);
        self.storage.remove_prefix(&snap_prefix);
        self.storage.remove_prefix(&state_prefix);
        self.storage.remove(&self.schema_key());
    }

    /// If `search` contains `?reset=1`, clears stored snapshot + state entries and returns `true`.
    pub fn handle_url_query(&mut self, search: &str) -> bool {
        if query_has_reset_param(search) {
            self.clear();
            true
        } else {
            false
        }
    }
}

#[cfg(target_arch = "wasm32")]
impl WebSnapshotStore<BrowserLocalStorage> {
    /// Opens a browser `localStorage`-backed store for `(app_slug, schema_version)`.
    pub fn browser(app_slug: impl Into<String>, schema_version: u32) -> Option<Self> {
        let storage = BrowserLocalStorage::open()?;
        Some(Self::new(storage, app_slug, schema_version))
    }
}
