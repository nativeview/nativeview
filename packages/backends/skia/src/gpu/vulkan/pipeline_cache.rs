//! Bounded, checksummed on-disk Vulkan `VkPipelineCache` persistence.
//!
//! Stores pipeline cache blobs keyed by `(vendor_id, device_id, driver_version, pipeline_cache_uuid)`
//! with an `xxh64` integrity digest and atomic temp-file rename so truncated or stale driver blobs
//! are always rejected safely.
//!
//! Note: `skia-safe 0.157.0` does not yet expose `ContextOptions::persistent_cache` (`// TODO:
//! PersistentCache` upstream), so this module drives Skia's `has_new_vk_pipeline_cache_data` /
//! `store_vk_pipeline_cache_data_with_max_size` hooks alongside an `ash::vk::PipelineCache`
//! lifecycle backed by the validated disk store.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use nativeview_codec::{ByteReader, ByteWriter};
use nativeview_hash::xxh64;

/// Magic header identifying a NativeView Vulkan pipeline cache file.
pub(crate) const CACHE_MAGIC: [u8; 4] = *b"NVPC";
/// On-disk binary format version.
pub(crate) const CACHE_FORMAT_VERSION: u32 = 1;
/// Hard cap on persisted pipeline cache payload bytes (8 MiB).
pub(crate) const MAX_VK_PIPELINE_CACHE_BYTES: usize = 8 * 1024 * 1024;
/// Fixed header size: 4B magic + 4B version + 4B vendor + 4B device + 4B driver + 16B UUID + 4B len + 8B xxh64.
const HEADER_LEN: usize = 48;
const XXH64_SEED: u64 = 0x4E56_5043_564B_0001;

/// Hardware/driver identity used to validate cached Vulkan pipeline binaries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct VkPipelineCacheIdentity {
    pub(crate) vendor_id: u32,
    pub(crate) device_id: u32,
    pub(crate) driver_version: u32,
    pub(crate) pipeline_cache_uuid: [u8; 16],
}

/// Resolves the PSO cache directory from `NV_PSO_CACHE_DIR` or the OS cache directory.
pub(crate) fn resolve_cache_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("NV_PSO_CACHE_DIR")
        && !dir.is_empty()
    {
        return Some(PathBuf::from(dir));
    }
    #[cfg(target_os = "macos")]
    if let Some(home) = std::env::var_os("HOME") {
        return Some(PathBuf::from(home).join("Library/Caches/nativeview/pso"));
    }
    #[cfg(target_os = "windows")]
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        return Some(PathBuf::from(local).join("nativeview").join("pso"));
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        if let Some(xdg) = std::env::var_os("XDG_CACHE_HOME")
            && !xdg.is_empty()
        {
            return Some(PathBuf::from(xdg).join("nativeview/pso"));
        }
        if let Some(home) = std::env::var_os("HOME") {
            return Some(PathBuf::from(home).join(".cache/nativeview/pso"));
        }
    }
    None
}

/// Returns the device-scoped pipeline cache filename inside `dir`.
pub(crate) fn cache_file_path(dir: &Path, id: &VkPipelineCacheIdentity) -> PathBuf {
    dir.join(format!(
        "vk_pipeline_cache_{:04x}_{:04x}.bin",
        id.vendor_id, id.device_id
    ))
}

/// Encodes `payload` with a versioned, device-scoped header and `xxh64` integrity checksum.
/// Returns `None` if `payload` is empty or exceeds [`MAX_VK_PIPELINE_CACHE_BYTES`].
pub(crate) fn encode_cache_blob(id: &VkPipelineCacheIdentity, payload: &[u8]) -> Option<Vec<u8>> {
    if payload.is_empty() || payload.len() > MAX_VK_PIPELINE_CACHE_BYTES {
        return None;
    }
    let mut w = ByteWriter::with_capacity(HEADER_LEN + payload.len());
    w.write_raw(&CACHE_MAGIC);
    w.write_u32(CACHE_FORMAT_VERSION);
    w.write_u32(id.vendor_id);
    w.write_u32(id.device_id);
    w.write_u32(id.driver_version);
    w.write_raw(&id.pipeline_cache_uuid);
    w.write_u32(payload.len() as u32);
    let digest = xxh64(payload, xxh64(w.as_slice(), XXH64_SEED));
    w.write_u64(digest);
    debug_assert_eq!(w.as_slice().len(), HEADER_LEN);
    w.write_raw(payload);
    Some(w.into_bytes())
}

