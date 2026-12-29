//! Studio multi-family Web/SSR preview surface ([`WidgetPreviewSurface`], [`WidgetPreviewConfig`]).
//!
//! Renders any `NodeStore` widget scene into a sized, appearance-aware Studio preview container
//! (`Light | Dark | Tinted`, privacy-redaction toggle) across every [`WidgetFamily`] with zero
//! native OS dependencies (compiles identically on native and `wasm32-unknown-unknown`).

use core::fmt::Write as _;
use std::sync::LazyLock;

#[cfg(any(not(target_arch = "wasm32"), feature = "ssr"))]
use nativeview_backend_web::html::write_attr;
use nativeview_backend_web::{WebBackend, WebTableSystem};
use nativeview_style::BlurMaterial;
use nativeview_engine::{BackendApplyStats, BackendError, StoreBackend};
use nativeview_store::{ChangeSet, NodeStore, Rgba};
use nativeview_widgets::{WidgetFamily, MAX_WIDGET_ANIM_DURATION_MS};

use crate::system::WidgetWebSystem;

/// Appearance mode simulated by [`WidgetPreviewSurface`] in NV Studio.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum WidgetPreviewAppearance {
    #[default]
    Light,
    Dark,
    Tinted,
}

impl WidgetPreviewAppearance {
    /// Canonical `data-nv-widget-appearance` attribute value.
    #[inline]
    pub const fn as_attr_value(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Dark => "dark",
            Self::Tinted => "tinted",
        }
    }
}

/// Logical CSS-pixel frame geometry for one [`WidgetFamily`] in Studio preview.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WidgetPreviewDimensions {
    pub width_px: f32,
    pub height_px: f32,
    pub corner_radius_px: f32,
}

/// Returns canonical Studio preview dimensions (`width_px`, `height_px`, `corner_radius_px`) for
/// every [`WidgetFamily`] (from `SystemSmall` through `AccessoryInline` and Live Activities).
#[inline]
pub const fn dimensions_for_family(family: WidgetFamily) -> WidgetPreviewDimensions {
    match family {
        WidgetFamily::SystemSmall => WidgetPreviewDimensions {
            width_px: 170.0,
            height_px: 170.0,
            corner_radius_px: 22.0,
        },
        WidgetFamily::SystemMedium => WidgetPreviewDimensions {
            width_px: 364.0,
            height_px: 170.0,
            corner_radius_px: 22.0,
        },
        WidgetFamily::SystemLarge => WidgetPreviewDimensions {
            width_px: 364.0,
            height_px: 382.0,
            corner_radius_px: 22.0,
        },
        WidgetFamily::SystemExtraLarge => WidgetPreviewDimensions {
            width_px: 715.0,
            height_px: 382.0,
            corner_radius_px: 24.0,
        },
        WidgetFamily::AccessoryCircular => WidgetPreviewDimensions {
            width_px: 76.0,
            height_px: 76.0,
            corner_radius_px: 38.0,
        },
        WidgetFamily::AccessoryRectangular => WidgetPreviewDimensions {
            width_px: 172.0,
            height_px: 76.0,
            corner_radius_px: 16.0,
        },
        WidgetFamily::AccessoryInline => WidgetPreviewDimensions {
            width_px: 240.0,
            height_px: 24.0,
            corner_radius_px: 6.0,
        },
        WidgetFamily::LiveActivityLockScreen => WidgetPreviewDimensions {
            width_px: 364.0,
            height_px: 116.0,
            corner_radius_px: 22.0,
        },
        WidgetFamily::LiveActivityDynamicIslandCompactLeading => WidgetPreviewDimensions {
            width_px: 72.0,
            height_px: 37.0,
            corner_radius_px: 18.5,
        },
        WidgetFamily::LiveActivityDynamicIslandCompactTrailing => WidgetPreviewDimensions {
            width_px: 72.0,
            height_px: 37.0,
            corner_radius_px: 18.5,
        },
        WidgetFamily::LiveActivityDynamicIslandMinimal => WidgetPreviewDimensions {
            width_px: 37.0,
            height_px: 37.0,
            corner_radius_px: 18.5,
        },
        WidgetFamily::LiveActivityDynamicIslandExpandedLeading => WidgetPreviewDimensions {
            width_px: 120.0,
            height_px: 72.0,
            corner_radius_px: 16.0,
        },
        WidgetFamily::LiveActivityDynamicIslandExpandedTrailing => WidgetPreviewDimensions {
            width_px: 120.0,
            height_px: 72.0,
            corner_radius_px: 16.0,
        },
        WidgetFamily::LiveActivityDynamicIslandExpandedCenter => WidgetPreviewDimensions {
            width_px: 160.0,
            height_px: 44.0,
            corner_radius_px: 14.0,
        },
        WidgetFamily::LiveActivityDynamicIslandExpandedBottom => WidgetPreviewDimensions {
            width_px: 340.0,
            height_px: 84.0,
            corner_radius_px: 24.0,
        },
    }
}

