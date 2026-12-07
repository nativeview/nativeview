use std::panic::{catch_unwind, AssertUnwindSafe};
#[cfg(not(target_arch = "wasm32"))]
use std::path::Path;

use nativeview_abi::{
    FrameId, NvAppHandle, NvBufferSlice, NvComponentApi, NvDevApi, NvGestureDisposition,
    NvGetInterfaceFn, NvIntrinsicSize, NvLayoutApi, NvMapEntry, NvSizeConstraints,
    NvSurfaceApi, SurfaceId, ValidatedEvents,
};
#[cfg(not(target_arch = "wasm32"))]
use nativeview_engine::loader::{LoaderError, StagedDylib};

use super::manifest::{
    resolve_and_validate_tables, PluginCapabilities, PluginError, PluginId, PluginMetadata,
    PluginRequirement, PluginSourceKind, ResolvedTables,
};

/// Safe RAII wrapper owning one live `nv_get_interface`-compatible plugin instance.
pub struct NvPluginSlot {
    #[cfg(not(target_arch = "wasm32"))]
    staged: Option<StagedDylib>,
    metadata: PluginMetadata,
    surface: NvSurfaceApi,
    layout: Option<NvLayoutApi>,
    component: Option<NvComponentApi>,
    dev: Option<NvDevApi>,
    handle: NvAppHandle,
}

