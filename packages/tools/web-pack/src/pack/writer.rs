//! Writes the content-hashed files of one asset directory.

use std::io;
use std::path::{Path, PathBuf};

use nativeview_web_delivery::manifest::AssetRecord;

use super::PackError;
use super::published::Published;
use crate::cache::{BuildCache, CacheStats};
use crate::compress::{
    SIDECAR_EXTENSIONS, WrittenAssetSizes, content_hash_12, hashed_filename, sri_sha384,
    write_with_sidecars,
};

/// Names, writes and describes every output of a pack.
pub struct AssetWriter<'a> {
    out_dir: &'a Path,
    assets_subdir: &'a str,
    precompress: bool,
    emit_sri: bool,
    pub(crate) cache: Option<&'a BuildCache>,
    pub(crate) stats: &'a mut CacheStats,
    published: Option<Published>,
}

impl<'a> AssetWriter<'a> {
    /// Writes to `<out_dir>/<assets_subdir>/`. `precompress` adds `.br` and `.gz` files, and
    /// `emit_sri` a `sha384-` digest to each record.
    pub fn new(
        out_dir: &'a Path,
        assets_subdir: &'a str,
        precompress: bool,
        emit_sri: bool,
        cache: Option<&'a BuildCache>,
        stats: &'a mut CacheStats,
    ) -> Self {
        Self {
            out_dir,
            assets_subdir: assets_subdir.trim_matches('/'),
            precompress,
            emit_sri,
            cache,
            stats,
            published: None,
        }
    }

    /// Records every file in the inventory of `bundle`, see [`Published`].
    pub(super) fn track(&mut self, cache_scope: Option<&str>, bundle: &str) -> io::Result<()> {
        if let Some(cache) = self.cache {
            let dir = self.assets_dir();
            self.published =
                Some(Published::open(cache, &dir, self.assets_subdir, cache_scope, bundle)?);
        }
        Ok(())
    }

    /// Removes the tracked files that this build replaced.
    pub(super) fn finish(self) -> io::Result<()> {
        self.published.map_or(Ok(()), Published::finish)
    }

    pub(super) fn assets_dir(&self) -> PathBuf {
        if self.assets_subdir.is_empty() {
            self.out_dir.to_path_buf()
        } else {
            self.out_dir.join(self.assets_subdir)
        }
    }

    /// Writes `<stem>.<12hex>.<ext>`.
    pub fn emit(&mut self, stem: &str, ext: &str, bytes: &[u8]) -> Result<AssetRecord, PackError> {
        self.emit_with(stem, ext, bytes, self.precompress)
    }

    /// Like [`Self::emit`] for a format that is already compressed.
    pub(crate) fn emit_compressed(
        &mut self,
        stem: &str,
        ext: &str,
        bytes: &[u8],
    ) -> Result<AssetRecord, PackError> {
        self.emit_with(stem, ext, bytes, false)
    }

    fn emit_with(
        &mut self,
        stem: &str,
        ext: &str,
        bytes: &[u8],
        precompress: bool,
    ) -> Result<AssetRecord, PackError> {
        let hash = content_hash_12(bytes);
        let (path, sizes) = self.write(&hashed_filename(stem, &hash, ext), bytes, precompress)?;
        Ok(AssetRecord {
            path,
            hash,
            raw_bytes: sizes.raw_bytes,
            gz_bytes: sizes.gz_bytes,
            br_bytes: sizes.br_bytes,
            integrity: self.emit_sri.then(|| sri_sha384(bytes)),
        })
    }

    /// Writes an already compressed file under a name that contains its hash and returns its path
    /// relative to the output directory.
    pub(crate) fn emit_named(&mut self, name: &str, bytes: &[u8]) -> Result<String, PackError> {
        self.write(name, bytes, false).map(|(path, _)| path)
    }

    fn write(
        &mut self,
        name: &str,
        bytes: &[u8],
        precompress: bool,
    ) -> Result<(String, WrittenAssetSizes), PackError> {
        if let Some(published) = &mut self.published {
            let sidecars = SIDECAR_EXTENSIONS.iter().filter(|_| precompress);
            published.add(
                std::iter::once(name.to_owned())
                    .chain(sidecars.map(|extension| format!("{name}{extension}"))),
            );
        }
        let path = join_rel(self.assets_subdir, name);
        let file = self.out_dir.join(&path);
        let sizes = write_with_sidecars(&file, bytes, precompress, self.cache, self.stats)
            .map_err(|e| PackError::Message(format!("failed to write {}: {e}", file.display())))?;
        Ok((path, sizes))
    }

    /// Where to put files that exist only during the build.
    pub(super) fn scratch_dir(&self) -> PathBuf {
        let tracked = self.published.as_ref().and_then(Published::scratch_dir);
        tracked.map_or_else(|| self.assets_dir(), Path::to_path_buf)
    }
}

pub(crate) fn join_rel(subdir: &str, filename: &str) -> String {
    if subdir.is_empty() {
        filename.to_owned()
    } else {
        format!("{subdir}/{filename}")
    }
}