/// Canonical `data-nv-widget-family` attribute slug for `family`.
#[inline]
pub const fn family_attr_value(family: WidgetFamily) -> &'static str {
    match family {
        WidgetFamily::SystemSmall => "system-small",
        WidgetFamily::SystemMedium => "system-medium",
        WidgetFamily::SystemLarge => "system-large",
        WidgetFamily::SystemExtraLarge => "system-extra-large",
        WidgetFamily::AccessoryCircular => "accessory-circular",
        WidgetFamily::AccessoryRectangular => "accessory-rectangular",
        WidgetFamily::AccessoryInline => "accessory-inline",
        WidgetFamily::LiveActivityLockScreen => "live-activity-lock-screen",
        WidgetFamily::LiveActivityDynamicIslandCompactLeading => {
            "live-activity-dynamic-island-compact-leading"
        }
        WidgetFamily::LiveActivityDynamicIslandCompactTrailing => {
            "live-activity-dynamic-island-compact-trailing"
        }
        WidgetFamily::LiveActivityDynamicIslandMinimal => "live-activity-dynamic-island-minimal",
        WidgetFamily::LiveActivityDynamicIslandExpandedLeading => {
            "live-activity-dynamic-island-expanded-leading"
        }
        WidgetFamily::LiveActivityDynamicIslandExpandedTrailing => {
            "live-activity-dynamic-island-expanded-trailing"
        }
        WidgetFamily::LiveActivityDynamicIslandExpandedCenter => {
            "live-activity-dynamic-island-expanded-center"
        }
        WidgetFamily::LiveActivityDynamicIslandExpandedBottom => {
            "live-activity-dynamic-island-expanded-bottom"
        }
    }
}

/// Preview configuration selecting widget family dimensions, Light/Dark/Tinted appearance,
/// Lock Screen privacy redaction simulation, and optional custom accent tint.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct WidgetPreviewConfig {
    pub family: WidgetFamily,
    pub appearance: WidgetPreviewAppearance,
    pub privacy_redacted: bool,
    pub accent_color: Option<Rgba>,
}

impl Default for WidgetPreviewConfig {
    fn default() -> Self {
        Self::new(WidgetFamily::SystemSmall)
    }
}

impl WidgetPreviewConfig {
    /// Creates a Light, unredacted preview configuration for `family`.
    #[inline]
    pub const fn new(family: WidgetFamily) -> Self {
        Self {
            family,
            appearance: WidgetPreviewAppearance::Light,
            privacy_redacted: false,
            accent_color: None,
        }
    }

    #[inline]
    pub const fn with_appearance(mut self, appearance: WidgetPreviewAppearance) -> Self {
        self.appearance = appearance;
        self
    }

    #[inline]
    pub const fn with_privacy_redacted(mut self, redacted: bool) -> Self {
        self.privacy_redacted = redacted;
        self
    }

    #[inline]
    pub const fn with_accent_color(mut self, accent: Rgba) -> Self {
        self.accent_color = Some(accent);
        self
    }

    /// Logical CSS-pixel dimensions for `self.family`.
    #[inline]
    pub const fn dimensions(&self) -> WidgetPreviewDimensions {
        dimensions_for_family(self.family)
    }
}