impl NvPluginSlot {
    /// Opens a dynamic library and validates its required ABI interfaces before any surface slot
    /// is allocated.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn open_and_validate_dylib(
        plugin_id: PluginId,
        generation: u64,
        dylib_path: &Path,
        req: PluginRequirement,
    ) -> Result<(StagedDylib, ResolvedTables), PluginError> {
        let staged = StagedDylib::load(
            dylib_path,
            "nv-plugin-host",
            &format!("p{plugin_id}_g{generation}"),
        )
        .map_err(|err| match err {
            LoaderError::Io(io) => PluginError::Io(io.to_string()),
            LoaderError::Load(load) => PluginError::LibraryLoadFailed(load.to_string()),
            LoaderError::MissingEntry(sym) => PluginError::SymbolNotFound(sym.to_string()),
            other => PluginError::LibraryLoadFailed(other.to_string()),
        })?;
        let tables = resolve_and_validate_tables(staged.get_interface(), req)?;
        Ok((staged, tables))
    }

    /// Instantiates a plugin slot from pre-validated ABI tables.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn from_resolved_tables(
        plugin_id: PluginId,
        name: String,
        surface_id: SurfaceId,
        generation: u64,
        tables: ResolvedTables,
        prior_state: Option<&[u8]>,
        source: PluginSourceKind,
        #[cfg(not(target_arch = "wasm32"))] staged: Option<StagedDylib>,
    ) -> Result<Self, PluginError> {
        nativeview_engine::clear_last_ffi_panic();
        let handle = catch_unwind(AssertUnwindSafe(|| {
            // SAFETY: `tables.surface.create` was resolved from a validated NV C-ABI plugin.
            unsafe { (tables.surface.create)(surface_id) }
        }))
        .map_err(|_| PluginError::PluginPanicked("NvSurfaceApi::create".into()))?;

        if let Some(msg) = nativeview_engine::take_last_ffi_panic() {
            if !handle.is_null() {
                let _ = catch_unwind(AssertUnwindSafe(|| {
                    // SAFETY: `handle` was returned by `tables.surface.create` and is destroyed once on error.
                    unsafe { (tables.surface.destroy)(handle) };
                }));
                nativeview_engine::clear_last_ffi_panic();
            }
            return Err(PluginError::PluginPanicked(msg));
        }

        if handle.is_null() {
            return Err(PluginError::NullHandleReturned);
        }

        if let (Some(dev_api), Some(state)) = (tables.dev, prior_state)
            && !state.is_empty()
        {
            nativeview_engine::clear_last_ffi_panic();
            let restore_res = catch_unwind(AssertUnwindSafe(|| {
                // SAFETY: `handle` is live and `state` slice remains valid for the synchronous FFI call.
                unsafe { (dev_api.restore_state)(handle, NvBufferSlice::from_slice(state)) };
            }));
            let ffi_panic = nativeview_engine::take_last_ffi_panic();
            if restore_res.is_err() || ffi_panic.is_some() {
                let _ = catch_unwind(AssertUnwindSafe(|| {
                    // SAFETY: `handle` is live and destroyed once after failed restore.
                    unsafe { (tables.surface.destroy)(handle) };
                }));
                nativeview_engine::clear_last_ffi_panic();
                return Err(PluginError::PluginPanicked(
                    ffi_panic.unwrap_or_else(|| "NvDevApi::restore_state".into()),
                ));
            }
        }

        Ok(Self {
            #[cfg(not(target_arch = "wasm32"))]
            staged,
            metadata: PluginMetadata {
                plugin_id,
                name,
                surface_id,
                generation,
                capabilities: tables.capabilities,
                source,
            },
            surface: tables.surface,
            layout: tables.layout,
            component: tables.component,
            dev: tables.dev,
            handle,
        })
    }

    /// Instantiates an in-process plugin from its `nv_get_interface` entry point.
    pub(super) fn from_in_process(
        plugin_id: PluginId,
        name: String,
        surface_id: SurfaceId,
        generation: u64,
        get_interface: NvGetInterfaceFn,
        req: PluginRequirement,
        prior_state: Option<&[u8]>,
    ) -> Result<Self, PluginError> {
        let tables = resolve_and_validate_tables(get_interface, req)?;
        Self::from_resolved_tables(
            plugin_id,
            name,
            surface_id,
            generation,
            tables,
            prior_state,
            PluginSourceKind::InProcess,
            #[cfg(not(target_arch = "wasm32"))]
            None,
        )
    }

    /// Loads a compiled dynamic library (`cdylib`) using `nativeview_engine::loader::StagedDylib`.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn from_dylib(
        plugin_id: PluginId,
        name: String,
        surface_id: SurfaceId,
        generation: u64,
        dylib_path: &Path,
        req: PluginRequirement,
        prior_state: Option<&[u8]>,
    ) -> Result<Self, PluginError> {
        let (staged, tables) =
            Self::open_and_validate_dylib(plugin_id, generation, dylib_path, req)?;
        Self::from_resolved_tables(
            plugin_id,
            name,
            surface_id,
            generation,
            tables,
            prior_state,
            PluginSourceKind::DynamicLibrary(dylib_path.to_path_buf()),
            Some(staged),
        )
    }

    #[cfg(test)]
    pub(super) fn set_generation_for_test(&mut self, generation: u64) {
        self.metadata.generation = generation;
    }

    /// Borrows this plugin slot's immutable [`PluginMetadata`].
    pub fn metadata(&self) -> &PluginMetadata {
        &self.metadata
    }

    /// Returns this slot's unique [`PluginId`].
    pub fn plugin_id(&self) -> PluginId {
        self.metadata.plugin_id
    }

    /// Returns the orchestrated [`SurfaceId`] owned by this plugin.
    pub fn surface_id(&self) -> SurfaceId {
        self.metadata.surface_id
    }

    /// Returns the current hot-swap generation counter of this slot.
    pub fn generation(&self) -> u64 {
        self.metadata.generation
    }

    /// Returns the probed C-ABI [`PluginCapabilities`] of this slot.
    pub fn capabilities(&self) -> PluginCapabilities {
        self.metadata.capabilities
    }

    /// Renders one frame, borrowing the plugin's binary `CommandBuffer` slice zero-copy.
    pub(super) fn render(&mut self, frame_id: FrameId) -> Result<&[u8], PluginError> {
        nativeview_engine::clear_last_ffi_panic();
        let slice = catch_unwind(AssertUnwindSafe(|| {
            // SAFETY: `self.handle` is live and belongs to this plugin slot.
            unsafe { (self.surface.render)(self.handle, frame_id) }
        }))
        .map_err(|_| PluginError::PluginPanicked("NvSurfaceApi::render".into()))?;
        if let Some(msg) = nativeview_engine::take_last_ffi_panic() {
            return Err(PluginError::PluginPanicked(msg));
        }
        // SAFETY: Returned frame slice remains valid until the next `&mut self` call on this slot.
        Ok(unsafe { slice.as_slice() })
    }

    /// Dispatches ingress-validated FFI events (`NvEventBatch`) into the plugin.
    pub(super) fn dispatch_events(
        &mut self,
        events: ValidatedEvents<'_>,
    ) -> Result<nativeview_abi::DispatchResult, PluginError> {
        nativeview_engine::clear_last_ffi_panic();
        let handled = catch_unwind(AssertUnwindSafe(|| {
            // SAFETY: `self.handle` is live and `events` remains valid for the synchronous FFI call.
            unsafe { (self.surface.dispatch_events)(self.handle, events.as_raw_batch()) }
        }))
        .map_err(|_| PluginError::PluginPanicked("NvSurfaceApi::dispatch_events".into()))?;
        if let Some(msg) = nativeview_engine::take_last_ffi_panic() {
            return Err(PluginError::PluginPanicked(msg));
        }
        Ok(nativeview_abi::DispatchResult::from_bits_truncate(handled))
    }

    /// Queries intrinsic size via `NV_IFACE_LAYOUT` if exported.
    pub(super) fn measure(&mut self, constraints: NvSizeConstraints) -> Option<NvIntrinsicSize> {
        let api = self.layout?;
        nativeview_engine::clear_last_ffi_panic();
        let res = catch_unwind(AssertUnwindSafe(|| {
            // SAFETY: `self.handle` is live and `api` came from the same loaded plugin.
            unsafe { (api.measure)(self.handle, constraints) }
        }))
        .ok()?;
        if nativeview_engine::take_last_ffi_panic().is_some() {
            return None;
        }
        Some(res)
    }

    /// Queries gesture disposition via `NV_IFACE_LAYOUT` if exported.
    pub(super) fn hit_test(&mut self, x: f32, y: f32, pointer_phase: u8) -> NvGestureDisposition {
        let Some(api) = self.layout else {
            return NvGestureDisposition::PassThrough;
        };
        nativeview_engine::clear_last_ffi_panic();
        match catch_unwind(AssertUnwindSafe(|| {
            // SAFETY: `self.handle` is live and `api` came from the same loaded plugin.
            unsafe { (api.hit_test)(self.handle, x, y, pointer_phase) }
        })) {
            Ok(code) if nativeview_engine::take_last_ffi_panic().is_none() => {
                NvGestureDisposition::from_u8(code)
            }
            _ => {
                nativeview_engine::clear_last_ffi_panic();
                NvGestureDisposition::PassThrough
            }
        }
    }

    /// Updates plugin props via direct structured `NvMapEntry` slice (`NV_IFACE_COMPONENT`).
    pub(super) fn set_props(&mut self, entries: &[NvMapEntry]) -> Result<bool, PluginError> {
        let Some(api) = self.component else {
            return Err(PluginError::UnsupportedCapability("NV_IFACE_COMPONENT"));
        };
        nativeview_engine::clear_last_ffi_panic();
        let changed = catch_unwind(AssertUnwindSafe(|| {
            // SAFETY: `self.handle` is live and `entries` remains valid for the synchronous FFI call.
            unsafe {
                (api.set_props)(
                    self.handle,
                    entries.as_ptr(),
                    entries.len().min(u32::MAX as usize) as u32,
                )
            }
        }))
        .map_err(|_| PluginError::PluginPanicked("NvComponentApi::set_props".into()))?;
        if let Some(msg) = nativeview_engine::take_last_ffi_panic() {
            return Err(PluginError::PluginPanicked(msg));
        }
        Ok(changed != 0)
    }

    /// Drains component-emitted outbound events via `NV_IFACE_COMPONENT` if exported, returning
    /// an ingress-validated zero-copy [`ValidatedEvents`] view.
    pub(super) fn drain_emitted_events(&mut self) -> ValidatedEvents<'_> {
        let Some(api) = self.component else {
            return ValidatedEvents::EMPTY;
        };
        nativeview_engine::clear_last_ffi_panic();
        match catch_unwind(AssertUnwindSafe(|| {
            // SAFETY: `self.handle` is live and `api` came from the same loaded plugin.
            unsafe { (api.drain_emitted_events)(self.handle) }
        })) {
            Ok(batch) if nativeview_engine::take_last_ffi_panic().is_none() => {
                // SAFETY: Borrowed batch remains valid until the next `&mut self` call on this slot.
                unsafe { ValidatedEvents::from_raw(batch) }
            }
            _ => {
                nativeview_engine::clear_last_ffi_panic();
                ValidatedEvents::EMPTY
            }
        }
    }

    /// Forwards one binary `NV_HOT_PATCH` Tier-1 hot-patch frame via `NV_IFACE_DEV` if exported.
    pub(super) fn apply_hot_patch(&mut self, patch: &[u8]) -> bool {
        let Some(api) = self.dev else {
            return false;
        };
        nativeview_engine::clear_last_ffi_panic();
        let res = catch_unwind(AssertUnwindSafe(|| {
            // SAFETY: `self.handle` is live and `patch` stays valid for the synchronous FFI call.
            unsafe {
                (api.apply_hot_patch)(self.handle, NvBufferSlice::from_slice(patch)) != 0
            }
        }))
        .unwrap_or(false);
        if nativeview_engine::take_last_ffi_panic().is_some() {
            return false;
        }
        res
    }

    /// Snapshots plugin state via `NV_IFACE_DEV` if exported.
    pub(super) fn snapshot_state(&mut self) -> Vec<u8> {
        let Some(api) = self.dev else {
            return Vec::new();
        };
        nativeview_engine::clear_last_ffi_panic();
        match catch_unwind(AssertUnwindSafe(|| {
            // SAFETY: `self.handle` is live and `api` came from the same loaded plugin.
            unsafe { (api.snapshot_state)(self.handle) }
        })) {
            Ok(slice) if nativeview_engine::take_last_ffi_panic().is_none() => {
                // SAFETY: Snapshot buffer stays valid during this call and is copied immediately.
                unsafe { slice.as_slice().to_vec() }
            }
            _ => {
                nativeview_engine::clear_last_ffi_panic();
                Vec::new()
            }
        }
    }

    /// Restores plugin state via `NV_IFACE_DEV` if exported.
    pub(super) fn restore_state(&mut self, state: &[u8]) -> bool {
        let Some(api) = self.dev else {
            return false;
        };
        nativeview_engine::clear_last_ffi_panic();
        let ok = catch_unwind(AssertUnwindSafe(|| {
            // SAFETY: `self.handle` is live and `state` stays valid for the synchronous FFI call.
            unsafe { (api.restore_state)(self.handle, NvBufferSlice::from_slice(state)) };
        }))
        .is_ok();
        ok && nativeview_engine::take_last_ffi_panic().is_none()
    }
}

