//! Story descriptors, execution contexts, and zero-linker registry for `#[story]` examples
//! (`docs/design/studio.md` §6).
//!
//! A `#[story]` is a zero-argument `fn() -> impl View` next to a component. It produces a
//! `Copy` [`StorySpec`] that Studio, DevTools, `BreakRuler`, documentation stages, and CI
//! checks share as one canonical type. Registration follows the same portable zero-linker
//! pattern as `dev_registry` and is dead-code-eliminated in release builds without `devtools`
//! or `test`.

mod registry;

use core::fmt;
use core::sync::atomic::{AtomicU64, Ordering};
use std::borrow::Cow;

use nativeview_abi::{ColorScheme, xxh64};
use nativeview_interop::traits::reactive::ReactiveTraitStore;
use nativeview_interop::traits::{
    ContainerSize, DeviceFormFactor, HighContrast, Locale, PlatformOs, PointerKind, TextScale,
    TraitOverrides, TraitStore, ViewportOrientation,
};
use nativeview_reactive::Signal;
use nativeview_style::{PlatformKind, SemanticColor, StyleEnv, ThemeValues, TypedStyle};
use nativeview_tables::LayoutDirection;

use crate::node::Node;
use crate::theme::ScopedTheme;
use crate::traits::{TraitProvider, TraitScope};
use crate::view::{AnyView, IntoAnyView};

pub use registry::{
    StoryRegistry, list_stories, lookup_story, lookup_story_by_id, register_story,
    stories_in_group,
};

/// Prefix of the internal `test_id` assigned to root stage containers created by
/// [`StoryContext::wrap`] (unique per mount to avoid `DUPLICATE_TEST_ID` across multi-story canvases).
pub const STORY_STAGE_TEST_ID: &str = "__nv_story_stage";

static NEXT_STORY_STAGE_ID: AtomicU64 = AtomicU64::new(1);

/// Returns `true` when `test_id` belongs to a [`StoryContext`] stage wrapper node.
#[inline]
pub fn is_story_stage_test_id(test_id: &str) -> bool {
    test_id == STORY_STAGE_TEST_ID
        || test_id
            .strip_prefix(STORY_STAGE_TEST_ID)
            .is_some_and(|rest| rest.starts_with('-'))
}

/// Deterministic 64-bit story identifier computed with `const fn xxh64` over module path,
/// function name, and source location.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(transparent)]
pub struct StoryId(pub u64);

impl StoryId {
    const SEED: u64 = 0x4E56_5354_4F52_5931;

    /// Wraps a raw 64-bit hash value.
    #[inline]
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    /// Returns the underlying 64-bit identifier.
    #[inline]
    pub const fn raw(self) -> u64 {
        self.0
    }

    /// Computes a deterministic [`StoryId`] at compile time using `xxh64`.
    #[inline]
    pub const fn from_location(
        module_path: &str,
        fn_name: &str,
        file: &str,
        line: u32,
        column: u32,
    ) -> Self {
        let mut h = xxh64(module_path.as_bytes(), Self::SEED);
        h = xxh64(b"::", h);
        h = xxh64(fn_name.as_bytes(), h);
        h = xxh64(b"@", h);
        h = xxh64(file.as_bytes(), h);
        let loc = ((line as u64) << 32) | (column as u64);
        h = xxh64(&loc.to_le_bytes(), h);
        Self(h)
    }
}

impl fmt::Display for StoryId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "story:{:016x}", self.0)
    }
}

/// Theme polarity for a [`StoryContext`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum StoryPolarity {
    /// Light appearance.
    #[default]
    Light,
    /// Dark appearance.
    Dark,
}

impl StoryPolarity {
    /// Returns `true` when dark appearance is active.
    #[inline]
    pub const fn is_dark(self) -> bool {
        matches!(self, Self::Dark)
    }

    /// Canonical lowercase label (`"light"` or `"dark"`).
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }
}

