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

    /// Returns the fallback Kitchen Sink v2 section demo ID for UI control and framework module
    /// slugs that do not ship a dedicated standalone capture.
    ///
    /// Exact standalone captures in [`DemoManifest`] always take precedence via
    /// [`Self::resolve_demo_id`].
    #[must_use]
    pub fn fallback_demo_id(slug: &str) -> Option<&'static str> {
        let trimmed = slug.trim();
        let normalized = trimmed
            .strip_prefix("nativeview-")
            .unwrap_or(trimmed);
        if normalized.is_empty() {
            return None;
        }
        const ALIASES: [(&str, &str); 21] = [
            ("button", "forms"),
            ("checkbox", "forms"),
            ("toggle", "forms"),
            ("slider", "forms"),
            ("stepper", "forms"),
            ("progress", "forms"),
            ("text-input", "forms"),
            ("color-picker", "forms"),
            ("date-picker", "forms"),
            ("time-picker", "forms"),
            ("segmented-control", "forms"),
            ("select", "selection"),
            ("context-menu", "overlays"),
            ("desktop-menu", "overlays"),
            ("layout-yoga", "layout"),
            ("markdown", "markdown"),
            ("virtual-list", "virtualization"),
            ("gestures", "drag-drop"),
            ("svg", "vector"),
            ("canvas", "vector"),
            ("icons", "vector"),
        ];
        ALIASES
            .iter()
            .find_map(|&(module_slug, demo_id)| {
                normalized.eq_ignore_ascii_case(module_slug).then_some(demo_id)
            })
    }

    /// Resolves a demo or module slug to the canonical key present in this manifest.
    ///
    /// Precedence:
    /// 1. Exact key match (after trimming whitespace, or after stripping a `nativeview-` prefix).
    /// 2. Kitchen Sink v2 fallback mapping via [`Self::fallback_demo_id`] if that section exists in
    ///    this manifest.
    #[must_use]
    pub fn resolve_demo_id<'a>(&'a self, slug: &'a str) -> Option<&'a str> {
        let trimmed = slug.trim();
        if trimmed.is_empty() {
            return None;
        }
        if let Some((key, _)) = self.demos.get_key_value(trimmed) {
            return Some(key.as_str());
        }
        if let Some(stripped) = trimmed.strip_prefix("nativeview-")
            && let Some((key, _)) = self.demos.get_key_value(stripped)
        {
            return Some(key.as_str());
        }
        if let Some(fallback) = Self::fallback_demo_id(trimmed)
            && let Some((key, _)) = self.demos.get_key_value(fallback)
        {
            return Some(key.as_str());
        }
        None
    }

    /// Returns the sorted platform capture entries for an exact `demo_id` key without applying
    /// module fallback aliases.
    #[must_use]
    pub fn entries_for_exact(&self, demo_id: &str) -> &[DemoCaptureEntry] {
        self.demos.get(demo_id.trim()).map_or(&[], Vec::as_slice)
    }

    /// Returns the sorted platform capture entries for a module or demo `slug`, preferring an
    /// exact capture key and falling back to [`Self::fallback_demo_id`] when available.
    #[must_use]
    pub fn entries_for_module(&self, slug: &str) -> &[DemoCaptureEntry] {
        self.resolve_demo_id(slug)
            .and_then(|id| self.demos.get(id))
            .map_or(&[], Vec::as_slice)
    }

    /// Returns the sorted platform capture entries for `demo_id` (empty slice when none exist).
    ///
    /// Applies [`Self::resolve_demo_id`] so module slugs without standalone captures seamlessly
    /// resolve to their Kitchen Sink v2 section capture when present.
    #[must_use]
    pub fn entries_for(&self, demo_id: &str) -> &[DemoCaptureEntry] {
        self.entries_for_module(demo_id)
    }

    /// Returns `true` when `demo_id` (or its resolved module fallback) has at least one captured
    /// platform.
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
mod tests;
