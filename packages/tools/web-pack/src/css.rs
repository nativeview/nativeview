//! Build-time static CSS extraction, deduplication, `xxh64` content hashing, `.br`/`.gz`
//! precompression, and `sha384-` SRI asset emission.
//!
//! Used by SSR/SSG pipelines (`nativeview-docs-site`, `nv build -t web`) to emit a single
//! immutable, browser-cached `<stem>.<12hex>.css` asset linked via `<link rel="stylesheet">`
//! instead of duplicating base reset and static style rules inline in every HTML document.

use std::collections::HashSet;
use std::fs;
use std::path::Path;

use nativeview_web_delivery::manifest::AssetRecord;

use crate::cache::{BuildCache, CacheStats};
use crate::compress::{
    content_hash_12, hashed_filename, sri_sha384, write_asset_with_sidecars_cached,
};
use crate::PackError;

/// Deduplicating collector for build-time static CSS (base reset, `@view-transition`, chrome, and
/// extracted SSR/SSG class rules) preserving deterministic cascade order.
#[derive(Debug, Default, Clone)]
pub struct StaticCssCollector {
    base_blocks: Vec<String>,
    base_seen: HashSet<u64>,
    rule_blocks: Vec<String>,
    rule_blocks_seen: HashSet<u64>,
    rule_hashes: Vec<String>,
    rule_hashes_seen: HashSet<String>,
}

impl StaticCssCollector {
    /// Creates an empty [`StaticCssCollector`].
    pub fn new() -> Self {
        Self::default()
    }

    /// Appends a base/reset/chrome CSS block (deduplicated by `xxh64`), emitted before rule blocks.
    pub fn push_base_css(&mut self, css: &str) -> &mut Self {
        let trimmed = css.trim();
        if !trimmed.is_empty() {
            let h = nativeview_abi::xxh64(trimmed.as_bytes(), 0);
            if self.base_seen.insert(h) {
                self.base_blocks.push(trimmed.to_owned());
            }
        }
        self
    }

    /// Appends a static/SSR CSS rule block and its associated content-addressed class hashes,
    /// deduplicating identical blocks and hashes while preserving first-seen order.
    pub fn push_rules(&mut self, css: &str, hashes: &[String]) -> &mut Self {
        let trimmed = css.trim();
        if !trimmed.is_empty() {
            let h = nativeview_abi::xxh64(trimmed.as_bytes(), 1);
            if self.rule_blocks_seen.insert(h) {
                self.rule_blocks.push(trimmed.to_owned());
            }
        }
        for hash in hashes {
            let t = hash.trim();
            if !t.is_empty() && self.rule_hashes_seen.insert(t.to_owned()) {
                self.rule_hashes.push(t.to_owned());
            }
        }
        self
    }

    /// Returns the deduplicated content-addressed class hashes in deterministic registration order.
    #[inline]
    pub fn rule_hashes(&self) -> &[String] {
        &self.rule_hashes
    }

    /// Concatenates all collected base and rule blocks into one deterministic stylesheet string.
    pub fn finish_css(&self) -> String {
        let cap: usize = self
            .base_blocks
            .iter()
            .chain(self.rule_blocks.iter())
            .map(String::len)
            .sum();
        let mut out = String::with_capacity(cap);
        for block in &self.base_blocks {
            out.push_str(block);
        }
        for block in &self.rule_blocks {
            out.push_str(block);
        }
        out
    }

    /// Emits the collected stylesheet as a content-hashed `.css` asset (+ optional `.br`/`.gz`
    /// sidecars and `sha384-` SRI digest) under `<out_dir>/<assets_subdir>/`.
    #[allow(clippy::too_many_arguments)]
    pub fn emit_asset(
        &self,
        out_dir: &Path,
        assets_subdir: &str,
        stem: &str,
        precompress: bool,
        emit_sri: bool,
        cache: Option<&BuildCache>,
        stats: &mut CacheStats,
    ) -> Result<StaticCssAsset, PackError> {
        let css = self.finish_css();
        emit_static_css_asset(
            out_dir,
            assets_subdir,
            stem,
            &css,
            self.rule_hashes.clone(),
            precompress,
            emit_sri,
            cache,
            stats,
        )
    }
}

