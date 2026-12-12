//! Built-in Theme & Environment DevTools plugin (`nv.theme_env`, `devtools` feature).
//!
//! Exposes a live NativeView UI panel plus headless `snapshot` / `invoke` actions for inspecting
//! and overriding [`ReactiveTraitStore`] traits (color scheme, high contrast, reduced motion,
//! text scale, UI density, locale/RTL, safe-area insets) and `@theme` [`ThemeValues`] tokens
//! (`base_radius` and [`SemanticColor`] roles).

mod panel;

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::ColorRgba;
use nativeview_engine::devtools::{DevToolsPluginMeta, PluginValue};
use nativeview_interop::traits::{
    ColorScheme, HighContrast, Locale, ReactiveTraitStore, ReducedMotion, SafeAreaInsets,
    TextScale, TraitEnvironment, UiDensity,
};
use nativeview_style::{SemanticColor, ThemeOverride, ThemeValues};

use super::{
    plugin_action, plugin_arg, plugin_arg_bool, plugin_arg_f32, plugin_arg_str, plugin_param,
    ViewDevToolsPlugin,
};

/// Key [`SemanticColor`] roles displayed in the Design Tokens (`@theme`) swatch table and snapshot.
pub const INSPECTED_SEMANTIC_COLORS: [SemanticColor; 13] = [
    SemanticColor::Background,
    SemanticColor::Foreground,
    SemanticColor::Surface,
    SemanticColor::Card,
    SemanticColor::Primary,
    SemanticColor::Secondary,
    SemanticColor::Accent,
    SemanticColor::Destructive,
    SemanticColor::Success,
    SemanticColor::Warning,
    SemanticColor::Info,
    SemanticColor::Border,
    SemanticColor::Ring,
];

pub(super) const SAFE_AREA_PRESETS: [(&str, &str, &str, SafeAreaInsets); 4] = [
    ("theme-safe-none", "none", "None", SafeAreaInsets::ZERO),
    (
        "theme-safe-notch",
        "notch",
        "Notch (47/34)",
        SafeAreaInsets::new(47.0, 0.0, 34.0, 0.0),
    ),
    (
        "theme-safe-island",
        "dynamic_island",
        "Dynamic Island (59/34)",
        SafeAreaInsets::new(59.0, 0.0, 34.0, 0.0),
    ),
    (
        "theme-safe-landscape",
        "landscape",
        "Landscape (0/21/44/44)",
        SafeAreaInsets::new(0.0, 44.0, 21.0, 44.0),
    ),
];

type ThemeChangeCallback = Box<dyn Fn(ThemeValues)>;
type EnvChangeCallback = Box<dyn Fn(&TraitEnvironment)>;

/// Shared controller backing [`theme_env_devtools_plugin`].
///
/// Mutates the application's [`ReactiveTraitStore`], maintains active [`ThemeOverride`]s over
/// resolved [`ThemeValues`], and notifies optional `on_theme_change` / `on_env_change` observers.
pub struct ThemeEnvDevToolsHandle {
    traits: ReactiveTraitStore,
    custom_base_theme: Option<ThemeValues>,
    theme: ThemeValues,
    theme_override: ThemeOverride,
    on_theme_change: Option<ThemeChangeCallback>,
    on_env_change: Option<EnvChangeCallback>,
    revision: u64,
}

impl ThemeEnvDevToolsHandle {
    /// Creates a handle bound to `traits`, resolving ambient light/dark/high-contrast presets.
    pub fn new(traits: ReactiveTraitStore) -> Self {
        let theme = preset_for_traits(&traits);
        Self {
            traits,
            custom_base_theme: None,
            theme,
            theme_override: ThemeOverride::new(),
            on_theme_change: None,
            on_env_change: None,
            revision: 0,
        }
    }

    /// Creates a handle bound to `traits` with an explicit initial base [`ThemeValues`].
    pub fn with_theme(traits: ReactiveTraitStore, base_theme: ThemeValues) -> Self {
        let _ = traits.set::<ColorScheme>(if base_theme.is_dark {
            ColorScheme::Dark
        } else {
            ColorScheme::Light
        });
        let _ = traits.set::<HighContrast>(base_theme.high_contrast);
        let theme = base_theme.clone();
        Self {
            traits,
            custom_base_theme: Some(base_theme),
            theme,
            theme_override: ThemeOverride::new(),
            on_theme_change: None,
            on_env_change: None,
            revision: 0,
        }
    }

