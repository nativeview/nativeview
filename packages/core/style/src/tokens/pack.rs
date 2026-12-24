//! Compile-time imported CSS theme packs ([`CssThemePack`]), `@property` descriptors
//! ([`CssPropertyDef`]), and [`IntoTokenValue`] conversions.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

pub use nativeview_abi::CssPropertySyntax;
use nativeview_abi::{ColorRgba, Polarity};
use nativeview_tables::paint::BackgroundFill;
use nativeview_tables::tables::{BoxShadow, TextTransform};

use super::{BorderStyle, LineHeight, SemanticRadius, ThemeOverride, ThemeValues, TokenId, TokenValue};

/// Typed CSS `@property --name { syntax; inherits; initial-value; }` metadata stored on
/// [`CssThemePack`].
#[derive(Debug, Clone, PartialEq)]
pub struct CssPropertyDef {
    /// Custom property name including the leading `--`.
    pub name: Cow<'static, str>,
    /// Deterministic [`TokenId`] (`TokenId::of(name)`).
    pub id: TokenId,
    /// Validated CSS syntax descriptor (`"<color>"`, `"<length>"`, `"*"`, etc.).
    pub syntax: CssPropertySyntax,
    /// Whether the property inherits down the tree (`inherits: true|false`).
    pub inherits: bool,
    /// Optional resolved typed initial [`TokenValue`].
    pub initial_value: Option<TokenValue>,
    /// Optional raw CSS `initial-value` string (for Web `@property` emission).
    pub initial_raw: Option<Cow<'static, str>>,
}

/// Named custom variant registered via `@custom-variant <name> <condition>;` in a CSS theme sheet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CustomVariantDef {
    /// Variant prefix name without trailing `:` (e.g. `"dark"`, `"active-row"`).
    pub name: Cow<'static, str>,
    /// Raw CSS selector or media condition (e.g. `"(&:where([data-active]))"`).
    pub condition: Cow<'static, str>,
}

/// Collection of light, dark, high-contrast, 1D named variant, 2D `Skin × Polarity` matrix
/// [`ThemeOverride`] layers, `@property` descriptors, and `@custom-variant` rules produced at
/// compile time by `include_css_theme!` or `css_theme!`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CssThemePack {
    /// Default light-mode overrides (`@theme` + `:root` + `.light` / `@variant light`).
    pub light: ThemeOverride,
    /// Dark-mode overrides (`@theme` + `:root` + `.dark` / `@variant dark`).
    pub dark: ThemeOverride,
    /// Optional high-contrast light overrides (`[data-polarity="high-contrast-light"]`).
    pub high_contrast_light: Option<ThemeOverride>,
    /// Optional high-contrast dark overrides (`[data-polarity="high-contrast-dark"]`).
    pub high_contrast_dark: Option<ThemeOverride>,
    /// 1D named theme variants from `[data-theme="<name>"]` and `@variant <name>` blocks.
    pub variants: BTreeMap<Cow<'static, str>, ThemeOverride>,
    /// 2D multi-axis `Skin × Polarity` cells from `[data-skin="..."]` / `[data-skin="..."].dark` /
    /// `[data-skin="..."][data-polarity="..."]` blocks.
    pub skins: BTreeMap<(Cow<'static, str>, Polarity), ThemeOverride>,
    /// Typed `@property --name { ... }` descriptors declared in the stylesheet.
    pub properties: Vec<CssPropertyDef>,
    /// Named `@custom-variant <name> <condition>;` declarations in the stylesheet.
    pub custom_variants: Vec<CustomVariantDef>,
}

impl CssThemePack {
    /// Creates a new [`CssThemePack`] with explicit `light` and `dark` overrides.
    #[inline]
    pub fn new(light: ThemeOverride, dark: ThemeOverride) -> Self {
        Self {
            light,
            dark,
            high_contrast_light: None,
            high_contrast_dark: None,
            variants: BTreeMap::new(),
            skins: BTreeMap::new(),
            properties: Vec::new(),
            custom_variants: Vec::new(),
        }
    }

