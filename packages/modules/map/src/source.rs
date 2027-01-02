//! A style owns its tile schema and data endpoints.
use std::sync::Arc;

/// Basemap and its associated assets. A custom style declares its own sources.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum MapSource {
    /// Public service with Liberty and Dark styles.
    #[default]
    OpenFreeMap,
    /// The base URL of a self-hosted Shortbread server with the VersaTiles frontend.
    VersaTiles(Arc<str>),
    /// A MapLibre style document with app-specified attribution.
    Style {
        light: Arc<str>,
        dark: Arc<str>,
        credit: Arc<str>,
    },
}

impl MapSource {
    /// Use the standard colorful and colorful-dark styles of a self-hosted server.
    pub fn versatiles(origin: impl Into<Arc<str>>) -> Self {
        Self::VersaTiles(origin.into())
    }

    /// The style is the only authority for tile sources, glyphs and sprite URLs.
    pub fn style_url(&self, dark: bool) -> std::borrow::Cow<'_, str> {
        match self {
            Self::OpenFreeMap => if dark {
                "https://tiles.openfreemap.org/styles/dark"
            } else {
                "https://tiles.openfreemap.org/styles/liberty"
            }
            .into(),
            Self::VersaTiles(root) => format!(
                "{}/assets/styles/colorful{}/style.json",
                root.trim_end_matches('/'),
                if dark { "-dark" } else { "" }
            )
            .into(),
            Self::Style {
                light, dark: night, ..
            } => if dark { night.as_ref() } else { light.as_ref() }.into(),
        }
    }
}
