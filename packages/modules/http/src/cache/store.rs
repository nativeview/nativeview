//! RFC 9111 HTTP cache with in-memory LRU eviction, optional disk persistence, `Cache-Control`,
//! `ETag` / `If-None-Match` (`304 Not Modified`), `Last-Modified` / `If-Modified-Since`, and `Vary`.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::AtomicU64;
use std::time::{SystemTime, UNIX_EPOCH};

use minicbor::{Decode, Encode};

use crate::cache::disk::{clear_disk_dir, load_disk_key, remove_disk_key, upsert_disk_entry};
use crate::cache::freshness::{
    CacheControlDirectives, compute_freshness_lifetime_ms, compute_initial_age_ms,
    parse_cache_control,
};
use crate::spec::{
    HttpCacheConfig, HttpCachePolicy, HttpHeader, HttpMethod, HttpRequest, HttpResponse,
};

#[derive(Debug, Clone, Encode, Decode)]
pub(super) struct CachedHeader {
    #[n(0)]
    name: String,
    #[n(1)]
    value: String,
}

#[derive(Debug, Clone, Encode, Decode)]
pub(super) struct CachedEntry {
    #[n(0)]
    status: u16,
    #[n(1)]
    headers: Vec<CachedHeader>,
    #[n(2)]
    body: Vec<u8>,
    #[n(3)]
    final_url: String,
    #[n(4)]
    etag: Option<String>,
    #[n(5)]
    last_modified: Option<String>,
    #[n(6)]
    pub(super) vary_headers: Vec<(String, String)>,
    #[n(7)]
    stored_at_ms: i64,
    #[n(8)]
    expires_at_ms: i64,
    #[n(9)]
    must_revalidate: bool,
    #[n(10)]
    last_access_seq: u64,
}

impl CachedEntry {
    fn byte_size(&self) -> usize {
        self.body.len()
            + self.final_url.len()
            + self
                .headers
                .iter()
                .map(|h| h.name.len() + h.value.len())
                .sum::<usize>()
    }

    fn is_fresh(&self, now_ms: i64) -> bool {
        !self.must_revalidate && now_ms >= self.stored_at_ms && now_ms < self.expires_at_ms
    }

    fn matches_vary(&self, req_headers: &[HttpHeader]) -> bool {
        for (name, expected) in &self.vary_headers {
            let actual = joined_header_value(req_headers, name);
            if actual != *expected {
                return false;
            }
        }
        true
    }

    fn to_response(&self) -> HttpResponse {
        HttpResponse {
            status: self.status,
            headers: self
                .headers
                .iter()
                .map(|h| HttpHeader {
                    name: h.name.clone(),
                    value: h.value.clone(),
                })
                .collect(),
            body: self.body.clone(),
            final_url: self.final_url.clone(),
            protocol: crate::spec::HttpProtocol::Http11,
            metrics: None,
        }
    }
}

/// Result of consulting [`HttpCacheStore`] before dispatching an HTTP request.
#[derive(Debug, Clone)]
pub enum CacheLookup {
    /// No usable cached representation exists.
    Miss,
    /// Fresh cached response that can be served immediately without network I/O.
    Hit(HttpResponse),
    /// Stale or `no-cache` entry that should be revalidated conditionally via origin request.
    Revalidate {
        /// Stored response to serve if the origin replies `304 Not Modified`.
        stale: HttpResponse,
        /// Optional `ETag` value for `If-None-Match`.
        etag: Option<String>,
        /// Optional `Last-Modified` value for `If-Modified-Since`.
        last_modified: Option<String>,
    },
}

struct StoreInner {
    entries: HashMap<String, Vec<CachedEntry>>,
    total_bytes: usize,
    access_seq: u64,
}

impl StoreInner {
    fn next_access_seq(&mut self) -> u64 {
        let seq = self.access_seq;
        self.access_seq = seq.wrapping_add(1);
        seq
    }

    /// Replaces the variant `entry` stands for, keeping `entry` only when it fits in `cap`.
    fn put(&mut self, key: String, entry: CachedEntry, cap: usize) {
        let bytes = entry.byte_size();
        let fits = cap > 0 && bytes <= cap;
        if !fits && !self.entries.contains_key(&key) {
            return;
        }
        let variants = self.entries.entry(key.clone()).or_default();
        if let Some(pos) = variants
            .iter()
            .position(|existing| existing.vary_headers == entry.vary_headers)
        {
            let old = variants.swap_remove(pos);
            self.total_bytes = self.total_bytes.saturating_sub(old.byte_size());
        }
        if fits {
            variants.push(entry);
            self.total_bytes = self.total_bytes.saturating_add(bytes);
            evict_lru_to_cap(self, cap);
        } else if variants.is_empty() {
            self.entries.remove(&key);
        }
    }
}

