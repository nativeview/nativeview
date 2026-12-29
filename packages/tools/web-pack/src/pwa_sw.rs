//! Origin-root PWA Service Worker (`sw.js`) generator and HTML registration injector.
//!
//! Emits a self-contained, syntax-checked Service Worker with:
//! - `install` / `activate` cache lifecycle + `clients.claim()`,
//! - opt-in or message-triggered `skipWaiting()` (`{ type: "NV_SKIP_WAITING" }`) restricted to
//!   same-origin clients,
//! - safe Web Push & `notificationclick` navigation hooks enforcing strict same-origin `http(s)`
//!   URL allowlisting (matching `packages/modules/notifications/web/js/service-worker.js`).

use std::sync::LazyLock;

use nativeview_web_delivery::manifest::{contains_header_control_chars, validate_same_origin_web_path};
use regex::Regex;

/// Canonical origin-root PWA Service Worker filename.
pub const PWA_SW_FILENAME: &str = "sw.js";

/// Message `type` that requests an installed waiting Service Worker to call `self.skipWaiting()`.
pub const NV_SKIP_WAITING_MESSAGE: &str = "NV_SKIP_WAITING";

/// Shared JS helper verifying that a `message` event's `event.source` belongs to the Service
/// Worker's registration origin before executing privileged commands like `NV_SKIP_WAITING`.
pub const NV_SW_SAME_ORIGIN_SOURCE_JS: &str =
    "const isSameOriginSource = (src) => {\n\
     \x20 if (!src) return false;\n\
     \x20 if (typeof src.url !== \"string\" || src.url.length === 0) return true;\n\
     \x20 try {\n\
     \x20   const expected = self.registration ? new URL(self.registration.scope).origin : self.location.origin;\n\
     \x20   return new URL(src.url).origin === expected;\n\
     \x20 } catch (_) {\n\
     \x20   return false;\n\
     \x20 }\n\
     };";

/// `Cache-Control` header value for mutable origin-root Service Worker scripts (`sw.js`).
pub const SW_MUTABLE_CACHE_CONTROL: &str = "no-cache, no-store, must-revalidate";

static SW_REGISTER_SCRIPT_RE: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"(?is)<script\b[^>]*\bdata-nv-sw-register\b").ok());

/// Options controlling generated origin-root PWA `sw.js` output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PwaSwOptions {
    /// Cache storage prefix (sanitized to ASCII `[A-Za-z0-9._-]`, default `"nv-pwa"`).
    pub cache_prefix: String,
    /// Cache revision tag appended to `cache_prefix` (default `"v1"`).
    pub cache_version: String,
    /// Optional app-shell URLs to precache during `install` (`sw.js` is always excluded).
    pub precache_urls: Vec<String>,
    /// When `true`, `install` calls `self.skipWaiting()` immediately without waiting for
    /// `{ type: "NV_SKIP_WAITING" }` (default `false` so updates are user/app-controlled).
    pub immediate_skip_waiting: bool,
    /// When `true` (default), includes safe Web Push (`push`) and same-origin `notificationclick`
    /// focus/navigate hooks.
    pub push_hooks: bool,
    /// Optional default notification title when a push payload omits `title`.
    pub default_push_title: Option<String>,
    /// Optional default notification icon URL (same-origin relative or `https://`).
    pub default_push_icon: Option<String>,
}

impl Default for PwaSwOptions {
    fn default() -> Self {
        Self {
            cache_prefix: "nv-pwa".to_owned(),
            cache_version: "v1".to_owned(),
            precache_urls: Vec::new(),
            immediate_skip_waiting: false,
            push_hooks: true,
            default_push_title: None,
            default_push_icon: None,
        }
    }
}

/// Validates a PWA Service Worker script URL or scope path via the unified
/// `nativeview-web-delivery` validator.
pub fn validate_sw_url_or_scope(raw: &str) -> Result<String, String> {
    validate_same_origin_web_path(raw, false)
        .map(str::to_owned)
        .map_err(|reason| format!("invalid service worker URL/scope '{raw}': {reason}"))
}

