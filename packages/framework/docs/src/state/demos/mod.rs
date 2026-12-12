//! Cross-platform demo capture manifest (`DemoPlatform`, `DemoCaptureEntry`, `DemoManifest`).
//!
//! Single-sources canonical platform slugs, display labels, engine subtitles, themed screenshot
//! URL resolution, and zero-dependency JSON serialization/parsing shared by static site builds,
//! SSR, and browser WASM hydration.

mod json;

use std::collections::BTreeMap;

use crate::config::DocsSiteConfig;

/// Default relative directory where build-time demo screenshots and `manifest.json` are staged.
pub const DEMOS_ASSET_PREFIX: &str = "/assets/docs/demos";

/// Supported target platforms for per-platform demo captures.
///
/// Variant declaration order defines the canonical tab display order in [`crate::PlatformShowcase`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DemoPlatform {
    /// macOS native host (AppKit / SwiftUI).
    MacOs,
    /// iOS native host (UIKit).
    Ios,
    /// Android native host (Jetpack Compose).
    Android,
    /// Windows native host (WinUI / Direct2D).
    Windows,
    /// Linux native host (GTK4 / Qt 6).
    Linux,
    /// Browser host (Semantic HTML5 / WASM).
    Web,
    /// Cross-platform Skia GPU host.
    Skia,
    /// Terminal UI host.
    Tui,
}

impl DemoPlatform {
    /// All platforms in canonical display order.
    pub const ALL: [Self; 8] = [
        Self::MacOs,
        Self::Ios,
        Self::Android,
        Self::Windows,
        Self::Linux,
        Self::Web,
        Self::Skia,
        Self::Tui,
    ];

    /// Canonical lowercase filename and URL slug (e.g. `"macos"`, `"ios"`, `"tui"`).
    #[inline]
    #[must_use]
    pub const fn slug(self) -> &'static str {
        match self {
            Self::MacOs => "macos",
            Self::Ios => "ios",
            Self::Android => "android",
            Self::Windows => "windows",
            Self::Linux => "linux",
            Self::Web => "web",
            Self::Skia => "skia",
            Self::Tui => "tui",
        }
    }

    /// Human-readable tab label (e.g. `"macOS"`, `"iOS"`, `"TUI"`).
    #[inline]
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::MacOs => "macOS",
            Self::Ios => "iOS",
            Self::Android => "Android",
            Self::Windows => "Windows",
            Self::Linux => "Linux",
            Self::Web => "Web",
            Self::Skia => "Skia",
            Self::Tui => "TUI",
        }
    }

    /// Concise rendering backend caption shown beneath captured screenshots.
    #[inline]
    #[must_use]
    pub const fn engine_subtitle(self) -> &'static str {
        match self {
            Self::MacOs => "AppKit \u{00b7} SwiftUI",
            Self::Ios => "UIKit \u{00b7} iOS",
            Self::Android => "Compose \u{00b7} Android",
            Self::Windows => "WinUI \u{00b7} Direct2D",
            Self::Linux => "GTK4 \u{00b7} Qt 6",
            Self::Web => "HTML \u{00b7} WASM",
            Self::Skia => "Skia GPU",
            Self::Tui => "Terminal TUI",
        }
    }

    /// Parse a platform slug case-insensitively (e.g. `"macos"` or `"macOS"`).
    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        let s = raw.trim();
        if s.eq_ignore_ascii_case("macos") {
            Some(Self::MacOs)
        } else if s.eq_ignore_ascii_case("ios") {
            Some(Self::Ios)
        } else if s.eq_ignore_ascii_case("android") {
            Some(Self::Android)
        } else if s.eq_ignore_ascii_case("windows") {
            Some(Self::Windows)
        } else if s.eq_ignore_ascii_case("linux") {
            Some(Self::Linux)
        } else if s.eq_ignore_ascii_case("web") {
            Some(Self::Web)
        } else if s.eq_ignore_ascii_case("skia") {
            Some(Self::Skia)
        } else if s.eq_ignore_ascii_case("tui") {
            Some(Self::Tui)
        } else {
            None
        }
    }
}

/// Captured dark/light screenshot metadata for one `(demo_id, platform)` pair.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DemoCaptureEntry {
    /// Captured target platform.
    pub platform: DemoPlatform,
    /// Relative asset path for dark mode (e.g. `"/assets/docs/demos/camera/macos-dark.webp"`).
    pub dark: Option<String>,
    /// Relative asset path for light mode (e.g. `"/assets/docs/demos/camera/macos-light.webp"`).
    pub light: Option<String>,
    /// Natural image width in pixels (`0` when unspecified).
    pub width: u32,
    /// Natural image height in pixels (`0` when unspecified).
    pub height: u32,
}