    /// Registers a callback invoked whenever resolved [`ThemeValues`] change.
    pub fn on_theme_change(mut self, callback: impl Fn(ThemeValues) + 'static) -> Self {
        self.on_theme_change = Some(Box::new(callback));
        self
    }

    /// Registers a callback invoked whenever any [`TraitEnvironment`] trait changes.
    pub fn on_env_change(mut self, callback: impl Fn(&TraitEnvironment) + 'static) -> Self {
        self.on_env_change = Some(Box::new(callback));
        self
    }

    /// Returns a reference to the backing [`ReactiveTraitStore`].
    #[inline]
    pub fn traits(&self) -> &ReactiveTraitStore {
        &self.traits
    }

    /// Returns a non-tracking snapshot of the current [`TraitEnvironment`].
    #[inline]
    pub fn environment(&self) -> TraitEnvironment {
        self.traits.peek_environment()
    }

    /// Returns the currently resolved [`ThemeValues`].
    #[inline]
    pub fn theme(&self) -> &ThemeValues {
        &self.theme
    }

    /// Returns the active partial [`ThemeOverride`].
    #[inline]
    pub fn theme_override(&self) -> &ThemeOverride {
        &self.theme_override
    }

    /// Returns the monotonic mutation revision counter.
    #[inline]
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Updates [`ColorScheme`] on the trait store, recomputes resolved theme tokens, and notifies callbacks.
    pub fn set_color_scheme(&mut self, scheme: ColorScheme) {
        let _ = self.traits.set::<ColorScheme>(scheme);
        self.recompute_theme();
        self.notify_env_change();
    }

    /// Updates [`HighContrast`] on the trait store, recomputes resolved theme tokens, and notifies callbacks.
    pub fn set_high_contrast(&mut self, enabled: bool) {
        let _ = self.traits.set::<HighContrast>(enabled);
        self.recompute_theme();
        self.notify_env_change();
    }

    /// Updates [`ReducedMotion`] on the trait store and notifies environment callbacks.
    pub fn set_reduced_motion(&mut self, enabled: bool) {
        let _ = self.traits.set::<ReducedMotion>(enabled);
        self.bump_and_notify_env();
    }

    /// Updates [`TextScale`] (sanitized into `[0.5, 3.5]`) on the trait store and notifies callbacks.
    pub fn set_text_scale(&mut self, scale: f32) {
        let _ = self.traits.set::<TextScale>(TextScale::sanitize(scale));
        self.bump_and_notify_env();
    }

    /// Updates [`UiDensity`] on the trait store and notifies environment callbacks.
    pub fn set_density(&mut self, density: UiDensity) {
        let _ = self.traits.set::<UiDensity>(density);
        self.bump_and_notify_env();
    }

    /// Updates [`Locale`] on the trait store and notifies environment callbacks.
    pub fn set_locale(&mut self, locale: impl Into<Locale>) {
        let _ = self.traits.set::<Locale>(locale.into());
        self.bump_and_notify_env();
    }

    /// Updates simulated [`SafeAreaInsets`] on the trait store and notifies environment callbacks.
    pub fn set_safe_area(&mut self, insets: SafeAreaInsets) {
        let _ = self.traits.set::<SafeAreaInsets>(insets.sanitized());
        self.bump_and_notify_env();
    }

    /// Overrides `@theme` `base_radius` (in logical pixels) and notifies theme callbacks.
    pub fn set_base_radius(&mut self, radius_px: f32) {
        if radius_px.is_finite() && radius_px >= 0.0 {
            self.theme_override.base_radius = Some(radius_px);
            self.recompute_theme();
        }
    }

    /// Overrides a single [`SemanticColor`] token role and notifies theme callbacks.
    pub fn set_token_color(&mut self, role: SemanticColor, color: ColorRgba) {
        self.theme_override.colors[role.index()] = Some(color);
        self.recompute_theme();
    }

    /// Clears all active `@theme` [`ThemeOverride`] entries and restores the active base preset.
    pub fn reset_overrides(&mut self) {
        self.theme_override = ThemeOverride::new();
        self.recompute_theme();
    }

