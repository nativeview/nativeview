//! Percent-encoded query-string and flat JSON configuration parser ([`IslandConfig`]) for
//! external `mount_island(app, mountId, config)` boundaries.

use crate::{percent_decode, percent_encode};

/// Typed configuration parsed from the `config` string handed to `mount_island(app, mountId, config)`
/// (`key=value&...`, e.g. `sync=wss%3A%2F%2Fhost%2Fws&room=demo&reset=1`, or a flat JSON object
/// `{"demo":"forms","theme":"light","chrome":"minimal"}`). Never reads `window.location`.
///
/// # Examples
///
/// ```rust
/// use nativeview_island::IslandConfig;
///
/// let cfg = IslandConfig::parse("sync=wss%3A%2F%2Fexample.test%2Fws&room=docs&token=abc");
/// assert_eq!(cfg.room.as_deref(), Some("docs"));
/// assert_eq!(
///     cfg.effective_ws_url().as_deref(),
///     Some("wss://example.test/ws?room=docs&token=abc"),
/// );
/// ```
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct IslandConfig {
    /// Base WebSocket / WebTransport sync endpoint (`sync=` or `ws=` parameter).
    pub sync_url: Option<String>,
    /// Optional multiplayer room identifier (`room=` parameter).
    pub room: Option<String>,
    /// Optional authentication token appended to the sync URL (`token=` parameter).
    pub token: Option<String>,
    /// Whether the island should clear its persisted state on mount (`reset=1` / `reset=true`).
    pub reset: bool,
    /// Optional deep-link demo/section slug (`demo=` parameter or JSON key).
    pub demo: Option<String>,
    /// Optional color scheme override (`theme=dark|light` parameter or JSON key).
    pub theme: Option<String>,
    /// Optional shell chrome density (`chrome=full|minimal` parameter or JSON key).
    pub chrome: Option<String>,
    /// Additional string key-value props forwarded to `NV_IFACE_COMPONENT::set_props`.
    pub props: Vec<(String, String)>,
}

fn canonical_theme(raw: &str) -> Option<&'static str> {
    let s = raw.trim();
    if s.eq_ignore_ascii_case("dark") {
        Some("dark")
    } else if s.eq_ignore_ascii_case("light") {
        Some("light")
    } else {
        None
    }
}

fn canonical_chrome(raw: &str) -> Option<&'static str> {
    let s = raw.trim();
    if s.eq_ignore_ascii_case("full") {
        Some("full")
    } else if s.eq_ignore_ascii_case("minimal") {
        Some("minimal")
    } else {
        None
    }
}

fn parse_json_str(bytes: &[u8], i: &mut usize) -> Option<String> {
    if bytes.get(*i).copied() != Some(b'"') {
        return None;
    }
    *i += 1;
    let mut out = String::new();
    while *i < bytes.len() {
        let b = bytes[*i];
        *i += 1;
        match b {
            b'"' => return Some(out),
            b'\\' => {
                let esc = *bytes.get(*i)?;
                *i += 1;
                match esc {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    _ => out.push(esc as char),
                }
            }
            _ => {
                let start = *i - 1;
                while *i < bytes.len() && bytes[*i] != b'"' && bytes[*i] != b'\\' {
                    *i += 1;
                }
                if let Ok(chunk) = core::str::from_utf8(&bytes[start..*i]) {
                    out.push_str(chunk);
                }
            }
        }
    }
    None
}

fn skip_ws(bytes: &[u8], i: &mut usize) {
    while *i < bytes.len() && matches!(bytes[*i], b' ' | b'\t' | b'\r' | b'\n') {
        *i += 1;
    }
}

impl IslandConfig {
    fn apply_kv(&mut self, key: &str, value: &str, collect_unknown: bool) {
        let k = key.trim();
        let v = value.trim();
        if k.is_empty() || v.is_empty() {
            return;
        }
        match k {
            "sync" | "ws" => self.sync_url = Some(v.to_string()),
            "room" => self.room = Some(v.to_string()),
            "token" => self.token = Some(v.to_string()),
            "reset" => self.reset = v == "1" || v.eq_ignore_ascii_case("true"),
            "demo" => self.demo = Some(v.to_string()),
            "theme" => {
                if let Some(c) = canonical_theme(v) {
                    self.theme = Some(c.to_string());
                }
            }
            "chrome" => {
                if let Some(c) = canonical_chrome(v) {
                    self.chrome = Some(c.to_string());
                }
            }
            "section" => self.upsert_prop("section", v),
            other if collect_unknown => self.upsert_prop(other, v),
            _ => {}
        }
    }

