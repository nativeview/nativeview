//! Safe, typed native-speed plugin host registry (`NvPluginHost`) built directly on NV's
//! modular `nv_get_interface(uint32_t)` C ABI.
//!
//! Supports both dynamic `cdylib` plugins (`load_dynamic` / `hot_swap_dynamic`) and zero-copy
//! in-process `NvGetInterfaceFn` plugins (`register_in_process` / `hot_swap_in_process`) with:
//! - Strict ABI capability verification (`NV_IFACE_SURFACE` mandatory; optional `NV_IFACE_LAYOUT`,
//!   `NV_IFACE_COMPONENT`, `NV_IFACE_DEV`).
//! - Strictly isolated `SurfaceId` allocation per plugin slot.
//! - Crash-safe transactional hot-swap: snapshots old plugin state, validates and instantiates the
//!   replacement plugin BEFORE dropping the old instance, restoring state onto the same isolated
//!   `SurfaceId` — if the new plugin fails ABI checks or returns a null handle, the host stays
//!   alive with the previous plugin untouched.

mod manifest;
mod reload;
mod sandbox;
#[cfg(test)]
mod cascade_tests;
#[cfg(test)]
mod lifecycle_tests;
#[cfg(test)]
mod panic_tests;

pub use manifest::{
    PluginCapabilities, PluginError, PluginId, PluginMetadata, PluginRequirement, PluginSourceKind,
};
pub use reload::NvPluginHost;
pub use sandbox::{NvPluginSlot, PluginSlotMut};
