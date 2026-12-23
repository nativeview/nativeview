//! Buffered and streaming HTTP/1.1 request execution, redirect loops, and pool checkout.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::cache::CacheLookup;
use crate::cache::store::now_unix_ms;
use crate::error::HttpError;
use crate::framing::{
    ExchangeParams, ParsedResponseHead, RawResponse, classify_response_body,
    exchange_http1_buffered, is_idempotent_method, send_and_read_head,
};
use crate::pool::{PoolKey, PooledConn};
use crate::session::metrics::MetricsTracker;
use crate::spec::{HttpCachePolicy, HttpHeader, HttpRequest, HttpResponse, HttpResponseHead};
use crate::ssrf::validate_scheme_for_host;
use crate::stream::ContentEncoding;
use crate::streaming::body::{PreparedBody, UploadChunkChannel};
use crate::streaming::reader::HttpResponseStream;
use crate::url::{ParsedUrl, is_sensitive_redirect_header, parse_url, resolve_redirect};

use super::HttpClient;
use super::dial::configure_socket_slice;

impl HttpClient {
    pub(crate) fn send_cancellable_with_upload_progress<'a>(
        &self,
        req: &HttpRequest,
        cancel: &AtomicBool,
        mut on_upload_progress: Option<&'a mut (dyn FnMut(u64, Option<u64>) + 'a)>,
    ) -> Result<HttpResponse, HttpError> {
        if cancel.load(Ordering::Relaxed) {
            return Err(HttpError::Cancelled);
        }

        let mut metrics = MetricsTracker::new();
        let requested_at_ms = now_unix_ms();

        let (deadline, connect_timeout, read_timeout) = self.resolve_timeouts(req)?;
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
        let mut revalidation_stale: Option<HttpResponse> = None;
        if let Some(ref cache) = self.cache {
            match cache.lookup(req, cache_policy) {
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

            let is_head = method_str.eq_ignore_ascii_case("HEAD");
            let params = ExchangeParams {
                method_str: &method_str,
                is_head,
                parsed: &current,
                headers: &hop_headers,
                body: &prepared_body,
                user_agent: &self.config.user_agent,
                accept_compressed: self.config.accept_compressed,
                follow_redirects,
                keep_alive: keep_alive_enabled,
                max_bytes,
                deadline,
                read_timeout,
                cancel,
            };

            let pool_key = PoolKey::new(
                current.is_https,
                &current.host,
                current.port,
                self.tls_config_key(),
            );
            let can_retry_stale = is_idempotent_method(&method_str)
                && matches!(prepared_body, PreparedBody::Empty | PreparedBody::Bytes(_));

            let (raw, conn) = self.execute_hop_with_pool(
                &current,
                &pool_key,
                &params,
                connect_timeout,
                read_timeout,
                deadline,
                cancel,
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
                apply_redirect_mutation(
                    raw.status,
                    is_head,
                    &current,
                    &next,
                    &mut method_str,
                    &mut prepared_body,
                    &mut headers,
                );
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
                let mut merged =
                    cache.apply_not_modified(req, stale, &not_mod, requested_at_ms, cache_policy);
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
            if let Some(ref cache) = self.cache {
                cache.store(req, &resp, requested_at_ms, cache_policy);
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

    pub(crate) fn open_response_stream_internal(
        &self,
        req: &HttpRequest,
        cancel: Arc<AtomicBool>,
        upload_channel: Option<Arc<UploadChunkChannel>>,
        unbounded_body: bool,
    ) -> Result<HttpResponseStream, HttpError> {
        if cancel.load(Ordering::Acquire) {
            return Err(HttpError::Cancelled);
        }
        let mut metrics = MetricsTracker::new();
        let (deadline, connect_timeout, read_timeout) = self.resolve_timeouts(req)?;
        let max_output_bytes = if unbounded_body {
            None
        } else if req.max_response_bytes > 0 {
            Some(u64::from(req.max_response_bytes))
        } else {
            None
        };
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

            let is_head = method_str.eq_ignore_ascii_case("HEAD");
            let params = ExchangeParams {
                method_str: &method_str,
                is_head,
                parsed: &current,
                headers: &hop_headers,
                body: &prepared_body,
                user_agent: &self.config.user_agent,
                accept_compressed: self.config.accept_compressed,
                follow_redirects,
                keep_alive: keep_alive_enabled,
                max_bytes: usize::MAX,
                deadline,
                read_timeout,
                cancel: &cancel,
            };

            let pool_key = PoolKey::new(
                current.is_https,
                &current.host,
                current.port,
                self.tls_config_key(),
            );
            let can_retry_stale = is_idempotent_method(&method_str)
                && matches!(prepared_body, PreparedBody::Empty | PreparedBody::Bytes(_));

            let (mut parsed_head, conn) = self.open_head_with_pool(
                &current,
                &pool_key,
                &params,
                connect_timeout,
                read_timeout,
                deadline,
                &cancel,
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
                );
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
            let pool_return = if keep_alive_enabled {
                Some((Arc::clone(&self.pool), pool_key))
            } else {
                None
            };
            return Ok(HttpResponseStream::new(
                head,
                conn,
                pool_return,
                parsed_head.keep_alive,
                framing,
                encoding,
                max_output_bytes,
                deadline,
                read_timeout,
                cancel,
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
        read_timeout: Option<Duration>,
        deadline: Instant,
        cancel: &AtomicBool,
        can_retry_stale: bool,
        metrics: &mut MetricsTracker,
        on_upload_progress: &mut Option<&'a mut (dyn FnMut(u64, Option<u64>) + 'a)>,
    ) -> Result<(RawResponse, PooledConn), HttpError> {
        if let Some(mut pooled) =
            self.pool
                .take(pool_key, self.config.ssrf_policy, self.config.scheme_policy)
        {
            configure_socket_slice(pooled.reader.get_ref(), deadline, read_timeout);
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
            self.dial_connection(parsed, connect_timeout, read_timeout, deadline, cancel, metrics)?;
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
        read_timeout: Option<Duration>,
        deadline: Instant,
        cancel: &AtomicBool,
        can_retry_stale: bool,
        metrics: &mut MetricsTracker,
    ) -> Result<(ParsedResponseHead, PooledConn), HttpError> {
        if let Some(mut pooled) =
            self.pool
                .take(pool_key, self.config.ssrf_policy, self.config.scheme_policy)
        {
            configure_socket_slice(pooled.reader.get_ref(), deadline, read_timeout);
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
            self.dial_connection(parsed, connect_timeout, read_timeout, deadline, cancel, metrics)?;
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
) {
    if !current.same_origin(next) {
        headers.retain(|h| !is_sensitive_redirect_header(&h.name));
    }
    if status == 303 || (matches!(status, 301 | 302) && method_str.eq_ignore_ascii_case("POST")) {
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
    }
}

fn is_stale_pool_error(err: &HttpError) -> bool {
    matches!(err, HttpError::Io(_))
        || matches!(err, HttpError::MalformedResponse(msg) if msg.contains("empty HTTP response"))
}
