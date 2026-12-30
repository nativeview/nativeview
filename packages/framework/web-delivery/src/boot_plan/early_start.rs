//! Inline `<head>` early-start specification (`<script data-nv-early>`) for pre-sending initial
//! RPC queries and pre-opening WebTransport/WebSocket connections in parallel with WASM download.

use std::collections::BTreeSet;

use nativeview_codec::json::push_string;
use serde::{Deserialize, Serialize};

use super::{escape_script_json, format_nonce_attr, normalize_origin_url};

const DEFAULT_ACCEPT: &str = "application/cbor";

const EARLY_START_IIFE_PREFIX: &str = r#"(function(C){try{var E=window.__nvEarly||(window.__nvEarly={f:Object.create(null),s:Object.create(null)});var F=C.f||[];for(var i=0;i<F.length;i++){(function(x){try{var m=x.m,u=x.u,a=x.a,c=x.c,b=x.b,cm=x.cm||(m==="GET"?"no-cache":"no-store"),ac=new AbortController(),h={accept:a},o={method:m,headers:h,credentials:c,redirect:"manual",cache:cm,signal:ac.signal},d=null;if(m!=="GET"){h["content-type"]=a;if(b){var s=atob(b);d=new Uint8Array(s.length);for(var j=0;j<s.length;j++)d[j]=s.charCodeAt(j);}else{d=new Uint8Array(0);}o.body=d;}var k=m+" "+u,prev=E.f[k];if(prev){if(prev.t)clearTimeout(prev.t);if(prev.ac)try{prev.ac.abort("replaced");}catch(_){}}var t=setTimeout(function(){if(E.f[k]&&E.f[k].ac===ac){delete E.f[k];try{ac.abort("timeout");}catch(_){}}},15000),p=fetch(u,o);p.catch(function(){});E.f[k]={p:p,ac:ac,t:t,c:c,a:a,cm:cm,b:d};}catch(_){}})(F[i]);}var S=C.s;if(S){var ok=0;if(S.wt&&typeof WebTransport==="function"){try{var wt=new WebTransport(S.wt);wt.ready.catch(function(){});wt.closed.catch(function(){});var ew={k:"wt",w:wt,t:0};ew.t=setTimeout(function(){if(E.s[S.wt]===ew){delete E.s[S.wt];try{wt.close();}catch(_){}}},15000);E.s[S.wt]=ew;ok=1;}catch(_){}}if(!ok&&S.ws&&typeof WebSocket==="function"){try{var sp=Array.isArray(S.p)?S.p:[],ws=sp.length?new WebSocket(S.ws,sp):new WebSocket(S.ws);ws.binaryType="arraybuffer";var q=[],qb=0,es={k:"ws",w:ws,q:q,p:sp,t:0},clr=function(){if(E.s[S.ws]===es){delete E.s[S.ws];if(es.t){clearTimeout(es.t);es.t=0;}}};ws.onmessage=function(ev){if(ev.data instanceof ArrayBuffer){var n=ev.data.byteLength;if(q.length<64&&qb+n<=4194304){q.push(ev.data);qb+=n;}}};ws.onclose=clr;ws.onerror=clr;es.t=setTimeout(function(){if(E.s[S.ws]===es){delete E.s[S.ws];es.t=0;try{ws.close();}catch(_){}}},15000);E.s[S.ws]=es;}catch(_){}}}}catch(_){}})("#;

/// HTTP method for an early-start `<head>` fetch.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum EarlyFetchMethod {
    /// `GET` request (defaults to `cache: "no-cache"`).
    #[default]
    Get,
    /// `POST` request (defaults to `cache: "no-store"`).
    Post,
}

impl EarlyFetchMethod {
    /// Returns the uppercase HTTP method token (`"GET"` or `"POST"`).
    #[inline]
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Get => "GET",
            Self::Post => "POST",
        }
    }
}

/// Fetch `credentials` mode for an early-start `<head>` fetch.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum EarlyCredentials {
    /// Send cookies only for same-origin requests (`"same-origin"`).
    #[default]
    SameOrigin,
    /// Send cookies for cross-origin requests as well (`"include"`).
    Include,
    /// Never send cookies (`"omit"`).
    Omit,
}

impl EarlyCredentials {
    /// Returns the Fetch API credentials string (`"same-origin"`, `"include"`, or `"omit"`).
    #[inline]
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::SameOrigin => "same-origin",
            Self::Include => "include",
            Self::Omit => "omit",
        }
    }
}

