//! Zero-serialization MDN `Sec-CH-*` Client Hints parser (RFC 8941 Structured Field syntax)
//! for Server-Side Rendering (SSR) viewport, color-scheme, reduced-motion, DPR, and mobile
//! adaptation before any client JavaScript/WASM executes.
//!
//! Reference:
//! - <https://developer.mozilla.org/en-US/docs/Web/HTTP/Guides/Client_hints>
//! - <https://www.rfc-editor.org/rfc/rfc8941.html>

use nativeview_abi::num::parse_f32;

use crate::media::MediaEnv;

/// `Accept-CH` response header opting browsers into sending user-preference, viewport, DPR,
/// network/hardware capability, and device-class Client Hints on subsequent requests.
pub const SSR_ACCEPT_CH_HEADER: &str = "Sec-CH-Prefers-Color-Scheme, Sec-CH-Prefers-Reduced-Motion, Sec-CH-Prefers-Reduced-Transparency, Sec-CH-Viewport-Width, Sec-CH-Viewport-Height, Sec-CH-DPR, Sec-CH-UA-Mobile, Sec-CH-UA-Platform, Save-Data, ECT, Device-Memory";

/// `Critical-CH` response header requesting an immediate transparent retry if color-scheme or
/// viewport-width hints were absent from the first request.
pub const SSR_CRITICAL_CH_HEADER: &str = "Sec-CH-Prefers-Color-Scheme, Sec-CH-Viewport-Width";

/// `Vary` response header ensuring intermediate caches key SSR HTML variants by the hints that
/// affect initial server rendering.
pub const SSR_VARY_HEADER: &str = "Sec-CH-Prefers-Color-Scheme, Sec-CH-Prefers-Reduced-Motion, Sec-CH-Viewport-Width, Sec-CH-UA-Mobile";

const MOBILE_FALLBACK_WIDTH_PT: f32 = 390.0;
const MOBILE_FALLBACK_HEIGHT_PT: f32 = 844.0;
const MAX_PLATFORM_LEN: usize = 64;
const MAX_VIEWPORT_PT: f32 = 65_535.0;
const MAX_DPR: f32 = 16.0;
const MAX_DOWNLINK_MBPS: f32 = 100_000.0;
const MAX_RTT_MS: u32 = 60_000;
const MAX_DEVICE_MEMORY_GB: f32 = 1024.0;

/// Coarse client device/network capability tier derived from HTTP Client Hints or runtime probing.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum DeviceTier {
    /// Save-Data, slow/high-latency network, or low-memory (`<= 2 GiB`) client.
    Constrained = 0,
    /// Balanced default capability tier when signals are mixed or absent.
    #[default]
    Standard = 1,
    /// Fast network (`4g` or `>= 5 Mbps`, `RTT < 100 ms`) with ample memory (`>= 4 GiB`).
    High = 2,
}

impl DeviceTier {
    /// Returns the canonical lowercase string token (`"constrained"`, `"standard"`, or `"high"`).
    #[inline]
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Constrained => "constrained",
            Self::Standard => "standard",
            Self::High => "high",
        }
    }

    /// Parses a case-insensitive [`DeviceTier`] token (`"constrained"`, `"standard"`, `"high"`).
    #[inline]
    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        let trimmed = raw.trim();
        if trimmed.eq_ignore_ascii_case("constrained") {
            Some(Self::Constrained)
        } else if trimmed.eq_ignore_ascii_case("standard") {
            Some(Self::Standard)
        } else if trimmed.eq_ignore_ascii_case("high") {
            Some(Self::High)
        } else {
            None
        }
    }
}

/// MDN Network Information API effective connection type (`ECT` / `Sec-CH-ECT`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum EffectiveConnectionType {
    /// `slow-2g`
    Slow2g,
    /// `2g`
    TwoG,
    /// `3g`
    ThreeG,
    /// `4g`
    FourG,
}