/// Studio preview stylesheet styling Light/Dark/Tinted containers, accentable highlights,
/// container-relative corner shapes, image accent modes, Lock Screen privacy redaction,
/// monospaced digits, and smooth Live Activity state transitions (derived from [`BlurMaterial`]
/// blur radii and clamped to `<= 2000ms`).
pub static WIDGET_PREVIEW_CSS: LazyLock<String> = LazyLock::new(|| {
    let tinted_blur_px = BlurMaterial::Chrome.css_blur_px();
    let privacy_blur_px = BlurMaterial::UltraThin.css_blur_px();
    let max_ms = MAX_WIDGET_ANIM_DURATION_MS;
    format!(
        "\
[data-nv-widget-preview=\"true\"]{{box-sizing:border-box;overflow:hidden;position:relative;\
border-radius:var(--nv-widget-radius,22px);font-family:system-ui,-apple-system,sans-serif;\
--nv-widget-anim-dur:min(300ms,{max_ms}ms);--nv-widget-anim-ease:cubic-bezier(0.4,0,0.2,1);}}\
[data-nv-widget-appearance=\"light\"]{{--nv-widget-surface:#ffffff;--nv-widget-fg:#0f172a;\
--nv-widget-accent:#007aff;background:var(--nv-widget-surface);color:var(--nv-widget-fg);}}\
[data-nv-widget-appearance=\"dark\"]{{--nv-widget-surface:#1c1c1e;--nv-widget-fg:#f8fafc;\
--nv-widget-accent:#0a84ff;background:var(--nv-widget-surface);color:var(--nv-widget-fg);}}\
[data-nv-widget-appearance=\"tinted\"]{{--nv-widget-surface:rgba(28,28,30,0.72);\
--nv-widget-fg:#f8fafc;--nv-widget-accent:#60a5fa;background:var(--nv-widget-surface);\
color:var(--nv-widget-fg);backdrop-filter:blur({tinted_blur_px}px);}}\
[data-nv-widget-appearance=\"tinted\"] [data-nv-widget-accentable=\"true\"]{{\
color:var(--nv-widget-accent);border-color:var(--nv-widget-accent);}}\
[data-nv-widget-appearance=\"tinted\"] [data-nv-widget-image-accent=\"desaturated\"]{{\
filter:grayscale(1);}}\
[data-nv-widget-appearance=\"tinted\"] [data-nv-widget-image-accent=\"accented\"]{{\
filter:sepia(1) hue-rotate(180deg) saturate(2);}}\
[data-nv-widget-appearance=\"tinted\"] [data-nv-widget-image-accent=\"accented-desaturated\"]{{\
filter:grayscale(1) contrast(1.1);}}\
[data-nv-widget-container-shape=\"true\"]{{border-radius:calc(var(--nv-widget-radius,22px) - 4px);}}\
[data-nv-widget-monospaced-digit=\"true\"]{{font-variant-numeric:tabular-nums;}}\
[data-nv-widget-preview=\"true\"] [data-nv-widget-key],\
[data-nv-widget-preview=\"true\"] [data-nv-widget-content-transition],\
[data-nv-widget-preview=\"true\"] [data-nv-widget-presence-transition],\
[data-nv-widget-preview=\"true\"] [data-nv-widget-anim-duration-ms],\
[data-nv-widget-preview=\"true\"] [data-nv-widget-anim-curve]{{\
transition:background var(--nv-widget-anim-dur,300ms) var(--nv-widget-anim-ease),\
color var(--nv-widget-anim-dur,300ms) var(--nv-widget-anim-ease),\
opacity var(--nv-widget-anim-dur,300ms) var(--nv-widget-anim-ease),\
transform var(--nv-widget-anim-dur,300ms) var(--nv-widget-anim-ease),\
border-color var(--nv-widget-anim-dur,300ms) var(--nv-widget-anim-ease);}}\
[data-nv-widget-anim-curve=\"linear\"]{{--nv-widget-anim-ease:linear;}}\
[data-nv-widget-anim-curve=\"ease-in\"]{{--nv-widget-anim-ease:ease-in;}}\
[data-nv-widget-anim-curve=\"ease-out\"]{{--nv-widget-anim-ease:ease-out;}}\
[data-nv-widget-anim-curve=\"ease-in-out\"]{{--nv-widget-anim-ease:ease-in-out;}}\
[data-nv-widget-anim-curve=\"spring-snappy\"]{{--nv-widget-anim-ease:cubic-bezier(0.2,0.9,0.3,1.02);}}\
[data-nv-widget-anim-curve=\"spring-gentle\"]{{--nv-widget-anim-ease:cubic-bezier(0.25,0.8,0.25,1);}}\
[data-nv-widget-anim-curve=\"spring-bouncy\"]{{--nv-widget-anim-ease:cubic-bezier(0.34,1.45,0.64,1);}}\
[data-nv-widget-preview=\"true\"] [data-nv-widget-content-transition=\"identity\"],\
[data-nv-widget-preview=\"true\"] [data-nv-widget-presence-transition=\"identity\"]{{transition:none;}}\
[data-nv-widget-privacy-redacted=\"true\"] [data-nv-widget-privacy-sensitive=\"true\"]{{\
filter:blur({privacy_blur_px}px);user-select:none;pointer-events:none;}}\
@media (prefers-reduced-motion:reduce){{[data-nv-widget-preview=\"true\"] *{{transition-duration:0ms !important;}}}}\
"
    )
});