    fn has_theme_overrides(&self) -> bool {
        self.theme_override != ThemeOverride::new()
    }

    fn recompute_theme(&mut self) {
        let scheme = self.traits.peek::<ColorScheme>();
        let hc = self.traits.peek::<HighContrast>();
        let is_dark = matches!(scheme, ColorScheme::Dark);
        let base = match &self.custom_base_theme {
            Some(custom) if custom.is_dark == is_dark && custom.high_contrast == hc => {
                custom.clone()
            }
            _ => preset_for_polarity(is_dark, hc),
        };
        self.theme = if self.has_theme_overrides() {
            base.with_override(&self.theme_override)
        } else {
            base
        };
        self.revision = self.revision.wrapping_add(1);
        if let Some(ref cb) = self.on_theme_change {
            cb(self.theme.clone());
        }
    }

    fn bump_and_notify_env(&mut self) {
        self.revision = self.revision.wrapping_add(1);
        self.notify_env_change();
    }

    fn notify_env_change(&self) {
        if let Some(ref cb) = self.on_env_change {
            let env = self.traits.peek_environment();
            cb(&env);
        }
    }

    /// Builds a structured headless [`PluginValue::Map`] snapshot of all traits and theme tokens.
    pub fn snapshot(&self) -> PluginValue {
        let env = self.traits.peek_environment();
        let b = env.builtins();
        let locale_str = b.locale.as_str().to_owned();
        let is_rtl = b.locale.is_rtl();
        let color_entries: Vec<(String, PluginValue)> = INSPECTED_SEMANTIC_COLORS
            .iter()
            .map(|&role| {
                (
                    role.as_str().to_owned(),
                    PluginValue::str(format_hex(self.theme.color(role))),
                )
            })
            .collect();

        PluginValue::map([
            ("color_scheme", PluginValue::str(color_scheme_str(b.color_scheme))),
            ("high_contrast", PluginValue::Bool(b.high_contrast)),
            ("reduced_motion", PluginValue::Bool(b.reduced_motion)),
            ("text_scale", PluginValue::Float(f64::from(b.text_scale))),
            ("density", PluginValue::str(density_str(b.ui_density))),
            ("locale", PluginValue::Str(locale_str)),
            ("direction", PluginValue::str(if is_rtl { "rtl" } else { "ltr" })),
            ("is_rtl", PluginValue::Bool(is_rtl)),
            (
                "safe_area",
                PluginValue::map([
                    ("top", PluginValue::Float(f64::from(b.safe_area.top))),
                    ("right", PluginValue::Float(f64::from(b.safe_area.right))),
                    ("bottom", PluginValue::Float(f64::from(b.safe_area.bottom))),
                    ("left", PluginValue::Float(f64::from(b.safe_area.left))),
                ]),
            ),
            (
                "theme",
                PluginValue::map([
                    ("is_dark", PluginValue::Bool(self.theme.is_dark)),
                    ("high_contrast", PluginValue::Bool(self.theme.high_contrast)),
                    ("base_radius", PluginValue::Float(f64::from(self.theme.base_radius))),
                    ("spacing_unit", PluginValue::Float(f64::from(self.theme.spacing_unit))),
                    ("epoch", PluginValue::Int(self.theme.epoch as i64)),
                    ("has_overrides", PluginValue::Bool(self.has_theme_overrides())),
                    ("colors", PluginValue::Map(color_entries)),
                ]),
            ),
            (
                "host",
                PluginValue::map([
                    ("platform_os", PluginValue::str(format!("{:?}", b.platform_os))),
                    ("host_toolkit", PluginValue::str(format!("{:?}", b.host_toolkit))),
                    ("size_class", PluginValue::str(format!("{:?}", b.size_class))),
                    ("orientation", PluginValue::str(format!("{:?}", b.orientation))),
                    ("scale_factor", PluginValue::Float(f64::from(b.scale_factor))),
                    ("pointer_kind", PluginValue::str(format!("{:?}", b.pointer_kind))),
                    ("can_hover", PluginValue::Bool(b.can_hover)),
                    ("has_hardware_keyboard", PluginValue::Bool(b.has_hardware_keyboard)),
                ]),
            ),
        ])
    }