impl EffectiveConnectionType {
    /// Returns the canonical MDN token (`"slow-2g"`, `"2g"`, `"3g"`, or `"4g"`).
    #[inline]
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Slow2g => "slow-2g",
            Self::TwoG => "2g",
            Self::ThreeG => "3g",
            Self::FourG => "4g",
        }
    }

    /// Parses an RFC 8941 string/token `ECT` / `Sec-CH-ECT` value without heap allocation.
    #[inline]
    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        let s = strip_optional_quotes(raw)?;
        if s.eq_ignore_ascii_case("slow-2g") {
            Some(Self::Slow2g)
        } else if s.eq_ignore_ascii_case("2g") {
            Some(Self::TwoG)
        } else if s.eq_ignore_ascii_case("3g") {
            Some(Self::ThreeG)
        } else if s.eq_ignore_ascii_case("4g") {
            Some(Self::FourG)
        } else {
            None
        }
    }
}

/// Parsed MDN `Sec-CH-*` Client Hints snapshot driving initial SSR [`MediaEnv`] evaluation
/// and [`DeviceTier`] classification.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ClientHintsSnapshot {
    /// Synthesized [`MediaEnv`] derived from viewport, color-scheme, reduced-motion, and mobile hints.
    pub media: MediaEnv,
    /// Parsed `Sec-CH-DPR` device pixel ratio, if valid.
    pub dpr: Option<f32>,
    /// Parsed `Sec-CH-Prefers-Reduced-Transparency` preference (`true` = `reduce`), if present.
    pub reduced_transparency: Option<bool>,
    /// Parsed `Sec-CH-UA-Mobile` mobile user-agent flag, if present.
    pub mobile: Option<bool>,
    /// Parsed `Sec-CH-UA-Platform` OS platform token (e.g. `"macOS"`, `"Android"`), if present.
    pub platform: Option<String>,
    /// `true` when the client sent `Save-Data: on`.
    pub save_data: bool,
    /// Parsed `ECT` / `Sec-CH-ECT` effective connection type, if valid.
    pub ect: Option<EffectiveConnectionType>,
    /// Parsed `Downlink` / `Sec-CH-Downlink` bandwidth estimate in Mbps, if valid.
    pub downlink_mbps: Option<f32>,
    /// Parsed `RTT` / `Sec-CH-RTT` round-trip time estimate in milliseconds, if valid.
    pub rtt_ms: Option<u32>,
    /// Parsed `Device-Memory` / `Sec-CH-Device-Memory` approximate RAM in GiB, if valid.
    pub device_memory_gb: Option<f32>,
}

/// Parses an RFC 8941 Structured Field string or bare token value, stripping optional
/// surrounding `"` and unescaping `\"` / `\\` pairs without ever panicking on malformed input.
fn parse_sf_string(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(rest) = trimmed.strip_prefix('"') {
        let inner = rest.strip_suffix('"')?;
        let mut out = String::with_capacity(inner.len().min(MAX_PLATFORM_LEN));
        let mut chars = inner.chars();
        while let Some(ch) = chars.next() {
            if ch == '\\' {
                match chars.next() {
                    Some(escaped @ ('"' | '\\')) => out.push(escaped),
                    _ => return None,
                }
            } else if ch.is_control() {
                return None;
            } else {
                out.push(ch);
            }
            if out.len() > MAX_PLATFORM_LEN {
                return None;
            }
        }
        let cleaned = out.trim();
        if cleaned.is_empty() {
            None
        } else {
            Some(cleaned.to_owned())
        }
    } else {
        if trimmed.len() > MAX_PLATFORM_LEN || trimmed.chars().any(char::is_control) {
            return None;
        }
        Some(trimmed.to_owned())
    }
}

/// Parses an RFC 8941 Structured Field boolean (`?1` or `?0`), tolerating surrounding whitespace
/// or optional quotes.
fn parse_sf_bool(raw: &str) -> Option<bool> {
    let mut s = raw.trim();
    if let Some(inner) = s.strip_prefix('"').and_then(|r| r.strip_suffix('"')) {
        s = inner.trim();
    }
    match s {
        "?1" => Some(true),
        "?0" => Some(false),
        _ => None,
    }
}

/// Strips optional surrounding whitespace and matching RFC 8941 double quotes without allocating.
#[inline]
fn strip_optional_quotes(raw: &str) -> Option<&str> {
    let mut s = raw.trim();
    if let Some(rest) = s.strip_prefix('"') {
        s = rest.strip_suffix('"')?.trim();
    }
    if s.is_empty() || s.chars().any(char::is_control) {
        None
    } else {
        Some(s)
    }
}