/// Text & layout writing direction for a [`StoryContext`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum StoryDirection {
    /// Left-to-right writing direction.
    #[default]
    Ltr,
    /// Right-to-left writing direction (Arabic, Hebrew, etc.).
    Rtl,
}

impl StoryDirection {
    /// Returns `true` for right-to-left layouts.
    #[inline]
    pub const fn is_rtl(self) -> bool {
        matches!(self, Self::Rtl)
    }

    /// Canonical lowercase label (`"ltr"` or `"rtl"`).
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ltr => "ltr",
            Self::Rtl => "rtl",
        }
    }
}

/// Primary pointer modality for a [`StoryContext`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum StoryPointer {
    /// Fine pointer such as mouse or trackpad (24×24pt WCAG 2.5.8 target floor).
    #[default]
    Mouse,
    /// Coarse touch pointer (44×44pt Apple HIG / WCAG AAA touch target floor).
    Touch,
}

impl StoryPointer {
    /// Canonical lowercase label (`"mouse"` or `"touch"`).
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Mouse => "mouse",
            Self::Touch => "touch",
        }
    }
}

/// Target platform preset for a [`StoryContext`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum StoryPlatform {
    /// Web browser.
    Web,
    /// Apple macOS desktop.
    #[default]
    MacOs,
    /// Apple iOS / iPadOS.
    Ios,
    /// Google Android.
    Android,
    /// Microsoft Windows desktop.
    Windows,
    /// Linux desktop.
    Linux,
}

impl StoryPlatform {
    /// Converts to [`PlatformOs`] for trait overrides.
    #[inline]
    pub const fn to_platform_os(self) -> PlatformOs {
        match self {
            Self::Web => PlatformOs::Web,
            Self::MacOs => PlatformOs::MacOs,
            Self::Ios => PlatformOs::Ios,
            Self::Android => PlatformOs::Android,
            Self::Windows => PlatformOs::Windows,
            Self::Linux => PlatformOs::Linux,
        }
    }

    /// Converts to [`PlatformKind`] for [`StyleEnv`].
    #[inline]
    pub const fn to_platform_kind(self) -> PlatformKind {
        match self {
            Self::Web => PlatformKind::Web,
            Self::MacOs => PlatformKind::Macos,
            Self::Ios => PlatformKind::Ios,
            Self::Android => PlatformKind::Android,
            Self::Windows => PlatformKind::Windows,
            Self::Linux => PlatformKind::Linux,
        }
    }

    /// Canonical lowercase label.
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Web => "web",
            Self::MacOs => "macos",
            Self::Ios => "ios",
            Self::Android => "android",
            Self::Windows => "windows",
            Self::Linux => "linux",
        }
    }
}

/// Surrounding environment under which a `#[story]` is rendered and audited (`docs/design/studio.md` §6).
#[derive(Debug, Clone, PartialEq)]
pub struct StoryContext {
    /// Human-readable label for this context (e.g. `"desktop"`, `"mobile-dark-rtl"`).
    pub name: Cow<'static, str>,
    /// Viewport width in logical points.
    pub width: f32,
    /// Viewport height in logical points.
    pub height: f32,
    /// Light or dark color scheme.
    pub polarity: StoryPolarity,
    /// Whether WCAG high-contrast mode is active.
    pub high_contrast: bool,
    /// BCP-47 locale tag (e.g. `"en-US"`, `"ar-SA"`).
    pub locale: Cow<'static, str>,
    /// Layout & text writing direction.
    pub direction: StoryDirection,
    /// Dynamic Type / font scale multiplier (clamped to `0.5..=3.5`).
    pub font_scale: f32,
    /// Primary input pointer modality (mouse vs touch).
    pub pointer: StoryPointer,
    /// Host platform preset.
    pub platform: StoryPlatform,
}

impl Default for StoryContext {
    fn default() -> Self {
        Self::desktop()
    }
}