/// Complete SSR Studio preview payload preserving component stylesheets (`base_css`, `style_css`)
/// alongside [`WIDGET_PREVIEW_CSS`] and the wrapped preview container HTML.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WidgetPreviewSsr {
    pub base_css: &'static str,
    pub style_css: String,
    pub preview_css: &'static str,
    pub html: String,
}

/// Web/SSR Studio widget preview surface owning a [`WebBackend`] pre-registered with
/// [`WidgetWebSystem`].
pub struct WidgetPreviewSurface {
    backend: WebBackend,
    config: WidgetPreviewConfig,
}

impl Default for WidgetPreviewSurface {
    fn default() -> Self {
        Self::new(WidgetPreviewConfig::default())
    }
}

impl WidgetPreviewSurface {
    /// Creates a preview surface pre-registered with [`WidgetWebSystem`] (both `nv.widget.style`
    /// and `nv.widget.action`).
    pub fn new(config: WidgetPreviewConfig) -> Self {
        Self::from_backend(WebBackend::new(), config)
    }

    /// Wraps an existing [`WebBackend`] (e.g. `WebBackend::mount_into(el)` on `wasm32`) and
    /// registers [`WidgetWebSystem`] on it without clobbering mounted DOM state.
    pub fn from_backend(mut backend: WebBackend, config: WidgetPreviewConfig) -> Self {
        WidgetWebSystem::register(&mut backend);
        Self { backend, config }
    }

    /// Registers an additional module [`WebTableSystem`] (e.g. `ToggleWebSystem`,
    /// `GaugeWebSystem`, `ProgressWebSystem`, `DateTextWebSystem`, `SvgWebSystem`).
    pub fn register_table_system<S: WebTableSystem>(&mut self, system: S) -> &mut Self {
        self.backend.register_table_system(system);
        self
    }

    #[inline]
    pub const fn config(&self) -> WidgetPreviewConfig {
        self.config
    }

    #[inline]
    pub fn set_config(&mut self, config: WidgetPreviewConfig) {
        self.config = config;
    }

    /// Formats the inline CSS `style` declaration for `self.config` (for syncing a mounted DOM
    /// preview wrapper element alongside `data-nv-widget-*` attributes).
    pub fn wrapper_inline_style(&self) -> String {
        let mut out = String::with_capacity(96);
        write_preview_inline_style(self.config, &mut out);
        out
    }

    #[inline]
    pub fn backend(&self) -> &WebBackend {
        &self.backend
    }

    #[inline]
    pub fn backend_mut(&mut self) -> &mut WebBackend {
        &mut self.backend
    }

