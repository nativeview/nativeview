//! RFC 9111 HTTP cache with in-memory LRU eviction, optional disk persistence, `Cache-Control`,
//! `ETag` / `If-None-Match` (`304 Not Modified`), `Last-Modified` / `If-Modified-Since`, and `Vary`.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use minicbor::{Decode, Encode};
use nativeview_hash::xxh64;

use crate::cache::http_date::parse_http_date_ms;
use crate::spec::{HttpCacheConfig, HttpCachePolicy, HttpHeader, HttpMethod, HttpRequest, HttpResponse};

#[derive(Debug, Clone, Encode, Decode)]
struct CachedHeader {
    #[n(0)]
    name: String,
    #[n(1)]
    value: String,
}

#[derive(Debug, Clone, Encode, Decode)]
struct CachedEntry {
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
    vary_headers: Vec<(String, String)>,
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
            + self.headers.iter().map(|h| h.name.len() + h.value.len()).sum::<usize>()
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

/// Thread-safe RFC 9111 HTTP response cache supporting in-memory and optional on-disk storage.
pub struct HttpCacheStore {
    config: HttpCacheConfig,
    disk_dir: Option<PathBuf>,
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
        if !is_cacheable_method(req) {
            return CacheLookup::Miss;
        }
        if matches!(
            effective_policy,
            HttpCachePolicy::ReloadIgnoringCache | HttpCachePolicy::NoStore
        ) {
            return CacheLookup::Miss;
        }
        let req_cc = parse_cache_control(&req.headers);
        if req_cc.no_store {
            return CacheLookup::Miss;
        }

        let key = cache_key(req);
        let now_ms = now_unix_ms();

        let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if !st.entries.contains_key(&key)
            && let Some(disk_entries) = self.load_disk_key(&key)
        {
            let added: usize = disk_entries.iter().map(CachedEntry::byte_size).sum();
            st.entries.insert(key.clone(), disk_entries);
            st.total_bytes = st.total_bytes.saturating_add(added);
        }

        let next_seq = st.access_seq;
        st.access_seq = st.access_seq.wrapping_add(1);

        let Some(variants) = st.entries.get_mut(&key) else {
            return CacheLookup::Miss;
        };
        let Some(entry) = variants.iter_mut().find(|e| e.matches_vary(&req.headers)) else {
            return CacheLookup::Miss;
        };
        entry.last_access_seq = next_seq;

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

    /// Invalidates cached entries for `url` when an unsafe method (`POST`/`PUT`/`PATCH`/`DELETE`) succeeds.
    pub fn invalidate_url(&self, url: &str) {
        let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        for prefix in ["GET ", "HEAD "] {
            let key = format!("{prefix}{url}");
            if let Some(removed) = st.entries.remove(&key) {
                let bytes: usize = removed.iter().map(CachedEntry::byte_size).sum();
                st.total_bytes = st.total_bytes.saturating_sub(bytes);
            }
            self.remove_disk_key(&key);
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
        if !is_cacheable_method(req) {
            if (200..400).contains(&resp.status) {
                self.invalidate_url(&req.url);
            }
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
        let req_cc = parse_cache_control(&req.headers);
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
                    let lower = tok.to_ascii_lowercase();
                    if !vary_names.contains(&lower) {
                        vary_names.push(lower);
                    }
                }
            }
        }
        vary_names.sort();
        let vary_headers: Vec<(String, String)> = vary_names
            .iter()
            .map(|name| (name.clone(), joined_header_value(&req.headers, name)))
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

        let entry = CachedEntry {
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
        let entry_bytes = entry.byte_size();

        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let st = &mut *guard;
        let seq = st.access_seq;
        st.access_seq = st.access_seq.wrapping_add(1);
        let mut entry = entry;
        entry.last_access_seq = seq;

        let mem_cap = usize::try_from(self.config.memory_capacity_bytes).unwrap_or(usize::MAX);
        if mem_cap > 0 && entry_bytes <= mem_cap {
            let variants = st.entries.entry(key.clone()).or_default();
            if let Some(pos) = variants
                .iter()
                .position(|existing| existing.vary_headers == entry.vary_headers)
            {
                let old_bytes = variants[pos].byte_size();
                st.total_bytes = st.total_bytes.saturating_sub(old_bytes);
                variants[pos] = entry.clone();
            } else {
                variants.push(entry.clone());
            }
            st.total_bytes = st.total_bytes.saturating_add(entry_bytes);
            evict_lru_to_cap(st, mem_cap);
        }

        if let Some(variants) = st.entries.get(&key) {
            self.save_disk_key(&key, variants);
        } else if self.disk_dir.is_some() {
            self.save_disk_key(&key, &[entry]);
        }
    }

    /// Merges headers from a `304 Not Modified` response into `stale` and refreshes the cache entry.
    pub fn apply_not_modified(
        &self,
        req: &HttpRequest,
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
        self.store(req, &stale, requested_at_ms, effective_policy);
        stale
    }

