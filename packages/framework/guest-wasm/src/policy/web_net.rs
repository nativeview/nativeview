//! Per-origin sandboxing rules for `app-scene`, `webview`, `web-auth`, `http`, and URL filtering.

use std::borrow::Cow;

use nativeview_abi::NvModStatus;
use nativeview_codec::{ByteReader, ByteSink, ByteWriter, NvDecode, NvEncode, DEFAULT_MAX_BYTES};
use nativeview_http::{
    parse_url, HttpBodySource, HttpMultipartSource, HttpRedirectPolicy, HttpRequest,
    MAX_BEACON_BYTES, NV_MOD_HTTP_METHOD_ACK_BACKGROUND_SESSION,
    NV_MOD_HTTP_METHOD_CANCEL_STREAM, NV_MOD_HTTP_METHOD_CANCEL_TRANSFER,
    NV_MOD_HTTP_METHOD_CAPABILITIES, NV_MOD_HTTP_METHOD_CLEAR_CACHE,
    NV_MOD_HTTP_METHOD_CLEAR_COOKIES, NV_MOD_HTTP_METHOD_CLOSE_SESSION,
    NV_MOD_HTTP_METHOD_CREATE_SESSION, NV_MOD_HTTP_METHOD_GET_COOKIES,
    NV_MOD_HTTP_METHOD_GRANT_READ_CREDITS, NV_MOD_HTTP_METHOD_LIST_TRANSFERS,
    NV_MOD_HTTP_METHOD_OPEN_STREAM, NV_MOD_HTTP_METHOD_PAUSE_TRANSFER,
    NV_MOD_HTTP_METHOD_RESPOND_AUTH_CHALLENGE, NV_MOD_HTTP_METHOD_RESUME_TRANSFER,
    NV_MOD_HTTP_METHOD_SEND, NV_MOD_HTTP_METHOD_SEND_BEACON,
    NV_MOD_HTTP_METHOD_SEND_WITH_SESSION, NV_MOD_HTTP_METHOD_SET_COOKIE,
    NV_MOD_HTTP_METHOD_START_DOWNLOAD, NV_MOD_HTTP_METHOD_START_UPLOAD,
    NV_MOD_HTTP_METHOD_WRITE_STREAM_CHUNK,
};

use crate::manifest::parse::canonical_origin_from_parsed;
use crate::sanitize::{check_host_ssrf, is_loopback_host, starts_with_ascii_ci};

use super::events::read_u32_head;
use super::store::Capability;
use super::{OriginPolicyProxy, PostReplyAction, ProxyAction};

const MAX_URL_BYTES: usize = 8 * 1024;