    /// Executes a headless DevTools plugin action against this handle.
    pub fn invoke(
        &mut self,
        action: &str,
        args: &[(String, PluginValue)],
    ) -> Result<PluginValue, String> {
        match action {
            "set_color_scheme" => {
                let raw = plugin_arg_str(args, "scheme")?.trim();
                let scheme = if raw.eq_ignore_ascii_case("light") {
                    ColorScheme::Light
                } else if raw.eq_ignore_ascii_case("dark") {
                    ColorScheme::Dark
                } else {
                    return Err(format!("invalid color scheme `{raw}` (expected light|dark)"));
                };
                self.set_color_scheme(scheme);
                Ok(PluginValue::map([(
                    "color_scheme",
                    PluginValue::str(color_scheme_str(scheme)),
                )]))
            }
            "set_high_contrast" => {
                let enabled = plugin_arg_bool(args, "enabled")?;
                self.set_high_contrast(enabled);
                Ok(PluginValue::map([("high_contrast", PluginValue::Bool(enabled))]))
            }
            "set_reduced_motion" => {
                let enabled = plugin_arg_bool(args, "enabled")?;
                self.set_reduced_motion(enabled);
                Ok(PluginValue::map([("reduced_motion", PluginValue::Bool(enabled))]))
            }
            "set_text_scale" => {
                let scale = plugin_arg_f32(args, "scale")?;
                if !scale.is_finite() || scale <= 0.0 {
                    return Err(format!("invalid text scale `{scale}` (expected finite > 0)"));
                }
                self.set_text_scale(scale);
                let actual = self.traits.peek::<TextScale>();
                Ok(PluginValue::map([("text_scale", PluginValue::Float(f64::from(actual)))]))
            }
            "set_density" => {
                let raw = plugin_arg_str(args, "density")?.trim();
                let density = if raw.eq_ignore_ascii_case("compact") {
                    UiDensity::Compact
                } else if raw.eq_ignore_ascii_case("comfortable") {
                    UiDensity::Comfortable
                } else if raw.eq_ignore_ascii_case("spacious") {
                    UiDensity::Spacious
                } else {
                    return Err(format!(
                        "invalid density `{raw}` (expected compact|comfortable|spacious)"
                    ));
                };
                self.set_density(density);
                Ok(PluginValue::map([("density", PluginValue::str(density_str(density)))]))
            }
            "set_locale" => {
                let tag = plugin_arg_str(args, "tag")?;
                if tag.trim().is_empty() {
                    return Err("locale `tag` cannot be empty".to_owned());
                }
                self.set_locale(Locale::new(tag));
                let active = self.traits.peek::<Locale>();
                Ok(PluginValue::map([
                    ("locale", PluginValue::str(active.as_str())),
                    ("direction", PluginValue::str(if active.is_rtl() { "rtl" } else { "ltr" })),
                    ("is_rtl", PluginValue::Bool(active.is_rtl())),
                ]))
            }
            "set_safe_area" => {
                let insets =
                    if let Some(preset) = plugin_arg(args, "preset").and_then(PluginValue::as_str) {
                        let key = preset.trim();
                        SAFE_AREA_PRESETS
                            .iter()
                            .find(|(_, slug, _, _)| slug.eq_ignore_ascii_case(key))
                            .map(|(_, _, _, ins)| *ins)
                            .ok_or_else(|| {
                                format!(
                                    "unknown safe_area preset `{preset}` (expected none|notch|dynamic_island|landscape)"
                                )
                            })?
                    } else {
                        let top = opt_nonneg_f32(args, "top")?.unwrap_or(0.0);
                        let right = opt_nonneg_f32(args, "right")?.unwrap_or(0.0);
                        let bottom = opt_nonneg_f32(args, "bottom")?.unwrap_or(0.0);
                        let left = opt_nonneg_f32(args, "left")?.unwrap_or(0.0);
                        SafeAreaInsets::new(top, right, bottom, left)
                    };
                self.set_safe_area(insets);
                let cur = self.traits.peek::<SafeAreaInsets>();
                Ok(PluginValue::map([
                    ("top", PluginValue::Float(f64::from(cur.top))),
                    ("right", PluginValue::Float(f64::from(cur.right))),
                    ("bottom", PluginValue::Float(f64::from(cur.bottom))),
                    ("left", PluginValue::Float(f64::from(cur.left))),
                ]))
            }
            "set_base_radius" => {
                let radius = plugin_arg_f32(args, "radius")?;
                if !radius.is_finite() || radius < 0.0 {
                    return Err(format!("invalid base_radius `{radius}` (expected finite >= 0)"));
                }
                self.set_base_radius(radius);
                Ok(PluginValue::map([(
                    "base_radius",
                    PluginValue::Float(f64::from(self.theme.base_radius)),
                )]))
            }
            "set_token_color" => {
                let role_raw = plugin_arg_str(args, "role")?;
                let color_raw = plugin_arg_str(args, "color")?;
                let role = SemanticColor::from_name(role_raw.trim())
                    .ok_or_else(|| format!("unknown semantic color role `{role_raw}`"))?;
                let color = parse_hex_color(color_raw)?;
                self.set_token_color(role, color);
                Ok(PluginValue::map([
                    ("role", PluginValue::str(role.as_str())),
                    ("color", PluginValue::str(format_hex(color))),
                ]))
            }
            "reset_overrides" => {
                self.reset_overrides();
                Ok(PluginValue::map([
                    ("base_radius", PluginValue::Float(f64::from(self.theme.base_radius))),
                    ("has_overrides", PluginValue::Bool(self.has_theme_overrides())),
                ]))
            }
            other => Err(format!("unknown nv.theme_env action `{other}`")),
        }
    }
}