/// Thread-safe RFC 9111 HTTP response cache supporting in-memory and optional on-disk storage.
pub struct HttpCacheStore {
    config: HttpCacheConfig,
    disk_dir: Option<PathBuf>,
    disk_lock: Mutex<()>,
    tmp_nonce: AtomicU64,
    inner: Mutex<StoreInner>,
}

impl core::fmt::Debug for HttpCacheStore {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        f.debug_struct("HttpCacheStore")
            .field("policy", &self.config.policy)
            .field("keys", &st.entries.len())
            .field("total_bytes", &st.total_bytes)
            .finish()
    }
}

impl HttpCacheStore {
    /// Creates an [`HttpCacheStore`] from `config`.
    #[must_use]
    pub fn new(config: HttpCacheConfig) -> Self {
        let disk_dir = if config.disk_capacity_bytes > 0 {
            config.disk_path.as_ref().map(PathBuf::from)
        } else {
            None
        };
        if let Some(ref dir) = disk_dir {
            let _ = std::fs::create_dir_all(dir);
        }
        Self {
            config,
            disk_dir,
            disk_lock: Mutex::new(()),
            tmp_nonce: AtomicU64::new(1),
            inner: Mutex::new(StoreInner {
                entries: HashMap::new(),
                total_bytes: 0,
                access_seq: 1,
            }),
        }
    }

    /// Returns the default cache policy for this store.
    #[must_use]
    pub const fn default_policy(&self) -> HttpCachePolicy {
        self.config.policy
    }

    /// Looks up a cached response for `req` honoring `effective_policy` and `Vary` headers.
    pub fn lookup(&self, req: &HttpRequest, effective_policy: HttpCachePolicy) -> CacheLookup {
        self.lookup_with_headers(req, &req.headers, effective_policy)
    }

    /// Looks up a cached response using the effective outgoing request headers (including session
    /// default headers, jar `Cookie`, and `Accept-Encoding`) for accurate `Vary` matching.
    pub fn lookup_with_headers(
        &self,
        req: &HttpRequest,
        effective_headers: &[HttpHeader],
        effective_policy: HttpCachePolicy,
    ) -> CacheLookup {
        if !is_cacheable_method(req) || has_range_header(effective_headers) {
            return CacheLookup::Miss;
        }
        if matches!(
            effective_policy,
            HttpCachePolicy::ReloadIgnoringCache | HttpCachePolicy::NoStore
        ) {
            return CacheLookup::Miss;
        }
        let req_cc = parse_cache_control(effective_headers);
        if req_cc.no_store {
            return CacheLookup::Miss;
        }

        let key = cache_key(req);
        let now_ms = now_unix_ms();
        let mem_cap = usize::try_from(self.config.memory_capacity_bytes).unwrap_or(usize::MAX);

        // Fast-path in-memory lookup.
        let need_disk = {
            let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let next_seq = st.next_access_seq();
            if let Some(entry) = st
                .entries
                .get_mut(&key)
                .and_then(|list| list.iter_mut().find(|e| e.matches_vary(effective_headers)))
            {
                entry.last_access_seq = next_seq;
                return evaluate_entry(entry, &req_cc, effective_policy, now_ms);
            }
            self.disk_dir.is_some()
        };

        if !need_disk {
            return CacheLookup::Miss;
        }

        // Load from disk outside `self.inner` mutex.
        let disk_entries = {
            let _disk_guard = self.disk_lock.lock().unwrap_or_else(|e| e.into_inner());
            self.disk_dir
                .as_deref()
                .and_then(|dir| load_disk_key(dir, &key))
        };
        let Some(mut entry) = disk_entries
            .into_iter()
            .flatten()
            .find(|e| e.matches_vary(effective_headers))
        else {
            return CacheLookup::Miss;
        };
        let result = evaluate_entry(&entry, &req_cc, effective_policy, now_ms);
        let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        // A response stored while the disk was read is newer than what the disk returned.
        let superseded = st
            .entries
            .get(&key)
            .is_some_and(|list| list.iter().any(|e| e.vary_headers == entry.vary_headers));
        if !superseded {
            entry.last_access_seq = st.next_access_seq();
            st.put(key, entry, mem_cap);
        }
        result
    }