/// Fetch `cache` mode for an early-start `<head>` fetch (mirrors `FetchCacheMode`).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum EarlyCacheMode {
    /// Browser `cache: "no-cache"` (default for `GET`): revalidates via `If-None-Match`.
    #[default]
    NoCache,
    /// Browser `cache: "default"`: honors fresh `Cache-Control: max-age` from browser HTTP cache.
    Default,
    /// Browser `cache: "no-store"` (default for `POST`): bypasses browser HTTP cache storage.
    NoStore,
}

impl EarlyCacheMode {
    /// Returns the Fetch API cache mode string (`"no-cache"`, `"default"`, or `"no-store"`).
    #[inline]
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NoCache => "no-cache",
            Self::Default => "default",
            Self::NoStore => "no-store",
        }
    }
}

/// Specification for a single `fetch()` launched in `<head>` before WASM finishes downloading.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EarlyFetchSpec {
    /// Relative or absolute request URL.
    pub url: String,
    /// HTTP method (`GET` or `POST`).
    pub method: EarlyFetchMethod,
    /// Fetch `credentials` mode (defaults to [`EarlyCredentials::SameOrigin`]).
    pub credentials: EarlyCredentials,
    /// `Accept` (and `POST` `Content-Type`) media type (defaults to `"application/cbor"`).
    pub accept: String,
    /// Optional Standard Base64-encoded request body for `POST` requests.
    pub body_b64: Option<String>,
    /// Optional Fetch `cache` mode override (defaults to [`EarlyCacheMode::NoCache`] for `GET`
    /// and [`EarlyCacheMode::NoStore`] for `POST`).
    #[serde(default)]
    pub cache_mode: Option<EarlyCacheMode>,
}

impl EarlyFetchSpec {
    /// Creates an early `GET` fetch spec with `credentials: "same-origin"`,
    /// `accept: "application/cbor"`, and `cache: "no-cache"`.
    #[must_use]
    pub fn get(url: impl Into<String>) -> Self {
        Self {
            url: url.into(),
            method: EarlyFetchMethod::Get,
            credentials: EarlyCredentials::SameOrigin,
            accept: DEFAULT_ACCEPT.to_owned(),
            body_b64: None,
            cache_mode: None,
        }
    }

    /// Creates an early `POST` fetch spec with a Standard Base64-encoded body and
    /// `cache: "no-store"`.
    #[must_use]
    pub fn post_b64(url: impl Into<String>, body_b64: impl Into<String>) -> Self {
        Self {
            url: url.into(),
            method: EarlyFetchMethod::Post,
            credentials: EarlyCredentials::SameOrigin,
            accept: DEFAULT_ACCEPT.to_owned(),
            body_b64: Some(body_b64.into()),
            cache_mode: None,
        }
    }

    /// Creates an early `GET` RPC query fetch matching `nativeview-rpc`'s
    /// `<base><prefix>/<proc_name>?q=<b64url>` format.
    #[must_use]
    pub fn rpc_query(
        base_url: &str,
        rpc_prefix: &str,
        proc_name: &str,
        encoded_q_param: &str,
    ) -> Self {
        Self::get(format_early_rpc_query_url(
            base_url,
            rpc_prefix,
            proc_name,
            encoded_q_param,
        ))
    }

    /// Overrides the Fetch `credentials` policy.
    #[must_use]
    pub const fn with_credentials(mut self, credentials: EarlyCredentials) -> Self {
        self.credentials = credentials;
        self
    }

    /// Overrides the `Accept` (and `POST` `Content-Type`) header value.
    #[must_use]
    pub fn with_accept(mut self, accept: impl Into<String>) -> Self {
        self.accept = accept.into();
        self
    }

    /// Sets the optional Standard Base64-encoded `POST` body.
    #[must_use]
    pub fn with_body_b64(mut self, body_b64: impl Into<String>) -> Self {
        self.body_b64 = Some(body_b64.into());
        self
    }

    /// Overrides the Fetch `cache` mode (defaults to [`EarlyCacheMode::NoCache`] for `GET` and
    /// [`EarlyCacheMode::NoStore`] for `POST`).
    #[must_use]
    pub const fn with_cache_mode(mut self, cache_mode: EarlyCacheMode) -> Self {
        self.cache_mode = Some(cache_mode);
        self
    }

    /// Returns the effective Fetch `cache` mode for this spec.
    #[inline]
    #[must_use]
    pub const fn effective_cache_mode(&self) -> EarlyCacheMode {
        match self.cache_mode {
            Some(mode) => mode,
            None => match self.method {
                EarlyFetchMethod::Get => EarlyCacheMode::NoCache,
                EarlyFetchMethod::Post => EarlyCacheMode::NoStore,
            },
        }
    }
}