impl StoryContext {
    /// Standard desktop context (`1280×800`, light, LTR, mouse, macOS).
    pub fn desktop() -> Self {
        Self {
            name: Cow::Borrowed("desktop"),
            width: 1280.0,
            height: 800.0,
            polarity: StoryPolarity::Light,
            high_contrast: false,
            locale: Cow::Borrowed("en-US"),
            direction: StoryDirection::Ltr,
            font_scale: 1.0,
            pointer: StoryPointer::Mouse,
            platform: StoryPlatform::MacOs,
        }
    }

    /// Tablet context (`768×1024`, light, LTR, touch, iOS).
    pub fn tablet() -> Self {
        Self {
            name: Cow::Borrowed("tablet"),
            width: 768.0,
            height: 1024.0,
            polarity: StoryPolarity::Light,
            high_contrast: false,
            locale: Cow::Borrowed("en-US"),
            direction: StoryDirection::Ltr,
            font_scale: 1.0,
            pointer: StoryPointer::Touch,
            platform: StoryPlatform::Ios,
        }
    }

    /// Mobile phone context (`390×844`, light, LTR, touch, iOS).
    pub fn mobile() -> Self {
        Self {
            name: Cow::Borrowed("mobile"),
            width: 390.0,
            height: 844.0,
            polarity: StoryPolarity::Light,
            high_contrast: false,
            locale: Cow::Borrowed("en-US"),
            direction: StoryDirection::Ltr,
            font_scale: 1.0,
            pointer: StoryPointer::Touch,
            platform: StoryPlatform::Ios,
        }
    }

    /// Dark desktop preset (`1280×800`, dark).
    pub fn dark() -> Self {
        Self::desktop()
            .with_name("dark")
            .with_polarity(StoryPolarity::Dark)
    }

    /// Right-to-left Arabic preset (`390×844`, RTL, `ar-SA`, touch).
    pub fn rtl() -> Self {
        Self::mobile()
            .with_name("rtl")
            .with_locale("ar-SA")
            .with_direction(StoryDirection::Rtl)
    }

    /// High-contrast accessibility preset (`1280×800`, high contrast).
    pub fn high_contrast() -> Self {
        Self::desktop()
            .with_name("high-contrast")
            .with_high_contrast(true)
    }

    /// Large Dynamic Type accessibility preset (`390×844`, 1.5× font scale, touch).
    pub fn large_text() -> Self {
        Self::mobile()
            .with_name("large-text")
            .with_font_scale(1.5)
    }

    /// Sets a custom human-readable context label.
    #[must_use]
    pub fn with_name(mut self, name: impl Into<Cow<'static, str>>) -> Self {
        self.name = name.into();
        self
    }

    /// Sets viewport width in logical points.
    #[must_use]
    pub fn with_width(mut self, width: f32) -> Self {
        self.width = width;
        self
    }

    /// Sets viewport height in logical points.
    #[must_use]
    pub fn with_height(mut self, height: f32) -> Self {
        self.height = height;
        self
    }

    /// Sets viewport `(width, height)` in logical points.
    #[must_use]
    pub fn with_size(mut self, width: f32, height: f32) -> Self {
        self.width = width;
        self.height = height;
        self
    }

    /// Sets theme polarity (light or dark).
    #[must_use]
    pub fn with_polarity(mut self, polarity: StoryPolarity) -> Self {
        self.polarity = polarity;
        self
    }

    /// Sets high-contrast mode.
    #[must_use]
    pub fn with_high_contrast(mut self, enabled: bool) -> Self {
        self.high_contrast = enabled;
        self
    }

    /// Sets BCP-47 locale tag.
    #[must_use]
    pub fn with_locale(mut self, locale: impl Into<Cow<'static, str>>) -> Self {
        self.locale = locale.into();
        self
    }

    /// Sets layout and text writing direction.
    #[must_use]
    pub fn with_direction(mut self, direction: StoryDirection) -> Self {
        self.direction = direction;
        self
    }

    /// Sets Dynamic Type / font scale multiplier.
    #[must_use]
    pub fn with_font_scale(mut self, scale: f32) -> Self {
        self.font_scale = scale;
        self
    }