    /// Removes all in-memory and on-disk cached entries.
    pub fn clear(&self) {
        {
            let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            st.entries.clear();
            st.total_bytes = 0;
        }
        if let Some(ref dir) = self.disk_dir
            && let Ok(rd) = std::fs::read_dir(dir)
        {
            for entry in rd.flatten() {
                let p = entry.path();
                if p.extension().is_some_and(|e| e == "nvcache") {
                    let _ = std::fs::remove_file(p);
                }
            }
        }
    }

    fn disk_path_for(&self, key: &str) -> Option<PathBuf> {
        let dir = self.disk_dir.as_ref()?;
        let hash = xxh64(key.as_bytes(), 0x4E56_4341_4348_4531);
        Some(dir.join(format!("{hash:016x}.nvcache")))
    }

    fn load_disk_key(&self, key: &str) -> Option<Vec<CachedEntry>> {
        let path = self.disk_path_for(key)?;
        let bytes = std::fs::read(path).ok()?;
        minicbor::decode::<Vec<CachedEntry>>(&bytes).ok()
    }

    fn save_disk_key(&self, key: &str, entries: &[CachedEntry]) {
        let Some(path) = self.disk_path_for(key) else {
            return;
        };
        let Ok(encoded) = minicbor::to_vec(entries) else {
            return;
        };
        if encoded.len() as u64 > self.config.disk_capacity_bytes {
            return;
        }
        let tmp = path.with_extension("nvcache.tmp");
        if std::fs::write(&tmp, &encoded).is_ok() {
            let _ = std::fs::rename(&tmp, &path);
        }
    }

    fn remove_disk_key(&self, key: &str) {
        if let Some(path) = self.disk_path_for(key) {
            let _ = std::fs::remove_file(path);
        }
    }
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

#[derive(Default)]
struct CacheControlDirectives {
    no_store: bool,
    no_cache: bool,
    max_age: Option<i64>,
}

fn parse_cache_control(headers: &[HttpHeader]) -> CacheControlDirectives {
    let mut out = CacheControlDirectives::default();
    for h in headers {
        if !h.name.eq_ignore_ascii_case("cache-control") {
            continue;
        }
        for raw_dir in h.value.split(',') {
            let dir = raw_dir.trim();
            if dir.is_empty() {
                continue;
            }
            let (name, val) = dir.split_once('=').unwrap_or((dir, ""));
            let name = name.trim();
            if name.eq_ignore_ascii_case("no-store") {
                out.no_store = true;
            } else if name.eq_ignore_ascii_case("no-cache") {
                out.no_cache = true;
            } else if name.eq_ignore_ascii_case("max-age") {
                let cleaned = val.trim().trim_matches('"');
                if let Ok(secs) = cleaned.parse::<i64>() {
                    out.max_age = Some(secs.max(0));
                }
            }
        }
    }
    out
}

fn compute_freshness_lifetime_ms(
    headers: &[HttpHeader],
    cc: &CacheControlDirectives,
    now_ms: i64,
) -> i64 {
    if let Some(secs) = cc.max_age {
        return secs.saturating_mul(1000);
    }
    let expires_ms = headers
        .iter()
        .find(|h| h.name.eq_ignore_ascii_case("expires"))
        .and_then(|h| parse_http_date_ms(&h.value));
    if let Some(exp) = expires_ms {
        let base_ms = headers
            .iter()
            .find(|h| h.name.eq_ignore_ascii_case("date"))
            .and_then(|h| parse_http_date_ms(&h.value))
            .unwrap_or(now_ms);
        return exp.saturating_sub(base_ms).max(0);
    }
    0
}

fn compute_initial_age_ms(headers: &[HttpHeader], requested_at_ms: i64, now_ms: i64) -> i64 {
    let apparent_age = headers
        .iter()
        .find(|h| h.name.eq_ignore_ascii_case("date"))
        .and_then(|h| parse_http_date_ms(&h.value))
        .map_or(0, |date_ms| now_ms.saturating_sub(date_ms).max(0));
    let age_val_ms = headers
        .iter()
        .find(|h| h.name.eq_ignore_ascii_case("age"))
        .and_then(|h| h.value.trim().parse::<i64>().ok())
        .map_or(0, |s| s.max(0).saturating_mul(1000));
    let response_delay = now_ms.saturating_sub(requested_at_ms).max(0);
    apparent_age.max(age_val_ms.saturating_add(response_delay))
}

fn is_cacheable_method(req: &HttpRequest) -> bool {
    if let Some(ref custom) = req.custom_method {
        custom.eq_ignore_ascii_case("GET") || custom.eq_ignore_ascii_case("HEAD")
    } else {
        matches!(req.method, HttpMethod::Get | HttpMethod::Head)
    }
}

fn is_cacheable_status(status: u16) -> bool {
    matches!(status, 200 | 203 | 204 | 206 | 300 | 301 | 404 | 405 | 410 | 414 | 501)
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