/// Constructs the built-in `"nv.theme_env"` (`"Theme & Env"`) [`ViewDevToolsPlugin`].
pub fn theme_env_devtools_plugin(handle: Rc<RefCell<ThemeEnvDevToolsHandle>>) -> ViewDevToolsPlugin {
    let ui_handle = Rc::clone(&handle);
    let snap_handle = Rc::clone(&handle);
    let act_handle = Rc::clone(&handle);

    ViewDevToolsPlugin::new(theme_env_plugin_meta(), move |ctx| {
        panel::build_theme_env_ui(Rc::clone(&ui_handle), ctx)
    })
    .with_snapshot(move |_ctx| snap_handle.borrow().snapshot())
    .with_action_handler(move |action, args, _ctx| act_handle.borrow_mut().invoke(action, args))
}

fn theme_env_plugin_meta() -> DevToolsPluginMeta {
    DevToolsPluginMeta {
        id: "nv.theme_env".into(),
        title: "Theme & Env".into(),
        category: "environment".into(),
        has_ui: true,
        has_node_inspector: false,
        actions: vec![
            plugin_action(
                "set_color_scheme",
                "Switches active ColorScheme between light and dark.",
                vec![plugin_param("scheme", "string", true, "light or dark")],
            ),
            plugin_action(
                "set_high_contrast",
                "Toggles high-contrast accessibility mode.",
                vec![plugin_param("enabled", "bool", true, "true for high contrast")],
            ),
            plugin_action(
                "set_reduced_motion",
                "Toggles reduced-motion accessibility preference.",
                vec![plugin_param("enabled", "bool", true, "true to reduce motion")],
            ),
            plugin_action(
                "set_text_scale",
                "Sets dynamic typography scale multiplier in [0.5, 3.5].",
                vec![plugin_param("scale", "float", true, "Scale multiplier (e.g. 1.25)")],
            ),
            plugin_action(
                "set_density",
                "Sets UI control spacing density.",
                vec![plugin_param(
                    "density",
                    "string",
                    true,
                    "compact, comfortable, or spacious",
                )],
            ),
            plugin_action(
                "set_locale",
                "Sets active BCP-47 locale tag and updates LTR/RTL direction.",
                vec![plugin_param("tag", "string", true, "BCP-47 tag (e.g. en-US, ar-EG)")],
            ),
            plugin_action(
                "set_safe_area",
                "Simulates device safe-area insets via preset or explicit edge values.",
                vec![
                    plugin_param("preset", "string", false, "none, notch, dynamic_island, or landscape"),
                    plugin_param("top", "float", false, "Top inset in logical px"),
                    plugin_param("right", "float", false, "Right inset in logical px"),
                    plugin_param("bottom", "float", false, "Bottom inset in logical px"),
                    plugin_param("left", "float", false, "Left inset in logical px"),
                ],
            ),
            plugin_action(
                "set_base_radius",
                "Overrides @theme base_radius and re-derives semantic corner radii.",
                vec![plugin_param("radius", "float", true, "Base radius in logical px (>= 0)")],
            ),
            plugin_action(
                "set_token_color",
                "Overrides one @theme SemanticColor role with a hex color.",
                vec![
                    plugin_param("role", "string", true, "SemanticColor name (e.g. primary, background)"),
                    plugin_param("color", "string", true, "Hex color (#RGB, #RRGGBB, or #RRGGBBAA)"),
                ],
            ),
            plugin_action(
                "reset_overrides",
                "Clears all active @theme design-token overrides.",
                vec![],
            ),
        ],
    }
}