/// Specification for pre-opening a `WebTransport` or `WebSocket` sync connection in `<head>`.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EarlySyncSpec {
    /// Optional `ws://` or `wss://` WebSocket endpoint URL.
    pub ws_url: Option<String>,
    /// Optional `https://` HTTP/3 `WebTransport` endpoint URL (preferred when supported).
    pub webtransport_url: Option<String>,
    /// Optional WebSocket subprotocol list.
    pub protocols: Vec<String>,
}

impl EarlySyncSpec {
    /// Creates an [`EarlySyncSpec`] pre-opening a `WebSocket` connection.
    #[must_use]
    pub fn ws(url: impl Into<String>) -> Self {
        Self {
            ws_url: Some(url.into()),
            webtransport_url: None,
            protocols: Vec::new(),
        }
    }

    /// Creates an [`EarlySyncSpec`] pre-opening a `WebTransport` connection.
    #[must_use]
    pub fn webtransport(url: impl Into<String>) -> Self {
        Self {
            ws_url: None,
            webtransport_url: Some(url.into()),
            protocols: Vec::new(),
        }
    }

    /// Sets the fallback `WebSocket` URL.
    #[must_use]
    pub fn with_ws_url(mut self, url: impl Into<String>) -> Self {
        let s = url.into();
        self.ws_url = (!s.trim().is_empty()).then_some(s);
        self
    }

    /// Sets the preferred `WebTransport` URL.
    #[must_use]
    pub fn with_webtransport_url(mut self, url: impl Into<String>) -> Self {
        let s = url.into();
        self.webtransport_url = (!s.trim().is_empty()).then_some(s);
        self
    }

    /// Sets WebSocket subprotocols.
    #[must_use]
    pub fn with_protocols(
        mut self,
        protocols: impl IntoIterator<Item = impl Into<String>>,
    ) -> Self {
        self.protocols = protocols.into_iter().map(Into::into).collect();
        self
    }
}

pub(crate) fn format_early_rpc_query_url(
    base_url: &str,
    rpc_prefix: &str,
    proc_name: &str,
    encoded_q_param: &str,
) -> String {
    let clean_base = base_url.trim().trim_end_matches('/');
    let clean_prefix = rpc_prefix.trim().trim_matches('/');
    let clean_proc = proc_name.trim().trim_start_matches('/');
    let mut out = String::with_capacity(
        clean_base.len() + clean_prefix.len() + clean_proc.len() + encoded_q_param.len() + 6,
    );
    out.push_str(clean_base);
    if !clean_prefix.is_empty() {
        out.push('/');
        out.push_str(clean_prefix);
    }
    out.push('/');
    out.push_str(clean_proc);
    out.push_str("?q=");
    out.push_str(encoded_q_param.trim());
    out
}

fn sanitize_non_empty(raw: &str) -> Option<&str> {
    if raw.chars().any(char::is_control) {
        return None;
    }
    let trimmed = raw.trim();
    (!trimmed.is_empty()).then_some(trimmed)
}

fn validate_fetch_url(raw: &str) -> Option<&str> {
    let trimmed = sanitize_non_empty(raw)?;
    if trimmed.starts_with("//") || trimmed.contains('\\') {
        return None;
    }
    let first_delim = trimmed.find([':', '/', '?', '#']);
    if let Some(idx) = first_delim
        && trimmed.as_bytes()[idx] == b':'
    {
        let is_http = trimmed.len() > 7 && trimmed[..7].eq_ignore_ascii_case("http://");
        let is_https = trimmed.len() > 8 && trimmed[..8].eq_ignore_ascii_case("https://");
        if (!is_http && !is_https) || normalize_origin_url(trimmed).is_none() {
            return None;
        }
    }
    Some(trimmed)
}

fn validate_webtransport_url(raw: &str) -> Option<&str> {
    let trimmed = sanitize_non_empty(raw)?;
    if trimmed.len() > 8
        && trimmed[..8].eq_ignore_ascii_case("https://")
        && normalize_origin_url(trimmed).is_some()
    {
        Some(trimmed)
    } else {
        None
    }
}

fn validate_ws_url(raw: &str) -> Option<&str> {
    let trimmed = sanitize_non_empty(raw)?;
    let is_ws = trimmed.len() > 5 && trimmed[..5].eq_ignore_ascii_case("ws://");
    let is_wss = trimmed.len() > 6 && trimmed[..6].eq_ignore_ascii_case("wss://");
    if (is_ws || is_wss) && normalize_origin_url(trimmed).is_some() {
        Some(trimmed)
    } else {
        None
    }
}

