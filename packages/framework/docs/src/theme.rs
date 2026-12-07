//! Docs bridges onto the unified [`nativeview_ui::Theme`]: [`AppBrand::Docs`] accent, OS-following
//! polarity via `nativeview-system-env`, MDX syntax-token and callout-tone lookups.

use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

use nativeview_abi::ColorRgba;
use nativeview_clipboard::ClipboardService;
use nativeview_host_services::{ServiceSlots, TypedEventBus};
use nativeview_mdx::{CalloutKind, MdxTokenKind};
use nativeview_system_env::{SystemEnvService, ThemeSnapshot};
use nativeview_ui::{AppBrand, Appearance, Syntax, Theme, ThemeConfig, ThemeMode, Tone};

/// Direct zero-serialization host-service bundle (`ServiceSlots` + `TypedEventBus`) for `nativeview-docs`.
#[derive(Clone, Default)]
pub struct DocsHostServices {
    slots: ServiceSlots,
    typed_events: Arc<TypedEventBus>,
}

impl DocsHostServices {
    /// Creates an empty host-services bundle with no registered platform backends.
    pub fn new() -> Self {
        Self::default()
    }

    /// Wraps `slots` with a fresh [`TypedEventBus`].
    pub fn from_slots(slots: ServiceSlots) -> Self {
        Self {
            slots,
            typed_events: Arc::new(TypedEventBus::new()),
        }
    }

    /// Combines an existing [`ServiceSlots`] registry and shared [`TypedEventBus`].
    pub fn from_parts(slots: ServiceSlots, typed_events: Arc<TypedEventBus>) -> Self {
        Self {
            slots,
            typed_events,
        }
    }

    /// Shared reference to the underlying [`ServiceSlots`].
    #[inline]
    pub fn slots(&self) -> &ServiceSlots {
        &self.slots
    }

    /// Shared reference to the underlying [`TypedEventBus`].
    #[inline]
    pub fn typed_events(&self) -> &TypedEventBus {
        &self.typed_events
    }

    /// Returns the registered [`ClipboardService`], if available on this host.
    #[inline]
    pub fn clipboard(&self) -> Option<&ClipboardService> {
        self.slots.get::<ClipboardService>()
    }

    /// Returns the registered [`SystemEnvService`], if available on this host.
    #[inline]
    pub fn system_env(&self) -> Option<&SystemEnvService> {
        self.slots.get::<SystemEnvService>()
    }
}

/// The user's [`ThemeMode`], shared between a mounted docs surface and its host: the surface
/// writes it (through [`crate::DocsAppState::set_theme_mode`]), hosts read it to persist the
/// choice and to paint document chrome, and rebuilt surfaces mounted with the same cell keep it.
/// Clones share one value; equality is identity.
#[derive(Debug, Clone, Default)]
pub struct ThemeModeCell(Arc<AtomicU8>);

impl ThemeModeCell {
    /// Creates a new cell initialized to `mode`.
    pub fn new(mode: ThemeMode) -> Self {
        Self(Arc::new(AtomicU8::new(mode.as_u8())))
    }

    /// Reads the stored [`ThemeMode`].
    pub fn get(&self) -> ThemeMode {
        ThemeMode::from_u8(self.0.load(Ordering::Relaxed))
    }

    /// Stores a new [`ThemeMode`].
    pub fn set(&self, mode: ThemeMode) {
        self.0.store(mode.as_u8(), Ordering::Relaxed);
    }
}

impl PartialEq for ThemeModeCell {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for ThemeModeCell {}

/// Docs theme preferences: Docs brand, following the OS unless the user toggles a mode.
pub const fn docs_theme_config(mode: ThemeMode) -> ThemeConfig {
    ThemeConfig { mode, ..ThemeConfig::new(AppBrand::Docs) }
}

/// Reads the host appearance from `nativeview-system-env`; `fallback_dark` applies when the host
/// does not report a color scheme.
pub fn system_appearance(services: &DocsHostServices, fallback_dark: bool) -> Appearance {
    match services.system_env().and_then(|env| env.theme_snapshot().ok()) {
        Some(snapshot) => snapshot_appearance(&snapshot, fallback_dark),
        None => fallback_appearance(fallback_dark),
    }
}

/// Maps an `nativeview-system-env` [`ThemeSnapshot`] to an [`Appearance`]; `fallback_dark` applies
/// when the host does not report a color scheme.
pub const fn snapshot_appearance(snapshot: &ThemeSnapshot, fallback_dark: bool) -> Appearance {
    Appearance {
        scheme: match snapshot.color_scheme {
            Some(scheme) => scheme,
            None => fallback_appearance(fallback_dark).scheme,
        },
        contrast: snapshot.contrast,
    }
}

const fn fallback_appearance(fallback_dark: bool) -> Appearance {
    if fallback_dark { Appearance::DARK } else { Appearance::LIGHT }
}

/// Foreground color of an MDX syntax token.
pub const fn syntax_color(syntax: &Syntax, kind: MdxTokenKind) -> ColorRgba {
    match kind {
        MdxTokenKind::Plain => syntax.plain,
        MdxTokenKind::Keyword => syntax.keyword,
        MdxTokenKind::TypeName => syntax.type_name,
        MdxTokenKind::StringLit => syntax.string,
        MdxTokenKind::Comment => syntax.comment,
        MdxTokenKind::Number => syntax.number,
        MdxTokenKind::Function => syntax.function,
        MdxTokenKind::Macro => syntax.macro_name,
        MdxTokenKind::Attribute => syntax.attribute,
        MdxTokenKind::Punctuation => syntax.punctuation,
        MdxTokenKind::DiffAdd => syntax.diff_add,
        MdxTokenKind::DiffDel => syntax.diff_del,
    }
}

/// Semantic tone plus badge label and glyph for a `:::callout` / `<Callout>`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CalloutTone {
    /// Semantic surface, border, and foreground color bundle.
    pub colors: Tone,
    /// Uppercase badge text (e.g. `"TIP"`, `"WARNING"`).
    pub label: &'static str,
    /// Leading indicator glyph.
    pub icon: &'static str,
}

/// Resolves the semantic [`CalloutTone`] for `kind` from `theme`.
pub const fn callout_tone(theme: &Theme, kind: CalloutKind) -> CalloutTone {
    let s = &theme.status;
    let (colors, label, icon) = match kind {
        CalloutKind::Tip => (s.success, "TIP", "✦"),
        CalloutKind::Info => (s.info, "INFO", "i"),
        CalloutKind::Warning => (s.warning, "WARNING", "!"),
        CalloutKind::Danger => (s.danger, "DANGER", "×"),
        CalloutKind::Note => (s.accent, "NOTE", "•"),
    };
    CalloutTone { colors, label, icon }
}
