//! Declarative `[app.splash]` schema, canonical cross-platform constants, validation, and
//! deterministic Web HTML injection for `nativeview.toml`.

use nativeview_codegen::xml_escape;
use nativeview_splash::contract::{
    DEFAULT_IMAGE_WIDTH_DP, MAX_IMAGE_WIDTH_DP, MIN_IMAGE_WIDTH_DP, WEB_OVERLAY_ELEMENT_ID,
};
use serde::Deserialize;

use super::{validate_hex_rgb, validate_artwork_path, ManifestError};

/// Default logical width (in dp/pt/px) for the centered splash artwork.
pub const DEFAULT_SPLASH_IMAGE_WIDTH: u32 = DEFAULT_IMAGE_WIDTH_DP;
/// Minimum permitted logical width for `[app.splash].image_width`.
pub const MIN_SPLASH_IMAGE_WIDTH: u32 = MIN_IMAGE_WIDTH_DP;
/// Maximum permitted logical width for `[app.splash].image_width`.
pub const MAX_SPLASH_IMAGE_WIDTH: u32 = MAX_IMAGE_WIDTH_DP;

/// iOS asset catalog color set name referenced by `UILaunchScreen.UIColorName`.
pub const IOS_SPLASH_COLOR_NAME: &str = "NvSplashBackground";
/// iOS asset catalog image set name (and macOS resource stem) for the light/primary splash image.
pub const IOS_SPLASH_IMAGE_NAME: &str = "NvSplashImage";
/// macOS resource stem for the optional dark-mode splash image in `Contents/Resources/`.
pub const MACOS_SPLASH_DARK_IMAGE_NAME: &str = "NvSplashImageDark";

/// Apple `Info.plist` key for the `#RRGGBB` light-mode splash background color.
pub const APPLE_PLIST_KEY_BACKGROUND: &str = "NvSplashBackground";
/// Apple `Info.plist` key for the optional `#RRGGBB` dark-mode splash background color.
pub const APPLE_PLIST_KEY_DARK_BACKGROUND: &str = "NvSplashDarkBackground";
/// Apple `Info.plist` key for the logical splash image width in points.
pub const APPLE_PLIST_KEY_IMAGE_WIDTH: &str = "NvSplashImageWidth";
/// Apple `Info.plist` key for the hold policy (`"first-frame"` or `"manual"`).
pub const APPLE_PLIST_KEY_HOLD: &str = "NvSplashHold";
/// Apple `Info.plist` key for the splash image asset/resource name.
pub const APPLE_PLIST_KEY_IMAGE: &str = "NvSplashImage";
/// Apple `Info.plist` key for the optional dark-mode splash image resource name on macOS.
pub const APPLE_PLIST_KEY_DARK_IMAGE: &str = "NvSplashDarkImage";

/// Android `<application>` theme attribute when `[app.splash]` is configured.
pub const ANDROID_SPLASH_THEME: &str = "@style/Theme.NvSplash";
/// Android `<application>` default theme attribute when `[app.splash]` is absent.
pub const ANDROID_DEFAULT_THEME: &str = "@android:style/Theme.Material.NoActionBar";
/// Android `<meta-data>` key for the hold policy (`"first-frame"` or `"manual"`).
pub const ANDROID_META_HOLD: &str = "nv.splash.hold";
/// Android `<meta-data>` key for the `#RRGGBB` light-mode background color.
pub const ANDROID_META_BACKGROUND: &str = "nv.splash.background";
/// Android `<meta-data>` key for the optional `#RRGGBB` dark-mode background color.
pub const ANDROID_META_DARK_BACKGROUND: &str = "nv.splash.dark_background";
/// Android `<meta-data>` key for the logical image width in dp (integer string).
pub const ANDROID_META_IMAGE_WIDTH: &str = "nv.splash.image_width";
/// Android color resource name for the splash background (`res/values/colors.xml`).
pub const ANDROID_COLOR_BG: &str = "nv_splash_bg";
/// Android drawable resource name for the API 24–30 splash layer list.
pub const ANDROID_DRAWABLE_LAYER: &str = "nv_splash_layer";
/// Android drawable resource name for the splash bitmap icon.
pub const ANDROID_DRAWABLE_ICON: &str = "nv_splash_icon";
/// Android style name emitted into `res/values/styles.xml` and `res/values-v31/styles.xml`.
pub const ANDROID_STYLE_NAME: &str = "Theme.NvSplash";