fn sanitize_cache_token(raw: &str, fallback: &str) -> String {
    let cleaned: String = raw
        .trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        .collect();
    if cleaned.is_empty() {
        fallback.to_owned()
    } else {
        cleaned
    }
}

fn escape_js_json(json: String) -> String {
    json.replace('<', "\\u003c")
        .replace('>', "\\u003e")
        .replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029")
}

fn js_str(raw: &str) -> String {
    escape_js_json(serde_json::to_string(raw).unwrap_or_else(|_| "\"\"".to_owned()))
}

fn escape_html_attr(raw: &str) -> String {
    raw.replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// Renders the standalone, IIFE-wrapped Web Push (`push`) and same-origin `notificationclick`
/// hook block so both `nv build -t web` and `nv package -t web` share one single-source push
/// implementation.
#[must_use]
pub fn render_pwa_push_hooks_js(
    default_push_title: Option<&str>,
    default_push_icon: Option<&str>,
) -> String {
    let default_title = default_push_title
        .filter(|s| !s.trim().is_empty())
        .map(js_str)
        .unwrap_or_else(|| "null".to_owned());
    let default_icon = default_push_icon
        .and_then(|s| validate_sw_url_or_scope(s).ok())
        .map(|s| js_str(&s))
        .unwrap_or_else(|| "null".to_owned());

    format!(
        "(() => {{\n\
         \x20 const NV_PUSH_CHANNEL = \"nv.pwa.push\";\n\
         \x20 const NV_DEFAULT_PUSH_TITLE = {default_title};\n\
         \x20 const NV_DEFAULT_PUSH_ICON = {default_icon};\n\
         \n\
         \x20 const scopeOrigin = () => {{\n\
         \x20   try {{\n\
         \x20     return new URL(self.registration.scope).origin;\n\
         \x20   }} catch (_) {{\n\
         \x20     return self.location.origin;\n\
         \x20   }}\n\
         \x20 }};\n\
         \n\
         \x20 const resolveSameOriginUrlOrNull = (rawUrl) => {{\n\
         \x20   if (typeof rawUrl !== \"string\" || rawUrl.trim().length === 0) return null;\n\
         \x20   try {{\n\
         \x20     const base = self.registration ? self.registration.scope : self.location.origin + \"/\";\n\
         \x20     const resolved = new URL(rawUrl, base);\n\
         \x20     const allowedProto = resolved.protocol === \"https:\" || resolved.protocol === \"http:\";\n\
         \x20     return allowedProto && resolved.origin === scopeOrigin() ? resolved.href : null;\n\
         \x20   }} catch (_) {{\n\
         \x20     return null;\n\
         \x20   }}\n\
         \x20 }};\n\
         \n\
         \x20 const resolveSameOriginUrl = (rawUrl) => {{\n\
         \x20   const fallback = self.registration ? self.registration.scope : self.location.origin + \"/\";\n\
         \x20   return resolveSameOriginUrlOrNull(rawUrl) || fallback;\n\
         \x20 }};\n\
         \n\
         \x20 const resolveMediaUrl = (rawUrl) => {{\n\
         \x20   if (typeof rawUrl !== \"string\" || rawUrl.trim().length === 0) return null;\n\
         \x20   try {{\n\
         \x20     const base = self.registration ? self.registration.scope : self.location.href;\n\
         \x20     const resolved = new URL(rawUrl, base);\n\
         \x20     const localHttp = resolved.protocol === \"http:\" && resolved.origin === scopeOrigin();\n\
         \x20     return resolved.protocol === \"https:\" || localHttp ? resolved.href : null;\n\
         \x20   }} catch (_) {{\n\
         \x20     return null;\n\
         \x20   }}\n\
         \x20 }};\n\
         \n\
         \x20 self.addEventListener(\"push\", (event) => {{\n\
         \x20   event.waitUntil(\n\
         \x20     (async () => {{\n\
         \x20       let payload = {{}};\n\
         \x20       if (event.data) {{\n\
         \x20         try {{\n\
         \x20           payload = event.data.json();\n\
         \x20         }} catch (_) {{\n\
         \x20           payload = {{ body: event.data.text() }};\n\
         \x20         }}\n\
         \x20       }}\n\
         \x20       if (!payload || typeof payload !== \"object\") payload = {{ body: String(payload) }};\n\
         \x20       const n = payload.notification && typeof payload.notification === \"object\"\n\
         \x20         ? Object.assign({{}}, payload, payload.notification)\n\
         \x20         : payload;\n\
         \x20       const title = typeof n.title === \"string\" && n.title.length > 0 ? n.title : NV_DEFAULT_PUSH_TITLE;\n\
         \x20       const body = typeof n.body === \"string\" ? n.body : \"\";\n\
         \x20       const silent = n.silent === true || !title;\n\
         \x20       const url = resolveSameOriginUrlOrNull(n.url);\n\
         \x20       const tag = typeof n.tag === \"string\" && n.tag.length > 0 ? n.tag : undefined;\n\
         \x20       const icon = resolveMediaUrl(n.icon) || resolveMediaUrl(NV_DEFAULT_PUSH_ICON);\n\
         \x20       const image = resolveMediaUrl(n.image);\n\
         \x20       const badge = resolveMediaUrl(n.badge);\n\
         \x20       const clients = await self.clients.matchAll({{ type: \"window\", includeUncontrolled: true }});\n\
         \x20       for (const client of clients) {{\n\
         \x20         client.postMessage({{ nv: NV_PUSH_CHANNEL, type: \"push\", title, body, url, silent, data: n.data ?? null }});\n\
         \x20       }}\n\
         \x20       if (silent) return;\n\
         \x20       const options = {{\n\
         \x20         body,\n\
         \x20         tag,\n\
         \x20         data: {{ url, data: n.data ?? null, foreground: n.foreground !== false }},\n\
         \x20       }};\n\
         \x20       if (icon) options.icon = icon;\n\
         \x20       if (image) options.image = image;\n\
         \x20       if (badge) options.badge = badge;\n\
         \x20       await self.registration.showNotification(title, options);\n\
         \x20     }})()\n\
         \x20   );\n\
         \x20 }});\n\
         \n\
         \x20 self.addEventListener(\"notificationclick\", (event) => {{\n\
         \x20   event.notification.close();\n\
         \x20   event.waitUntil(\n\
         \x20     (async () => {{\n\
         \x20       const d = (event.notification && event.notification.data) || {{}};\n\
         \x20       const foreground = d.foreground !== false;\n\
         \x20       const targetHref = resolveSameOriginUrl(d.url);\n\
         \x20       const list = await self.clients.matchAll({{ type: \"window\", includeUncontrolled: true }});\n\
         \x20       let target = list.find((c) => c.focused) || list.find((c) => c.visibilityState === \"visible\") || list[0] || null;\n\
         \x20       if (foreground) {{\n\
         \x20         if (target) {{\n\
         \x20           try {{\n\
         \x20             if (typeof target.navigate === \"function\" && d.url && target.url !== targetHref) {{\n\
         \x20               target = (await target.navigate(targetHref)) || target;\n\
         \x20             }}\n\
         \x20           }} catch (_) {{}}\n\
         \x20           try {{\n\
         \x20             if (typeof target.focus === \"function\") target = (await target.focus()) || target;\n\
         \x20           }} catch (_) {{}}\n\
         \x20         }} else if (typeof self.clients.openWindow === \"function\") {{\n\
         \x20           try {{\n\
         \x20             target = await self.clients.openWindow(targetHref);\n\
         \x20           }} catch (_) {{}}\n\
         \x20         }}\n\
         \x20       }}\n\
         \x20       if (target && typeof target.postMessage === \"function\") {{\n\
         \x20         target.postMessage({{\n\
         \x20           nv: NV_PUSH_CHANNEL,\n\
         \x20           type: \"notificationclick\",\n\
         \x20           url: targetHref,\n\
         \x20           tag: event.notification ? event.notification.tag : null,\n\
         \x20           action: event.action || null,\n\
         \x20           data: d.data ?? null,\n\
         \x20         }});\n\
         \x20       }}\n\
         \x20     }})()\n\
         \x20   );\n\
         \x20 }});\n\
         }})();\n"
    )
}

/// Renders a deterministic, syntax-valid origin-root PWA Service Worker script (`sw.js`).
#[must_use]
pub fn render_pwa_service_worker_js(opts: &PwaSwOptions) -> String {
    let prefix = sanitize_cache_token(&opts.cache_prefix, "nv-pwa");
    let version = sanitize_cache_token(&opts.cache_version, "v1");
    let cache_name = format!("{prefix}-{version}");

    let filtered_precache: Vec<String> = opts
        .precache_urls
        .iter()
        .filter_map(|u| validate_sw_url_or_scope(u).ok())
        .filter(|u| {
            let last = u.rsplit('/').next().unwrap_or(u);
            !last.eq_ignore_ascii_case(PWA_SW_FILENAME)
        })
        .collect();

    let prefix_js = js_str(&prefix);
    let cache_name_js = js_str(&cache_name);
    let precache_js = escape_js_json(
        serde_json::to_string(&filtered_precache).unwrap_or_else(|_| "[]".to_owned()),
    );
    let immediate_skip = if opts.immediate_skip_waiting { "true" } else { "false" };

    let mut js = format!(
        "// Generated by Native View Engine PWA Service Worker staging.\n\
         \"use strict\";\n\
         (() => {{\n\
         \x20 const NV_CACHE_PREFIX = {prefix_js};\n\
         \x20 const NV_CACHE_NAME = {cache_name_js};\n\
         \x20 const NV_PRECACHE_URLS = {precache_js};\n\
         \x20 const NV_IMMEDIATE_SKIP_WAITING = {immediate_skip};\n\
         \x20 const NV_SKIP_WAITING = \"{NV_SKIP_WAITING_MESSAGE}\";\n\
         \n\
         {NV_SW_SAME_ORIGIN_SOURCE_JS}\n\
         \n\
         \x20 self.addEventListener(\"install\", (event) => {{\n\
         \x20   event.waitUntil(\n\
         \x20     (async () => {{\n\
         \x20       if (NV_PRECACHE_URLS.length > 0 && typeof caches !== \"undefined\") {{\n\
         \x20         const cache = await caches.open(NV_CACHE_NAME);\n\
         \x20         await cache.addAll(NV_PRECACHE_URLS);\n\
         \x20       }}\n\
         \x20       if (NV_IMMEDIATE_SKIP_WAITING) {{\n\
         \x20         await self.skipWaiting();\n\
         \x20       }}\n\
         \x20     }})()\n\
         \x20   );\n\
         \x20 }});\n\
         \n\
         \x20 self.addEventListener(\"activate\", (event) => {{\n\
         \x20   event.waitUntil(\n\
         \x20     (async () => {{\n\
         \x20       if (typeof caches !== \"undefined\") {{\n\
         \x20         const keys = await caches.keys();\n\
         \x20         await Promise.all(\n\
         \x20           keys\n\
         \x20             .filter((k) => k.startsWith(NV_CACHE_PREFIX + \"-\") && k !== NV_CACHE_NAME)\n\
         \x20             .map((k) => caches.delete(k))\n\
         \x20         );\n\
         \x20       }}\n\
         \x20       if (self.clients && typeof self.clients.claim === \"function\") {{\n\
         \x20         await self.clients.claim();\n\
         \x20       }}\n\
         \x20     }})()\n\
         \x20   );\n\
         \x20 }});\n\
         \n\
         \x20 self.addEventListener(\"message\", (event) => {{\n\
         \x20   const msg = event && event.data;\n\
         \x20   if (!msg || typeof msg !== \"object\") return;\n\
         \x20   if (msg.type === NV_SKIP_WAITING) {{\n\
         \x20     if (!isSameOriginSource(event.source)) return;\n\
         \x20     const p = Promise.resolve(self.skipWaiting()).then(() => {{\n\
         \x20       if (event.ports && event.ports[0]) {{\n\
         \x20         event.ports[0].postMessage({{ type: \"NV_SKIP_WAITING_ACK\", cacheName: NV_CACHE_NAME }});\n\
         \x20       }}\n\
         \x20     }});\n\
         \x20     if (typeof event.waitUntil === \"function\") event.waitUntil(p);\n\
         \x20   }}\n\
         \x20 }});\n\
         }})();\n"
    );

    if opts.push_hooks {
        js.push('\n');
        js.push_str(&render_pwa_push_hooks_js(
            opts.default_push_title.as_deref(),
            opts.default_push_icon.as_deref(),
        ));
    }

    js
}

fn format_sw_register_script_tag(
    script_url: &str,
    scope: &str,
    nonce: Option<&str>,
) -> Result<String, String> {
    let nonce_attr = match nonce {
        Some(n) => {
            let trimmed = n.trim();
            if trimmed.is_empty() || contains_header_control_chars(n) {
                return Err("invalid CSP script nonce".to_owned());
            }
            format!(" nonce=\"{}\"", escape_html_attr(trimmed))
        }
        None => String::new(),
    };
    let url_js = js_str(script_url);
    let scope_js = js_str(scope);
    Ok(format!(
        "<script data-nv-sw-register{nonce_attr}>(function(){{if(!(\"serviceWorker\" in navigator))return;\
         var reg=function(){{var p=navigator.serviceWorker.register({url_js},{{scope:{scope_js}}});\
         window.__nvSwRegistration=p;if(p&&typeof p.then===\"function\")p.then(function(r){{window.__nvSwReg=r;}}).catch(function(){{}});}};\
         if(document.readyState===\"complete\"){{reg();}}else{{window.addEventListener(\"load\",reg,{{once:true}});}}}})();</script>"
    ))
}

/// Renders an inline `<script data-nv-sw-register>` tag (with optional CSP `nonce`) that
/// registers `script_url` with `scope`, attaching `.catch(() => {})` so private browsing or
/// non-secure dev origins never trigger `unhandledrejection`.
pub fn render_sw_register_script_with_nonce(
    script_url: &str,
    scope: &str,
    nonce: Option<&str>,
) -> Result<String, String> {
    let clean_url = validate_sw_url_or_scope(script_url)?;
    let clean_scope = validate_sw_url_or_scope(scope)?;
    format_sw_register_script_tag(&clean_url, &clean_scope, nonce)
}

/// Renders an inline `<script data-nv-sw-register>` tag that registers `script_url` with `scope`.
pub fn render_sw_register_script(script_url: &str, scope: &str) -> Result<String, String> {
    render_sw_register_script_with_nonce(script_url, scope, None)
}

/// Finds the byte index of the **last** closing `</body>` (or `</head>` if no `</body>` exists)
/// strictly outside HTML comments (`<!-- ... -->`), `<script>...</script>`, and `<style>...</style>`.
fn find_last_closing_tag_outside_raw_blocks(html: &str, tag: &[u8]) -> Option<usize> {
    let bytes = html.as_bytes();
    let mut i = 0usize;
    let mut last_match = None;

    while i < bytes.len() {
        if bytes[i] != b'<' {
            i += 1;
            continue;
        }
        if bytes[i..].starts_with(b"<!--") {
            if let Some(end) = find_subslice(&bytes[i + 4..], b"-->") {
                i = i + 4 + end + 3;
                continue;
            }
            break;
        }
        if starts_with_tag_open(&bytes[i..], b"<script") {
            i = skip_raw_element(bytes, i + 7, b"</script>");
            continue;
        }
        if starts_with_tag_open(&bytes[i..], b"<style") {
            i = skip_raw_element(bytes, i + 6, b"</style>");
            continue;
        }
        if bytes.get(i..i + tag.len()).is_some_and(|s| s.eq_ignore_ascii_case(tag)) {
            last_match = Some(i);
            i += tag.len();
            continue;
        }
        i += 1;
    }
    last_match
}

fn starts_with_tag_open(slice: &[u8], prefix: &[u8]) -> bool {
    slice.get(..prefix.len()).is_some_and(|head| head.eq_ignore_ascii_case(prefix))
        && slice.get(prefix.len()).is_some_and(|&next| {
            next == b'>' || next == b'/' || next.is_ascii_whitespace()
        })
}

fn skip_raw_element(bytes: &[u8], mut i: usize, close_tag: &[u8]) -> usize {
    while i < bytes.len() {
        if bytes.get(i..i + close_tag.len()).is_some_and(|s| s.eq_ignore_ascii_case(close_tag)) {
            return i + close_tag.len();
        }
        i += 1;
    }
    bytes.len()
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn insert_sw_script_tag(html: &str, tag: &str) -> String {
    let insert_at = find_last_closing_tag_outside_raw_blocks(html, b"</body>")
        .or_else(|| find_last_closing_tag_outside_raw_blocks(html, b"</head>"));
    if let Some(pos) = insert_at {
        let mut out = String::with_capacity(html.len() + tag.len() + 2);
        out.push_str(&html[..pos]);
        out.push_str(tag);
        out.push('\n');
        out.push_str(&html[pos..]);
        out
    } else {
        format!("{html}\n{tag}\n")
    }
}

/// Idempotently injects `<script data-nv-sw-register>` (with optional CSP `nonce`) into `html`
/// before the last real `</body>` (or `</head>`).
pub fn inject_sw_registration_html_with_nonce(
    html: &str,
    script_url: &str,
    scope: &str,
    nonce: Option<&str>,
) -> Result<String, String> {
    if SW_REGISTER_SCRIPT_RE
        .as_ref()
        .is_some_and(|re| re.is_match(html))
    {
        return Ok(html.to_owned());
    }
    let tag = render_sw_register_script_with_nonce(script_url, scope, nonce)?;
    Ok(insert_sw_script_tag(html, &tag))
}

/// Idempotently injects `<script data-nv-sw-register>` for a staged HTML document nested `depth`
/// directories below the bundle root `sw.js` (`depth == 0` registers `"/sw.js"` or `"./sw.js"`;
/// `depth > 0` registers `"../".repeat(depth) + "sw.js"` without weakening user-input `..`
/// validation on `scope`).
pub fn inject_sw_registration_html_at_depth(
    html: &str,
    depth: usize,
    configured_scope: Option<&str>,
    nonce: Option<&str>,
) -> Result<String, String> {
    if SW_REGISTER_SCRIPT_RE
        .as_ref()
        .is_some_and(|re| re.is_match(html))
    {
        return Ok(html.to_owned());
    }
    let clean_scope = configured_scope
        .map(validate_sw_url_or_scope)
        .transpose()?;
    let script_url = if depth == 0 {
        if clean_scope.as_deref().is_some_and(|s| s.starts_with('.')) {
            format!("./{PWA_SW_FILENAME}")
        } else {
            format!("/{PWA_SW_FILENAME}")
        }
    } else {
        format!("{}{PWA_SW_FILENAME}", "../".repeat(depth))
    };
    let scope = match clean_scope {
        Some(s) => s,
        None if depth == 0 => "/".to_owned(),
        None => "../".repeat(depth),
    };
    if script_url.starts_with('/') && !scope.starts_with('/') && scope != "." && !scope.starts_with("./") {
        return Err(format!(
            "PWA service worker scope '{scope}' is incompatible with script URL '{script_url}'"
        ));
    }
    let tag = format_sw_register_script_tag(&script_url, &scope, nonce)?;
    Ok(insert_sw_script_tag(html, &tag))
}

/// Idempotently injects `<script data-nv-sw-register>` into `html` before the last `</body>` (or `</head>`).
pub fn inject_sw_registration_html(
    html: &str,
    script_url: &str,
    scope: &str,
) -> Result<String, String> {
    inject_sw_registration_html_with_nonce(html, script_url, scope, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_valid_sw_with_skip_waiting_origin_check_and_sanitized_push_url() {
        let js = render_pwa_service_worker_js(&PwaSwOptions {
            cache_prefix: "acme-app".to_owned(),
            cache_version: "2026.1".to_owned(),
            precache_urls: vec![
                "/".to_owned(),
                "/sw.js".to_owned(),
                "/index.html".to_owned(),
                "/a\u{2028}b".to_owned(),
            ],
            immediate_skip_waiting: false,
            push_hooks: true,
            default_push_title: Some("Acme".to_owned()),
            default_push_icon: Some("/nv-app-icon-192.png".to_owned()),
        });
        assert!(js.contains("NV_SKIP_WAITING"));
        assert!(js.contains("isSameOriginSource(event.source)"));
        assert!(js.contains("self.clients.claim()"));
        assert!(js.contains("addEventListener(\"push\""));
        assert!(js.contains("const url = resolveSameOriginUrlOrNull(n.url);"));
        assert!(js.contains("addEventListener(\"notificationclick\""));
        assert!(!js.contains('\u{2028}'), "U+2028 must be escaped in JS");
        assert!(!js.contains('\u{2029}'), "U+2029 must be escaped in JS");
        assert!(!js.contains("\"/sw.js\""), "sw.js itself must never be precached");
        assert!(js.contains("\"/index.html\""));

        // Verify syntax via `node --check` when Node is installed on PATH.
        if let Ok(tmp) = tempfile::tempdir() {
            let sw_path = tmp.path().join("sw.js");
            std::fs::write(&sw_path, &js).expect("write sw.js");
            if let Ok(out) = std::process::Command::new("node")
                .arg("--check")
                .arg(&sw_path)
                .output()
            {
                assert!(
                    out.status.success(),
                    "node --check failed for emitted sw.js:\n{}\n{}",
                    String::from_utf8_lossy(&out.stdout),
                    String::from_utf8_lossy(&out.stderr)
                );
            }
        }
    }

    #[test]
    fn validates_sw_urls_injects_before_last_real_body_and_supports_nonce() {
        assert!(validate_sw_url_or_scope("/sw.js").is_ok());
        assert!(validate_sw_url_or_scope("/app/").is_ok());
        for bad in [
            "",
            "javascript:alert(1)",
            "data:text/javascript,1",
            "../sw.js",
            "/app/%2e%2e/sw.js",
            "//evil.example/sw.js",
            "/sw.js\n",
        ] {
            assert!(validate_sw_url_or_scope(bad).is_err(), "must reject {bad:?}");
        }

        // Must ignore `</body>` inside comments and `<script>` strings and inject before the real last `</body>`.
        let html = "<!doctype html><html><head><title>A</title></head><body>\
                    <!-- </body> --><script>var s='</body>';</script><div id=\"app\"></div></body></html>";
        let once = inject_sw_registration_html_with_nonce(html, "/sw.js", "/", Some("abc123"))
            .expect("inject");
        assert!(once.contains("<script data-nv-sw-register nonce=\"abc123\">"));
        assert!(once.contains(".catch(function(){})"));
        let injected_pos = once.find("data-nv-sw-register").expect("tag");
        let app_div_pos = once.find("<div id=\"app\"></div>").expect("app div");
        assert!(
            injected_pos > app_div_pos,
            "must inject before real final </body>, not inside comment/script:\n{once}"
        );
        let twice = inject_sw_registration_html_with_nonce(&once, "/sw.js", "/", Some("abc123"))
            .expect("idempotent");
        assert_eq!(once, twice);
    }
}
