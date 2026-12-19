//! Stateful Direct-First [`IconsHybrid`](crate::spec::IconsHybrid) implementation backed by
//! [`IconRegistry`], [`IconPack`], and [`IconPackBuilder`].

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock};

use nativeview_abi::{ColorRgba, MemoryPressureLevel, NvModStatus};
use nativeview_store::FlatResource;

use crate::spec::{
    IconIdParts, IconPackBuildInput, IconPackInfo as WireIconPackInfo, IconRegistryHandle,
    IconsHybrid, MemoryPressure, ResolvedIconData,
};
use crate::{IconPack, IconPackError, IconRegistry, OwnedIconPack};

#[inline]
const fn to_memory_pressure_level(level: MemoryPressure) -> MemoryPressureLevel {
    match level {
        MemoryPressure::Moderate => MemoryPressureLevel::Moderate,
        MemoryPressure::Background => MemoryPressureLevel::Background,
        MemoryPressure::Critical => MemoryPressureLevel::Critical,
    }
}

#[inline]
fn to_wire_info(info: crate::IconPackInfo<'_>) -> WireIconPackInfo {
    WireIconPackInfo {
        prefix: info.prefix.to_owned(),
        license_spdx: info.license_spdx.to_owned(),
        author: info.author.to_owned(),
        version: info.version.to_owned(),
        icon_count: info.icon_count,
        has_names: info.has_names,
    }
}

#[inline]
const fn map_pack_error(err: &IconPackError) -> NvModStatus {
    match err {
        IconPackError::TooLarge | IconPackError::TooManyIcons(_) => NvModStatus::InvalidArg,
        IconPackError::TooShort
        | IconPackError::UnalignedLength
        | IconPackError::BadMagic(_)
        | IconPackError::UnsupportedVersion(_)
        | IconPackError::UnknownFlags(_)
        | IconPackError::BadSectionLayout(_)
        | IconPackError::HashMismatch
        | IconPackError::CorruptMetadata(_)
        | IconPackError::UnsortedOrDuplicateKey
        | IconPackError::InvalidIndexEntry
        | IconPackError::InvalidPictureBlob => NvModStatus::Codec,
    }
}

#[inline]
const fn rgba_from_u32(packed: u32) -> ColorRgba {
    ColorRgba::rgba(
        ((packed >> 24) & 0xFF) as u8,
        ((packed >> 16) & 0xFF) as u8,
        ((packed >> 8) & 0xFF) as u8,
        (packed & 0xFF) as u8,
    )
}

/// Thread-safe Direct-FFI engine owning isolated [`IconRegistry`] instances keyed by
/// [`IconRegistryHandle`].
pub struct DirectIconsEngine {
    next_id: AtomicU64,
    registries: RwLock<HashMap<u64, Arc<IconRegistry>>>,
}

impl std::fmt::Debug for DirectIconsEngine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DirectIconsEngine")
            .field("live_registries", &self.live_registry_count())
            .finish()
    }
}

impl Default for DirectIconsEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl DirectIconsEngine {
    /// Creates a new empty [`DirectIconsEngine`].
    #[must_use]
    pub fn new() -> Self {
        Self {
            next_id: AtomicU64::new(1),
            registries: RwLock::new(HashMap::new()),
        }
    }

    /// Returns the number of currently live [`IconRegistryHandle`]s.
    #[must_use]
    pub fn live_registry_count(&self) -> usize {
        self.registries
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .len()
    }

    fn get_registry(&self, handle: IconRegistryHandle) -> Result<Arc<IconRegistry>, NvModStatus> {
        let raw = handle.raw();
        if raw == 0 {
            return Err(NvModStatus::NullHandle);
        }
        self.registries
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(&raw)
            .cloned()
            .ok_or(NvModStatus::NullHandle)
    }

    fn create_registry_impl(&self) -> IconRegistryHandle {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let mut map = self.registries.write().unwrap_or_else(|e| e.into_inner());
        map.insert(id, Arc::new(IconRegistry::new()));
        IconRegistryHandle(id)
    }

    fn destroy_registry_impl(&self, registry: IconRegistryHandle) -> Result<(), NvModStatus> {
        let raw = registry.raw();
        if raw == 0 {
            return Err(NvModStatus::NullHandle);
        }
        let mut map = self.registries.write().unwrap_or_else(|e| e.into_inner());
        if map.remove(&raw).is_some() {
            Ok(())
        } else {
            Err(NvModStatus::NullHandle)
        }
    }

    fn mount_pack_impl(
        &self,
        registry: IconRegistryHandle,
        bytes: &[u8],
    ) -> Result<WireIconPackInfo, NvModStatus> {
        let reg = self.get_registry(registry)?;
        let owned = OwnedIconPack::from_bytes(bytes).map_err(|e| map_pack_error(&e))?;
        let info = to_wire_info(owned.as_pack().info());
        reg.mount_pack(owned);
        Ok(info)
    }