/// Web DOM `<style>` element id injected into `<head>`.
pub const WEB_SPLASH_STYLE_ID: &str = "nv-splash-style";
/// Web DOM root overlay `<div>` element id injected at the start of `<body>`.
pub const WEB_SPLASH_ELEMENT_ID: &str = WEB_OVERLAY_ELEMENT_ID;
/// Web DOM `<img>` element id inside `#nv-splash`.
pub const WEB_SPLASH_IMAGE_ID: &str = "nv-splash-image";
/// Web DOM data attribute storing the splash hold policy on `#nv-splash`.
pub const WEB_SPLASH_HOLD_ATTR: &str = "data-nv-splash-hold";

/// Splash screen dismissal policy configured in `[app.splash].hold`.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum SplashHold {
    /// Dismiss automatically once the application renders its first frame (default).
    #[default]
    FirstFrame,
    /// Keep the splash overlay visible until app code calls the splash dismiss API.
    Manual,
}

impl SplashHold {
    /// Parses `"first-frame"` or `"manual"`.
    pub fn parse(raw: &str) -> Result<Self, ManifestError> {
        match raw.trim() {
            "first-frame" => Ok(Self::FirstFrame),
            "manual" => Ok(Self::Manual),
            other => Err(ManifestError::InvalidField {
                field: "app.splash.hold",
                reason: format!("invalid hold policy '{other}' (expected \"first-frame\" or \"manual\")"),
            }),
        }
    }

    /// Canonical string representation serialized to OS manifests and metadata.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::FirstFrame => "first-frame",
            Self::Manual => "manual",
        }
    }
}

/// `[app.splash]` section of `nativeview.toml`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SplashSection {
    /// Required light-mode background color in canonical uppercase `#RRGGBB` format.
    pub background: String,
    /// Optional dark-mode background color in canonical uppercase `#RRGGBB` format.
    /// Defaults to [`Self::background`] when omitted.
    pub dark_background: Option<String>,
    /// Optional relative asset path (`.svg` or `.png`) for light/default appearance.
    pub image: Option<String>,
    /// Optional relative asset path (`.svg` or `.png`) for dark appearance (with `image` or standalone).
    pub dark_image: Option<String>,
    /// Logical target width of the splash artwork in dp/pt/px (`24..=512`, default `120`).
    pub image_width: u32,
    /// Splash dismissal policy (`first-frame` default, or `manual`).
    pub hold: SplashHold,
}

impl SplashSection {
    /// Returns the dark-mode background hex color, falling back to [`Self::background`].
    #[must_use]
    pub fn effective_dark_background(&self) -> &str {
        self.dark_background.as_deref().unwrap_or(&self.background)
    }

    /// Returns `true` when either `image` or `dark_image` is configured.
    #[must_use]
    pub fn has_any_image(&self) -> bool {
        self.image.is_some() || self.dark_image.is_some()
    }

    /// Parses a validated `#RRGGBB` hex string into `(r, g, b)` byte components.
    #[must_use]
    pub fn parse_hex_rgb(hex: &str) -> Option<(u8, u8, u8)> {
        let bytes = hex.as_bytes();
        if bytes.len() != 7 || bytes[0] != b'#' {
            return None;
        }
        let r = u8::from_str_radix(&hex[1..3], 16).ok()?;
        let g = u8::from_str_radix(&hex[3..5], 16).ok()?;
        let b = u8::from_str_radix(&hex[5..7], 16).ok()?;
        Some((r, g, b))
    }

    /// Resolves a relative splash asset path to its staged Web filesystem path under `assets/...`.
    ///
    /// Paths already prefixed with `assets/` keep their path verbatim (matching `stage_app_assets`);
    /// paths outside `assets/` are placed under `assets/<rel>` in the Web stage.
    #[must_use]
    pub fn web_asset_rel_path(rel_path: &str) -> String {
        let asset_prefix = format!("{}/", nativeview_resources::APP_ASSET_DIR);
        if rel_path.starts_with(&asset_prefix) {
            rel_path.to_owned()
        } else {
            format!("{asset_prefix}{rel_path}")
        }
    }

    /// Resolves a relative splash asset path to its percent-encoded Web URL under `assets/...`,
    /// safe for `<img src>` and `<source srcset>` (encoding spaces, commas, and non-unreserved bytes).
    #[must_use]
    pub fn web_asset_url(rel_path: &str) -> String {
        let raw = Self::web_asset_rel_path(rel_path);
        percent_encode_url_path(&raw)
    }
}

