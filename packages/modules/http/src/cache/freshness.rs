//! `Cache-Control` directives and RFC 9111 §4.2 freshness arithmetic.

use crate::cache::date::parse_http_date_ms;
use crate::spec::HttpHeader;

#[derive(Default)]
pub(super) struct CacheControlDirectives {
    pub no_store: bool,
    pub no_cache: bool,
    pub max_age: Option<i64>,
}

pub(super) fn parse_cache_control(headers: &[HttpHeader]) -> CacheControlDirectives {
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

pub(super) fn compute_freshness_lifetime_ms(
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

pub(super) fn compute_initial_age_ms(
    headers: &[HttpHeader],
    requested_at_ms: i64,
    now_ms: i64,
) -> i64 {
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
