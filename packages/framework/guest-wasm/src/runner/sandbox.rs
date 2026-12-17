//! Static checks on the final Companion guest bytes and bounds used by the JSC rewriter.

use wasmparser::{BinaryReaderError, Encoding, MemoryType, Parser, Payload, TableType, TypeRef};

use crate::error::GuestLoadError;

const WASM_PAGE_BYTES: usize = 65_536;

/// Default fuel budget for `nv_guest_create` and full-tree keyframe/remount renders (500M ops).
pub const DEFAULT_CREATE_FUEL: u64 = 500_000_000;

/// Default fuel budget per `render` / `dispatch` / `tick` / `collect_overrides` /
/// `set_props` / `direct_msg` call (250M ops; large enough for full-page in-app navigation and
/// theme switches on complex apps while still catching runaway loops quickly).
pub const DEFAULT_CALL_FUEL: u64 = 250_000_000;

/// Default linear memory cap (64 MiB).
pub const DEFAULT_MAX_MEMORY_BYTES: usize = 64 * 1024 * 1024;

/// Default Wasmtime epoch watchdog budget for `nv_guest_create` and instantiation (2,000 ms).
pub const DEFAULT_EPOCH_CREATE_MS: u64 = 2_000;

/// Default Wasmtime epoch watchdog budget per guest export call (500 ms).
pub const DEFAULT_EPOCH_CALL_MS: u64 = 500;

/// Absolute upper bound for linear memory cap configurable in developer settings (128 MiB).
pub const MAX_CONFIGURABLE_MEMORY_BYTES: usize = 128 * 1024 * 1024;

/// Default maximum elements per WebAssembly table, including growth.
pub const DEFAULT_MAX_TABLE_ELEMENTS: usize = 16_384;

/// Compute and memory resource caps enforced on every [`super::WasmGuestApp`] instance.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WasmGuestLimits {
    /// Fuel budget for `nv_guest_create`.
    pub create_fuel: u64,
    /// Fuel budget for each subsequent guest export invocation.
    pub call_fuel: u64,
    /// Linear memory byte cap (default 64 MiB, max 128 MiB).
    pub max_memory_bytes: usize,
    /// Maximum elements per WebAssembly table (default 16,384).
    pub max_table_elements: usize,
    /// Injects deterministic WASM fuel-metering instrumentation on the Apple JSC backend
    /// (default `true`). Verified first-party signed bundles may opt out when zero loop
    /// overhead is desired while retaining Memory/Table cap enforcement.
    pub jsc_fuel_instrumentation: bool,
    /// Wasmtime epoch watchdog timeout for instantiation and `nv_guest_create` in milliseconds.
    pub epoch_create_ms: u64,
    /// Wasmtime epoch watchdog timeout per guest export call in milliseconds.
    pub epoch_call_ms: u64,
}

impl Default for WasmGuestLimits {
    fn default() -> Self {
        Self {
            create_fuel: DEFAULT_CREATE_FUEL,
            call_fuel: DEFAULT_CALL_FUEL,
            max_memory_bytes: DEFAULT_MAX_MEMORY_BYTES,
            max_table_elements: DEFAULT_MAX_TABLE_ELEMENTS,
            jsc_fuel_instrumentation: true,
            epoch_create_ms: DEFAULT_EPOCH_CREATE_MS,
            epoch_call_ms: DEFAULT_EPOCH_CALL_MS,
        }
    }
}

impl WasmGuestLimits {
    /// Validates limits against hard sandbox upper bounds.
    pub fn validate(&self) -> Result<(), GuestLoadError> {
        if self.create_fuel == 0 || self.call_fuel == 0 {
            return Err(GuestLoadError::InvalidConfig(
                "fuel budgets must be non-zero".into(),
            ));
        }
        if self.epoch_create_ms == 0 || self.epoch_call_ms == 0 {
            return Err(GuestLoadError::InvalidConfig(
                "epoch watchdog budgets must be non-zero".into(),
            ));
        }
        if self.max_memory_bytes == 0 || self.max_memory_bytes > MAX_CONFIGURABLE_MEMORY_BYTES {
            return Err(GuestLoadError::InvalidConfig(format!(
                "max_memory_bytes ({}) must be in 1..={MAX_CONFIGURABLE_MEMORY_BYTES}",
                self.max_memory_bytes
            )));
        }
        if self.max_table_elements == 0 {
            return Err(GuestLoadError::InvalidConfig(
                "max_table_elements must be non-zero".into(),
            ));
        }
        Ok(())
    }
}