/// Sealed mutable borrow guard over a mounted [`NvPluginSlot`] owned by [`crate::InteropRuntime`].
///
/// Exposes every read/write plugin operation (`render`, `dispatch_events`, `measure`, `hit_test`,
/// `set_props`, `drain_emitted_events`, `apply_hot_patch`, `snapshot_state`, `restore_state`)
/// while preventing external code from calling `std::mem::swap` / `std::mem::replace` on the
/// underlying [`NvPluginSlot`] and corrupting `NvPluginHost`'s `name_index`/`surface_index`.
pub struct PluginSlotMut<'a>(&'a mut NvPluginSlot);

impl<'a> PluginSlotMut<'a> {
    #[inline(always)]
    pub(crate) fn new(slot: &'a mut NvPluginSlot) -> Self {
        Self(slot)
    }

    #[cfg(test)]
    pub(super) fn set_generation_for_test(&mut self, generation: u64) {
        self.0.set_generation_for_test(generation);
    }

    /// Renders one frame, borrowing the plugin's binary `CommandBuffer` slice zero-copy.
    #[inline]
    pub fn render(&mut self, frame_id: FrameId) -> Result<&[u8], PluginError> {
        self.0.render(frame_id)
    }

    /// Dispatches ingress-validated FFI events (`NvEventBatch`) into the plugin. The result keeps
    /// the plugin's close request: the host owning the scene the plugin renders into routes it
    /// with `LaidOutScene::try_dispatch_routing_close_request(events, batch, |ev| slot.dispatch_events(ev))`
    /// ([INV:close-request-single-path]).
    #[inline]
    pub fn dispatch_events(
        &mut self,
        events: ValidatedEvents<'_>,
    ) -> Result<nativeview_abi::DispatchResult, PluginError> {
        self.0.dispatch_events(events)
    }

