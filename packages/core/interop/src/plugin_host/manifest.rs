use std::fmt;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;

use nativeview_abi::{
    query_interface, query_interface_prefix, InterfaceId, NvComponentApi, NvDevApi,
    NvGetInterfaceFn, NvLayoutApi, NvSurfaceApi, SurfaceId, NV_IFACE_COMPONENT, NV_IFACE_DEV,
    NV_IFACE_LAYOUT, NV_IFACE_SURFACE,
};

use crate::error::InteropError;

/// Unique handle identifying a mounted plugin inside [`super::NvPluginHost`].
pub type PluginId = u32;

/// Probed ABI capability bitmap discovered via `nv_get_interface(uint32_t)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PluginCapabilities {
    /// Exposes the required `NV_IFACE_SURFACE` interface.
    pub surface: bool,
    /// Exposes the optional `NV_IFACE_LAYOUT` interface.
    pub layout: bool,
    /// Exposes the optional `NV_IFACE_COMPONENT` interface.
    pub component: bool,
    /// Exposes the optional `NV_IFACE_DEV` hot-reload/snapshot interface.
    pub dev: bool,
    /// Supports direct validated event batches.
    pub direct_events: bool,
    /// Supports direct map-entry prop updates.
    pub direct_props: bool,
}

/// Optional interface requirements enforced when mounting or hot-swapping a plugin.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PluginRequirement {
    /// Rejects plugins that do not export `NV_IFACE_LAYOUT`.
    pub require_layout: bool,
    /// Rejects plugins that do not export `NV_IFACE_COMPONENT`.
    pub require_component: bool,
    /// Rejects plugins that do not export `NV_IFACE_DEV`.
    pub require_dev: bool,
}

impl PluginRequirement {
    /// Only the core `NV_IFACE_SURFACE` interface is required.
    pub const SURFACE_ONLY: Self = Self {
        require_layout: false,
        require_component: false,
        require_dev: false,
    };

    /// Requires both `NV_IFACE_SURFACE` and `NV_IFACE_COMPONENT` (for prop-driven plugins).
    pub const EMBEDDED_COMPONENT: Self = Self {
        require_layout: false,
        require_component: true,
        require_dev: false,
    };
}

/// Describes how a plugin slot was loaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PluginSourceKind {
    /// Linked directly in-process via a function pointer.
    InProcess,
    /// Dynamically staged and loaded from a `cdylib` file on disk.
    DynamicLibrary(PathBuf),
}

/// Immutable descriptor of a mounted plugin slot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginMetadata {
    /// Unique identifier assigned by [`super::NvPluginHost`].
    pub plugin_id: PluginId,
    /// Human-readable unique plugin name.
    pub name: String,
    /// Orchestrated surface owned by this plugin.
    pub surface_id: SurfaceId,
    /// Current hot-swap generation counter.
    pub generation: u64,
    /// Probed C-ABI interface capability flags.
    pub capabilities: PluginCapabilities,
    /// How this plugin module was loaded.
    pub source: PluginSourceKind,
}

/// Errors produced by [`super::NvPluginHost`] and [`super::NvPluginSlot`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PluginError {
    /// Plugin did not export the mandatory `NV_IFACE_SURFACE` vtable.
    MissingSurfaceInterface,
    /// Plugin omitted an interface required by [`PluginRequirement`].
    MissingRequiredInterface {
        /// Human-readable interface name.
        interface_name: &'static str,
        /// Numeric ABI interface identifier.
        interface_id: InterfaceId,
    },
    /// Plugin's `NvSurfaceApi::create` returned a null handle.
    NullHandleReturned,
    /// No free generational surface slots remained.
    SurfaceSlotsExhausted,
    /// Plugin's surface was already destroyed before a hot-swap or operation.
    SurfaceNotLive(SurfaceId),
    /// Failed to register a surface for the plugin.
    SurfaceAllocationFailed(String),
    /// Exhausted monotonic `PluginId` space.
    PluginIdsExhausted,
    /// Exhausted monotonic plugin generation counter.
    GenerationExhausted(PluginId),
    /// No mounted plugin matches the requested [`PluginId`].
    PluginNotFound(PluginId),
    /// Another mounted plugin already registered the same name.
    DuplicatePluginName(String),
    /// Supplied plugin name was empty or invalid.
    InvalidPluginName(String),
    /// Operation required an optional capability not exported by this plugin.
    UnsupportedCapability(&'static str),
    /// OS dynamic loader failed to load the plugin `cdylib`.
    LibraryLoadFailed(String),
    /// Required `nv_get_interface` symbol was not found in the library.
    SymbolNotFound(String),
    /// Filesystem I/O error while staging a dynamic plugin.
    Io(String),
    /// Plugin panicked across the FFI boundary (caught by the sandbox).
    PluginPanicked(String),
}