    /// Sets explicit high-contrast light overrides.
    #[inline]
    pub fn with_high_contrast_light(mut self, override_values: ThemeOverride) -> Self {
        self.high_contrast_light = Some(override_values);
        self
    }

    /// Sets explicit high-contrast dark overrides.
    #[inline]
    pub fn with_high_contrast_dark(mut self, override_values: ThemeOverride) -> Self {
        self.high_contrast_dark = Some(override_values);
        self
    }

    /// Registers a 1D named variant override (e.g. `"ocean"`, `"midnight"`).
    #[inline]
    pub fn with_variant(
        mut self,
        name: impl Into<Cow<'static, str>>,
        override_values: ThemeOverride,
    ) -> Self {
        self.variants.insert(name.into(), override_values);
        self
    }

    /// Registers one 2D `(skin, polarity)` cell override (e.g. `("editorial", Polarity::Dark)`).
    #[inline]
    pub fn with_skin(
        mut self,
        skin: impl Into<Cow<'static, str>>,
        polarity: Polarity,
        override_values: ThemeOverride,
    ) -> Self {
        self.skins.insert((skin.into(), polarity), override_values);
        self
    }

    /// Registers a parsed `@property` custom-property descriptor on this pack (last-wins when a
    /// descriptor with the same `--name` already exists).
    #[inline]
    pub fn with_property(mut self, prop: CssPropertyDef) -> Self {
        if let Some(existing) = self
            .properties
            .iter_mut()
            .find(|p| p.name.as_ref() == prop.name.as_ref())
        {
            *existing = prop;
        } else {
            self.properties.push(prop);
        }
        self
    }

    /// Registers a parsed `@custom-variant <name> <condition>;` definition (last-wins by name).
    #[inline]
    pub fn with_custom_variant(
        mut self,
        name: impl Into<Cow<'static, str>>,
        condition: impl Into<Cow<'static, str>>,
    ) -> Self {
        let name = name.into();
        let condition = condition.into();
        if let Some(existing) = self
            .custom_variants
            .iter_mut()
            .find(|v| v.name.as_ref() == name.as_ref())
        {
            existing.condition = condition;
        } else {
            self.custom_variants.push(CustomVariantDef { name, condition });
        }
        self
    }

    /// Returns all registered `@custom-variant` declarations on this pack.
    #[inline]
    pub fn custom_variants(&self) -> &[CustomVariantDef] {
        &self.custom_variants
    }

    /// Looks up a registered `@custom-variant` definition by `name`.
    #[inline]
    pub fn custom_variant(&self, name: &str) -> Option<&CustomVariantDef> {
        self.custom_variants.iter().find(|v| v.name.as_ref() == name)
    }

    /// Borrows the light-mode [`ThemeOverride`].
    #[inline]
    pub fn light(&self) -> &ThemeOverride {
        &self.light
    }

    /// Borrows the dark-mode [`ThemeOverride`].
    #[inline]
    pub fn dark(&self) -> &ThemeOverride {
        &self.dark
    }

    /// Borrows the base [`ThemeOverride`] for `polarity` (falling back from high-contrast to
    /// standard light/dark when no dedicated high-contrast block was defined).
    #[inline]
    pub fn override_for_polarity(&self, polarity: Polarity) -> &ThemeOverride {
        match polarity {
            Polarity::Light => &self.light,
            Polarity::Dark => &self.dark,
            Polarity::HighContrastLight => self.high_contrast_light.as_ref().unwrap_or(&self.light),
            Polarity::HighContrastDark => self.high_contrast_dark.as_ref().unwrap_or(&self.dark),
        }
    }