/// Emitted content-hashed static `.css` asset ready for `<link rel="stylesheet">` injection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StaticCssAsset {
    /// Manifest record (`path`, `hash`, raw/gz/br byte sizes, optional `sha384-` SRI).
    pub record: AssetRecord,
    /// Deduplicated CSS rule hashes covered by this stylesheet (for `data-nv-hashes="..."`).
    pub rule_hashes: Vec<String>,
}

/// Writes `css` as `<out_dir>/<assets_subdir>/<stem>.<12hex>.css` with optional `.br`/`.gz`
/// sidecars and `sha384-` SRI integrity digest.
#[allow(clippy::too_many_arguments)]
pub fn emit_static_css_asset(
    out_dir: &Path,
    assets_subdir: &str,
    stem: &str,
    css: &str,
    rule_hashes: Vec<String>,
    precompress: bool,
    emit_sri: bool,
    cache: Option<&BuildCache>,
    stats: &mut CacheStats,
) -> Result<StaticCssAsset, PackError> {
    let subdir = assets_subdir.trim_matches('/');
    let assets_dir = if subdir.is_empty() {
        out_dir.to_path_buf()
    } else {
        out_dir.join(subdir)
    };
    fs::create_dir_all(&assets_dir).map_err(|e| {
        PackError::Message(format!("failed to create {}: {e}", assets_dir.display()))
    })?;

    let bytes = css.as_bytes();
    let hash = content_hash_12(bytes);
    let filename = hashed_filename(stem, &hash, "css");
    let rel_path = if subdir.is_empty() {
        filename
    } else {
        format!("{subdir}/{filename}")
    };
    let out_path = out_dir.join(&rel_path);
    let sizes = write_asset_with_sidecars_cached(&out_path, bytes, precompress, cache, stats)
        .map_err(|e| PackError::Message(format!("failed to write {}: {e}", out_path.display())))?;
    let integrity = emit_sri.then(|| sri_sha384(bytes));

    Ok(StaticCssAsset {
        record: AssetRecord {
            path: rel_path,
            hash,
            raw_bytes: sizes.raw_bytes,
            gz_bytes: sizes.gz_bytes,
            br_bytes: sizes.br_bytes,
            integrity,
        },
        rule_hashes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collector_deduplicates_base_rules_and_hashes_and_emits_precompressed_sri_asset() {
        let mut c = StaticCssCollector::new();
        c.push_base_css("@layer nv-base{.nv{display:flex}}")
            .push_base_css("@layer nv-base{.nv{display:flex}}")
            .push_rules(
                "@layer nv-s{.n1{padding:8px;}}",
                &["n1".into(), "n2".into()],
            )
            .push_rules(
                "@layer nv-s{.n1{padding:8px;}}",
                &["n2".into(), "n3".into()],
            );

        let css = c.finish_css();
        assert_eq!(css.matches(".nv{display:flex}").count(), 1);
        assert_eq!(css.matches(".n1{padding:8px;}").count(), 1);
        assert_eq!(c.rule_hashes(), &["n1", "n2", "n3"]);

        let tmp = tempfile::tempdir().expect("tempdir");
        let mut stats = CacheStats::default();
        let asset = c
            .emit_asset(tmp.path(), "assets", "app", true, true, None, &mut stats)
            .expect("emit static css");

        assert!(asset.record.path.starts_with("assets/app."));
        assert!(asset.record.path.ends_with(".css"));
        assert_eq!(asset.record.hash.len(), 12);
        assert_eq!(asset.record.raw_bytes, css.len() as u64);
        assert!(asset.record.br_bytes.is_some());
        assert!(asset.record.gz_bytes.is_some());
        assert!(
            asset
                .record
                .integrity
                .as_deref()
                .is_some_and(|s| s.starts_with("sha384-"))
        );
        let written = fs::read_to_string(tmp.path().join(&asset.record.path)).expect("read css");
        assert_eq!(written, css);
        assert!(tmp.path().join(format!("{}.br", asset.record.path)).is_file());
        assert!(tmp.path().join(format!("{}.gz", asset.record.path)).is_file());
    }
}
