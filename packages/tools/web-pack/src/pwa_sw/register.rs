//! Inline `<script data-nv-sw-register>` rendering and safe HTML injection helpers.

use nativeview_abi::codec::html_entity::escaped;
use std::sync::LazyLock;

use nativeview_web_delivery::manifest::contains_header_control_chars;
use regex::Regex;

use super::{PWA_SW_FILENAME, js_str, validate_sw_url_or_scope};

static SW_REGISTER_SCRIPT_RE: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"(?is)<script\b[^>]*\bdata-nv-sw-register\b").ok());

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
            format!(" nonce=\"{}\"", escaped(trimmed))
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
        if bytes
            .get(i..i + tag.len())
            .is_some_and(|s| s.eq_ignore_ascii_case(tag))
        {
            last_match = Some(i);
            i += tag.len();
            continue;
        }
        i += 1;
    }
    last_match
}

fn starts_with_tag_open(slice: &[u8], prefix: &[u8]) -> bool {
    slice
        .get(..prefix.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
        && slice
            .get(prefix.len())
            .is_some_and(|&next| next == b'>' || next == b'/' || next.is_ascii_whitespace())
}

fn skip_raw_element(bytes: &[u8], mut i: usize, close_tag: &[u8]) -> usize {
    while i < bytes.len() {
        if bytes
            .get(i..i + close_tag.len())
            .is_some_and(|s| s.eq_ignore_ascii_case(close_tag))
        {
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
    if script_url.starts_with('/')
        && !scope.starts_with('/')
        && scope != "."
        && !scope.starts_with("./")
    {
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