/// Validates header magic, version, device/driver/UUID identity, size bounds, and `xxh64` digest.
pub(crate) fn decode_cache_blob<'a>(
    bytes: &'a [u8],
    expected: &VkPipelineCacheIdentity,
) -> Option<&'a [u8]> {
    if bytes.len() <= HEADER_LEN {
        return None;
    }
    let mut r = ByteReader::new(bytes);
    let magic = r.read_array::<4>().ok()?;
    let version = r.read_u32().ok()?;
    let vendor_id = r.read_u32().ok()?;
    let device_id = r.read_u32().ok()?;
    let driver_version = r.read_u32().ok()?;
    let uuid = r.read_array::<16>().ok()?;
    let payload_len = r.read_u32().ok()? as usize;
    let stored_digest = r.read_u64().ok()?;

    if magic != CACHE_MAGIC
        || version != CACHE_FORMAT_VERSION
        || vendor_id != expected.vendor_id
        || device_id != expected.device_id
        || driver_version != expected.driver_version
        || uuid != expected.pipeline_cache_uuid
        || payload_len == 0
        || payload_len > MAX_VK_PIPELINE_CACHE_BYTES
        || bytes.len() != HEADER_LEN + payload_len
    {
        return None;
    }

    let payload = &bytes[HEADER_LEN..];
    let computed = xxh64(payload, xxh64(&bytes[0..40], XXH64_SEED));
    if computed != stored_digest {
        return None;
    }
    Some(payload)
}

/// Reads and validates a pipeline cache file from `path` (bounded to `HEADER_LEN + MAX_VK_PIPELINE_CACHE_BYTES`).
pub(crate) fn read_validated_cache(
    path: &Path,
    expected: &VkPipelineCacheIdentity,
) -> Option<Vec<u8>> {
    let meta = fs::metadata(path).ok()?;
    if meta.len() as usize > HEADER_LEN + MAX_VK_PIPELINE_CACHE_BYTES {
        return None;
    }
    let raw = fs::read(path).ok()?;
    decode_cache_blob(&raw, expected).map(ToOwned::to_owned)
}

/// Atomically writes `payload` to `path` via a sibling temp file + `fs::rename`.
pub(crate) fn write_cache_atomic(
    path: &Path,
    id: &VkPipelineCacheIdentity,
    payload: &[u8],
) -> std::io::Result<()> {
    let Some(encoded) = encode_cache_blob(id, payload) else {
        return Ok(());
    };
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp_name = format!(
        "{}.tmp.{}",
        path.file_name().and_then(|s| s.to_str()).unwrap_or("vk_cache"),
        std::process::id()
    );
    let tmp_path = path.with_file_name(tmp_name);
    let write_res = (|| -> std::io::Result<()> {
        let mut f = fs::File::create(&tmp_path)?;
        f.write_all(&encoded)?;
        f.sync_data()?;
        Ok(())
    })();
    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }
    if let Err(err) = fs::rename(&tmp_path, path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }
    Ok(())
}

#[cfg(feature = "skia-vulkan")]
pub(super) struct VulkanPipelineCache {
    cache: ash::vk::PipelineCache,
    identity: VkPipelineCacheIdentity,
    path: Option<PathBuf>,
}

#[cfg(feature = "skia-vulkan")]
impl VulkanPipelineCache {
    /// Creates a `VkPipelineCache` seeded with validated on-disk data for `physical_device`.
    pub(super) fn load(
        instance: &ash::Instance,
        physical_device: ash::vk::PhysicalDevice,
        device: &ash::Device,
    ) -> Option<Self> {
        // SAFETY: `instance` and `physical_device` are live Vulkan handles.
        let props = unsafe { instance.get_physical_device_properties(physical_device) };
        let identity = VkPipelineCacheIdentity {
            vendor_id: props.vendor_id,
            device_id: props.device_id,
            driver_version: props.driver_version,
            pipeline_cache_uuid: props.pipeline_cache_uuid,
        };
        let path = resolve_cache_dir().map(|d| cache_file_path(&d, &identity));
        let initial = path
            .as_deref()
            .and_then(|p| read_validated_cache(p, &identity))
            .unwrap_or_default();
        let info = ash::vk::PipelineCacheCreateInfo::default().initial_data(&initial);
        // SAFETY: `device` is a live Vulkan logical device and `initial` outlives `create_pipeline_cache`.
        let cache = unsafe { device.create_pipeline_cache(&info, None) }.ok()?;
        Some(Self { cache, identity, path })
    }