fn percent_encode_url_path(path: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(path.len());
    for (idx, seg) in path.split('/').enumerate() {
        if idx > 0 {
            out.push('/');
        }
        for &b in seg.as_bytes() {
            if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
                out.push(b as char);
            } else {
                out.push('%');
                out.push(HEX[(b >> 4) as usize] as char);
                out.push(HEX[(b & 0x0F) as usize] as char);
            }
        }
    }
    out
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RawSplashSection {
    pub(super) background: Option<String>,
    pub(super) dark_background: Option<String>,
    pub(super) image: Option<String>,
    pub(super) dark_image: Option<String>,
    pub(super) image_width: Option<u32>,
    pub(super) hold: Option<String>,
}

pub(super) fn parse_splash_section(
    raw: Option<RawSplashSection>,
) -> Result<Option<SplashSection>, ManifestError> {
    let Some(raw) = raw else {
        return Ok(None);
    };
    let bg_raw = raw.background.as_deref().ok_or_else(|| ManifestError::InvalidField {
        field: "app.splash.background",
        reason: "required when [app.splash] is present (expected #RRGGBB hex color)".to_owned(),
    })?;
    let background = validate_hex_rgb("app.splash.background", bg_raw)?;
    let dark_background = raw
        .dark_background
        .as_deref()
        .map(|v| validate_hex_rgb("app.splash.dark_background", v))
        .transpose()?;
    let image = raw
        .image
        .as_deref()
        .map(|v| validate_artwork_path("app.splash.image", v))
        .transpose()?;
    let dark_image = raw
        .dark_image
        .as_deref()
        .map(|v| validate_artwork_path("app.splash.dark_image", v))
        .transpose()?;
    let image_width = raw.image_width.unwrap_or(DEFAULT_SPLASH_IMAGE_WIDTH);
    if !(MIN_SPLASH_IMAGE_WIDTH..=MAX_SPLASH_IMAGE_WIDTH).contains(&image_width) {
        return Err(ManifestError::InvalidField {
            field: "app.splash.image_width",
            reason: format!(
                "must be in {MIN_SPLASH_IMAGE_WIDTH}..={MAX_SPLASH_IMAGE_WIDTH} (got {image_width})"
            ),
        });
    }
    let hold = match raw.hold.as_deref() {
        Some(h) => SplashHold::parse(h)?,
        None => SplashHold::FirstFrame,
    };

    Ok(Some(SplashSection { background, dark_background, image, dark_image, image_width, hold }))
}

fn is_tag_delim(b: u8) -> bool {
    b == b'>' || b.is_ascii_whitespace() || b == b'/'
}

fn starts_with_ci(bytes: &[u8], pos: usize, needle: &[u8]) -> bool {
    bytes.get(pos..pos + needle.len()).is_some_and(|w| w.eq_ignore_ascii_case(needle))
}

/// Computes sorted non-overlapping byte ranges of HTML comments (`<!-- ... -->`),
/// `<script ...>...</script>`, and `<style ...>...</style>` blocks so tag/id scans never match
/// commented-out markup or string literals inside scripts/styles.
fn html_inert_ranges(html: &str) -> Vec<(usize, usize)> {
    let bytes = html.as_bytes();
    let len = bytes.len();
    let mut ranges = Vec::new();
    let mut i = 0usize;

    while i < len {
        if bytes[i] != b'<' {
            i += 1;
            continue;
        }
        if starts_with_ci(bytes, i, b"<!--") {
            let start = i;
            let mut j = i + 4;
            let end = loop {
                if j + 3 > len {
                    break len;
                }
                if &bytes[j..j + 3] == b"-->" {
                    break j + 3;
                }
                j += 1;
            };
            ranges.push((start, end));
            i = end;
            continue;
        }
        for raw_tag in [b"script".as_slice(), b"style".as_slice()] {
            let after_name = i + 1 + raw_tag.len();
            if starts_with_ci(bytes, i + 1, raw_tag)
                && bytes.get(after_name).copied().is_some_and(is_tag_delim)
            {
                let start = i;
                let Some(open_end_rel) = html[after_name..].find('>') else {
                    ranges.push((start, len));
                    return ranges;
                };
                let mut j = after_name + open_end_rel + 1;
                let end = loop {
                    if j >= len {
                        break len;
                    }
                    if bytes[j] == b'<'
                        && bytes.get(j + 1) == Some(&b'/')
                        && starts_with_ci(bytes, j + 2, raw_tag)
                        && bytes
                            .get(j + 2 + raw_tag.len())
                            .copied()
                            .is_some_and(|b| b == b'>' || b.is_ascii_whitespace())
                    {
                        if let Some(gt) = html[j + 2 + raw_tag.len()..].find('>') {
                            break j + 2 + raw_tag.len() + gt + 1;
                        }
                        break len;
                    }
                    j += 1;
                };
                ranges.push((start, end));
                i = end;
                continue;
            }
        }
        i += 1;
    }
    ranges
}