fn is_valid_standard_base64(s: &str) -> bool {
    let bytes = s.as_bytes();
    if bytes.is_empty() || !bytes.len().is_multiple_of(4) {
        return false;
    }
    let pad = if bytes.ends_with(b"==") {
        2
    } else if bytes.ends_with(b"=") {
        1
    } else {
        0
    };
    bytes[..bytes.len() - pad]
        .iter()
        .all(|&b| b.is_ascii_alphanumeric() || b == b'+' || b == b'/')
}

pub(crate) fn render_early_start_script(
    fetches: &[EarlyFetchSpec],
    sync: Option<&EarlySyncSpec>,
    script_nonce: Option<&str>,
) -> Option<String> {
    let mut wire_fetches = String::new();
    let mut seen_fetches = BTreeSet::new();
    for spec in fetches {
        let Some(url) = validate_fetch_url(&spec.url) else {
            continue;
        };
        let accept = sanitize_non_empty(&spec.accept).unwrap_or(DEFAULT_ACCEPT);
        let body = match spec.method {
            EarlyFetchMethod::Get => None,
            EarlyFetchMethod::Post => match spec.body_b64.as_deref() {
                None => None,
                Some(raw) => {
                    if raw.chars().any(char::is_control) {
                        continue;
                    }
                    let trimmed = raw.trim();
                    if trimmed.is_empty() {
                        None
                    } else if !is_valid_standard_base64(trimmed) {
                        continue;
                    } else {
                        Some(trimmed)
                    }
                }
            },
        };
        if !seen_fetches.insert((spec.method, url)) {
            continue;
        }
        if !wire_fetches.is_empty() {
            wire_fetches.push(',');
        }
        wire_fetches.push('{');
        push_string_fields(
            &mut wire_fetches,
            [
                ("m", Some(spec.method.as_str())),
                ("u", Some(url)),
                ("a", Some(accept)),
                ("c", Some(spec.credentials.as_str())),
                ("cm", Some(spec.effective_cache_mode().as_str())),
                ("b", body),
            ],
        );
        wire_fetches.push('}');
    }

    let wire_sync = sync.and_then(render_sync_config);
    if wire_fetches.is_empty() && wire_sync.is_none() {
        return None;
    }

    let mut json = String::from("{");
    if !wire_fetches.is_empty() {
        json.push_str(r#""f":["#);
        json.push_str(&wire_fetches);
        json.push(']');
        if wire_sync.is_some() {
            json.push(',');
        }
    }
    if let Some(sync) = wire_sync {
        json.push_str(r#""s":"#);
        json.push_str(&sync);
    }
    json.push('}');
    let safe_json = escape_script_json(&json);

    let nonce_attr = format_nonce_attr(script_nonce);
    let mut out = String::with_capacity(
        EARLY_START_IIFE_PREFIX.len() + safe_json.len() + nonce_attr.len() + 38,
    );
    out.push_str("<script data-nv-early");
    out.push_str(&nonce_attr);
    out.push('>');
    out.push_str(EARLY_START_IIFE_PREFIX);
    out.push_str(&safe_json);
    out.push_str(");</script>");
    Some(out)
}


fn render_sync_config(spec: &EarlySyncSpec) -> Option<String> {
    let wt = spec
        .webtransport_url
        .as_deref()
        .and_then(validate_webtransport_url);
    let ws = spec.ws_url.as_deref().and_then(validate_ws_url);
    if wt.is_none() && ws.is_none() {
        return None;
    }

    let mut json = String::from("{");
    push_string_fields(&mut json, [("wt", wt), ("ws", ws)]);
    let mut protocols = spec
        .protocols
        .iter()
        .filter_map(|proto| sanitize_non_empty(proto));
    if let Some(first) = protocols.next() {
        json.push_str(r#","p":["#);
        push_string(&mut json, first);
        for proto in protocols {
            json.push(',');
            push_string(&mut json, proto);
        }
        json.push(']');
    }
    json.push('}');
    Some(json)
}

fn push_string_fields<'a>(
    json: &mut String,
    fields: impl IntoIterator<Item = (&'static str, Option<&'a str>)>,
) {
    for (index, (key, value)) in fields
        .into_iter()
        .filter_map(|(key, value)| value.map(|value| (key, value)))
        .enumerate()
    {
        if index != 0 {
            json.push(',');
        }
        push_string(json, key);
        json.push(':');
        push_string(json, value);
    }
}
