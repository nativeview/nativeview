//! Build-time responsive image variant descriptors (AVIF / WebP / fallback multi-width sets)
//! converted into [`ImagePreloadSpec`]s on [`WebBootPlan`] so `rewrite_standalone_html_with_plan`
//! emits `<link rel="preload" as="image" imagesrcset="..." imagesizes="...">` automatically in
//! every production bundle & HTML rewrite path.

use std::fmt::Write as _;

use nativeview_web_delivery::boot_plan::{ImagePreloadSpec, WebBootPlan};
use nativeview_web_delivery::manifest::{ResponsiveImageRecord, is_safe_srcset_url};
use serde::{Deserialize, Serialize};

use crate::pack::join_rel;

/// Maximum serialized `srcset` length (`64 KiB`), matching `nativeview_image::MAX_IMAGE_SRCSET_BYTES`.
const MAX_SRCSET_BYTES: usize = 64 * 1024;
/// Maximum `sizes` attribute length (`4 KiB`), matching `nativeview_image::MAX_IMAGE_SIZES_BYTES`.
const MAX_SIZES_BYTES: usize = 4 * 1024;

/// One packed width variant for a responsive image asset.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackedImageVariant {
    /// Output asset path relative to the web bundle root (e.g. `"assets/hero-800.abcd1234.avif"`).
    pub url: String,
    /// Intrinsic pixel width of this variant.
    pub width: u16,
    /// MIME type (`"image/avif"`, `"image/webp"`, `"image/jpeg"`, `"image/png"`).
    pub mime: String,
}

/// Complete responsive image variant set emitted at build time for a logical asset.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResponsiveImageSet {
    /// Logical asset stem (e.g. `"images/hero"`).
    pub logical_name: String,
    /// Intrinsic natural width of the source asset in pixels (for zero-CLS reservation).
    pub intrinsic_width: u16,
    /// Intrinsic natural height of the source asset in pixels (for zero-CLS reservation).
    pub intrinsic_height: u16,
    /// Fallback `<img src>` URL (e.g. WebP or JPEG/PNG).
    pub fallback_src: String,
    /// Optional inline low-resolution blur-up placeholder data URI (`data:image/...`).
    pub placeholder_uri: Option<String>,
    /// Width/format variants sorted ascending by width.
    pub variants: Vec<PackedImageVariant>,
}

impl ResponsiveImageSet {
    /// Constructs a [`ResponsiveImageSet`] directly from an [`AssetManifest`](nativeview_web_delivery::manifest::AssetManifest)
    /// [`ResponsiveImageRecord`] produced by [`crate::image_pipeline::pack_image_assets`].
    #[must_use]
    pub fn from_manifest_record(
        logical_name: impl Into<String>,
        record: &ResponsiveImageRecord,
    ) -> Self {
        Self {
            logical_name: logical_name.into(),
            intrinsic_width: u16::try_from(record.intrinsic_width).unwrap_or(u16::MAX),
            intrinsic_height: u16::try_from(record.intrinsic_height).unwrap_or(u16::MAX),
            fallback_src: record.fallback_path.clone(),
            placeholder_uri: None,
            variants: record
                .variants
                .iter()
                .filter_map(|v| {
                    let width = u16::try_from(v.width).ok()?;
                    Some(PackedImageVariant {
                        url: v.path.clone(),
                        width,
                        mime: v.mime.clone(),
                    })
                })
                .collect(),
        }
    }

    /// Formats a validated, deduplicated, size-bounded HTML `srcset` string for `mime`, validating
    /// each raw URL BEFORE prefixing against `base_path`, normalizing path separators, and
    /// validating the resolved URL again.
    #[must_use]
    pub fn srcset_for_mime_with_base(&self, mime: &str, base_path: &str) -> String {
        let mut matching: Vec<&PackedImageVariant> = self
            .variants
            .iter()
            .filter(|v| v.mime.eq_ignore_ascii_case(mime) && v.width > 0)
            .collect();
        matching.sort_by_key(|v| v.width);

        let mut out = String::new();
        let mut last_width: Option<u16> = None;
        let mut desc_buf = String::new();
        for v in matching {
            if last_width == Some(v.width) {
                continue;
            }
            let raw = v.url.trim();
            if !is_safe_srcset_url(raw) {
                continue;
            }
            let resolved = resolve_variant_url(base_path, raw);
            if !is_safe_srcset_url(&resolved) {
                continue;
            }
            desc_buf.clear();
            let _ = write!(desc_buf, "{}w", v.width);
            let added = if out.is_empty() { 0 } else { 2 } + resolved.len() + 1 + desc_buf.len();
            if out.len() + added > MAX_SRCSET_BYTES {
                break;
            }
            if !out.is_empty() {
                out.push_str(", ");
            }
            out.push_str(&resolved);
            out.push(' ');
            out.push_str(&desc_buf);
            last_width = Some(v.width);
        }
        out
    }

    /// Formats a validated, deduplicated `srcset` string for `mime` using raw variant URLs.
    #[must_use]
    pub fn srcset_for_mime(&self, mime: &str) -> String {
        self.srcset_for_mime_with_base(mime, "")
    }

    /// Picks the highest-efficiency `srcset` available (`image/avif` > `image/webp` > fallback mime).
    #[must_use]
    pub fn best_srcset_with_base(&self, base_path: &str) -> (String, Option<&'static str>) {
        for mime in ["image/avif", "image/webp", "image/jpeg", "image/png"] {
            let s = self.srcset_for_mime_with_base(mime, base_path);
            if !s.is_empty() {
                return (s, Some(mime));
            }
        }
        (String::new(), None)
    }