fn find_outside_inert(html: &str, needle: &str, inert: &[(usize, usize)]) -> Option<usize> {
    let h = html.as_bytes();
    let n = needle.as_bytes();
    if n.is_empty() || n.len() > h.len() {
        return None;
    }
    let mut pos = 0usize;
    let mut inert_idx = 0usize;
    while pos + n.len() <= h.len() {
        while inert_idx < inert.len() && inert[inert_idx].1 <= pos {
            inert_idx += 1;
        }
        if inert_idx < inert.len() && pos >= inert[inert_idx].0 {
            pos = inert[inert_idx].1;
            continue;
        }
        let limit = if inert_idx < inert.len() { inert[inert_idx].0 } else { h.len() };
        if pos + n.len() > limit {
            pos = inert[inert_idx].1;
            continue;
        }
        if let Some(rel) = h[pos..limit].windows(n.len()).position(|w| w.eq_ignore_ascii_case(n)) {
            return Some(pos + rel);
        }
        pos = if inert_idx < inert.len() { inert[inert_idx].1 } else { h.len() };
    }
    None
}

fn contains_nv_splash_element(html: &str, inert: &[(usize, usize)]) -> bool {
    let dq = format!("id=\"{WEB_SPLASH_ELEMENT_ID}\"");
    let sq = format!("id='{WEB_SPLASH_ELEMENT_ID}'");
    find_outside_inert(html, &dq, inert).is_some()
        || find_outside_inert(html, &sq, inert).is_some()
}

fn contains_web_manifest_link(html: &str, inert: &[(usize, usize)]) -> bool {
    find_outside_inert(html, "rel=\"manifest\"", inert).is_some()
        || find_outside_inert(html, "rel='manifest'", inert).is_some()
}

fn contains_apple_smart_app_banner(html: &str, inert: &[(usize, usize)]) -> bool {
    find_outside_inert(html, "apple-itunes-app", inert).is_some()
}

fn find_body_open_tag_end(html: &str, inert: &[(usize, usize)]) -> Option<usize> {
    let bytes = html.as_bytes();
    let mut offset = 0usize;
    while offset < bytes.len() {
        let rel = find_outside_inert(&html[offset..], "<body", &shift_inert(inert, offset))?;
        let start = offset + rel;
        let after_name = start + 5;
        let valid_delim = bytes.get(after_name).copied().is_some_and(is_tag_delim);
        if valid_delim {
            if let Some(gt_rel) = html[after_name..].find('>') {
                return Some(after_name + gt_rel + 1);
            }
            return None;
        }
        offset = after_name;
    }
    None
}

fn shift_inert(inert: &[(usize, usize)], offset: usize) -> Vec<(usize, usize)> {
    inert
        .iter()
        .filter_map(|&(s, e)| {
            if e <= offset {
                None
            } else {
                Some((s.saturating_sub(offset), e - offset))
            }
        })
        .collect()
}

/// Injects `<link rel="manifest" href="...">` into `<head>` (ignoring HTML comments and
/// `<script>`/`<style>` blocks). Idempotent if a `rel="manifest"` link is already present.
#[must_use]
pub fn inject_web_manifest_link(html: &str, href: &str) -> String {
    let inert = html_inert_ranges(html);
    if contains_web_manifest_link(html, &inert) {
        return html.to_owned();
    }
    let escaped_href = xml_escape(href);
    let link_tag = format!("<link rel=\"manifest\" href=\"{escaped_href}\">");
    let mut out = html.to_owned();
    if let Some(head_close) = find_outside_inert(&out, "</head>", &inert) {
        out.insert_str(head_close, &format!("{link_tag}\n"));
    } else if let Some(body_open) = find_outside_inert(&out, "<body", &inert) {
        out.insert_str(body_open, &format!("{link_tag}\n"));
    } else {
        out.insert_str(0, &format!("{link_tag}\n"));
    }
    out
}