/// Parses a non-negative finite Structured Field numeric hint (`Downlink`), rejecting non-finite,
/// negative, or out-of-range values without heap allocation.
fn parse_non_negative_hint_f32(raw: &str, max_value: f32) -> Option<f32> {
    let s = strip_optional_quotes(raw)?;
    let val = parse_f32(s)?;
    if val.is_finite() && !val.is_sign_negative() && val <= max_value {
        Some(val)
    } else {
        None
    }
}

/// Parses a non-negative integer Structured Field hint (`RTT`) in milliseconds without heap allocation.
fn parse_hint_u32(raw: &str, max_value: u32) -> Option<u32> {
    let s = strip_optional_quotes(raw)?;
    if !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let val: u32 = s.parse().ok()?;
    (val <= max_value).then_some(val)
}

/// Parses a positive finite Structured Field numeric hint (`Sec-CH-Viewport-Width`,
/// `Sec-CH-Viewport-Height`, `Sec-CH-DPR`, `Device-Memory`), rejecting non-finite, negative, zero,
/// or out-of-range values.
fn parse_positive_hint_f32(raw: &str, max_value: f32) -> Option<f32> {
    let s = strip_optional_quotes(raw)?;
    let val = parse_f32(s)?;
    if val.is_finite() && val > 0.0 && val <= max_value {
        Some(val)
    } else {
        None
    }
}

impl ClientHintsSnapshot {
    /// Parses MDN `Sec-CH-*` Client Hints from an arbitrary HTTP header iterator.
    ///
    /// Header names are matched ASCII case-insensitively. Malformed, hostile, or out-of-range
    /// values are ignored gracefully and never panic.
    ///
    /// When `Sec-CH-UA-Mobile: ?1` is present and `Sec-CH-Viewport-Width` is absent (or invalid),
    /// [`MediaEnv::width_pt`] falls back to `390.0`, [`MediaEnv::height_pt`] falls back to `844.0`
    /// (unless `Sec-CH-Viewport-Height` was explicitly supplied), and [`MediaEnv::coarse_pointer`]
    /// is set to `true`.
    pub fn from_headers<'a>(headers: impl IntoIterator<Item = (&'a str, &'a str)>) -> Self {
        let mut snap = Self::default();
        let mut has_viewport_width = false;
        let mut has_viewport_height = false;