/// Checks a staged WebAssembly module against the default Companion startup resource limits
/// and host import namespace. Engines separately validate and instantiate the module.
pub fn validate_guest_artifact(bytes: &[u8]) -> Result<(), GuestLoadError> {
    validate_guest_artifact_with_limits(bytes, WasmGuestLimits::default())
}

/// Checks a WebAssembly module against explicit [`WasmGuestLimits`] and the `nv_host` import
/// allowlist.
pub(crate) fn validate_guest_artifact_with_limits(
    bytes: &[u8],
    limits: WasmGuestLimits,
) -> Result<(), GuestLoadError> {
    for payload in Parser::new(0).parse_all(bytes) {
        match payload.map_err(compile_error)? {
            Payload::Version {
                encoding: Encoding::Component,
                ..
            } => {
                return Err(GuestLoadError::Compile(
                    "Companion requires a WebAssembly core module".into(),
                ));
            }
            Payload::ImportSection(imports) => {
                for import in imports {
                    let import = import.map_err(compile_error)?;
                    if import.module != "nv_host" || !matches!(import.ty, TypeRef::Func(_)) {
                        return Err(GuestLoadError::Instantiate(format!(
                            "unsupported guest import {}.{} (Companion supplies nv_host functions)",
                            import.module, import.name
                        )));
                    }
                }
            }
            Payload::TableSection(tables) => {
                for table in tables {
                    validate_and_clamp_table(
                        table.map_err(compile_error)?.ty,
                        limits.max_table_elements as u64,
                    )?;
                }
            }
            Payload::MemorySection(memories) => {
                for memory in memories {
                    validate_and_clamp_memory(
                        memory.map_err(compile_error)?,
                        max_memory_pages(limits),
                    )?;
                }
            }
            _ => {}
        }
    }
    Ok(())
}

pub(super) fn max_memory_pages(limits: WasmGuestLimits) -> u64 {
    (limits.max_memory_bytes / WASM_PAGE_BYTES) as u64
}

fn compile_error(err: BinaryReaderError) -> GuestLoadError {
    GuestLoadError::Compile(err.to_string())
}

pub(super) fn validate_and_clamp_memory(
    mut mem: MemoryType,
    max_pages: u64,
) -> Result<MemoryType, GuestLoadError> {
    if mem.initial > max_pages {
        return Err(GuestLoadError::Instantiate(format!(
            "memory initial pages ({}) exceed limit ({})",
            mem.initial, max_pages
        )));
    }
    if let Some(m) = mem.maximum
        && m < mem.initial
    {
        return Err(GuestLoadError::Compile(format!(
            "memory maximum ({m}) is smaller than initial ({})",
            mem.initial
        )));
    }
    mem.maximum = Some(mem.maximum.map_or(max_pages, |m| m.min(max_pages)));
    Ok(mem)
}

pub(super) fn validate_and_clamp_table(
    mut tab: TableType,
    max_elements: u64,
) -> Result<TableType, GuestLoadError> {
    if tab.initial > max_elements {
        return Err(GuestLoadError::Instantiate(format!(
            "table initial elements ({}) exceed limit ({})",
            tab.initial, max_elements
        )));
    }
    if let Some(m) = tab.maximum
        && m < tab.initial
    {
        return Err(GuestLoadError::Compile(format!(
            "table maximum ({m}) is smaller than initial ({})",
            tab.initial
        )));
    }
    tab.maximum = Some(tab.maximum.map_or(max_elements, |m| m.min(max_elements)));
    Ok(tab)
}