    /// Looks up a 2D `(skin, polarity)` [`ThemeOverride`].
    ///
    /// - When `skin` is `None`, returns [`Self::override_for_polarity`].
    /// - When `skin` is `Some(name)`, returns the exact `(name, polarity)` cell, falling back for
    ///   high-contrast polarities to `(name, Light)` / `(name, Dark)` if present.
    pub fn override_for(&self, skin: Option<&str>, polarity: Polarity) -> Option<&ThemeOverride> {
        let Some(skin_name) = skin else {
            return Some(self.override_for_polarity(polarity));
        };
        if let Some(ov) = self.skin_cell(skin_name, polarity) {
            return Some(ov);
        }
        if polarity.is_high_contrast() {
            let fallback_pol = if polarity.is_dark() {
                Polarity::Dark
            } else {
                Polarity::Light
            };
            if let Some(ov) = self.skin_cell(skin_name, fallback_pol) {
                return Some(ov);
            }
        }
        None
    }

    #[inline]
    fn skin_cell(&self, skin_name: &str, polarity: Polarity) -> Option<&ThemeOverride> {
        self.skins
            .iter()
            .find_map(|((s, p), ov)| (s.as_ref() == skin_name && *p == polarity).then_some(ov))
    }

    /// Resolves a 2D `(skin, polarity)` theme onto [`ThemeValues::for_polarity`].
    pub fn theme_for(&self, skin: Option<&str>, polarity: Polarity) -> Option<ThemeValues> {
        let ov = self.override_for(skin, polarity)?;
        Some(ThemeValues::for_polarity(polarity).with_override(ov))
    }

    /// Returns all unique skin names declared in this pack in sorted order.
    pub fn skin_names(&self) -> Vec<&str> {
        let mut set = BTreeSet::new();
        for (skin, _) in self.skins.keys() {
            set.insert(skin.as_ref());
        }
        set.into_iter().collect()
    }

    /// Returns all registered `@property` descriptors declared in this pack.
    #[inline]
    pub fn properties(&self) -> &[CssPropertyDef] {
        &self.properties
    }

    /// Looks up a registered `@property` descriptor by its `--name`.
    #[inline]
    pub fn property(&self, name: &str) -> Option<&CssPropertyDef> {
        self.properties.iter().find(|p| p.name.as_ref() == name)
    }

    /// Registers all typed `@property` descriptors declared in this pack into `NodeStore`'s
    /// `TokenTable` so Web backends emit them into `PaletteSheet` and SSR stylesheets.
    /// Returns `true` when at least one descriptor was newly added or updated.
    pub fn register_properties(&self, tx: &mut nativeview_store::TxCore<'_>) -> bool {
        let mut changed = false;
        for prop in &self.properties {
            changed |= tx.register_css_property(
                prop.name.as_ref(),
                prop.syntax,
                prop.inherits,
                prop.initial_raw.as_deref(),
            );
        }
        changed
    }

    /// Looks up a 1D named variant [`ThemeOverride`] (`"light"` and `"dark"` resolve to
    /// [`Self::light`] and [`Self::dark`] if not explicitly shadowed in [`Self::variants`]).
    #[inline]
    pub fn variant(&self, name: &str) -> Option<&ThemeOverride> {
        if let Some(ov) = self.variants.get(name) {
            return Some(ov);
        }
        match name {
            "light" => Some(&self.light),
            "dark" => Some(&self.dark),
            "high-contrast-light" | "hc-light" => {
                Some(self.override_for_polarity(Polarity::HighContrastLight))
            }
            "high-contrast-dark" | "hc-dark" => {
                Some(self.override_for_polarity(Polarity::HighContrastDark))
            }
            _ => None,
        }
    }

    /// Iterates over all custom 1D named variant keys (excluding built-in polarity names).
    #[inline]
    pub fn variant_names(&self) -> impl Iterator<Item = &str> {
        self.variants.keys().map(Cow::as_ref)
    }

