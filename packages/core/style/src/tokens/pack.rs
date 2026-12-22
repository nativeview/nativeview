//! Compile-time imported CSS theme packs ([`CssThemePack`]) and [`IntoTokenValue`] conversions.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::sync::Arc;

use nativeview_abi::ColorRgba;
use nativeview_tables::paint::BackgroundFill;
use nativeview_tables::tables::{BoxShadow, TextTransform};

use super::{BorderStyle, LineHeight, SemanticRadius, ThemeOverride, ThemeValues, TokenValue};

/// Collection of light, dark, and named variant [`ThemeOverride`] layers produced at compile time
/// by `include_css_theme!` or `css_theme!`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CssThemePack {
    /// Default light-mode overrides (`@theme` + `:root` + `@variant light`).
    pub light: ThemeOverride,
    /// Dark-mode overrides (`@theme` + `:root` + `.dark` / `@variant dark`).
    pub dark: ThemeOverride,
    /// Named theme variants from `[data-theme="<name>"]` and `@variant <name>` blocks.
    pub variants: BTreeMap<Cow<'static, str>, ThemeOverride>,
}

impl CssThemePack {
    /// Creates a new [`CssThemePack`] with explicit `light` and `dark` overrides.
    #[inline]
    pub fn new(light: ThemeOverride, dark: ThemeOverride) -> Self {
        Self {
            light,
            dark,
            variants: BTreeMap::new(),
        }
    }

    /// Registers a named variant override (e.g. `"ocean"`, `"midnight"`).
    #[inline]
    pub fn with_variant(
        mut self,
        name: impl Into<Cow<'static, str>>,
        override_values: ThemeOverride,
    ) -> Self {
        self.variants.insert(name.into(), override_values);
        self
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

    /// Looks up a named variant [`ThemeOverride`] (`"light"` and `"dark"` resolve to [`Self::light`]
    /// and [`Self::dark`] if not explicitly shadowed in [`Self::variants`]).
    #[inline]
    pub fn variant(&self, name: &str) -> Option<&ThemeOverride> {
        if let Some(ov) = self.variants.get(name) {
            return Some(ov);
        }
        match name {
            "light" => Some(&self.light),
            "dark" => Some(&self.dark),
            _ => None,
        }
    }

    /// Iterates over all custom named variant keys (excluding built-in `"light"` / `"dark"`).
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

    /// Resolves a named variant onto [`ThemeValues::dark()`] (when `is_dark == Some(true)`) or
    /// [`ThemeValues::light()`].
    #[inline]
    pub fn variant_theme(&self, name: &str) -> Option<ThemeValues> {
        let ov = self.variant(name)?;
        let base = if ov.is_dark == Some(true) {
            ThemeValues::dark()
        } else {
            ThemeValues::light()
        };
        Some(base.with_override(ov))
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