fn preset_for_traits(traits: &ReactiveTraitStore) -> ThemeValues {
    preset_for_polarity(
        matches!(traits.peek::<ColorScheme>(), ColorScheme::Dark),
        traits.peek::<HighContrast>(),
    )
}

fn preset_for_polarity(is_dark: bool, high_contrast: bool) -> ThemeValues {
    match (is_dark, high_contrast) {
        (true, true) => ThemeValues::high_contrast_dark(),
        (true, false) => ThemeValues::dark(),
        (false, true) => ThemeValues::high_contrast_light(),
        (false, false) => ThemeValues::light(),
    }
}

fn color_scheme_str(scheme: ColorScheme) -> &'static str {
    match scheme {
        ColorScheme::Light => "light",
        ColorScheme::Dark => "dark",
    }
}

fn density_str(density: UiDensity) -> &'static str {
    match density {
        UiDensity::Compact => "compact",
        UiDensity::Comfortable => "comfortable",
        UiDensity::Spacious => "spacious",
    }
}

pub(super) fn format_hex(c: ColorRgba) -> String {
    if c.a == 255 {
        format!("#{:02X}{:02X}{:02X}", c.r, c.g, c.b)
    } else {
        format!("#{:02X}{:02X}{:02X}{:02X}", c.r, c.g, c.b, c.a)
    }
}

fn parse_hex_color(raw: &str) -> Result<ColorRgba, String> {
    let hex = raw.trim().strip_prefix('#').unwrap_or(raw.trim());
    if !hex.is_ascii() {
        return Err(format!("invalid hex color `{raw}`"));
    }
    let parse_byte =
        |s: &str| u8::from_str_radix(s, 16).map_err(|_| format!("invalid hex color `{raw}`"));
    match hex.len() {
        3 => Ok(ColorRgba::rgb(
            parse_byte(&hex[0..1])? * 17,
            parse_byte(&hex[1..2])? * 17,
            parse_byte(&hex[2..3])? * 17,
        )),
        4 => Ok(ColorRgba::rgba(
            parse_byte(&hex[0..1])? * 17,
            parse_byte(&hex[1..2])? * 17,
            parse_byte(&hex[2..3])? * 17,
            parse_byte(&hex[3..4])? * 17,
        )),
        6 => Ok(ColorRgba::rgb(
            parse_byte(&hex[0..2])?,
            parse_byte(&hex[2..4])?,
            parse_byte(&hex[4..6])?,
        )),
        8 => Ok(ColorRgba::rgba(
            parse_byte(&hex[0..2])?,
            parse_byte(&hex[2..4])?,
            parse_byte(&hex[4..6])?,
            parse_byte(&hex[6..8])?,
        )),
        _ => Err(format!(
            "invalid hex color `{raw}` (expected #RGB, #RGBA, #RRGGBB, or #RRGGBBAA)"
        )),
    }
}

fn opt_nonneg_f32(args: &[(String, PluginValue)], name: &str) -> Result<Option<f32>, String> {
    let Some(val) = plugin_arg(args, name) else {
        return Ok(None);
    };
    let n = val
        .as_f64()
        .map(|v| v as f32)
        .ok_or_else(|| format!("argument `{name}` must be a number"))?;
    if !n.is_finite() || n < 0.0 {
        return Err(format!("argument `{name}` must be finite and >= 0"));
    }
    Ok(Some(n))
}