        for (raw_name, raw_value) in headers {
            let name = raw_name.trim();
            if name.eq_ignore_ascii_case("sec-ch-prefers-color-scheme") {
                if let Some(val) = parse_sf_string(raw_value) {
                    if val.eq_ignore_ascii_case("dark") {
                        snap.media.dark_mode = true;
                    } else if val.eq_ignore_ascii_case("light") {
                        snap.media.dark_mode = false;
                    }
                }
            } else if name.eq_ignore_ascii_case("sec-ch-prefers-reduced-motion") {
                if let Some(val) = parse_sf_string(raw_value) {
                    if val.eq_ignore_ascii_case("reduce") {
                        snap.media.reduced_motion = true;
                    } else if val.eq_ignore_ascii_case("no-preference") {
                        snap.media.reduced_motion = false;
                    }
                }
            } else if name.eq_ignore_ascii_case("sec-ch-prefers-reduced-transparency") {
                if let Some(val) = parse_sf_string(raw_value) {
                    if val.eq_ignore_ascii_case("reduce") {
                        snap.reduced_transparency = Some(true);
                    } else if val.eq_ignore_ascii_case("no-preference") {
                        snap.reduced_transparency = Some(false);
                    }
                }
            } else if name.eq_ignore_ascii_case("sec-ch-viewport-width") {
                if let Some(w) = parse_positive_hint_f32(raw_value, MAX_VIEWPORT_PT) {
                    snap.media.width_pt = w;
                    has_viewport_width = true;
                }
            } else if name.eq_ignore_ascii_case("sec-ch-viewport-height") {
                if let Some(h) = parse_positive_hint_f32(raw_value, MAX_VIEWPORT_PT) {
                    snap.media.height_pt = h;
                    has_viewport_height = true;
                }
            } else if name.eq_ignore_ascii_case("sec-ch-dpr") {
                if let Some(dpr) = parse_positive_hint_f32(raw_value, MAX_DPR) {
                    snap.dpr = Some(dpr);
                }
            } else if name.eq_ignore_ascii_case("sec-ch-ua-mobile") {
                if let Some(is_mobile) = parse_sf_bool(raw_value) {
                    snap.mobile = Some(is_mobile);
                    snap.media.coarse_pointer = is_mobile;
                }
            } else if name.eq_ignore_ascii_case("sec-ch-ua-platform") {
                if let Some(platform) = parse_sf_string(raw_value) {
                    snap.platform = Some(platform);
                }
            } else if name.eq_ignore_ascii_case("save-data")
                && let Some(val) = strip_optional_quotes(raw_value)
            {
                if val.eq_ignore_ascii_case("on") {
                    snap.save_data = true;
                } else if val.eq_ignore_ascii_case("off") {
                    snap.save_data = false;
                }
            } else if name.eq_ignore_ascii_case("ect") || name.eq_ignore_ascii_case("sec-ch-ect") {
                if let Some(ect) = EffectiveConnectionType::parse(raw_value) {
                    snap.ect = Some(ect);
                }
            } else if name.eq_ignore_ascii_case("downlink")
                || name.eq_ignore_ascii_case("sec-ch-downlink")
            {
                if let Some(downlink) = parse_non_negative_hint_f32(raw_value, MAX_DOWNLINK_MBPS) {
                    snap.downlink_mbps = Some(downlink);
                }
            } else if name.eq_ignore_ascii_case("rtt") || name.eq_ignore_ascii_case("sec-ch-rtt") {
                if let Some(rtt) = parse_hint_u32(raw_value, MAX_RTT_MS) {
                    snap.rtt_ms = Some(rtt);
                }
            } else if name.eq_ignore_ascii_case("device-memory")
                || name.eq_ignore_ascii_case("sec-ch-device-memory")
            {
                if let Some(mem) = parse_positive_hint_f32(raw_value, MAX_DEVICE_MEMORY_GB) {
                    snap.device_memory_gb = Some(mem);
                }
            }
        }

        if snap.mobile == Some(true) {
            snap.media.coarse_pointer = true;
            if !has_viewport_width {
                snap.media.width_pt = MOBILE_FALLBACK_WIDTH_PT;
                if !has_viewport_height {
                    snap.media.height_pt = MOBILE_FALLBACK_HEIGHT_PT;
                }
            }
        }

        snap.media.device_tier = snap.device_tier();
        snap
    }

    /// Returns the [`MediaEnv`] synthesized from this snapshot with [`MediaEnv::device_tier`]
    /// populated from [`Self::device_tier`].
    #[inline]
    #[must_use]
    pub fn to_media_env(&self) -> MediaEnv {
        MediaEnv {
            device_tier: self.device_tier(),
            ..self.media
        }
    }

    /// Classifies the client into a coarse [`DeviceTier`] based on parsed network and hardware hints.
    #[inline]
    #[must_use]
    pub fn device_tier(&self) -> DeviceTier {
        if self.save_data
            || matches!(
                self.ect,
                Some(
                    EffectiveConnectionType::Slow2g
                        | EffectiveConnectionType::TwoG
                        | EffectiveConnectionType::ThreeG
                )
            )
            || self.downlink_mbps.is_some_and(|d| d < 2.0)
            || self.rtt_ms.is_some_and(|r| r > 250)
            || self.device_memory_gb.is_some_and(|m| m <= 2.0)
        {
            return DeviceTier::Constrained;
        }
        if (self.ect == Some(EffectiveConnectionType::FourG)
            || self.downlink_mbps.is_some_and(|d| d >= 5.0))
            && self.rtt_ms.is_none_or(|r| r < 100)
            && self.device_memory_gb.is_some_and(|m| m >= 4.0)
        {
            return DeviceTier::High;
        }
        DeviceTier::Standard
    }
}

impl MediaEnv {
    /// Builds a [`MediaEnv`] directly from HTTP `Sec-CH-*` Client Hints headers.
    pub fn from_client_hints<'a>(headers: impl IntoIterator<Item = (&'a str, &'a str)>) -> Self {
        ClientHintsSnapshot::from_headers(headers).to_media_env()
    }
}