    /// Flushes Skia's Vulkan pipeline cache hook (if new data is reported), persists validated
    /// `VkPipelineCache` bytes atomically to disk, and destroys the `VkPipelineCache` handle.
    pub(super) fn flush_and_destroy(
        &mut self,
        device: &ash::Device,
        dc: &mut skia_safe::gpu::DirectContext,
        device_lost: bool,
    ) {
        if !device_lost {
            if dc.has_new_vk_pipeline_cache_data() {
                dc.store_vk_pipeline_cache_data_with_max_size(MAX_VK_PIPELINE_CACHE_BYTES);
            }
            if self.cache != ash::vk::PipelineCache::null()
                && let Some(path) = self.path.as_deref()
                // SAFETY: `device` and `self.cache` are live and device is not lost.
                && let Ok(data) = unsafe { device.get_pipeline_cache_data(self.cache) }
                && !data.is_empty()
                && data.len() <= MAX_VK_PIPELINE_CACHE_BYTES
            {
                let _ = write_cache_atomic(path, &self.identity, &data);
            }
        }
        if self.cache != ash::vk::PipelineCache::null() {
            // SAFETY: `device` is live and `self.cache` is destroyed strictly before `VkDevice`.
            unsafe {
                device.destroy_pipeline_cache(self.cache, None);
            }
            self.cache = ash::vk::PipelineCache::null();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_id() -> VkPipelineCacheIdentity {
        VkPipelineCacheIdentity {
            vendor_id: 0x10DE,
            device_id: 0x2684,
            driver_version: 550_000,
            pipeline_cache_uuid: [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16],
        }
    }

    #[test]
    fn pipeline_cache_blob_roundtrips_and_rejects_mismatches_or_corruption() {
        let id = sample_id();
        let payload = b"vulkan-pso-binary-payload-bytes";
        let encoded = encode_cache_blob(&id, payload).expect("encode valid payload");
        assert_eq!(decode_cache_blob(&encoded, &id), Some(payload.as_slice()));

        // Reject wrong vendor / driver / UUID.
        let mut wrong_driver = id;
        wrong_driver.driver_version += 1;
        assert_eq!(decode_cache_blob(&encoded, &wrong_driver), None);

        let mut wrong_uuid = id;
        wrong_uuid.pipeline_cache_uuid[0] ^= 0xFF;
        assert_eq!(decode_cache_blob(&encoded, &wrong_uuid), None);

        // Reject flipped payload byte (checksum failure).
        let mut corrupted = encoded.clone();
        *corrupted.last_mut().unwrap() ^= 0x01;
        assert_eq!(decode_cache_blob(&corrupted, &id), None);

        // Reject empty and oversized payloads.
        assert!(encode_cache_blob(&id, &[]).is_none());
        let oversized = vec![0u8; MAX_VK_PIPELINE_CACHE_BYTES + 1];
        assert!(encode_cache_blob(&id, &oversized).is_none());
    }

    #[test]
    fn pipeline_cache_atomic_write_and_read_roundtrip() {
        let id = sample_id();
        // Verify OS cache dir resolution returns a non-empty path when HOME/XDG/LOCALAPPDATA is set.
        if let Some(resolved) = resolve_cache_dir() {
            assert!(!resolved.as_os_str().is_empty());
        }
        let dir = std::env::temp_dir().join(format!(
            "nv_vk_pso_cache_test_{}",
            std::process::id()
        ));
        let path = cache_file_path(&dir, &id);
        let payload = b"cached-pipeline-data-v1";
        write_cache_atomic(&path, &id, payload).expect("atomic write");
        assert_eq!(read_validated_cache(&path, &id).as_deref(), Some(payload.as_slice()));

        let _ = fs::remove_dir_all(&dir);
    }
}