    fn upsert_prop(&mut self, key: &str, value: &str) {
        if let Some((_, existing)) = self.props.iter_mut().find(|(k, _)| k == key) {
            existing.clear();
            existing.push_str(value);
        } else {
            self.props.push((key.to_string(), value.to_string()));
        }
    }

    fn parse_flat_json(raw: &str) -> Self {
        let mut out = Self::default();
        let bytes = raw.as_bytes();
        let mut i = 0;
        skip_ws(bytes, &mut i);
        if bytes.get(i).copied() != Some(b'{') {
            return out;
        }
        i += 1;
        loop {
            skip_ws(bytes, &mut i);
            if i >= bytes.len() || bytes[i] == b'}' {
                break;
            }
            let Some(key) = parse_json_str(bytes, &mut i) else {
                break;
            };
            skip_ws(bytes, &mut i);
            if bytes.get(i).copied() != Some(b':') {
                break;
            }
            i += 1;
            skip_ws(bytes, &mut i);
            let val = if bytes.get(i).copied() == Some(b'"') {
                match parse_json_str(bytes, &mut i) {
                    Some(s) => s,
                    None => break,
                }
            } else {
                let start = i;
                while i < bytes.len()
                    && !matches!(bytes[i], b',' | b'}' | b' ' | b'\t' | b'\r' | b'\n')
                {
                    i += 1;
                }
                core::str::from_utf8(&bytes[start..i]).unwrap_or("").to_string()
            };
            if val != "null" {
                out.apply_kv(&key, &val, true);
            }
            skip_ws(bytes, &mut i);
            if bytes.get(i).copied() == Some(b',') {
                i += 1;
            } else {
                break;
            }
        }
        out
    }

    /// Parses either a percent-encoded query-style `config` string (`demo=forms&theme=dark`) or a
    /// flat JSON object (`{"demo":"forms","theme":"light","chrome":"minimal"}`).
    pub fn parse(raw: &str) -> Self {
        let trimmed = raw.trim();
        if trimmed.starts_with('{') {
            return Self::parse_flat_json(trimmed);
        }
        let mut out = Self::default();
        for pair in trimmed.trim_start_matches('?').split('&') {
            let Some((k, v)) = pair.split_once('=') else {
                if pair.trim() == "reset" {
                    out.reset = true;
                }
                continue;
            };
            let decoded = percent_decode(v.trim());
            out.apply_kv(k, &decoded, false);
        }
        out
    }

    /// Returns the ordered `(key, value)` launch props (`demo`, `theme`, `chrome`, and any extra
    /// props) to forward into `NV_IFACE_COMPONENT::set_props`.
    pub fn launch_props(&self) -> Vec<(String, String)> {
        let mut out = Vec::with_capacity(3 + self.props.len());
        if let Some(ref demo) = self.demo {
            out.push(("demo".to_string(), demo.clone()));
        }
        if let Some(ref theme) = self.theme {
            out.push(("theme".to_string(), theme.clone()));
        }
        if let Some(ref chrome) = self.chrome {
            out.push(("chrome".to_string(), chrome.clone()));
        }
        out.extend(self.props.iter().cloned());
        out
    }

    /// Builds the effective WebSocket sync URL, percent-encoding `room` and `token` so neither
    /// can inject extra query parameters or fragments.
    pub fn effective_ws_url(&self) -> Option<String> {
        let base = self.sync_url.as_deref()?;
        let mut url = base.to_string();
        let mut sep = if url.contains('?') { '&' } else { '?' };
        if let Some(ref room) = self.room {
            url.push(sep);
            url.push_str("room=");
            percent_encode(room, &mut url);
            sep = '&';
        }
        if let Some(ref token) = self.token {
            url.push(sep);
            url.push_str("token=");
            percent_encode(token, &mut url);
        }
        Some(url)
    }
}