    /// Convenience wrapper around [`Self::best_srcset_with_base`] with an empty base prefix.
    #[must_use]
    pub fn best_srcset(&self) -> (String, Option<&'static str>) {
        self.best_srcset_with_base("")
    }

    /// Builds a [`ImagePreloadSpec`] for [`WebBootPlan`] using the highest-efficiency variant set
    /// resolved against `base_path` and validated `sizes`.
    #[must_use]
    pub fn to_preload_spec(&self, base_path: &str, sizes: &str) -> Option<ImagePreloadSpec> {
        let (srcset, mime) = self.best_srcset_with_base(base_path);
        if srcset.is_empty() {
            return None;
        }
        let clean_sizes = sizes.trim();
        let valid_sizes = (!clean_sizes.is_empty()
            && clean_sizes.len() <= MAX_SIZES_BYTES
            && !clean_sizes.bytes().any(|b| b < 0x20 || b == 0x7F))
        .then(|| clean_sizes.to_owned());
        Some(ImagePreloadSpec::new(
            srcset,
            valid_sizes,
            mime.map(str::to_owned),
        ))
    }

    /// Registers this responsive image set onto `plan` so `rewrite_standalone_html_with_plan`
    /// injects its `<link rel="preload" as="image" ...>` tag idempotently.
    pub fn add_to_boot_plan(&self, plan: &mut WebBootPlan, sizes: &str) {
        if let Some(spec) = self.to_preload_spec(&plan.base_path, sizes) {
            plan.add_image_preload(spec);
        }
    }

    /// Formats an HTML `<link rel="preload" as="image" ...>` tag via [`ImagePreloadSpec`].
    #[must_use]
    pub fn render_preload_link_with_base(&self, base_path: &str, sizes: &str) -> Option<String> {
        self.to_preload_spec(base_path, sizes)?.head_link_tag()
    }

    /// Formats an HTML `<link rel="preload" as="image" ...>` tag without an extra base prefix.
    #[must_use]
    pub fn render_preload_link(&self, sizes: &str) -> Option<String> {
        self.render_preload_link_with_base("", sizes)
    }
}

fn resolve_variant_url(base_path: &str, raw: &str) -> String {
    if raw.is_empty()
        || raw.starts_with('/')
        || raw.get(..8).is_some_and(|p| p.eq_ignore_ascii_case("https://"))
        || raw.get(..7).is_some_and(|p| p.eq_ignore_ascii_case("http://"))
    {
        return raw.to_owned();
    }
    let trimmed_base = base_path.trim().trim_end_matches('/');
    if trimmed_base.is_empty() {
        if base_path.trim() == "/" {
            format!("/{raw}")
        } else {
            raw.to_owned()
        }
    } else {
        join_rel(trimmed_base, raw.trim_start_matches('/'))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::html::rewrite_standalone_html_with_plan;
    use nativeview_web_delivery::boot_plan::SpeculationPolicy;

    #[test]
    fn builds_deduped_validated_srcset_and_wires_through_web_boot_plan_html_rewrite() {
        let set = ResponsiveImageSet {
            logical_name: "images/hero".into(),
            intrinsic_width: 1600,
            intrinsic_height: 900,
            fallback_src: "assets/hero-800.webp".into(),
            placeholder_uri: Some("data:image/webp;base64,UklGRg==".into()),
            variants: vec![
                PackedImageVariant { url: "assets/hero-1200.avif".into(), width: 1200, mime: "image/avif".into() },
                PackedImageVariant { url: "assets/hero-600.avif".into(), width: 600, mime: "image/avif".into() },
                PackedImageVariant { url: "assets/hero-600-dup.avif".into(), width: 600, mime: "image/avif".into() },
                PackedImageVariant { url: "javascript:alert(1)".into(), width: 900, mime: "image/avif".into() },
                PackedImageVariant { url: "//evil.example/a.avif".into(), width: 950, mime: "image/avif".into() },
                PackedImageVariant { url: "assets/bad,comma.avif".into(), width: 1000, mime: "image/avif".into() },
                PackedImageVariant { url: "assets/hero-800.webp".into(), width: 800, mime: "image/webp".into() },
            ],
        };
        assert_eq!(
            set.srcset_for_mime_with_base("image/avif", "/app/"),
            "/app/assets/hero-600.avif 600w, /app/assets/hero-1200.avif 1200w"
        );
        assert_eq!(
            set.srcset_for_mime_with_base("image/avif", "/"),
            "/assets/hero-600.avif 600w, /assets/hero-1200.avif 1200w"
        );
        let html = "<!doctype html><html><head><title>App</title></head><body></body></html>";
        let mut plan = WebBootPlan::new("/app/").with_speculation(SpeculationPolicy::Disabled);
        set.add_to_boot_plan(&mut plan, "(max-width: 768px) 100vw, 50vw");

        let once = rewrite_standalone_html_with_plan(html, "app", &plan);
        assert!(once.contains(
            "<link rel=\"preload\" as=\"image\" type=\"image/avif\" imagesrcset=\"/app/assets/hero-600.avif 600w, /app/assets/hero-1200.avif 1200w\" imagesizes=\"(max-width: 768px) 100vw, 50vw\">"
        ));
        let twice = rewrite_standalone_html_with_plan(&once, "app", &plan);
        assert_eq!(twice, once, "preload injection through WebBootPlan must be idempotent");
    }
}