    /// Applies [`Self::light`] onto [`ThemeValues::light()`].
    #[inline]
    pub fn light_theme(&self) -> ThemeValues {
        ThemeValues::light().with_override(&self.light)
    }

    /// Applies [`Self::dark`] onto [`ThemeValues::dark()`].
    #[inline]
    pub fn dark_theme(&self) -> ThemeValues {
        ThemeValues::dark().with_override(&self.dark)
    }

    /// Resolves a 1D named variant onto [`ThemeValues::dark()`] (when `is_dark == Some(true)`) or
    /// [`ThemeValues::light()`].
    #[inline]
    pub fn variant_theme(&self, name: &str) -> Option<ThemeValues> {
        let ov = self.variant(name)?;
        let polarity = match (ov.is_dark == Some(true), ov.high_contrast == Some(true)) {
            (false, false) => Polarity::Light,
            (true, false) => Polarity::Dark,
            (false, true) => Polarity::HighContrastLight,
            (true, true) => Polarity::HighContrastDark,
        };
        Some(ThemeValues::for_polarity(polarity).with_override(ov))
    }
}

/// Conversion into a heterogeneous [`TokenValue`] used by `create_theme!` custom token entries.
pub trait IntoTokenValue {
    /// Converts `self` into a [`TokenValue`].
    fn into_token_value(self) -> TokenValue;
}

impl IntoTokenValue for TokenValue {
    #[inline]
    fn into_token_value(self) -> TokenValue {
        self
    }
}

impl IntoTokenValue for ColorRgba {
    #[inline]
    fn into_token_value(self) -> TokenValue {
        TokenValue::Color(self)
    }
}

impl IntoTokenValue for f32 {
    #[inline]
    fn into_token_value(self) -> TokenValue {
        TokenValue::Length(self)
    }
}

impl IntoTokenValue for f64 {
    #[inline]
    fn into_token_value(self) -> TokenValue {
        TokenValue::Length(self as f32)
    }
}

impl IntoTokenValue for &'static str {
    #[inline]
    fn into_token_value(self) -> TokenValue {
        TokenValue::FontFamily(Cow::Borrowed(self))
    }
}

impl IntoTokenValue for String {
    #[inline]
    fn into_token_value(self) -> TokenValue {
        TokenValue::FontFamily(Cow::Owned(self))
    }
}

impl IntoTokenValue for Cow<'static, str> {
    #[inline]
    fn into_token_value(self) -> TokenValue {
        TokenValue::FontFamily(self)
    }
}

impl IntoTokenValue for Arc<[BoxShadow]> {
    #[inline]
    fn into_token_value(self) -> TokenValue {
        TokenValue::Shadow(self)
    }
}

impl IntoTokenValue for BackgroundFill {
    #[inline]
    fn into_token_value(self) -> TokenValue {
        TokenValue::BackgroundFill(Arc::new(self))
    }
}

impl IntoTokenValue for Arc<BackgroundFill> {
    #[inline]
    fn into_token_value(self) -> TokenValue {
        TokenValue::BackgroundFill(self)
    }
}

impl IntoTokenValue for BorderStyle {
    #[inline]
    fn into_token_value(self) -> TokenValue {
        TokenValue::BorderStyle(self)
    }
}

impl IntoTokenValue for TextTransform {
    #[inline]
    fn into_token_value(self) -> TokenValue {
        TokenValue::TextTransform(self)
    }
}

impl IntoTokenValue for u16 {
    #[inline]
    fn into_token_value(self) -> TokenValue {
        TokenValue::FontWeight(self.clamp(1, 1000))
    }
}

impl IntoTokenValue for LineHeight {
    #[inline]
    fn into_token_value(self) -> TokenValue {
        TokenValue::LineHeight(self)
    }
}

impl IntoTokenValue for [f32; SemanticRadius::COUNT] {
    #[inline]
    fn into_token_value(self) -> TokenValue {
        TokenValue::RadiusScale(self)
    }
}