/// Injects an Apple Safari Smart App Banner `<meta name="apple-itunes-app" ...>` tag into
/// `<head>` (ignoring HTML comments and `<script>`/`<style>` blocks). Idempotent if
/// `apple-itunes-app` is already present outside inert blocks.
#[must_use]
pub fn inject_apple_smart_app_banner_html(html: &str, meta_tag: &str) -> String {
    let inert = html_inert_ranges(html);
    if contains_apple_smart_app_banner(html, &inert) {
        return html.to_owned();
    }
    let mut out = html.to_owned();
    if let Some(head_close) = find_outside_inert(&out, "</head>", &inert) {
        out.insert_str(head_close, &format!("{meta_tag}\n"));
    } else if let Some(body_open) = find_outside_inert(&out, "<body", &inert) {
        out.insert_str(body_open, &format!("{meta_tag}\n"));
    } else {
        out.insert_str(0, &format!("{meta_tag}\n"));
    }
    out
}

/// Injects the deterministic `[app.splash]` `<style id="nv-splash-style">` into `<head>` and
/// `<div id="nv-splash" data-nv-splash-hold="...">` at the start of `<body>`.
///
/// Idempotent: if the document already authors an element with `id="nv-splash"` (outside comments,
/// `<script>`, and `<style>` blocks), returns `html` unchanged so custom user splash markup is
/// never double-injected.
#[must_use]
pub fn inject_web_splash_html(html: &str, splash: &SplashSection) -> String {
    let inert = html_inert_ranges(html);
    if contains_nv_splash_element(html, &inert) {
        return html.to_owned();
    }

    let mut css = format!(
        "#{WEB_SPLASH_ELEMENT_ID}{{position:fixed;inset:0;z-index:2147483647;\
         display:flex;align-items:center;justify-content:center;background:{bg};\
         margin:0;padding:0}}\
         #{WEB_SPLASH_ELEMENT_ID} picture{{display:block;max-width:90vw;height:auto}}\
         #{WEB_SPLASH_IMAGE_ID}{{display:block;width:{w}px;max-width:90vw;height:auto}}",
        bg = splash.background,
        w = splash.image_width,
    );
    if let Some(dark_bg) = &splash.dark_background {
        css.push_str(&format!(
            "@media (prefers-color-scheme:dark){{#{WEB_SPLASH_ELEMENT_ID}{{background:{dark_bg}}}}}"
        ));
    }
    if splash.image.is_none() && splash.dark_image.is_some() {
        css.push_str(&format!(
            "@media (prefers-color-scheme:light){{#{WEB_SPLASH_IMAGE_ID}{{display:none}}}}"
        ));
    }
    let style_tag = format!("<style id=\"{WEB_SPLASH_STYLE_ID}\">{css}</style>");

    let img_markup = match (&splash.image, &splash.dark_image) {
        (Some(light), Some(dark)) => {
            let light_url = xml_escape(&SplashSection::web_asset_url(light));
            let dark_url = xml_escape(&SplashSection::web_asset_url(dark));
            format!(
                "<picture><source media=\"(prefers-color-scheme: dark)\" srcset=\"{dark_url}\">\
                 <img id=\"{WEB_SPLASH_IMAGE_ID}\" src=\"{light_url}\" alt=\"\" width=\"{}\"></picture>",
                splash.image_width,
            )
        }
        (Some(light), None) => {
            let light_url = xml_escape(&SplashSection::web_asset_url(light));
            format!(
                "<img id=\"{WEB_SPLASH_IMAGE_ID}\" src=\"{light_url}\" alt=\"\" width=\"{}\">",
                splash.image_width,
            )
        }
        (None, Some(dark)) => {
            let dark_url = xml_escape(&SplashSection::web_asset_url(dark));
            format!(
                "<img id=\"{WEB_SPLASH_IMAGE_ID}\" src=\"{dark_url}\" alt=\"\" width=\"{}\">",
                splash.image_width,
            )
        }
        (None, None) => String::new(),
    };
    let div_tag = format!(
        "<div id=\"{WEB_SPLASH_ELEMENT_ID}\" {WEB_SPLASH_HOLD_ATTR}=\"{}\">{img_markup}</div>",
        splash.hold.as_str(),
    );

    let mut out = html.to_owned();
    if let Some(head_close) = find_outside_inert(&out, "</head>", &inert) {
        out.insert_str(head_close, &format!("{style_tag}\n"));
    } else if let Some(body_open) = find_outside_inert(&out, "<body", &inert) {
        out.insert_str(body_open, &format!("{style_tag}\n"));
    } else {
        out.insert_str(0, &format!("{style_tag}\n"));
    }

    let inert_after_head = html_inert_ranges(&out);
    if let Some(body_end) = find_body_open_tag_end(&out, &inert_after_head) {
        out.insert_str(body_end, &format!("\n{div_tag}"));
    } else {
        out.push('\n');
        out.push_str(&div_tag);
    }
    out
}

#[cfg(test)]
mod tests;
