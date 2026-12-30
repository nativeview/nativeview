//! Buffered and streaming HTTP/1.1 request execution, redirect loops, and pool checkout.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::cache::CacheLookup;
use crate::cache::store::{is_cacheable_method, now_unix_ms};
use crate::error::HttpError;
use crate::framing::{ContentEncoding, ExchangeParams, IoGuard, classify_response_body};
use crate::session::metrics::MetricsTracker;
use crate::spec::{HttpCachePolicy, HttpHeader, HttpRequest, HttpResponse, HttpResponseHead};
use crate::ssrf::validate_scheme_for_host;
use crate::streaming::body::{PreparedBody, UploadChunkChannel};
use crate::streaming::reader::{BodyLimits, HttpResponseStream};
use crate::url::{ParsedUrl, is_sensitive_redirect_header, parse_url, resolve_redirect};

use super::{ExchangeKind, HttpClient};

impl HttpClient {
    pub(crate) fn execute_buffered<'a>(
        &self,
        req: &HttpRequest,
        cancel: &AtomicBool,
        kind: ExchangeKind,
        mut on_upload_progress: Option<&'a mut (dyn FnMut(u64, Option<u64>) + 'a)>,
    ) -> Result<HttpResponse, HttpError> {
        if cancel.load(Ordering::Relaxed) {
            return Err(HttpError::Cancelled);
        }

        let mut metrics = MetricsTracker::new();
        let requested_at_ms = now_unix_ms();

        let timeouts = self.resolve_timeouts(req, kind);
        let guard = IoGuard {
            cancel,
            deadline: timeouts.deadline,
            idle_timeout: timeouts.head_idle,
            paused: None,
        };
        let hard_cap = self.config.max_response_bytes;
        let max_bytes = if req.max_response_bytes == 0 {
            hard_cap
        } else {
            (req.max_response_bytes as usize).min(hard_cap)
        };
        let (follow_redirects, max_redirects) = self.resolve_redirect_policy(req);

        let mut current = parse_url(&req.url, self.config.max_url_bytes)?;
        let method_owned = self.resolve_method(req)?;
        let mut headers = self.prepare_request_headers(req, &current)?;

        let cache_policy = self.effective_cache_policy(req);
        let cache_req_headers = self.cache_request_headers(&headers, &current);

        let mut revalidation_stale: Option<HttpResponse> = None;
        let mut injected_if_none_match = false;
        let mut injected_if_modified_since = false;
        if let Some(ref cache) = self.cache {
            let cached = cache.lookup_with_headers(req, &cache_req_headers, cache_policy);
            match terminal_cache_entry(cached, follow_redirects) {
                CacheLookup::Hit(mut cached) => {
                    let dec_len = cached.body.len() as u64;
                    cached.metrics = Some(metrics.finish(0, dec_len, true));
                    return Ok(cached);
                }
                CacheLookup::Revalidate {
                    stale,
                    etag,
                    last_modified,
                } => {
                    if let Some(et) = etag
                        && !headers
                            .iter()
                            .any(|h| h.name.eq_ignore_ascii_case("if-none-match"))
                    {
                        headers.push(HttpHeader {
                            name: "If-None-Match".to_owned(),
                            value: et,
                        });
                        injected_if_none_match = true;
                    }
                    if let Some(lm) = last_modified
                        && !headers
                            .iter()
                            .any(|h| h.name.eq_ignore_ascii_case("if-modified-since"))
                    {
                        headers.push(HttpHeader {
                            name: "If-Modified-Since".to_owned(),
                            value: lm,
                        });
                        injected_if_modified_since = true;
                    }
                    revalidation_stale = Some(stale);
                }
                CacheLookup::Miss => {
                    if cache_policy == HttpCachePolicy::ReturnCacheDontLoad {
                        return Err(HttpError::Unavailable(
                            "HTTP cache miss under ReturnCacheDontLoad".into(),
                        ));
                    }
                }
            }
        } else if cache_policy == HttpCachePolicy::ReturnCacheDontLoad {
            return Err(HttpError::Unavailable(
                "HTTP cache disabled under ReturnCacheDontLoad".into(),
            ));
        }

        let mut method_str = method_owned;
        let mut prepared_body = PreparedBody::prepare(&req.body, req.body_source.as_ref(), None)?;
        let keep_alive_enabled = self.config.pool_max_idle_per_host > 0;

        for hop in 0..=max_redirects {
            if cancel.load(Ordering::Acquire) {
                return Err(HttpError::Cancelled);
            }
            #[cfg(not(feature = "https"))]
            if current.is_https && self.platform.is_none() {
                return Err(HttpError::UnsupportedHttps);
            }

            let mut hop_headers = headers.clone();
            self.attach_cookies_for_hop(&current, &mut hop_headers);

            let proxy = self.select_proxy(&current, guard)?;
            metrics.set_proxy_used(proxy.is_some());
            let is_head = method_str.eq_ignore_ascii_case("HEAD");
            let params = ExchangeParams {
                method_str: &method_str,
                is_head,
                parsed: &current,
                proxy: proxy.as_ref(),
                headers: &hop_headers,
                body: &prepared_body,
                user_agent: &self.config.user_agent,
                accept_compressed: self.config.accept_compressed,
                follow_redirects,
                keep_alive: keep_alive_enabled,
                max_bytes,
                guard,
            };

            let (raw, authenticated) = self.hop_buffered(
                &params,
                timeouts.connect,
                &mut metrics,
                on_upload_progress.as_mut().map(|f| &mut **f as _),
            )?;

            if let Some(ref jar) = self.cookies {
                jar.store_response_headers(&current, &raw.headers);
            }

            if follow_redirects && crate::policy::is_redirect(raw.status) {
                let next = self.redirect_target(&current, &raw.headers, hop, max_redirects)?;
                if revalidation_stale.take().is_some() {
                    if injected_if_none_match {
                        headers.retain(|h| !h.name.eq_ignore_ascii_case("if-none-match"));
                        injected_if_none_match = false;
                    }
                    if injected_if_modified_since {
                        headers.retain(|h| !h.name.eq_ignore_ascii_case("if-modified-since"));
                        injected_if_modified_since = false;
                    }
                }
                apply_redirect_mutation(
                    raw.status,
                    is_head,
                    &current,
                    &next,
                    &mut method_str,
                    &mut prepared_body,
                    &mut headers,
                )?;
                current = next;
                continue;
            }

            if !authenticated
                && raw.status == 304
                && let (Some(stale), Some(cache)) = (revalidation_stale.take(), self.cache.as_ref())
            {
                let not_mod = HttpResponse {
                    status: 304,
                    headers: raw.headers,
                    body: Vec::new(),
                    final_url: current.to_url_string(),
                    protocol: raw.protocol,
                    metrics: None,
                };
                let mut merged = cache.apply_not_modified_with_headers(
                    req,
                    &cache_req_headers,
                    stale,
                    &not_mod,
                    requested_at_ms,
                    cache_policy,
                );
                let dec_len = merged.body.len() as u64;
                merged.protocol = raw.protocol;
                merged.metrics = Some(metrics.finish(raw.response_wire_bytes, dec_len, true));
                return Ok(merged);
            }

            let decoded_len = raw.body.len() as u64;
            let mut resp = HttpResponse {
                status: raw.status,
                headers: raw.headers,
                body: raw.body,
                final_url: current.to_url_string(),
                protocol: raw.protocol,
                metrics: Some(metrics.finish(raw.response_wire_bytes, decoded_len, false)),
            };
            // A redirected response describes the redirect target, not the requested URL.
            if let Some(ref cache) = self.cache
                && !authenticated
                && (hop == 0 || !is_cacheable_method(req))
            {
                cache.store_with_headers(
                    req,
                    &cache_req_headers,
                    &resp,
                    requested_at_ms,
                    cache_policy,
                );
            }
            if let Some(ref mut m) = resp.metrics {
                m.from_cache = false;
            }
            return Ok(resp);
        }

        Err(HttpError::TooManyRedirects {
            limit: max_redirects,
        })
    }

    fn redirect_target(
        &self,
        current: &ParsedUrl,
        headers: &[HttpHeader],
        hop: u32,
        limit: u32,
    ) -> Result<ParsedUrl, HttpError> {
        if hop >= limit {
            return Err(HttpError::TooManyRedirects { limit });
        }
        let mut locations = headers
            .iter()
            .filter(|h| h.name.eq_ignore_ascii_case("location"));
        let location = locations.next().ok_or_else(|| {
            HttpError::MalformedResponse("HTTP redirect missing Location header".into())
        })?;
        if locations.next().is_some() {
            return Err(HttpError::MalformedResponse(
                "multiple redirect Location headers".into(),
            ));
        }
        let next = resolve_redirect(current, &location.value, self.config.max_url_bytes)?;
        validate_scheme_for_host(next.is_https, &next.host, self.config.scheme_policy)?;
        Ok(next)
    }

    /// The headers that decide which stored response fits the request (`Vary`).
    fn cache_request_headers(&self, headers: &[HttpHeader], url: &ParsedUrl) -> Vec<HttpHeader> {
        let mut out = headers.to_vec();
        self.attach_cookies_for_hop(url, &mut out);
        let mut add = |name: &str, value: &str| {
            if !value.is_empty() && !out.iter().any(|h| h.name.eq_ignore_ascii_case(name)) {
                out.push(HttpHeader {
                    name: name.to_owned(),
                    value: value.to_owned(),
                });
            }
        };
        if self.config.accept_compressed {
            add("Accept-Encoding", "br, gzip, deflate");
        }
        add("User-Agent", &self.config.user_agent);
        out
    }

    /// A stored response for a stream. Streams are not stored themselves, so a stale response is
    /// replaced by a new request instead of being revalidated.
    fn stored_stream(
        &self,
        req: &HttpRequest,
        headers: &[HttpHeader],
        url: &ParsedUrl,
        follow_redirects: bool,
    ) -> Result<Option<HttpResponse>, HttpError> {
        let policy = self.effective_cache_policy(req);
        let found = self.cache.as_ref().map(|cache| {
            let cached =
                cache.lookup_with_headers(req, &self.cache_request_headers(headers, url), policy);
            terminal_cache_entry(cached, follow_redirects)
        });
        match found {
            Some(CacheLookup::Hit(stored)) => Ok(Some(stored)),
            _ if policy == HttpCachePolicy::ReturnCacheDontLoad => Err(HttpError::Unavailable(
                "HTTP cache miss under ReturnCacheDontLoad".into(),
            )),
            _ => Ok(None),
        }
    }

    pub(crate) fn open_exchange(
        &self,
        req: &HttpRequest,
        cancel: Arc<AtomicBool>,
        kind: ExchangeKind,
        upload_channel: Option<Arc<UploadChunkChannel>>,
    ) -> Result<HttpResponseStream, HttpError> {
        if cancel.load(Ordering::Acquire) {
            return Err(HttpError::Cancelled);
        }
        let mut metrics = MetricsTracker::new();
        let timeouts = self.resolve_timeouts(req, kind);
        let guard = IoGuard {
            cancel: &cancel,
            deadline: timeouts.deadline,
            idle_timeout: timeouts.head_idle,
            paused: None,
        };
        let max_output_bytes = (req.max_response_bytes > 0 && kind == ExchangeKind::Stream)
            .then(|| u64::from(req.max_response_bytes));
        let (follow_redirects, max_redirects) = self.resolve_redirect_policy(req);
        let mut current = parse_url(&req.url, self.config.max_url_bytes)?;
        let mut method_str = self.resolve_method(req)?;
        let mut headers = self.prepare_request_headers(req, &current)?;
        let limits = BodyLimits {
            cancel: Arc::clone(&cancel),
            deadline: timeouts.deadline,
            idle_timeout: timeouts.body_idle,
            paused: None,
            max_output_bytes,
        };
        if kind == ExchangeKind::Stream
            && let Some(stored) = self.stored_stream(req, &headers, &current, follow_redirects)?
        {
            return Ok(HttpResponseStream::from_cache(stored, limits, metrics));
        }
        let mut prepared_body =
            PreparedBody::prepare(&req.body, req.body_source.as_ref(), upload_channel)?;
        let keep_alive_enabled = self.config.pool_max_idle_per_host > 0;

        for hop in 0..=max_redirects {
            if cancel.load(Ordering::Acquire) {
                return Err(HttpError::Cancelled);
            }
            #[cfg(not(feature = "https"))]
            if current.is_https && self.platform.is_none() {
                return Err(HttpError::UnsupportedHttps);
            }

            let mut hop_headers = headers.clone();
            self.attach_cookies_for_hop(&current, &mut hop_headers);

            let proxy = self.select_proxy(&current, guard)?;
            metrics.set_proxy_used(proxy.is_some());
            let is_head = method_str.eq_ignore_ascii_case("HEAD");
            let params = ExchangeParams {
                method_str: &method_str,
                is_head,
                parsed: &current,
                proxy: proxy.as_ref(),
                headers: &hop_headers,
                body: &prepared_body,
                user_agent: &self.config.user_agent,
                accept_compressed: self.config.accept_compressed,
                follow_redirects,
                keep_alive: keep_alive_enabled,
                max_bytes: usize::MAX,
                guard,
            };

            let (mut parsed_head, carrier, _) =
                self.hop_head(&params, timeouts.connect, &mut metrics, None)?;

            if let Some(ref jar) = self.cookies {
                jar.store_response_headers(&current, &parsed_head.headers);
            }

            if follow_redirects && crate::policy::is_redirect(parsed_head.status) {
                let next =
                    self.redirect_target(&current, &parsed_head.headers, hop, max_redirects)?;
                if parsed_head.keep_alive
                    && keep_alive_enabled
                    && !parsed_head.chunked
                    && parsed_head.content_length == Some(0)
                {
                    carrier.recycle();
                }
                apply_redirect_mutation(
                    parsed_head.status,
                    is_head,
                    &current,
                    &next,
                    &mut method_str,
                    &mut prepared_body,
                    &mut headers,
                )?;
                current = next;
                continue;
            }

            let (framing, encoding) = classify_response_body(&parsed_head, is_head, false)?;
            if encoding != ContentEncoding::Identity {
                parsed_head.headers.retain(|h| {
                    !h.name.eq_ignore_ascii_case("content-encoding")
                        && !h.name.eq_ignore_ascii_case("content-length")
                });
            }
            let head = HttpResponseHead {
                status: parsed_head.status,
                headers: parsed_head.headers,
                final_url: current.to_url_string(),
                protocol: parsed_head.protocol,
            };
            return Ok(HttpResponseStream::new(
                head,
                carrier,
                keep_alive_enabled && parsed_head.keep_alive,
                framing,
                encoding,
                limits,
                metrics,
            ));
        }

        Err(HttpError::TooManyRedirects {
            limit: max_redirects,
        })
    }
}

