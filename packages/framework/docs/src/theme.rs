//! Docs bridges onto the unified [`nativeview_ui::Theme`]: [`TenantBrand::DOCS`] on
//! [`Skin::Precision`], OS-following polarity via `nativeview-system-env`, MDX syntax-token and
//! callout-tone lookups.

use std::marker::PhantomData;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

use nativeview_clipboard::ClipboardService;
use nativeview_host_services::{ServiceSlots, TypedEventBus};
pub use nativeview_markdown::theme::{callout_tone, syntax_color, CalloutTone};
use nativeview_system_env::{SystemEnvService, ThemeSnapshot};
use nativeview_ui::{Appearance, PlatformLook, Skin, TenantBrand, Theme, ThemeConfig, ThemeMode};

/// Direct zero-serialization host-service bundle (`ServiceSlots` + `TypedEventBus`) for `nativeview-docs`.
#[derive(Clone, Default)]
pub struct DocsHostServices {
    slots: ServiceSlots,
    typed_events: Arc<TypedEventBus>,
    layout_inspector: Option<LayoutInspectorHook>,
}

impl DocsHostServices {
    /// Creates an empty host-services bundle with no registered platform backends.
    pub fn new() -> Self {
        Self::default()
    }

    /// Wraps `slots` with a fresh [`TypedEventBus`].
    pub fn from_slots(slots: ServiceSlots) -> Self {
        Self::from_parts(slots, Arc::new(TypedEventBus::new()))
    }

    /// Combines an existing [`ServiceSlots`] registry and shared [`TypedEventBus`].
    pub fn from_parts(slots: ServiceSlots, typed_events: Arc<TypedEventBus>) -> Self {
        Self { slots, typed_events, layout_inspector: None }
    }

    /// Registers the host's [`LayoutInspectorHook`].
    #[must_use]
    pub fn with_layout_inspector(mut self, hook: LayoutInspectorHook) -> Self {
        self.layout_inspector = Some(hook);
        self
    }

    /// The registered [`LayoutInspectorHook`], if any.
    #[inline]
    pub fn layout_inspector(&self) -> Option<&LayoutInspectorHook> {
        self.layout_inspector.as_ref()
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

/// A user preference stored in one byte (see [`PrefCell`]).
pub trait BytePref: Copy + Default {
    /// The stored byte.
    fn to_byte(self) -> u8;
    /// The preference stored as `byte` (unknown bytes decode to a valid value).
    fn from_byte(byte: u8) -> Self;
}

impl BytePref for ThemeMode {
    fn to_byte(self) -> u8 {
        self.as_u8()
    }
    fn from_byte(byte: u8) -> Self {
        Self::from_u8(byte)
    }
}

/// A user preference shared between a mounted docs surface and its host: the surface writes it
/// (e.g. [`crate::DocsAppState::set_theme_mode`]), hosts read it to persist the choice and to
/// paint document chrome, and rebuilt surfaces mounted with the same cell keep it. Clones share
/// one value; equality is identity.
#[derive(Debug)]
pub struct PrefCell<T>(Arc<AtomicU8>, PhantomData<fn() -> T>);

impl<T: BytePref> PrefCell<T> {
    /// Creates a new cell holding `value`.
    pub fn new(value: T) -> Self {
        Self(Arc::new(AtomicU8::new(value.to_byte())), PhantomData)
    }

    /// Reads the stored value.
    pub fn get(&self) -> T {
        T::from_byte(self.0.load(Ordering::Relaxed))
    }

    /// Stores `value`.
    pub fn set(&self, value: T) {
        self.0.store(value.to_byte(), Ordering::Relaxed);
    }
}

impl<T: BytePref> Default for PrefCell<T> {
    fn default() -> Self {
        Self::new(T::default())
    }
}

impl<T> Clone for PrefCell<T> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0), PhantomData)
    }
}

impl<T> PartialEq for PrefCell<T> {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl<T> Eq for PrefCell<T> {}

/// The user's [`ThemeMode`] ([`ThemeMode::System`] follows the OS).
pub type ThemeModeCell = PrefCell<ThemeMode>;

/// Host hook showing (`true`) or hiding (`false`) the Visual Layout Inspector overlay, e.g. by
/// invoking `SERVICE_WINDOW` / `METHOD_WINDOW_SET_INSPECTOR`. Register it with
/// [`DocsHostServices::with_layout_inspector`]; the workbench's inspector toggle drives it.
#[derive(Clone)]
pub struct LayoutInspectorHook(pub Arc<dyn Fn(bool) + Send + Sync>);

/// Docs theme preferences: Docs tenant brand on Precision skin, following the OS unless the user
/// toggles a mode.
pub const fn docs_theme_config(mode: ThemeMode) -> ThemeConfig {
    ThemeConfig::new(Skin::Precision)
        .with_tenant(TenantBrand::DOCS)
        .with_mode(mode)
}

/// The resolved docs theme: Docs brand in `mode` on the host `appearance`, with the user's
/// [`PlatformLook`] and, when `reduced_motion`, zero-duration motion.
pub const fn docs_theme(mode: ThemeMode, appearance: Appearance, look: PlatformLook, reduced_motion: bool) -> Theme {
    let mut theme = docs_theme_config(mode).resolve(appearance).with_platform_look(look);
    if reduced_motion {
        theme.motion = theme.motion.reduced();
    }
    theme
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