    fn unmount_pack_impl(
        &self,
        registry: IconRegistryHandle,
        prefix: &str,
    ) -> Result<bool, NvModStatus> {
        if !crate::is_valid_segment(prefix) {
            return Err(NvModStatus::InvalidArg);
        }
        let reg = self.get_registry(registry)?;
        Ok(reg.unmount_pack(prefix))
    }

    fn inspect_pack_impl(&self, bytes: &[u8]) -> Result<WireIconPackInfo, NvModStatus> {
        let pack = IconPack::parse(bytes).map_err(|e| map_pack_error(&e))?;
        Ok(to_wire_info(pack.info()))
    }

    fn list_pack_names_impl(
        &self,
        registry: IconRegistryHandle,
        prefix: &str,
    ) -> Result<Vec<String>, NvModStatus> {
        if !crate::is_valid_segment(prefix) {
            return Err(NvModStatus::InvalidArg);
        }
        let reg = self.get_registry(registry)?;
        Ok(reg.list_pack_names(prefix))
    }

    fn resolve_impl(
        &self,
        registry: IconRegistryHandle,
        full_id: &str,
        width: f32,
        height: f32,
        tint_rgba: Option<u32>,
    ) -> Result<Option<ResolvedIconData>, NvModStatus> {
        if crate::split_icon_id(full_id).is_none() {
            return Err(NvModStatus::InvalidArg);
        }
        let reg = self.get_registry(registry)?;
        let Some(resolved) = reg.resolve(full_id) else {
            return Ok(None);
        };
        let eff_w = if width.is_finite() && width > 0.0 {
            width
        } else {
            resolved.picture.view_box.2
        };
        let eff_h = if height.is_finite() && height > 0.0 {
            height
        } else {
            resolved.picture.view_box.3
        };
        let mut svg_words = Vec::new();
        if let Some(words) = resolved.picture.as_words() {
            svg_words.extend_from_slice(words);
        } else if !resolved.picture.write_words(&mut svg_words) {
            return Err(NvModStatus::Codec);
        }
        let tint = tint_rgba.map(rgba_from_u32);
        let inline_svg = resolved.picture.to_inline_svg_html(eff_w, eff_h, tint);
        Ok(Some(ResolvedIconData {
            full_id: full_id.to_owned(),
            width: eff_w,
            height: eff_h,
            flags: resolved.flags.0,
            mirror_rtl: resolved.flags.mirror_rtl(),
            multicolor: resolved.flags.multicolor(),
            svg_words,
            inline_svg,
        }))
    }

    fn suggest_impl(
        &self,
        registry: IconRegistryHandle,
        prefix: &str,
        query: &str,
        limit: u32,
    ) -> Result<Vec<String>, NvModStatus> {
        if !crate::is_valid_segment(prefix) {
            return Err(NvModStatus::InvalidArg);
        }
        let reg = self.get_registry(registry)?;
        Ok(reg.suggest(prefix, query, limit as usize))
    }

    #[cfg(feature = "markup")]
    fn build_pack_impl(&self, input: IconPackBuildInput) -> Result<Vec<u8>, NvModStatus> {
        use crate::{IconFlags, IconPackBuilder};
        use nativeview_svg::SvgPicture;

        let mut builder = IconPackBuilder::new(input.prefix)
            .license_spdx(input.license_spdx)
            .author(input.author)
            .version(input.version)
            .include_names(input.include_names);

        for entry in input.icons {
            let flags = IconFlags(entry.flags);
            if !flags.is_valid() {
                return Err(NvModStatus::InvalidArg);
            }
            let pic = SvgPicture::from_markup(&entry.svg_markup)
                .map_err(|_| NvModStatus::InvalidArg)?;
            builder
                .add_icon(entry.name, &pic, flags)
                .map_err(|_| NvModStatus::InvalidArg)?;
        }
        builder.build().map_err(|_| NvModStatus::InvalidArg)
    }

    #[cfg(not(feature = "markup"))]
    fn build_pack_impl(&self, _input: IconPackBuildInput) -> Result<Vec<u8>, NvModStatus> {
        Err(NvModStatus::Unsupported)
    }

    #[inline]
    fn is_directional_name_impl(&self, name: &str) -> bool {
        crate::is_directional_icon_name(name)
    }

    #[inline]
    fn split_id_impl(&self, full_id: &str) -> Option<IconIdParts> {
        crate::split_icon_id(full_id).map(|(prefix, name)| IconIdParts {
            prefix: prefix.to_owned(),
            name: name.to_owned(),
        })
    }

    fn trim_memory_impl(
        &self,
        registry: IconRegistryHandle,
        level: MemoryPressure,
    ) -> Result<u32, NvModStatus> {
        let reg = self.get_registry(registry)?;
        let outcome = reg.trim_memory(to_memory_pressure_level(level));
        Ok(u32::try_from(outcome.entries_evicted).unwrap_or(u32::MAX))
    }
}

impl IconsHybrid for DirectIconsEngine {
    #[inline]
    fn create_registry(&mut self) -> IconRegistryHandle {
        self.create_registry_impl()
    }

