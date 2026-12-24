//! Buffered and streaming HTTP/1.1 request execution, redirect loops, and pool checkout.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use crate::cache::CacheLookup;
use crate::cache::store::{is_cacheable_method, now_unix_ms};
use crate::error::HttpError;
use crate::framing::{
    ContentEncoding, ExchangeParams, IoGuard, ParsedResponseHead, RawResponse,
    classify_response_body, exchange_http1_buffered, is_idempotent_method, send_and_read_head,
};
use crate::pool::{PoolKey, PooledConn};
use crate::session::metrics::MetricsTracker;
use crate::spec::{HttpCachePolicy, HttpHeader, HttpRequest, HttpResponse, HttpResponseHead};
use crate::ssrf::validate_scheme_for_host;
use crate::streaming::body::{PreparedBody, UploadChunkChannel};
use crate::streaming::reader::{BodyLimits, HttpResponseStream};
use crate::url::{ParsedUrl, is_sensitive_redirect_header, parse_url, resolve_redirect};

use super::dial::configure_socket_slice;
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
        let mut cache_req_headers = headers.clone();
        self.attach_cookies_for_hop(&current, &mut cache_req_headers);
        if self.config.accept_compressed
            && !cache_req_headers
                .iter()
                .any(|h| h.name.eq_ignore_ascii_case("accept-encoding"))
        {
            cache_req_headers.push(HttpHeader {
                name: "Accept-Encoding".to_owned(),
                value: "br, gzip, deflate".to_owned(),
            });
        }
        if !self.config.user_agent.is_empty()
            && !cache_req_headers
                .iter()
                .any(|h| h.name.eq_ignore_ascii_case("user-agent"))
        {
            cache_req_headers.push(HttpHeader {
                name: "User-Agent".to_owned(),
                value: self.config.user_agent.clone(),
            });
        }

        let mut revalidation_stale: Option<HttpResponse> = None;
        let mut injected_if_none_match = false;
        let mut injected_if_modified_since = false;
        if let Some(ref cache) = self.cache {
            match cache.lookup_with_headers(req, &cache_req_headers, cache_policy) {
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
            validate_scheme_for_host(current.is_https, &current.host, self.config.scheme_policy)?;
            #[cfg(not(feature = "https"))]
            if current.is_https {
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

            let pool_key = PoolKey::new(
                current.is_https,
                &current.host,
                current.port,
                self.tls_config_key(),
                proxy.clone(),
            );
            let can_retry_stale = is_idempotent_method(&method_str)
                && matches!(prepared_body, PreparedBody::Empty | PreparedBody::Bytes(_));

            let (raw, conn) = self.execute_hop_with_pool(
                &current,
                &pool_key,
                &params,
                timeouts.connect,
                can_retry_stale,
                &mut metrics,
                &mut on_upload_progress,
            )?;

            if raw.keep_alive && keep_alive_enabled {
                self.pool.put(pool_key, conn);
            }

            if let Some(ref jar) = self.cookies {
                jar.store_response_headers(&current, &raw.headers);
            }

            if follow_redirects && matches!(raw.status, 301 | 302 | 303 | 307 | 308) {
                if hop == max_redirects {
                    return Err(HttpError::TooManyRedirects {
                        limit: max_redirects,
                    });
                }
                let Some(loc) = raw.location.as_deref() else {
                    return Err(HttpError::MalformedResponse(format!(
                        "HTTP {} redirect missing Location header",
                        raw.status
                    )));
                };
                let next = resolve_redirect(&current, loc, self.config.max_url_bytes)?;
                validate_scheme_for_host(next.is_https, &next.host, self.config.scheme_policy)?;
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

            if raw.status == 304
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
        };
        let max_output_bytes = (req.max_response_bytes > 0 && kind == ExchangeKind::Stream)
            .then(|| u64::from(req.max_response_bytes));
        let (follow_redirects, max_redirects) = self.resolve_redirect_policy(req);
        let mut current = parse_url(&req.url, self.config.max_url_bytes)?;
        let mut method_str = self.resolve_method(req)?;
        let mut headers = self.prepare_request_headers(req, &current)?;
        let mut prepared_body =
            PreparedBody::prepare(&req.body, req.body_source.as_ref(), upload_channel)?;
        let keep_alive_enabled = self.config.pool_max_idle_per_host > 0;

        for hop in 0..=max_redirects {
            if cancel.load(Ordering::Acquire) {
                return Err(HttpError::Cancelled);
            }
            validate_scheme_for_host(current.is_https, &current.host, self.config.scheme_policy)?;
            #[cfg(not(feature = "https"))]
            if current.is_https {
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

            let pool_key = PoolKey::new(
                current.is_https,
                &current.host,
                current.port,
                self.tls_config_key(),
                proxy.clone(),
            );
            let can_retry_stale = is_idempotent_method(&method_str)
                && matches!(prepared_body, PreparedBody::Empty | PreparedBody::Bytes(_));

            let (mut parsed_head, conn) = self.open_head_with_pool(
                &current,
                &pool_key,
                &params,
                timeouts.connect,
                can_retry_stale,
                &mut metrics,
            )?;

            if let Some(ref jar) = self.cookies {
                jar.store_response_headers(&current, &parsed_head.headers);
            }

            if follow_redirects && matches!(parsed_head.status, 301 | 302 | 303 | 307 | 308) {
                if hop == max_redirects {
                    return Err(HttpError::TooManyRedirects {
                        limit: max_redirects,
                    });
                }
                if parsed_head.keep_alive
                    && keep_alive_enabled
                    && !parsed_head.chunked
                    && parsed_head.content_length == Some(0)
                {
                    self.pool.put(pool_key, conn);
                }
                let Some(loc) = parsed_head.location.as_deref() else {
                    return Err(HttpError::MalformedResponse(format!(
                        "HTTP {} redirect missing Location header",
                        parsed_head.status
                    )));
                };
                let next = resolve_redirect(&current, loc, self.config.max_url_bytes)?;
                validate_scheme_for_host(next.is_https, &next.host, self.config.scheme_policy)?;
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
            let pool_return = (keep_alive_enabled && parsed_head.keep_alive)
                .then(|| (Arc::clone(&self.pool), pool_key));
            let limits = BodyLimits {
                cancel: Arc::clone(&cancel),
                deadline: timeouts.deadline,
                idle_timeout: timeouts.body_idle,
                max_output_bytes,
            };
            return Ok(HttpResponseStream::new(
                head,
                conn,
                pool_return,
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

    #[allow(clippy::too_many_arguments)]
    fn execute_hop_with_pool<'a>(
        &self,
        parsed: &ParsedUrl,
        pool_key: &PoolKey,
        params: &ExchangeParams<'_>,
        connect_timeout: Duration,
        can_retry_stale: bool,
        metrics: &mut MetricsTracker,
        on_upload_progress: &mut Option<&'a mut (dyn FnMut(u64, Option<u64>) + 'a)>,
    ) -> Result<(RawResponse, PooledConn), HttpError> {
        if let Some(mut pooled) =
            self.pool
                .take(pool_key, self.config.ssrf_policy, self.config.scheme_policy)
        {
            configure_socket_slice(pooled.reader.get_ref(), params.guard);
            metrics.set_reused_connection(true);
            metrics.set_remote_addr(pooled.remote_addr);
            let cb = on_upload_progress
                .as_mut()
                .map(|f| &mut **f as &mut dyn FnMut(u64, Option<u64>));
            match exchange_http1_buffered(&mut pooled.reader, params, metrics, cb) {
                Ok(raw) => return Ok((raw, pooled)),
                Err(err) if can_retry_stale && is_stale_pool_error(&err) => {
                    metrics.set_reused_connection(false);
                }
                Err(err) => return Err(err),
            }
        }

        let mut fresh =
            self.dial_connection(parsed, params.proxy, connect_timeout, params.guard, metrics)?;
        metrics.set_reused_connection(false);
        metrics.set_remote_addr(fresh.remote_addr);
        let cb = on_upload_progress
            .as_mut()
            .map(|f| &mut **f as &mut dyn FnMut(u64, Option<u64>));
        let raw = exchange_http1_buffered(&mut fresh.reader, params, metrics, cb)?;
        Ok((raw, fresh))
    }

    #[allow(clippy::too_many_arguments)]
    fn open_head_with_pool(
        &self,
        parsed: &ParsedUrl,
        pool_key: &PoolKey,
        params: &ExchangeParams<'_>,
        connect_timeout: Duration,
        can_retry_stale: bool,
        metrics: &mut MetricsTracker,
    ) -> Result<(ParsedResponseHead, PooledConn), HttpError> {
        if let Some(mut pooled) =
            self.pool
                .take(pool_key, self.config.ssrf_policy, self.config.scheme_policy)
        {
            configure_socket_slice(pooled.reader.get_ref(), params.guard);
            metrics.set_reused_connection(true);
            metrics.set_remote_addr(pooled.remote_addr);
            match send_and_read_head(&mut pooled.reader, params, metrics, None) {
                Ok(head) => return Ok((head, pooled)),
                Err(err) if can_retry_stale && is_stale_pool_error(&err) => {
                    metrics.set_reused_connection(false);
                }
                Err(err) => return Err(err),
            }
        }

        let mut fresh =
            self.dial_connection(parsed, params.proxy, connect_timeout, params.guard, metrics)?;
        metrics.set_reused_connection(false);
        metrics.set_remote_addr(fresh.remote_addr);
        let head = send_and_read_head(&mut fresh.reader, params, metrics, None)?;
        Ok((head, fresh))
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
        });
    } else if prepared_body.is_chunked() {
        return Err(HttpError::InvalidRequest(format!(
            "cannot follow HTTP {status} redirect preserving non-replayable streaming request body"
        )));
    }
    Ok(())
}

fn is_stale_pool_error(err: &HttpError) -> bool {
    matches!(err, HttpError::Io(_))
        || matches!(err, HttpError::MalformedResponse(msg) if msg.contains("empty HTTP response"))
}