    /// Queries intrinsic size via `NV_IFACE_LAYOUT` if exported.
    #[inline]
    pub fn measure(&mut self, constraints: NvSizeConstraints) -> Option<NvIntrinsicSize> {
        self.0.measure(constraints)
    }

    /// Queries gesture disposition via `NV_IFACE_LAYOUT` if exported.
    #[inline]
    pub fn hit_test(&mut self, x: f32, y: f32, pointer_phase: u8) -> NvGestureDisposition {
        self.0.hit_test(x, y, pointer_phase)
    }

    /// Updates plugin props via direct structured `NvMapEntry` slice (`NV_IFACE_COMPONENT`).
    #[inline]
    pub fn set_props(&mut self, entries: &[NvMapEntry]) -> Result<bool, PluginError> {
        self.0.set_props(entries)
    }

    /// Drains component-emitted outbound events via `NV_IFACE_COMPONENT` if exported.
    #[inline]
    pub fn drain_emitted_events(&mut self) -> ValidatedEvents<'_> {
        self.0.drain_emitted_events()
    }

    /// Forwards one binary `NV_HOT_PATCH` Tier-1 hot-patch frame via `NV_IFACE_DEV` if exported.
    #[inline]
    pub fn apply_hot_patch(&mut self, patch: &[u8]) -> bool {
        self.0.apply_hot_patch(patch)
    }

    /// Snapshots plugin state via `NV_IFACE_DEV` if exported.
    #[inline]
    pub fn snapshot_state(&mut self) -> Vec<u8> {
        self.0.snapshot_state()
    }

    /// Restores plugin state via `NV_IFACE_DEV` if exported.
    #[inline]
    pub fn restore_state(&mut self, state: &[u8]) -> bool {
        self.0.restore_state(state)
    }
}

impl std::ops::Deref for PluginSlotMut<'_> {
    type Target = NvPluginSlot;

    #[inline(always)]
    fn deref(&self) -> &Self::Target {
        self.0
    }
}

impl Drop for NvPluginSlot {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            nativeview_engine::clear_last_ffi_panic();
            let _ = catch_unwind(AssertUnwindSafe(|| {
                // SAFETY: `self.handle` is live and destroyed once before unloading `staged`.
                unsafe { (self.surface.destroy)(self.handle) };
            }));
            nativeview_engine::clear_last_ffi_panic();
            self.handle = std::ptr::null_mut();
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            drop(self.staged.take());
        }
    }
}