    /// Invalidates cached entries for `url` when an unsafe method (`POST`/`PUT`/`PATCH`/`DELETE`) succeeds.
    pub fn invalidate_url(&self, url: &str) {
        let keys = [format!("GET {url}"), format!("HEAD {url}")];
        {
            let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            for key in &keys {
                if let Some(removed) = st.entries.remove(key) {
                    let bytes: usize = removed.iter().map(CachedEntry::byte_size).sum();
                    st.total_bytes = st.total_bytes.saturating_sub(bytes);
                }
            }
        }
        if let Some(ref dir) = self.disk_dir {
            let _disk_guard = self.disk_lock.lock().unwrap_or_else(|e| e.into_inner());
            for key in &keys {
                remove_disk_key(dir, key);
            }
        }
    }

    /// Stores `resp` in the cache if RFC 9111 directives and `effective_policy` allow it.
    pub fn store(
        &self,
        req: &HttpRequest,
        resp: &HttpResponse,
        requested_at_ms: i64,
        effective_policy: HttpCachePolicy,
    ) {
        self.store_with_headers(req, &req.headers, resp, requested_at_ms, effective_policy);
    }

    /// Stores `resp` using the effective outgoing request headers for `Vary` calculation.
    pub fn store_with_headers(
        &self,
        req: &HttpRequest,
        effective_headers: &[HttpHeader],
        resp: &HttpResponse,
        requested_at_ms: i64,
        effective_policy: HttpCachePolicy,
    ) {
        if !is_cacheable_method(req) {
            if (200..400).contains(&resp.status) {
                self.invalidate_url(&req.url);
            }
            return;
        }
        if has_range_header(effective_headers) {
            return;
        }
        if effective_policy == HttpCachePolicy::NoStore {
            return;
        }
        if self.config.memory_capacity_bytes == 0 && self.disk_dir.is_none() {
            return;
        }
        if !is_cacheable_status(resp.status) {
            return;
        }
        let req_cc = parse_cache_control(effective_headers);
        let resp_cc = parse_cache_control(&resp.headers);
        if req_cc.no_store || resp_cc.no_store {
            return;
        }

        // Parse `Vary` header; `Vary: *` is uncacheable per RFC 9111 §4.1.
        let mut vary_names: Vec<String> = Vec::new();
        for h in &resp.headers {
            if h.name.eq_ignore_ascii_case("vary") {
                for raw_tok in h.value.split(',') {
                    let tok = raw_tok.trim();
                    if tok.is_empty() {
                        continue;
                    }
                    if tok == "*" {
                        return;
                    }
                    let lower = crate::url::lowercase_key(tok);
                    if !vary_names.contains(&lower) {
                        vary_names.push(lower);
                    }
                }
            }
        }
        vary_names.sort();
        let vary_headers: Vec<(String, String)> = vary_names
            .iter()
            .map(|name| (name.clone(), joined_header_value(effective_headers, name)))
            .collect();

        let etag = resp.header("etag").map(str::to_owned);
        let last_modified = resp.header("last-modified").map(str::to_owned);

        let now_ms = now_unix_ms();
        let lifetime_ms = compute_freshness_lifetime_ms(&resp.headers, &resp_cc, now_ms);
        let age_ms = compute_initial_age_ms(&resp.headers, requested_at_ms, now_ms);
        let remaining_ms = lifetime_ms.saturating_sub(age_ms);

        // Only store if it has positive freshness lifetime or validators for 304 revalidation.
        if remaining_ms == 0 && etag.is_none() && last_modified.is_none() {
            return;
        }

        let mut entry = CachedEntry {
            status: resp.status,
            headers: resp
                .headers
                .iter()
                .map(|h| CachedHeader {
                    name: h.name.clone(),
                    value: h.value.clone(),
                })
                .collect(),
            body: resp.body.clone(),
            final_url: resp.final_url.clone(),
            etag,
            last_modified,
            vary_headers,
            stored_at_ms: now_ms,
            expires_at_ms: now_ms.saturating_add(remaining_ms),
            must_revalidate: resp_cc.no_cache,
            last_access_seq: 0,
        };

        let key = cache_key(req);
        let mem_cap = usize::try_from(self.config.memory_capacity_bytes).unwrap_or(usize::MAX);
        let has_disk = self.disk_dir.is_some();

        let disk_entry: Option<CachedEntry> = {
            let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            entry.last_access_seq = st.next_access_seq();
            let for_disk = has_disk.then(|| entry.clone());
            st.put(key.clone(), entry, mem_cap);
            for_disk
        };

        if let (Some(dir), Some(disk_entry)) = (self.disk_dir.as_deref(), disk_entry) {
            let _disk_guard = self.disk_lock.lock().unwrap_or_else(|e| e.into_inner());
            upsert_disk_entry(
                dir,
                self.config.disk_capacity_bytes,
                &self.tmp_nonce,
                &key,
                disk_entry,
            );
        }
    }