    /// Sets primary pointer modality.
    #[must_use]
    pub fn with_pointer(mut self, pointer: StoryPointer) -> Self {
        self.pointer = pointer;
        self
    }

    /// Sets target platform preset.
    #[must_use]
    pub fn with_platform(mut self, platform: StoryPlatform) -> Self {
        self.platform = platform;
        self
    }

    /// Returns a copy with finite, clamped dimensions and font scale.
    #[must_use]
    pub fn sanitized(&self) -> Self {
        let mut out = self.clone();
        out.width = if out.width.is_finite() {
            out.width.clamp(1.0, 16384.0)
        } else {
            1280.0
        };
        out.height = if out.height.is_finite() {
            out.height.clamp(1.0, 16384.0)
        } else {
            800.0
        };
        out.font_scale = if out.font_scale.is_finite() {
            out.font_scale.clamp(0.5, 3.5)
        } else {
            1.0
        };
        out
    }

    /// Resolves the [`ThemeValues`] preset for this context's polarity and contrast.
    pub fn to_theme_values(&self) -> ThemeValues {
        match (self.polarity, self.high_contrast) {
            (StoryPolarity::Dark, true) => ThemeValues::high_contrast_dark(),
            (StoryPolarity::Dark, false) => ThemeValues::dark(),
            (StoryPolarity::Light, true) => ThemeValues::high_contrast_light(),
            (StoryPolarity::Light, false) => ThemeValues::light(),
        }
    }

    /// Builds the [`StyleEnv`] corresponding to this context.
    pub fn to_style_env(&self) -> StyleEnv {
        let s = self.sanitized();
        let mut env = StyleEnv::new(s.platform.to_platform_kind());
        env.is_rtl = s.direction.is_rtl();
        env.text_scale = s.font_scale;
        env.coarse_pointer = matches!(s.pointer, StoryPointer::Touch);
        env
    }

    /// Builds [`TraitOverrides`] for this context at an explicit logical `width`.
    pub fn to_trait_overrides_at(&self, width: f32) -> TraitOverrides {
        let s = self.sanitized();
        let w = if width.is_finite() {
            width.clamp(1.0, 16384.0)
        } else {
            s.width
        };
        let color_scheme = match s.polarity {
            StoryPolarity::Light => ColorScheme::Light,
            StoryPolarity::Dark => ColorScheme::Dark,
        };
        let pointer = match s.pointer {
            StoryPointer::Mouse => PointerKind::Fine,
            StoryPointer::Touch => PointerKind::Coarse,
        };
        let form_factor = if w < 600.0 {
            DeviceFormFactor::Phone
        } else if w < 1024.0 && matches!(s.pointer, StoryPointer::Touch) {
            DeviceFormFactor::Tablet
        } else {
            DeviceFormFactor::Desktop
        };
        TraitOverrides::new()
            .with::<ColorScheme>(color_scheme)
            .with::<HighContrast>(s.high_contrast)
            .with::<TextScale>(s.font_scale)
            .with::<Locale>(Locale::new(&s.locale))
            .with::<PointerKind>(pointer)
            .with::<PlatformOs>(s.platform.to_platform_os())
            .with::<DeviceFormFactor>(form_factor)
            .with::<ViewportOrientation>(ViewportOrientation::from_dimensions(w, s.height))
            .with::<ContainerSize>(ContainerSize::new(w, s.height))
    }

    /// Wraps `child` in `TraitProvider`, `TraitScope`, `ScopedTheme`, and a root stage container
    /// honoring this context's width, height, theme, direction, font scale, pointer, and platform.
    pub fn wrap(&self, child: AnyView) -> AnyView {
        let s = self.sanitized();
        let width_sig = Signal::new(s.width);
        self.wrap_with_width(width_sig, child)
    }

