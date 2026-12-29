//! Origin-root PWA Service Worker (`sw.js`) generator and HTML registration injector.
//!
//! Emits a self-contained, syntax-checked Service Worker with:
//! - `install` / `activate` cache lifecycle + `clients.claim()`,
//! - opt-in or message-triggered `skipWaiting()` (`{ type: "NV_SKIP_WAITING" }`) restricted to
//!   same-origin clients,
//! - safe Web Push & `notificationclick` navigation hooks enforcing strict same-origin `http(s)`
//!   URL allowlisting (matching `packages/modules/notifications/web/js/service-worker.js`).

mod register;
#[cfg(test)]
mod tests;

use nativeview_web_delivery::manifest::validate_same_origin_web_path;

pub use register::{
    inject_sw_registration_html, inject_sw_registration_html_at_depth,
    inject_sw_registration_html_with_nonce, render_sw_register_script,
    render_sw_register_script_with_nonce,
};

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

pub(super) fn js_str(raw: &str) -> String {
    escape_js_json(serde_json::to_string(raw).unwrap_or_else(|_| "\"\"".to_owned()))
}

pub(super) fn escape_html_attr(raw: &str) -> String {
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
