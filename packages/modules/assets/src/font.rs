//! [`BundleFontSource`]: resolves font families and `asset://` font URIs against the
//! application's bundled resource directory via [`BundleAssetSource`].

use std::sync::Arc;

use nativeview_resources::{
    AssetError, AssetSource, FontFaceData, FontQuery, FontSource, FontSourceChain,
};

use crate::{strip_asset_scheme, BundleAssetSource};

/// [`FontSource::name`] of [`BundleFontSource`].
pub const BUNDLE_FONT_SOURCE_NAME: &str = "bundle-font";

/// Default subdirectory under the bundle root searched for family-based font queries
/// (`asset://fonts/<slug>.{ttf,otf,ttc}`).
pub const DEFAULT_BUNDLE_FONTS_DIR: &str = "fonts";

const FONT_EXTS: &[&str] = &["ttf", "otf", "ttc"];

/// Resolves bundled font assets (`asset://fonts/<family>.{ttf,otf,ttc}` and direct `asset://`
/// font URIs) using [`BundleAssetSource`]'s traversal-safe file containment.
#[derive(Debug, Clone)]
pub struct BundleFontSource {
    assets: BundleAssetSource,
    fonts_dir: String,
}

impl BundleFontSource {
    /// Discovers the platform bundle root and searches `<root>/fonts/`.
    pub fn discover() -> Self {
        Self::new(BundleAssetSource::discover())
    }

    /// Wraps an explicit [`BundleAssetSource`] searching `<root>/fonts/`.
    pub fn new(assets: BundleAssetSource) -> Self {
        Self {
            assets,
            fonts_dir: DEFAULT_BUNDLE_FONTS_DIR.to_owned(),
        }
    }

    /// Overrides the subdirectory searched for family queries (e.g. `"typography"`).
    #[must_use]
    pub fn with_fonts_dir(mut self, dir: impl Into<String>) -> Self {
        self.fonts_dir = dir.into();
        self
    }

    #[inline]
    pub fn assets(&self) -> &BundleAssetSource {
        &self.assets
    }

    fn try_load_candidate(
        &self,
        stem: &str,
        query: &FontQuery<'_>,
    ) -> Option<Result<FontFaceData, AssetError>> {
        let dir = self.fonts_dir.trim_matches('/');
        for ext in FONT_EXTS {
            let uri = if dir.is_empty() {
                format!("asset://{stem}.{ext}")
            } else {
                format!("asset://{dir}/{stem}.{ext}")
            };
            match self.assets.load(&uri) {
                Some(Ok(payload)) => {
                    return Some(Ok(FontFaceData {
                        family: Arc::from(query.family.trim()),
                        weight: query.weight,
                        italic: query.italic,
                        bytes: payload.bytes,
                        face_index: 0,
                    }));
                }
                Some(Err(AssetError::NotFound | AssetError::Unsupported)) | None => {}
                Some(Err(err)) => return Some(Err(err)),
            }
        }
        None
    }
}

/// Registers [`BundleFontSource::discover`] in [`FontSourceChain::global`] and returns it.
pub fn register_bundle_fonts() -> Arc<BundleFontSource> {
    let source = Arc::new(BundleFontSource::discover());
    FontSourceChain::global().register(Arc::clone(&source) as Arc<dyn FontSource>);
    source
}

/// Sanitizes a font family name into a lowercase ASCII filename slug (`"JetBrains Mono"` →
/// `"jetbrains-mono"`). Rejects empty names or unsafe path characters.
fn family_to_slug(family: &str) -> Option<String> {
    let trimmed = family.trim();
    if trimmed.is_empty() {
        return None;
    }
    let mut slug = String::with_capacity(trimmed.len());
    let mut last_dash = false;
    for ch in trimmed.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            last_dash = false;
        } else if matches!(ch, ' ' | '-' | '_') {
            if !slug.is_empty() && !last_dash {
                slug.push('-');
                last_dash = true;
            }
        } else {
            return None;
        }
    }
    while slug.ends_with('-') {
        slug.pop();
    }
    (!slug.is_empty()).then_some(slug)
}

impl FontSource for BundleFontSource {
    fn name(&self) -> &'static str {
        BUNDLE_FONT_SOURCE_NAME
    }

    fn load_font(&self, query: &FontQuery<'_>) -> Option<Result<FontFaceData, AssetError>> {
        let slug = family_to_slug(query.family)?;
        let is_bold = query.weight >= 600;
        if is_bold && query.italic {
            let candidate = format!("{slug}-bold-italic");
            if let Some(res) = self.try_load_candidate(&candidate, query) {
                return Some(res);
            }
        }
        if is_bold {
            let candidate = format!("{slug}-bold");
            if let Some(res) = self.try_load_candidate(&candidate, query) {
                return Some(res);
            }
        }
        if query.italic {
            let candidate = format!("{slug}-italic");
            if let Some(res) = self.try_load_candidate(&candidate, query) {
                return Some(res);
            }
        }
        self.try_load_candidate(&slug, query)
    }

    fn load_uri(&self, uri: &str) -> Option<Result<FontFaceData, AssetError>> {
        strip_asset_scheme(uri)?;
        let res = self.assets.load(uri)?;
        Some(res.map(|payload| FontFaceData {
            family: Arc::from(""),
            weight: 400,
            italic: false,
            bytes: payload.bytes,
            face_index: 0,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_resources::FontFormat;

    #[test]
    fn bundle_font_source_resolves_family_weight_and_uri() {
        let dir = std::env::temp_dir().join(format!(
            "nv_bundle_fonts_test_{}",
            std::process::id()
        ));
        let fonts_dir = dir.join("fonts");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&fonts_dir).expect("create fonts dir");

        let reg_bytes = [0x00, 0x01, 0x00, 0x00, 1, 2, 3, 4];
        let bold_bytes = *b"OTTObold";
        std::fs::write(fonts_dir.join("jetbrains-mono.ttf"), reg_bytes).expect("write reg");
        std::fs::write(fonts_dir.join("jetbrains-mono-bold.otf"), bold_bytes).expect("write bold");

        let source = BundleFontSource::new(BundleAssetSource::from_dir(&dir));

        let reg = source
            .load_font(&FontQuery::new("JetBrains Mono"))
            .expect("reg found")
            .expect("ok");
        assert_eq!(reg.format(), FontFormat::TrueType);
        assert_eq!(&*reg.bytes, &reg_bytes);

        let bold = source
            .load_font(&FontQuery::new("JetBrains Mono").with_weight(700))
            .expect("bold found")
            .expect("ok");
        assert_eq!(bold.format(), FontFormat::OpenType);
        assert_eq!(&*bold.bytes, &bold_bytes);

        let uri = source
            .load_uri("asset://fonts/jetbrains-mono.ttf")
            .expect("uri found")
            .expect("ok");
        assert_eq!(&*uri.bytes, &reg_bytes);

        // Traversal attempt in family name is safely rejected (`None`).
        assert!(source.load_font(&FontQuery::new("../etc/passwd")).is_none());
        assert!(source.load_font(&FontQuery::new("MissingFont")).is_none());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
