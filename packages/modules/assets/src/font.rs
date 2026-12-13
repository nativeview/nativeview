//! [`BundleFontSource`]: resolves font families and `asset://` font URIs against the
//! application's bundled resource directory via [`BundleAssetSource`].

use std::sync::Arc;

use nativeview_resources::{
    empty_arc_str, AssetError, AssetSource, FontFaceData, FontQuery, FontSource, FontSourceChain,
};

use crate::{strip_asset_scheme, BundleAssetSource};

/// [`FontSource::name`] of [`BundleFontSource`].
pub const BUNDLE_FONT_SOURCE_NAME: &str = "bundle-font";

/// Default subdirectory under the bundle root searched for family-based font queries
/// (`asset://fonts/<slug>.{ttf,otf,ttc}`).
pub const DEFAULT_BUNDLE_FONTS_DIR: &str = "fonts";

const FONT_EXTS: &[&str] = &["ttf", "otf", "ttc"];

/// Resolves bundled (or hybrid/remote) font assets (`asset://fonts/<family>.{ttf,otf,ttc}` and
/// direct `asset://` font URIs) using [`BundleAssetSource`] or any [`AssetSource`] (such as
/// [`crate::HybridAssetSource`]).
#[derive(Clone)]
pub struct BundleFontSource {
    assets: Arc<dyn AssetSource>,
    fonts_dir: String,
}

impl std::fmt::Debug for BundleFontSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BundleFontSource")
            .field("source", &self.assets.name())
            .field("fonts_dir", &self.fonts_dir)
            .finish()
    }
}

impl BundleFontSource {
    /// Discovers the platform bundle root (auto-mounting [`crate::HybridAssetSource`] when
    /// `assets.nvmanifest` is present) and searches `<root>/fonts/`.
    pub fn discover() -> Self {
        let bundle = BundleAssetSource::discover();
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(root) = bundle.root()
            && let Ok(Some(hybrid)) =
                crate::remote::HybridAssetSource::try_from_bundle_root(root, None)
        {
            return Self::with_asset_source(Arc::new(hybrid));
        }
        Self::new(bundle)
    }

    /// Wraps an explicit [`BundleAssetSource`] searching `<root>/fonts/`.
    pub fn new(assets: BundleAssetSource) -> Self {
        Self::with_asset_source(Arc::new(assets))
    }

    /// Wraps any [`AssetSource`] (for example [`crate::HybridAssetSource`]) searching `fonts/`.
    pub fn with_asset_source(assets: Arc<dyn AssetSource>) -> Self {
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

    /// Returns the underlying [`AssetSource`].
    #[inline]
    pub fn assets(&self) -> &dyn AssetSource {
        &*self.assets
    }

    fn try_load_variant(
        &self,
        uri_buf: &mut String,
        base_len: usize,
        suffix: &str,
        family: &str,
        matched_weight: u16,
        matched_italic: bool,
    ) -> Option<Result<FontFaceData, AssetError>> {
        for ext in FONT_EXTS {
            uri_buf.truncate(base_len);
            uri_buf.push_str(suffix);
            uri_buf.push('.');
            uri_buf.push_str(ext);
            match self.assets.load(uri_buf) {
                Some(Ok(payload)) => {
                    return Some(Ok(FontFaceData {
                        family: Arc::from(family),
                        weight: matched_weight,
                        italic: matched_italic,
                        bytes: payload.bytes,
                        face_index: nativeview_resources::FaceIndex::ZERO,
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
        let family = query.family.trim();
        let dir = self.fonts_dir.trim_matches('/');
        let mut uri_buf = String::with_capacity(
            "asset://".len() + dir.len() + 1 + slug.len() + "-bold-italic.ttf".len(),
        );
        uri_buf.push_str("asset://");
        if !dir.is_empty() {
            uri_buf.push_str(dir);
            uri_buf.push('/');
        }
        uri_buf.push_str(&slug);
        let base_len = uri_buf.len();

        let is_bold = query.weight >= 600;
        if is_bold
            && query.italic
            && let Some(res) =
                self.try_load_variant(&mut uri_buf, base_len, "-bold-italic", family, 700, true)
        {
            return Some(res);
        }
        if is_bold
            && let Some(res) =
                self.try_load_variant(&mut uri_buf, base_len, "-bold", family, 700, false)
        {
            return Some(res);
        }
        if query.italic
            && let Some(res) =
                self.try_load_variant(&mut uri_buf, base_len, "-italic", family, 400, true)
        {
            return Some(res);
        }
        self.try_load_variant(&mut uri_buf, base_len, "", family, 400, false)
    }

    fn load_uri(&self, uri: &str) -> Option<Result<FontFaceData, AssetError>> {
        strip_asset_scheme(uri)?;
        let res = self.assets.load(uri)?;
        Some(res.map(|payload| FontFaceData {
            family: empty_arc_str(),
            weight: 400,
            italic: false,
            bytes: payload.bytes,
            face_index: nativeview_resources::FaceIndex::ZERO,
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
        assert_eq!(bold.weight, 700);
        assert!(!bold.italic);
        assert_eq!(&*bold.bytes, &bold_bytes);

        // P1-4: fallback from missing `-bold-italic` to `-bold` reports actual matched metadata.
        let bold_italic_fallback = source
            .load_font(&FontQuery::new("JetBrains Mono").with_weight(700).with_italic(true))
            .expect("falls back to bold")
            .expect("ok");
        assert_eq!(bold_italic_fallback.weight, 700);
        assert!(!bold_italic_fallback.italic);

        // Fallback from missing `-italic` to base regular reports `(400, false)`.
        let italic_fallback = source
            .load_font(&FontQuery::new("JetBrains Mono").with_italic(true))
            .expect("falls back to regular")
            .expect("ok");
        assert_eq!(italic_fallback.weight, 400);
        assert!(!italic_fallback.italic);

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