impl OriginPolicyProxy {
    pub(crate) fn handle_app_scene<'a>(&self, method_id: u32, req: &'a [u8]) -> ProxyAction<'a> {
        match method_id {
            // 1 = capabilities(), 14 = list_displays()
            1 | 14 => ProxyAction::Forward {
                req: Cow::Borrowed(req),
                post_reply: PostReplyAction::None,
            },
            // 9 = set_surface_title(surface_id: u32, title: String)
            9 => {
                let mut r = ByteReader::new(req);
                let Ok(sid) = r.read_u32() else {
                    return ProxyAction::Deny(NvModStatus::Codec);
                };
                let Ok(_title) = r.read_str(DEFAULT_MAX_BYTES) else {
                    return ProxyAction::Deny(NvModStatus::Codec);
                };
                if r.finish().is_err() {
                    return ProxyAction::Deny(NvModStatus::Codec);
                }
                if !self.owns_surface_id(sid) {
                    return ProxyAction::Deny(NvModStatus::PermissionDenied);
                }
                ProxyAction::Forward {
                    req: Cow::Borrowed(req),
                    post_reply: PostReplyAction::None,
                }
            }
            2..=8 | 10..=13 => ProxyAction::Deny(NvModStatus::PermissionDenied),
            _ => ProxyAction::Deny(NvModStatus::InvalidArg),
        }
    }

    pub(crate) fn handle_webview<'a>(&self, method_id: u32, req: &'a [u8]) -> ProxyAction<'a> {
        if method_id == 1 {
            return ProxyAction::Forward {
                req: Cow::Borrowed(req),
                post_reply: PostReplyAction::None,
            };
        }
        if let Err(st) = self.require_capability(Capability::WebView) {
            return ProxyAction::Deny(st);
        }
        match method_id {
            2 => {
                let mut r = ByteReader::new(req);
                let Ok(initial_url) = r.read_str(DEFAULT_MAX_BYTES) else {
                    return ProxyAction::Deny(NvModStatus::Codec);
                };
                let Ok(allows_bf) = r.read_bool() else {
                    return ProxyAction::Deny(NvModStatus::Codec);
                };
                let Ok(js_enabled) = r.read_bool() else {
                    return ProxyAction::Deny(NvModStatus::Codec);
                };
                let Ok(user_agent) = Option::<String>::decode(&mut r) else {
                    return ProxyAction::Deny(NvModStatus::Codec);
                };
                let Ok(_guest_partition) = Option::<String>::decode(&mut r) else {
                    return ProxyAction::Deny(NvModStatus::Codec);
                };
                let Ok(ephemeral) = r.read_bool() else {
                    return ProxyAction::Deny(NvModStatus::Codec);
                };
                if r.finish().is_err() {
                    return ProxyAction::Deny(NvModStatus::Codec);
                }
                if !self.is_allowed_webview_url(initial_url, true) {
                    return ProxyAction::Deny(NvModStatus::PermissionDenied);
                }
                let mut w = ByteWriter::with_capacity(req.len() + 48);
                let forced_partition = Some(self.origin_id.as_hex().to_owned());
                let enc = w
                    .put_str(initial_url)
                    .and_then(|()| w.put_bool(allows_bf))
                    .and_then(|()| w.put_bool(js_enabled))
                    .and_then(|()| user_agent.encode(&mut w))
                    .and_then(|()| forced_partition.encode(&mut w))
                    .and_then(|()| w.put_bool(ephemeral));
                match enc {
                    Ok(()) => ProxyAction::Forward {
                        req: Cow::Owned(w.into_bytes()),
                        post_reply: PostReplyAction::RecordWebViewSession {
                            initial_url: initial_url.to_owned(),
                        },
                    },
                    Err(_) => ProxyAction::Deny(NvModStatus::Codec),
                }
            }
            3 => {
                let Some(sid) = read_u32_head(req) else {
                    return ProxyAction::Deny(NvModStatus::Codec);
                };
                if !self.owns_webview_session(sid) {
                    return ProxyAction::Deny(NvModStatus::PermissionDenied);
                }
                self.remove_webview_session(sid);
                ProxyAction::Forward {
                    req: Cow::Borrowed(req),
                    post_reply: PostReplyAction::None,
                }
            }
            4 => {
                let mut r = ByteReader::new(req);
                let Ok(sid) = r.read_u32() else {
                    return ProxyAction::Deny(NvModStatus::Codec);
                };
                let Ok(url) = r.read_str(DEFAULT_MAX_BYTES) else {
                    return ProxyAction::Deny(NvModStatus::Codec);
                };
                if r.finish().is_err() {
                    return ProxyAction::Deny(NvModStatus::Codec);
                }
                if !self.owns_webview_session(sid) || !self.is_allowed_webview_url(url, false) {
                    return ProxyAction::Deny(NvModStatus::PermissionDenied);
                }
                self.update_webview_url(sid, url);
                ProxyAction::Forward {
                    req: Cow::Borrowed(req),
                    post_reply: PostReplyAction::None,
                }
            }
            5 => {
                let mut r = ByteReader::new(req);
                let Ok(sid) = r.read_u32() else {
                    return ProxyAction::Deny(NvModStatus::Codec);
                };
                let Ok(_html) = r.read_str(DEFAULT_MAX_BYTES) else {
                    return ProxyAction::Deny(NvModStatus::Codec);
                };
                let Ok(base_url) = Option::<String>::decode(&mut r) else {
                    return ProxyAction::Deny(NvModStatus::Codec);
                };
                if r.finish().is_err() {
                    return ProxyAction::Deny(NvModStatus::Codec);
                }
                if !self.owns_webview_session(sid) {
                    return ProxyAction::Deny(NvModStatus::PermissionDenied);
                }
                if let Some(ref b) = base_url
                    && b != "about:blank"
                    && !self.is_same_origin_url(b)
                {
                    return ProxyAction::Deny(NvModStatus::PermissionDenied);
                }
                self.update_webview_url(sid, base_url.as_deref().unwrap_or("about:blank"));
                ProxyAction::Forward {
                    req: Cow::Borrowed(req),
                    post_reply: PostReplyAction::None,
                }
            }
            // 14 = evaluate_script: always denied for untrusted guests to prevent TOCTOU
            // cross-origin JavaScript injection after client-side redirects/navigations.
            14 => ProxyAction::Deny(NvModStatus::PermissionDenied),
            6..=13 => {
                let Some(sid) = read_u32_head(req) else {
                    return ProxyAction::Deny(NvModStatus::Codec);
                };
                if !self.owns_webview_session(sid) {
                    return ProxyAction::Deny(NvModStatus::PermissionDenied);
                }
                ProxyAction::Forward {
                    req: Cow::Borrowed(req),
                    post_reply: PostReplyAction::None,
                }
            }
            _ => ProxyAction::Deny(NvModStatus::InvalidArg),
        }
    }

    pub(crate) fn handle_web_auth<'a>(&self, method_id: u32, req: &'a [u8]) -> ProxyAction<'a> {
        match method_id {
            1 => ProxyAction::Forward {
                req: Cow::Borrowed(req),
                post_reply: PostReplyAction::None,
            },
            2 => {
                if let Err(st) = self.require_foreground() {
                    return ProxyAction::Deny(st);
                }
                let mut r = ByteReader::new(req);
                let Ok(url) = r.read_str(DEFAULT_MAX_BYTES) else {
                    return ProxyAction::Deny(NvModStatus::Codec);
                };
                let Ok(_guest_scheme) = r.read_str(DEFAULT_MAX_BYTES) else {
                    return ProxyAction::Deny(NvModStatus::Codec);
                };
                let Ok(_guest_ephemeral) = r.read_bool() else {
                    return ProxyAction::Deny(NvModStatus::Codec);
                };
                if r.finish().is_err() {
                    return ProxyAction::Deny(NvModStatus::Codec);
                }
                if !self.is_allowed_webview_url(url, false) || url == "about:blank" {
                    return ProxyAction::Deny(NvModStatus::PermissionDenied);
                }
                let scoped_scheme = format!("nv-auth-{}", &self.origin_id.as_hex()[..16]);
                let mut w = ByteWriter::with_capacity(req.len() + 32);
                let enc = w
                    .put_str(url)
                    .and_then(|()| w.put_str(&scoped_scheme))
                    .and_then(|()| w.put_bool(true));
                match enc {
                    Ok(()) => ProxyAction::Forward {
                        req: Cow::Owned(w.into_bytes()),
                        post_reply: PostReplyAction::None,
                    },
                    Err(_) => ProxyAction::Deny(NvModStatus::Codec),
                }
            }
            3 => {
                if let Err(st) = self.require_foreground() {
                    return ProxyAction::Deny(st);
                }
                ProxyAction::Forward {
                    req: Cow::Borrowed(req),
                    post_reply: PostReplyAction::None,
                }
            }
            _ => ProxyAction::Deny(NvModStatus::InvalidArg),
        }
    }

    pub(crate) fn handle_http<'a>(&self, method_id: u32, req: &'a [u8]) -> ProxyAction<'a> {
        match method_id {
            NV_MOD_HTTP_METHOD_CAPABILITIES => ProxyAction::Forward {
                req: Cow::Borrowed(req),
                post_reply: PostReplyAction::None,
            },
            NV_MOD_HTTP_METHOD_SEND => {
                let Ok(mut http_req) = HttpRequest::decode_exact(req) else {
                    return ProxyAction::Deny(NvModStatus::Codec);
                };
                if let Err(st) = self.sanitize_guest_http_request(&mut http_req) {
                    return ProxyAction::Deny(st);
                }
                match http_req.encode_to_vec() {
                    Ok(rewritten) => ProxyAction::Forward {
                        req: Cow::Owned(rewritten),
                        post_reply: PostReplyAction::None,
                    },
                    Err(_) => ProxyAction::Deny(NvModStatus::Codec),
                }
            }
            NV_MOD_HTTP_METHOD_SEND_WITH_SESSION => {
                let mut r = ByteReader::new(req);
                let Ok(session_id) = r.read_u64() else {
                    return ProxyAction::Deny(NvModStatus::Codec);
                };
                let Ok(mut http_req) = HttpRequest::decode(&mut r) else {
                    return ProxyAction::Deny(NvModStatus::Codec);
                };
                if r.finish().is_err() {
                    return ProxyAction::Deny(NvModStatus::Codec);
                }
                if session_id != 0 {
                    return ProxyAction::Deny(NvModStatus::PermissionDenied);
                }
                if let Err(st) = self.sanitize_guest_http_request(&mut http_req) {
                    return ProxyAction::Deny(st);
                }
                let mut w = ByteWriter::with_capacity(req.len() + 16);
                let enc = w.put_u64(0).and_then(|()| http_req.encode(&mut w));
                match enc {
                    Ok(()) => ProxyAction::Forward {
                        req: Cow::Owned(w.into_bytes()),
                        post_reply: PostReplyAction::None,
                    },
                    Err(_) => ProxyAction::Deny(NvModStatus::Codec),
                }
            }
            NV_MOD_HTTP_METHOD_OPEN_STREAM => {
                let mut r = ByteReader::new(req);
                let Ok(session_id) = r.read_u64() else {
                    return ProxyAction::Deny(NvModStatus::Codec);
                };
                let Ok(mut http_req) = HttpRequest::decode(&mut r) else {
                    return ProxyAction::Deny(NvModStatus::Codec);
                };
                let Ok(initial_credits) = r.read_u32() else {
                    return ProxyAction::Deny(NvModStatus::Codec);
                };
                if r.finish().is_err() {
                    return ProxyAction::Deny(NvModStatus::Codec);
                }
                if session_id != 0 {
                    return ProxyAction::Deny(NvModStatus::PermissionDenied);
                }
                if let Err(st) = self.sanitize_guest_http_request(&mut http_req) {
                    return ProxyAction::Deny(st);
                }
                let mut w = ByteWriter::with_capacity(req.len() + 16);
                let enc = w
                    .put_u64(0)
                    .and_then(|()| http_req.encode(&mut w))
                    .and_then(|()| w.put_u32(initial_credits));
                if enc.is_err() {
                    return ProxyAction::Deny(NvModStatus::Codec);
                }
                // Last check: a reserved slot must be answered by the forwarded call's reply.
                if !self.http_streams.reserve() {
                    return ProxyAction::Deny(NvModStatus::IoError);
                }
                ProxyAction::Forward {
                    req: Cow::Owned(w.into_bytes()),
                    post_reply: PostReplyAction::RecordHttpStream,
                }
            }
            NV_MOD_HTTP_METHOD_GRANT_READ_CREDITS => {
                let mut r = ByteReader::new(req);
                let Ok(stream_id) = r.read_u64() else {
                    return ProxyAction::Deny(NvModStatus::Codec);
                };
                let Ok(_additional_bytes) = r.read_u32() else {
                    return ProxyAction::Deny(NvModStatus::Codec);
                };
                if r.finish().is_err() {
                    return ProxyAction::Deny(NvModStatus::Codec);
                }
                if !self.http_streams.owns(stream_id) {
                    return ProxyAction::Deny(NvModStatus::PermissionDenied);
                }
                ProxyAction::Forward {
                    req: Cow::Borrowed(req),
                    post_reply: PostReplyAction::None,
                }
            }
            NV_MOD_HTTP_METHOD_WRITE_STREAM_CHUNK => {
                let mut r = ByteReader::new(req);
                let Ok(stream_id) = r.read_u64() else {
                    return ProxyAction::Deny(NvModStatus::Codec);
                };
                let Ok(_data) = r.read_bytes(DEFAULT_MAX_BYTES) else {
                    return ProxyAction::Deny(NvModStatus::Codec);
                };
                let Ok(_eof) = r.read_bool() else {
                    return ProxyAction::Deny(NvModStatus::Codec);
                };
                if r.finish().is_err() {
                    return ProxyAction::Deny(NvModStatus::Codec);
                }
                if !self.http_streams.owns(stream_id) {
                    return ProxyAction::Deny(NvModStatus::PermissionDenied);
                }
                ProxyAction::Forward {
                    req: Cow::Borrowed(req),
                    post_reply: PostReplyAction::None,
                }
            }
            NV_MOD_HTTP_METHOD_CANCEL_STREAM => {
                let mut r = ByteReader::new(req);
                let Ok(stream_id) = r.read_u64() else {
                    return ProxyAction::Deny(NvModStatus::Codec);
                };
                if r.finish().is_err() {
                    return ProxyAction::Deny(NvModStatus::Codec);
                }
                if !self.http_streams.owns(stream_id) {
                    return ProxyAction::Deny(NvModStatus::PermissionDenied);
                }
                ProxyAction::Forward {
                    req: Cow::Borrowed(req),
                    post_reply: PostReplyAction::None,
                }
            }
            NV_MOD_HTTP_METHOD_SEND_BEACON => {
                let mut r = ByteReader::new(req);
                let Ok(session_id) = r.read_u64() else {
                    return ProxyAction::Deny(NvModStatus::Codec);
                };
                let Ok(mut http_req) = HttpRequest::decode(&mut r) else {
                    return ProxyAction::Deny(NvModStatus::Codec);
                };
                if r.finish().is_err() {
                    return ProxyAction::Deny(NvModStatus::Codec);
                }
                if session_id != 0 {
                    return ProxyAction::Deny(NvModStatus::PermissionDenied);
                }
                if let Err(st) = self.sanitize_guest_http_request(&mut http_req) {
                    return ProxyAction::Deny(st);
                }
                if http_req.body.len() > MAX_BEACON_BYTES as usize
                    || (!http_req.body.is_empty() && http_req.body_source.is_some())
                {
                    return ProxyAction::Deny(NvModStatus::InvalidArg);
                }
                match http_req.body_source.as_ref() {
                    None | Some(HttpBodySource::Empty) => {}
                    Some(HttpBodySource::Bytes(bytes)) => {
                        if bytes.len() > MAX_BEACON_BYTES as usize {
                            return ProxyAction::Deny(NvModStatus::InvalidArg);
                        }
                    }
                    Some(HttpBodySource::File { .. }) => {
                        return ProxyAction::Deny(NvModStatus::PermissionDenied);
                    }
                    Some(HttpBodySource::Stream | HttpBodySource::Multipart { .. }) => {
                        return ProxyAction::Deny(NvModStatus::InvalidArg);
                    }
                }
                let mut w = ByteWriter::with_capacity(req.len() + 16);
                let enc = w.put_u64(0).and_then(|()| http_req.encode(&mut w));
                match enc {
                    Ok(()) => ProxyAction::Forward {
                        req: Cow::Owned(w.into_bytes()),
                        post_reply: PostReplyAction::None,
                    },
                    Err(_) => ProxyAction::Deny(NvModStatus::Codec),
                }
            }
            // Untrusted guests cannot create arbitrary host sessions, touch host filesystem paths
            // via downloads/uploads, access host cookie jars/caches, or handle host auth challenges.
            NV_MOD_HTTP_METHOD_CREATE_SESSION
            | NV_MOD_HTTP_METHOD_CLOSE_SESSION
            | NV_MOD_HTTP_METHOD_START_DOWNLOAD
            | NV_MOD_HTTP_METHOD_START_UPLOAD
            | NV_MOD_HTTP_METHOD_PAUSE_TRANSFER
            | NV_MOD_HTTP_METHOD_RESUME_TRANSFER
            | NV_MOD_HTTP_METHOD_CANCEL_TRANSFER
            | NV_MOD_HTTP_METHOD_LIST_TRANSFERS
            | NV_MOD_HTTP_METHOD_ACK_BACKGROUND_SESSION
            | NV_MOD_HTTP_METHOD_CLEAR_CACHE
            | NV_MOD_HTTP_METHOD_GET_COOKIES
            | NV_MOD_HTTP_METHOD_SET_COOKIE
            | NV_MOD_HTTP_METHOD_CLEAR_COOKIES
            | NV_MOD_HTTP_METHOD_RESPOND_AUTH_CHALLENGE => {
                ProxyAction::Deny(NvModStatus::PermissionDenied)
            }
            _ => ProxyAction::Deny(NvModStatus::InvalidArg),
        }
    }

    fn sanitize_guest_http_request(&self, http_req: &mut HttpRequest) -> Result<(), NvModStatus> {
        if http_req.session_id != 0 {
            return Err(NvModStatus::PermissionDenied);
        }
        // Reject any host filesystem body sources from untrusted guests.
        if let Some(ref src) = http_req.body_source {
            let touches_fs = match src {
                HttpBodySource::File { .. } => true,
                HttpBodySource::Multipart { parts, .. } => parts
                    .iter()
                    .any(|p| matches!(p.source, HttpMultipartSource::File { .. })),
                HttpBodySource::Empty | HttpBodySource::Bytes(_) | HttpBodySource::Stream => false,
            };
            if touches_fs {
                return Err(NvModStatus::PermissionDenied);
            }
        }
        if !self.is_allowed_http_url(&http_req.url) {
            return Err(NvModStatus::PermissionDenied);
        }
        // Force manual redirects so an allowed origin cannot 3xx-redirect to a disallowed host
        // or internal IP without proxy validation.
        http_req.session_id = 0;
        http_req.follow_redirects = false;
        http_req.redirect_policy_override = Some(HttpRedirectPolicy::Manual);
        Ok(())
    }

    pub(crate) fn is_same_origin_url(&self, raw_url: &str) -> bool {
        let Ok(parsed) = parse_url(raw_url, MAX_URL_BYTES) else {
            return false;
        };
        canonical_origin_from_parsed(&parsed) == self.canonical_origin
    }

    pub(crate) fn is_allowed_http_url(&self, raw_url: &str) -> bool {
        let Ok(parsed) = parse_url(raw_url, MAX_URL_BYTES) else {
            return false;
        };
        if !parsed.is_https && (!self.allow_local_dev || !is_loopback_host(&parsed.host)) {
            return false;
        }
        if !check_host_ssrf(&parsed.host, self.allow_local_dev) {
            return false;
        }
        let origin = canonical_origin_from_parsed(&parsed);
        if origin == self.canonical_origin {
            return true;
        }
        self.allowed_http_origins.iter().any(|o| o == &origin)
            && self.require_capability(Capability::HttpCrossOrigin).is_ok()
    }

    pub(crate) fn is_allowed_webview_url(&self, raw_url: &str, allow_empty: bool) -> bool {
        if allow_empty && raw_url.is_empty() {
            return true;
        }
        if raw_url == "about:blank" {
            return true;
        }
        let Ok(parsed) = parse_url(raw_url, MAX_URL_BYTES) else {
            return false;
        };
        if !parsed.is_https && (!self.allow_local_dev || !is_loopback_host(&parsed.host)) {
            return false;
        }
        check_host_ssrf(&parsed.host, self.allow_local_dev)
    }
}

/// Validates a URL for `linking` (`0x0013`) `open_url`/`can_open_url`: allows only `https://`,
/// `http://`, `mailto:`, and `tel:` (explicitly blocking `nv://`, `file://`, and custom schemes).
pub(crate) fn is_allowed_linking_url(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.len() > MAX_URL_BYTES
        || trimmed.bytes().any(|b| b < 0x20 || b == 0x7F)
    {
        return false;
    }
    if starts_with_ascii_ci(trimmed, "https://") || starts_with_ascii_ci(trimmed, "http://") {
        return parse_url(trimmed, MAX_URL_BYTES).is_ok();
    }
    if starts_with_ascii_ci(trimmed, "mailto:") {
        return trimmed.len() > 7;
    }
    if starts_with_ascii_ci(trimmed, "tel:") {
        return trimmed.len() > 4;
    }
    false
}
