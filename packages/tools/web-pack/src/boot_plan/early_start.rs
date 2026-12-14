//! Inline `<head>` early-start specification (`<script data-nv-early>`) for pre-sending initial
//! RPC queries and pre-opening WebTransport/WebSocket connections in parallel with WASM download.

use serde::{Deserialize, Serialize};

use crate::manifest::contains_header_control_chars;

use super::escape_script_json;

const DEFAULT_ACCEPT: &str = "application/cbor";

const EARLY_START_IIFE_PREFIX: &str = r#"(function(C){try{var E=window.__nvEarly||(window.__nvEarly={f:Object.create(null),s:Object.create(null)});var F=C.f||[];for(var i=0;i<F.length;i++){(function(x){var m=x.m,u=x.u,a=x.a,c=x.c,b=x.b,ac=new AbortController(),h={accept:a},o={method:m,headers:h,credentials:c,redirect:"manual",cache:m==="GET"?"default":"no-store",signal:ac.signal};if(m!=="GET"&&b){h["content-type"]=a;var s=atob(b),d=new Uint8Array(s.length);for(var j=0;j<s.length;j++)d[j]=s.charCodeAt(j);o.body=d;}var k=m+" "+u,t=setTimeout(function(){if(E.f[k]&&E.f[k].ac===ac){delete E.f[k];try{ac.abort("timeout");}catch(_){}}},15000),p=fetch(u,o);p.catch(function(){});E.f[k]={p:p,ac:ac,t:t,c:c,a:a};})(F[i]);}var S=C.s;if(S){if(S.wt&&typeof WebTransport==="function"){var wt=new WebTransport(S.wt);wt.ready.catch(function(){});var ew={k:"wt",w:wt,t:0};ew.t=setTimeout(function(){if(E.s[S.wt]===ew){delete E.s[S.wt];try{wt.close();}catch(_){}}},15000);E.s[S.wt]=ew;}else if(S.ws&&typeof WebSocket==="function"){var ws=(S.p&&S.p.length)?new WebSocket(S.ws,S.p):new WebSocket(S.ws);ws.binaryType="arraybuffer";var q=[],es={k:"ws",w:ws,q:q,t:0};ws.onmessage=function(ev){if(ev.data instanceof ArrayBuffer)q.push(ev.data);};es.t=setTimeout(function(){if(E.s[S.ws]===es){delete E.s[S.ws];try{ws.close();}catch(_){}}},15000);E.s[S.ws]=es;}}}catch(_){}})("#;

/// HTTP method for an early-start `<head>` fetch.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum EarlyFetchMethod {
    /// `GET` request (`cache: "default"`).
    #[default]
    Get,
    /// `POST` request (`cache: "no-store"`).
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
}

impl EarlyFetchSpec {
    /// Creates an early `GET` fetch spec with `credentials: "same-origin"` and
    /// `accept: "application/cbor"`.
    #[must_use]
    pub fn get(url: impl Into<String>) -> Self {
        Self {
            url: url.into(),
            method: EarlyFetchMethod::Get,
            credentials: EarlyCredentials::SameOrigin,
            accept: DEFAULT_ACCEPT.to_owned(),
            body_b64: None,
        }
    }

    /// Creates an early `POST` fetch spec with a Standard Base64-encoded body.
    #[must_use]
    pub fn post_b64(url: impl Into<String>, body_b64: impl Into<String>) -> Self {
        Self {
            url: url.into(),
            method: EarlyFetchMethod::Post,
            credentials: EarlyCredentials::SameOrigin,
            accept: DEFAULT_ACCEPT.to_owned(),
            body_b64: Some(body_b64.into()),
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

#[derive(Serialize)]
struct EarlyFetchWire<'a> {
    m: &'static str,
    u: &'a str,
    a: &'a str,
    c: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    b: Option<&'a str>,
}

#[derive(Serialize)]
struct EarlySyncWire<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    wt: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    ws: Option<&'a str>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    p: Vec<&'a str>,
}

#[derive(Serialize)]
struct EarlyConfigWire<'a> {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    f: Vec<EarlyFetchWire<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    s: Option<EarlySyncWire<'a>>,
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
    let trimmed = raw.trim();
    if trimmed.is_empty() || contains_header_control_chars(trimmed) {
        None
    } else {
        Some(trimmed)
    }
}

pub(crate) fn render_early_start_script(
    fetches: &[EarlyFetchSpec],
    sync: Option<&EarlySyncSpec>,
) -> Option<String> {
    let mut wire_fetches = Vec::with_capacity(fetches.len());
    for spec in fetches {
        let Some(url) = sanitize_non_empty(&spec.url) else {
            continue;
        };
        let accept = sanitize_non_empty(&spec.accept).unwrap_or(DEFAULT_ACCEPT);
        let body = match spec.method {
            EarlyFetchMethod::Get => None,
            EarlyFetchMethod::Post => spec.body_b64.as_deref().and_then(sanitize_non_empty),
        };
        wire_fetches.push(EarlyFetchWire {
            m: spec.method.as_str(),
            u: url,
            a: accept,
            c: spec.credentials.as_str(),
            b: body,
        });
    }

    let wire_sync = sync.and_then(|s| {
        let wt = s.webtransport_url.as_deref().and_then(sanitize_non_empty);
        let ws = s.ws_url.as_deref().and_then(sanitize_non_empty);
        if wt.is_none() && ws.is_none() {
            return None;
        }
        let p: Vec<&str> = s
            .protocols
            .iter()
            .filter_map(|proto| sanitize_non_empty(proto))
            .collect();
        Some(EarlySyncWire { wt, ws, p })
    });

    if wire_fetches.is_empty() && wire_sync.is_none() {
        return None;
    }

    let cfg = EarlyConfigWire {
        f: wire_fetches,
        s: wire_sync,
    };
    let json = serde_json::to_string(&cfg).ok()?;
    let safe_json = escape_script_json(&json);

    let mut out =
        String::with_capacity(EARLY_START_IIFE_PREFIX.len() + safe_json.len() + 38);
    out.push_str("<script data-nv-early>");
    out.push_str(EARLY_START_IIFE_PREFIX);
    out.push_str(&safe_json);
    out.push_str(");</script>");
    Some(out)
}