impl DemoCaptureEntry {
    /// Construct an entry using the standard asset path convention
    /// `/assets/docs/demos/<demo_id>/<platform>-<theme>.<ext>`.
    #[must_use]
    pub fn from_convention(
        demo_id: &str,
        platform: DemoPlatform,
        ext: &str,
        has_dark: bool,
        has_light: bool,
        width: u32,
        height: u32,
    ) -> Self {
        let clean_ext = ext.trim().trim_start_matches('.');
        let ext = if clean_ext.is_empty() { "webp" } else { clean_ext };
        let slug = platform.slug();
        Self {
            platform,
            dark: has_dark.then(|| format!("{DEMOS_ASSET_PREFIX}/{demo_id}/{slug}-dark.{ext}")),
            light: has_light.then(|| format!("{DEMOS_ASSET_PREFIX}/{demo_id}/{slug}-light.{ext}")),
            width,
            height,
        }
    }

    /// Returns `true` when at least one non-empty dark or light capture path is available.
    #[inline]
    #[must_use]
    pub fn has_any_capture(&self) -> bool {
        self.dark.as_deref().is_some_and(|s| !s.trim().is_empty())
            || self.light.as_deref().is_some_and(|s| !s.trim().is_empty())
    }

    /// Returns the raw capture path for `is_dark`, falling back to the alternate theme so a
    /// dark-only (or light-only) capture never produces a broken `<img>`.
    #[must_use]
    pub fn path_for_theme(&self, is_dark: bool) -> Option<&str> {
        let dark = self.dark.as_deref().map(str::trim).filter(|s| !s.is_empty());
        let light = self.light.as_deref().map(str::trim).filter(|s| !s.is_empty());
        if is_dark {
            dark.or(light)
        } else {
            light.or(dark)
        }
    }

    /// Resolves the theme-appropriate capture URL against `config.base_path`.
    #[must_use]
    pub fn resolve_href(&self, config: &DocsSiteConfig, is_dark: bool) -> Option<String> {
        let raw = self.path_for_theme(is_dark)?;
        let resolved = config.resolve_asset_href(raw);
        (!resolved.is_empty()).then_some(resolved)
    }
}

/// Manifest mapping canonical `demo_id` keys (e.g. `"studio"`, `"camera"`, `"motion"`) to their
/// available per-platform captures.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DemoManifest {
    demos: BTreeMap<String, Vec<DemoCaptureEntry>>,
}