    /// Merges headers from a `304 Not Modified` response into `stale` and refreshes the cache entry.
    pub fn apply_not_modified(
        &self,
        req: &HttpRequest,
        stale: HttpResponse,
        not_modified: &HttpResponse,
        requested_at_ms: i64,
        effective_policy: HttpCachePolicy,
    ) -> HttpResponse {
        self.apply_not_modified_with_headers(
            req,
            &req.headers,
            stale,
            not_modified,
            requested_at_ms,
            effective_policy,
        )
    }

    /// Merges headers from a `304 Not Modified` response into `stale` using effective request headers.
    pub fn apply_not_modified_with_headers(
        &self,
        req: &HttpRequest,
        effective_headers: &[HttpHeader],
        mut stale: HttpResponse,
        not_modified: &HttpResponse,
        requested_at_ms: i64,
        effective_policy: HttpCachePolicy,
    ) -> HttpResponse {
        for hdr in &not_modified.headers {
            stale
                .headers
                .retain(|existing| !existing.name.eq_ignore_ascii_case(&hdr.name));
        }
        stale.headers.extend(not_modified.headers.iter().cloned());
        self.store_with_headers(
            req,
            effective_headers,
            &stale,
            requested_at_ms,
            effective_policy,
        );
        stale
    }

    /// Removes all in-memory and on-disk cached entries.
    pub fn clear(&self) {
        {
            let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            st.entries.clear();
            st.total_bytes = 0;
        }
        if let Some(ref dir) = self.disk_dir {
            let _disk_guard = self.disk_lock.lock().unwrap_or_else(|e| e.into_inner());
            clear_disk_dir(dir);
        }
    }
}

fn evaluate_entry(
    entry: &CachedEntry,
    req_cc: &CacheControlDirectives,
    effective_policy: HttpCachePolicy,
    now_ms: i64,
) -> CacheLookup {
    match effective_policy {
        HttpCachePolicy::ReturnCacheElseLoad | HttpCachePolicy::ReturnCacheDontLoad => {
            return CacheLookup::Hit(entry.to_response());
        }
        _ => {}
    }

    let force_revalidate = req_cc.no_cache || req_cc.max_age == Some(0);
    if !force_revalidate && entry.is_fresh(now_ms) {
        return CacheLookup::Hit(entry.to_response());
    }

    if entry.etag.is_some() || entry.last_modified.is_some() {
        return CacheLookup::Revalidate {
            stale: entry.to_response(),
            etag: entry.etag.clone(),
            last_modified: entry.last_modified.clone(),
        };
    }
    CacheLookup::Miss
}

fn evict_lru_to_cap(st: &mut StoreInner, cap: usize) {
    while st.total_bytes > cap {
        let victim = st
            .entries
            .iter()
            .flat_map(|(k, list)| {
                list.iter()
                    .enumerate()
                    .map(move |(idx, e)| (k.clone(), idx, e.last_access_seq))
            })
            .min_by_key(|(_, _, seq)| *seq);
        let Some((key, idx, _)) = victim else {
            break;
        };
        if let Some(list) = st.entries.get_mut(&key) {
            let removed = list.swap_remove(idx);
            st.total_bytes = st.total_bytes.saturating_sub(removed.byte_size());
            if list.is_empty() {
                st.entries.remove(&key);
            }
        }
    }
}

fn has_range_header(headers: &[HttpHeader]) -> bool {
    headers.iter().any(|h| h.name.eq_ignore_ascii_case("range"))
}

pub(crate) fn is_cacheable_method(req: &HttpRequest) -> bool {
    if let Some(ref custom) = req.custom_method {
        custom.eq_ignore_ascii_case("GET") || custom.eq_ignore_ascii_case("HEAD")
    } else {
        matches!(req.method, HttpMethod::Get | HttpMethod::Head)
    }
}

fn is_cacheable_status(status: u16) -> bool {
    matches!(
        status,
        200 | 203 | 204 | 300 | 301 | 404 | 405 | 410 | 414 | 501
    )
}

fn cache_key(req: &HttpRequest) -> String {
    let m = req
        .custom_method
        .as_deref()
        .unwrap_or_else(|| req.method.as_str());
    format!("{} {}", m.to_ascii_uppercase(), req.url)
}

fn joined_header_value(headers: &[HttpHeader], name_lower: &str) -> String {
    let mut out = String::new();
    for h in headers {
        if h.name.eq_ignore_ascii_case(name_lower) {
            if !out.is_empty() {
                out.push_str(", ");
            }
            out.push_str(h.value.trim());
        }
    }
    out
}

pub(crate) fn now_unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}