// Manual requests can cache 301s. Neither fresh nor revalidated entries may bypass a
// subsequent request's hop limit and scheme checks. Re-enter the normal redirect loop.
fn terminal_cache_entry(cached: CacheLookup, follow: bool) -> CacheLookup {
    match &cached {
        CacheLookup::Hit(res) | CacheLookup::Revalidate { stale: res, .. }
            if follow && crate::policy::is_redirect(res.status) =>
        {
            CacheLookup::Miss
        }
        _ => cached,
    }
}

fn apply_redirect_mutation(
    status: u16,
    is_head: bool,
    current: &ParsedUrl,
    next: &ParsedUrl,
    method_str: &mut String,
    prepared_body: &mut PreparedBody<'_>,
    headers: &mut Vec<HttpHeader>,
) -> Result<(), HttpError> {
    if !current.same_origin(next) {
        headers.retain(|h| {
            !is_sensitive_redirect_header(&h.name)
                && !h.name.eq_ignore_ascii_case("if-range")
                && !h.name.eq_ignore_ascii_case("range")
                && !h.name.eq_ignore_ascii_case("if-none-match")
                && !h.name.eq_ignore_ascii_case("if-modified-since")
                && !h.name.eq_ignore_ascii_case("if-match")
                && !h.name.eq_ignore_ascii_case("if-unmodified-since")
        });
    }
    let downgrades_to_get =
        status == 303 || (matches!(status, 301 | 302) && method_str.eq_ignore_ascii_case("POST"));
    if downgrades_to_get {
        if !is_head {
            *method_str = "GET".to_owned();
        }
        *prepared_body = PreparedBody::Empty;
        headers.retain(|h| {
            !h.name.eq_ignore_ascii_case("content-type")
                && !h.name.eq_ignore_ascii_case("content-length")
                && !h.name.eq_ignore_ascii_case("content-encoding")
                && !h.name.eq_ignore_ascii_case("content-language")
                && !h.name.eq_ignore_ascii_case("content-location")
        });
    } else if prepared_body.is_chunked() {
        return Err(HttpError::InvalidRequest(format!(
            "cannot follow HTTP {status} redirect preserving non-replayable streaming request body"
        )));
    }
    Ok(())
}