    /// Returns the shared Studio preview stylesheet ([`WIDGET_PREVIEW_CSS`]).
    #[inline]
    pub fn preview_stylesheet() -> &'static str {
        WIDGET_PREVIEW_CSS.as_str()
    }

    /// Commits incremental `NodeStore` mutations into the underlying [`WebBackend`].
    #[inline]
    pub fn commit(
        &mut self,
        store: &NodeStore,
        changes: &ChangeSet,
    ) -> Result<BackendApplyStats, BackendError> {
        self.backend.commit(store, changes)
    }

    /// Renders `store` with complete component CSS (`base_css` + `style_css`) and wrapped preview
    /// container HTML using `self.config`.
    #[cfg(any(not(target_arch = "wasm32"), feature = "ssr"))]
    pub fn render_preview_ssr(&self, store: &NodeStore) -> WidgetPreviewSsr {
        self.render_preview_ssr_for(store, self.config)
    }

    /// Renders `store` with complete component CSS and wrapped preview container HTML for `config`.
    #[cfg(any(not(target_arch = "wasm32"), feature = "ssr"))]
    pub fn render_preview_ssr_for(
        &self,
        store: &NodeStore,
        config: WidgetPreviewConfig,
    ) -> WidgetPreviewSsr {
        let ssr = self.backend.render_ssr(store);
        let mut html = String::with_capacity(ssr.html.len() + 256);
        write_preview_open_tag(config, &mut html);
        html.push_str(&ssr.html);
        html.push_str("</div>");
        WidgetPreviewSsr {
            base_css: ssr.base_css,
            style_css: ssr.style_css,
            preview_css: WIDGET_PREVIEW_CSS.as_str(),
            html,
        }
    }

    /// Renders `store` inside a sized, appearance-tagged Studio preview frame HTML element using
    /// `self.config`.
    #[cfg(any(not(target_arch = "wasm32"), feature = "ssr"))]
    pub fn render_preview_html(&self, store: &NodeStore) -> String {
        let mut out = String::with_capacity(512);
        self.render_preview_html_for_into(store, self.config, &mut out);
        out
    }

    /// Appends the Studio preview frame HTML for `config` into `out` without extra wrapper
    /// `String` allocations.
    #[cfg(any(not(target_arch = "wasm32"), feature = "ssr"))]
    pub fn render_preview_html_for_into(
        &self,
        store: &NodeStore,
        config: WidgetPreviewConfig,
        out: &mut String,
    ) {
        write_preview_open_tag(config, out);
        let inner = self.backend.render_html(store);
        out.push_str(&inner);
        out.push_str("</div>");
    }

    /// Renders a multi-family / multi-appearance Studio preview matrix for `configs`.
    #[cfg(any(not(target_arch = "wasm32"), feature = "ssr"))]
    pub fn render_preview_matrix(
        &self,
        store: &NodeStore,
        configs: &[WidgetPreviewConfig],
    ) -> Vec<(WidgetPreviewConfig, String)> {
        configs
            .iter()
            .copied()
            .map(|cfg| {
                let mut html = String::with_capacity(512);
                self.render_preview_html_for_into(store, cfg, &mut html);
                (cfg, html)
            })
            .collect()
    }
}

fn write_preview_inline_style(config: WidgetPreviewConfig, out: &mut String) {
    let dims = config.dimensions();
    let _ = write!(
        out,
        "width:{}px;height:{}px;--nv-widget-radius:{}px;",
        dims.width_px, dims.height_px, dims.corner_radius_px
    );
    if let Some(c) = config.accent_color {
        let a = f32::from(c.a()) / 255.0;
        let _ = write!(
            out,
            "--nv-widget-accent:rgba({},{},{},{a:.3});",
            c.r(),
            c.g(),
            c.b()
        );
    }
}

#[cfg(any(not(target_arch = "wasm32"), feature = "ssr"))]
fn write_preview_open_tag(config: WidgetPreviewConfig, out: &mut String) {
    out.push_str("<div");
    write_attr("data-nv-widget-preview", "true", out);
    write_attr("data-nv-widget-family", family_attr_value(config.family), out);
    write_attr(
        "data-nv-widget-appearance",
        config.appearance.as_attr_value(),
        out,
    );
    if config.privacy_redacted {
        write_attr("data-nv-widget-privacy-redacted", "true", out);
    }
    out.push_str(" style=\"");
    write_preview_inline_style(config, out);
    out.push_str("\">");
}