impl DemoManifest {
    /// Creates an empty manifest.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns `true` when no demos have registered captures.
    #[inline]
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.demos.is_empty()
    }

    /// Number of demo IDs with at least one valid capture entry.
    #[inline]
    #[must_use]
    pub fn len(&self) -> usize {
        self.demos.len()
    }

    /// Insert or replace all capture entries for `demo_id`.
    ///
    /// Entries without any capture path are dropped, remaining entries are sorted into canonical
    /// [`DemoPlatform`] order, and duplicate platforms keep the later entry.
    pub fn insert(&mut self, demo_id: impl Into<String>, entries: Vec<DemoCaptureEntry>) {
        let id = demo_id.into().trim().to_owned();
        if id.is_empty() {
            return;
        }
        let mut by_platform: BTreeMap<DemoPlatform, DemoCaptureEntry> = BTreeMap::new();
        for entry in entries {
            if entry.has_any_capture() {
                by_platform.insert(entry.platform, entry);
            }
        }
        if by_platform.is_empty() {
            self.demos.remove(&id);
        } else {
            self.demos.insert(id, by_platform.into_values().collect());
        }
    }

    /// Add or replace a single platform capture entry for `demo_id`.
    pub fn add_capture(&mut self, demo_id: impl Into<String>, entry: DemoCaptureEntry) {
        if !entry.has_any_capture() {
            return;
        }
        let id = demo_id.into().trim().to_owned();
        if id.is_empty() {
            return;
        }
        let list = self.demos.entry(id).or_default();
        if let Some(existing) = list.iter_mut().find(|e| e.platform == entry.platform) {
            *existing = entry;
        } else {
            list.push(entry);
            list.sort_by_key(|e| e.platform);
        }
    }

    /// Returns the sorted platform capture entries for `demo_id` (empty slice when none exist).
    #[must_use]
    pub fn entries_for(&self, demo_id: &str) -> &[DemoCaptureEntry] {
        self.demos.get(demo_id).map_or(&[], Vec::as_slice)
    }

    /// Returns `true` when `demo_id` has at least one captured platform.
    #[inline]
    #[must_use]
    pub fn has_captures(&self, demo_id: &str) -> bool {
        !self.entries_for(demo_id).is_empty()
    }

    /// Iterates over all `(demo_id, entries)` pairs in deterministic sorted order.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &[DemoCaptureEntry])> {
        self.demos.iter().map(|(k, v)| (k.as_str(), v.as_slice()))
    }

    /// Serialize this manifest into compact deterministic JSON (`{"<demo_id>": [...]}`).
    #[must_use]
    pub fn to_json(&self) -> String {
        json::serialize_manifest(self)
    }

    /// Parse a [`DemoManifest`] from JSON.
    ///
    /// Accepts both flat maps (`{"camera": [...]}`) and wrapped maps (`{"demos": {"camera": [...]}}`),
    /// as well as either explicit `dark`/`light` asset paths or shorthand `ext`/`has_dark`/`has_light`
    /// fields.
    pub fn from_json(raw: &str) -> Result<Self, String> {
        json::parse_manifest(raw)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn platform_metadata_and_roundtrip_parsing() {
        for platform in DemoPlatform::ALL {
            assert_eq!(DemoPlatform::parse(platform.slug()), Some(platform));
            assert_eq!(
                DemoPlatform::parse(&platform.slug().to_ascii_uppercase()),
                Some(platform)
            );
            assert!(!platform.label().is_empty());
            assert!(!platform.engine_subtitle().is_empty());
        }
        assert_eq!(DemoPlatform::parse("unknown"), None);
    }

    #[test]
    fn manifest_json_roundtrip_and_shorthand_support() {
        let mut manifest = DemoManifest::new();
        manifest.add_capture(
            "camera",
            DemoCaptureEntry::from_convention("camera", DemoPlatform::Skia, "webp", true, false, 1280, 800),
        );
        manifest.add_capture(
            "camera",
            DemoCaptureEntry::from_convention("camera", DemoPlatform::MacOs, "webp", true, true, 1440, 900),
        );

        let entries = manifest.entries_for("camera");
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].platform, DemoPlatform::MacOs);
        assert_eq!(entries[1].platform, DemoPlatform::Skia);

        let raw_json = manifest.to_json();
        let parsed = DemoManifest::from_json(&raw_json).expect("round-trip parse");
        assert_eq!(parsed, manifest);

        let shorthand = r#"{
            "demos": {
                "motion": [
                    {"platform": "ios", "ext": "png", "has_dark": true, "has_light": true, "width": 390, "height": 844},
                    {"platform": "android", "has_dark": true, "has_light": false}
                ]
            }
        }"#;
        let parsed_short = DemoManifest::from_json(shorthand).expect("shorthand parse");
        let motion = parsed_short.entries_for("motion");
        assert_eq!(motion.len(), 2);
        assert_eq!(
            motion[0].dark.as_deref(),
            Some("/assets/docs/demos/motion/ios-dark.png")
        );
        assert_eq!(
            motion[0].light.as_deref(),
            Some("/assets/docs/demos/motion/ios-light.png")
        );
        assert_eq!(
            motion[1].dark.as_deref(),
            Some("/assets/docs/demos/motion/android-dark.webp")
        );
        assert_eq!(motion[1].light, None);
    }

    #[test]
    fn theme_path_fallback_and_base_path_resolution() {
        let dark_only = DemoCaptureEntry::from_convention(
            "studio",
            DemoPlatform::MacOs,
            "webp",
            true,
            false,
            1280,
            800,
        );
        let root_cfg = DocsSiteConfig::new("NV");
        let prefixed_cfg = DocsSiteConfig::new("NV").with_base_path("/nativeview");

        assert_eq!(
            dark_only.resolve_href(&root_cfg, true).as_deref(),
            Some("/assets/docs/demos/studio/macos-dark.webp")
        );
        assert_eq!(
            dark_only.resolve_href(&root_cfg, false).as_deref(),
            Some("/assets/docs/demos/studio/macos-dark.webp")
        );
        assert_eq!(
            dark_only.resolve_href(&prefixed_cfg, true).as_deref(),
            Some("/nativeview/assets/docs/demos/studio/macos-dark.webp")
        );
    }

    #[test]
    fn json_parser_rejects_excessive_nesting_depth() {
        let deep_arrays = format!("{}{}", "[".repeat(64), "]".repeat(64));
        let err = DemoManifest::from_json(&deep_arrays).expect_err("deep arrays must fail");
        assert!(err.contains("nesting depth"), "unexpected error: {err}");

        let deep_objects = format!("{}{}{}", "{\"a\":".repeat(64), "1", "}".repeat(64));
        let err = DemoManifest::from_json(&deep_objects).expect_err("deep objects must fail");
        assert!(err.contains("nesting depth"), "unexpected error: {err}");

        // Wide sibling entries (> 32 demos) must still succeed since depth resets per container.
        let mut wide = DemoManifest::new();
        for i in 0..40 {
            wide.add_capture(
                format!("demo-{i:02}"),
                DemoCaptureEntry::from_convention("x", DemoPlatform::MacOs, "webp", true, false, 100, 100),
            );
        }
        let reparsed = DemoManifest::from_json(&wide.to_json()).expect("wide manifest ok");
        assert_eq!(reparsed.len(), 40);
    }
}