    /// Wraps `child` inside this context while driving container width reactively from `width`
    /// so tools like `BreakRuler` can sweep every integer width without remounting the story.
    pub fn wrap_with_width(&self, width: Signal<f32>, child: AnyView) -> AnyView {
        let s = self.sanitized();
        let theme = s.to_theme_values();
        let env = s.to_style_env();
        let direction = if s.direction.is_rtl() {
            LayoutDirection::Rtl
        } else {
            LayoutDirection::Ltr
        };
        let bg = theme.color(SemanticColor::Background);
        let fg = theme.color(SemanticColor::Foreground);
        let height = s.height;
        let font_scale = s.font_scale;
        let ctx_for_traits = s.clone();

        let store = ReactiveTraitStore::new(TraitStore::new());
        let stage_id = format!(
            "{STORY_STAGE_TEST_ID}-{}",
            NEXT_STORY_STAGE_ID.fetch_add(1, Ordering::Relaxed)
        );
        let default_w = s.width;
        let sanitize_w = move |raw: f32| {
            if raw.is_finite() {
                raw.clamp(1.0, 16384.0)
            } else {
                default_w
            }
        };
        let stage = Node::new()
            .test_id(stage_id)
            .style(move || {
                let w = sanitize_w(width.get());
                let mut st = TypedStyle::new()
                    .flex_col()
                    .width_px(w)
                    .height_px(height)
                    .direction(direction)
                    .bg(bg)
                    .text_color(fg);
                if (font_scale - 1.0).abs() > 0.001 {
                    st = st.font_size(16.0 * font_scale);
                }
                st
            })
            .child(child);

        let themed = ScopedTheme::builder()
            .theme(theme)
            .env(env)
            .children(stage.into_any_view());

        let scoped = TraitScope::new(
            move || ctx_for_traits.to_trait_overrides_at(sanitize_w(width.get())),
            themed,
        );
        TraitProvider::new(store, scoped).into_any_view()
    }
}

/// Static descriptor emitted by `#[story]` for one component example.
#[derive(Clone, Copy)]
pub struct StorySpec {
    /// Deterministic `xxh64` story identifier.
    pub id: StoryId,
    /// Display name (defaults to `fn_name` unless overridden via `#[story(name = "...")]`).
    pub name: &'static str,
    /// Rust function identifier name.
    pub fn_name: &'static str,
    /// Optional grouping label (from `#[story(group = "...")]`, empty when omitted).
    pub group: &'static str,
    /// Defining Rust module path (`module_path!()`).
    pub module_path: &'static str,
    /// Source file path (`file!()`).
    pub file: &'static str,
    /// 1-based source line (`line!()`).
    pub line: u32,
    /// 1-based source column (`column!()`).
    pub column: u32,
    /// Preferred preview/check widths declared via `#[story(widths = [...])]`.
    pub widths: &'static [u32],
    /// Declared [`StoryContext`] presets from `#[story(contexts = [...])]`.
    pub contexts: fn() -> Vec<StoryContext>,
    /// Zero-argument view factory constructing this story's root [`AnyView`].
    pub build: fn() -> AnyView,
}

impl StorySpec {
    /// Constructs a fresh [`AnyView`] instance of this story.
    #[inline]
    pub fn build_view(&self) -> AnyView {
        (self.build)()
    }

    /// Evaluates and returns the [`StoryContext`] list configured on this story.
    ///
    /// Returns `[StoryContext::default()]` when the story declared no explicit `contexts`.
    pub fn resolve_contexts(&self) -> Vec<StoryContext> {
        let list = (self.contexts)();
        if list.is_empty() {
            vec![StoryContext::default()]
        } else {
            list
        }
    }

    /// Returns the raw declared [`StoryContext`] list (may be empty if none were specified).
    #[inline]
    pub fn declared_contexts(&self) -> Vec<StoryContext> {
        (self.contexts)()
    }
}

impl fmt::Debug for StorySpec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StorySpec")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("fn_name", &self.fn_name)
            .field("group", &self.group)
            .field("module_path", &self.module_path)
            .field("file", &self.file)
            .field("line", &self.line)
            .field("column", &self.column)
            .field("widths", &self.widths)
            .finish()
    }
}