    #[inline]
    fn destroy_registry(&mut self, registry: IconRegistryHandle) -> Result<(), NvModStatus> {
        self.destroy_registry_impl(registry)
    }

    #[inline]
    fn mount_pack(
        &mut self,
        registry: IconRegistryHandle,
        bytes: &[u8],
    ) -> Result<WireIconPackInfo, NvModStatus> {
        self.mount_pack_impl(registry, bytes)
    }

    #[inline]
    fn unmount_pack(
        &mut self,
        registry: IconRegistryHandle,
        prefix: &str,
    ) -> Result<bool, NvModStatus> {
        self.unmount_pack_impl(registry, prefix)
    }

    #[inline]
    fn inspect_pack(&mut self, bytes: &[u8]) -> Result<WireIconPackInfo, NvModStatus> {
        self.inspect_pack_impl(bytes)
    }

    #[inline]
    fn list_pack_names(
        &mut self,
        registry: IconRegistryHandle,
        prefix: &str,
    ) -> Result<Vec<String>, NvModStatus> {
        self.list_pack_names_impl(registry, prefix)
    }

    #[inline]
    fn resolve(
        &mut self,
        registry: IconRegistryHandle,
        full_id: &str,
        width: f32,
        height: f32,
        tint_rgba: Option<u32>,
    ) -> Result<Option<ResolvedIconData>, NvModStatus> {
        self.resolve_impl(registry, full_id, width, height, tint_rgba)
    }

    #[inline]
    fn suggest(
        &mut self,
        registry: IconRegistryHandle,
        prefix: &str,
        query: &str,
        limit: u32,
    ) -> Result<Vec<String>, NvModStatus> {
        self.suggest_impl(registry, prefix, query, limit)
    }

    #[inline]
    fn build_pack(&mut self, input: IconPackBuildInput) -> Result<Vec<u8>, NvModStatus> {
        self.build_pack_impl(input)
    }

    #[inline]
    fn is_directional_name(&mut self, name: &str) -> bool {
        self.is_directional_name_impl(name)
    }

    #[inline]
    fn split_id(&mut self, full_id: &str) -> Option<IconIdParts> {
        self.split_id_impl(full_id)
    }

    #[inline]
    fn trim_memory(
        &mut self,
        registry: IconRegistryHandle,
        level: MemoryPressure,
    ) -> Result<u32, NvModStatus> {
        self.trim_memory_impl(registry, level)
    }
}

impl IconsHybrid for &DirectIconsEngine {
    #[inline]
    fn create_registry(&mut self) -> IconRegistryHandle {
        self.create_registry_impl()
    }

    #[inline]
    fn destroy_registry(&mut self, registry: IconRegistryHandle) -> Result<(), NvModStatus> {
        self.destroy_registry_impl(registry)
    }

    #[inline]
    fn mount_pack(
        &mut self,
        registry: IconRegistryHandle,
        bytes: &[u8],
    ) -> Result<WireIconPackInfo, NvModStatus> {
        self.mount_pack_impl(registry, bytes)
    }

    #[inline]
    fn unmount_pack(
        &mut self,
        registry: IconRegistryHandle,
        prefix: &str,
    ) -> Result<bool, NvModStatus> {
        self.unmount_pack_impl(registry, prefix)
    }

    #[inline]
    fn inspect_pack(&mut self, bytes: &[u8]) -> Result<WireIconPackInfo, NvModStatus> {
        self.inspect_pack_impl(bytes)
    }

    #[inline]
    fn list_pack_names(
        &mut self,
        registry: IconRegistryHandle,
        prefix: &str,
    ) -> Result<Vec<String>, NvModStatus> {
        self.list_pack_names_impl(registry, prefix)
    }

    #[inline]
    fn resolve(
        &mut self,
        registry: IconRegistryHandle,
        full_id: &str,
        width: f32,
        height: f32,
        tint_rgba: Option<u32>,
    ) -> Result<Option<ResolvedIconData>, NvModStatus> {
        self.resolve_impl(registry, full_id, width, height, tint_rgba)
    }

    #[inline]
    fn suggest(
        &mut self,
        registry: IconRegistryHandle,
        prefix: &str,
        query: &str,
        limit: u32,
    ) -> Result<Vec<String>, NvModStatus> {
        self.suggest_impl(registry, prefix, query, limit)
    }

    #[inline]
    fn build_pack(&mut self, input: IconPackBuildInput) -> Result<Vec<u8>, NvModStatus> {
        self.build_pack_impl(input)
    }

    #[inline]
    fn is_directional_name(&mut self, name: &str) -> bool {
        self.is_directional_name_impl(name)
    }

    #[inline]
    fn split_id(&mut self, full_id: &str) -> Option<IconIdParts> {
        self.split_id_impl(full_id)
    }

    #[inline]
    fn trim_memory(
        &mut self,
        registry: IconRegistryHandle,
        level: MemoryPressure,
    ) -> Result<u32, NvModStatus> {
        self.trim_memory_impl(registry, level)
    }
}