impl fmt::Display for PluginError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingSurfaceInterface => {
                f.write_str("plugin did not export required NV_IFACE_SURFACE (8)")
            }
            Self::MissingRequiredInterface {
                interface_name,
                interface_id,
            } => write!(
                f,
                "plugin missing required interface {interface_name} ({})",
                interface_id.raw()
            ),
            Self::NullHandleReturned => {
                f.write_str("plugin NvSurfaceApi::create returned a null handle")
            }
            Self::SurfaceSlotsExhausted => {
                f.write_str("plugin host exhausted all generational surface slots")
            }
            Self::SurfaceNotLive(id) => {
                write!(f, "plugin surface {id} is no longer live in SurfaceOrchestrator")
            }
            Self::SurfaceAllocationFailed(msg) => {
                write!(f, "plugin surface operation failed: {msg}")
            }
            Self::PluginIdsExhausted => f.write_str("plugin host exhausted 32-bit plugin IDs"),
            Self::GenerationExhausted(id) => {
                write!(f, "plugin {id} exhausted 64-bit hot-swap generations")
            }
            Self::PluginNotFound(id) => write!(f, "plugin {id} not found"),
            Self::DuplicatePluginName(name) => write!(f, "plugin '{name}' is already registered"),
            Self::InvalidPluginName(name) => write!(f, "invalid plugin name: '{name}'"),
            Self::UnsupportedCapability(cap) => write!(f, "plugin does not support '{cap}'"),
            Self::LibraryLoadFailed(msg) => write!(f, "failed to load plugin library: {msg}"),
            Self::SymbolNotFound(msg) => write!(f, "missing nv_get_interface symbol: {msg}"),
            Self::Io(msg) => write!(f, "plugin I/O error: {msg}"),
            Self::PluginPanicked(msg) => write!(f, "plugin panicked across ABI boundary: {msg}"),
        }
    }
}

impl std::error::Error for PluginError {}

impl From<PluginError> for InteropError {
    fn from(err: PluginError) -> Self {
        Self::Plugin(err.to_string())
    }
}

/// Resolved function-pointer table set for one loaded plugin.
pub(super) struct ResolvedTables {
    pub(super) surface: NvSurfaceApi,
    pub(super) layout: Option<NvLayoutApi>,
    pub(super) component: Option<NvComponentApi>,
    pub(super) dev: Option<NvDevApi>,
    pub(super) capabilities: PluginCapabilities,
}

pub(super) fn resolve_and_validate_tables(
    get_iface: NvGetInterfaceFn,
    req: PluginRequirement,
) -> Result<ResolvedTables, PluginError> {
    let surface = catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: `get_iface` is a valid NV C-ABI interface resolver returning a static vtable or null.
        unsafe {
            query_interface_prefix::<NvSurfaceApi>(
                get_iface,
                NV_IFACE_SURFACE,
                NvSurfaceApi::REQUIRED_SLOTS,
            )
        }
    }))
    .map_err(|_| PluginError::PluginPanicked("nv_get_interface(NV_IFACE_SURFACE)".into()))?
    .ok_or(PluginError::MissingSurfaceInterface)?;

    let layout = catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: `get_iface` is a valid NV C-ABI interface resolver.
        unsafe { query_interface::<NvLayoutApi>(get_iface, NV_IFACE_LAYOUT) }
    }))
    .map_err(|_| PluginError::PluginPanicked("nv_get_interface(NV_IFACE_LAYOUT)".into()))?;
    if req.require_layout && layout.is_none() {
        return Err(PluginError::MissingRequiredInterface {
            interface_name: "NV_IFACE_LAYOUT",
            interface_id: NV_IFACE_LAYOUT,
        });
    }

    let component = catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: `get_iface` is a valid NV C-ABI interface resolver.
        unsafe { query_interface::<NvComponentApi>(get_iface, NV_IFACE_COMPONENT) }
    }))
    .map_err(|_| PluginError::PluginPanicked("nv_get_interface(NV_IFACE_COMPONENT)".into()))?;
    if req.require_component && component.is_none() {
        return Err(PluginError::MissingRequiredInterface {
            interface_name: "NV_IFACE_COMPONENT",
            interface_id: NV_IFACE_COMPONENT,
        });
    }

    let dev = catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: `get_iface` is a valid NV C-ABI interface resolver.
        unsafe { query_interface::<NvDevApi>(get_iface, NV_IFACE_DEV) }
    }))
    .map_err(|_| PluginError::PluginPanicked("nv_get_interface(NV_IFACE_DEV)".into()))?;
    if req.require_dev && dev.is_none() {
        return Err(PluginError::MissingRequiredInterface {
            interface_name: "NV_IFACE_DEV",
            interface_id: NV_IFACE_DEV,
        });
    }

    let capabilities = PluginCapabilities {
        surface: true,
        layout: layout.is_some(),
        component: component.is_some(),
        dev: dev.is_some(),
        direct_events: true,
        direct_props: component.is_some(),
    };

    Ok(ResolvedTables {
        surface,
        layout,
        component,
        dev,
        capabilities,
    })
}
