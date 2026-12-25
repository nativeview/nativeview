//! Pure-Rust multi-chunk WebAssembly splitter (`wasm-split`) for `nativeview-web-pack`.
//!
//! Consumes the single-source `__nv_split_<chunk_id>` export contract from `nativeview-view`:
//! - Discovers every exported function named `__nv_split_<chunk_id>`.
//! - Partitions the module's call graph so each split chunk receives ONLY functions exclusively
//!   reachable from its split root (zero code duplication with Primary or sibling chunks).
//! - Rewrites Primary to export `memory`, `__indirect_function_table` (grown with 1 dispatch slot
//!   per chunk), and only the primary functions/globals referenced by secondary chunks, replacing
//!   each `__nv_split_<chunk_id>` body with a `call_indirect` trampoline.
//! - Emits each lazy `chunk_<chunk_id>.wasm` importing `memory`, `__indirect_function_table`, and
//!   needed primary symbols from `"__nv_split_env"`, with an active element segment that registers
//!   the real split root into its table slot on instantiation.
//! - Validates Primary and every Secondary chunk with `wasmparser::Validator`.

mod code_refs;
mod data_emit;
mod emit;
mod graph;
mod graph_helpers;
mod ops;
mod parse;
mod reloc_parse;
mod shared_emit;
mod table_slots;
pub mod runtime_js;

use std::collections::BTreeMap;
use std::fmt;

use wasmparser::{Validator, WasmFeatures};

pub use self::code_refs::attach_code_refs;
pub use self::runtime_js::{
    render_chunk_loader_js, render_chunk_loader_js_full, render_chunk_loader_js_with_sri,
};

/// Canonical WASM export prefix for split view root functions (matches `nativeview-view`).
pub const SPLIT_SYMBOL_PREFIX: &str = "__nv_split_";

/// Canonical filename prefix for emitted WASM split chunks (`chunk_<chunk_id>.<hash>.wasm`).
pub const SPLIT_CHUNK_FILE_PREFIX: &str = "chunk_";

/// Reserved chunk key for the lazy common chunk (`shared.<hash>.wasm`) holding items reachable
/// from `>= 2` lazy chunks and `0` Primary roots.
pub const SPLIT_SHARED_CHUNK_ID: &str = "__shared";

/// Canonical filename stem for the lazy common chunk (`shared.<hash>.wasm`).
pub const SPLIT_SHARED_FILE_STEM: &str = "shared";

/// Import module name used by secondary chunks and `shared.wasm` to bind Primary's memory, table,
/// and symbols.
pub const SPLIT_ENV_MODULE: &str = "__nv_split_env";

/// Import module name used by secondary chunks to bind symbols exported by `shared.wasm`.
pub const SPLIT_SHARED_MODULE: &str = "__nv_split_shared";

/// Canonical export/import name for the shared indirect function table.
pub const SPLIT_TABLE_EXPORT: &str = "__indirect_function_table";

/// Canonical export/import name for the shared linear memory.
pub const SPLIT_MEMORY_EXPORT: &str = "memory";

/// Internal Primary export prefix for primary functions imported by secondary/shared chunks.
pub const SPLIT_FN_EXPORT_PREFIX: &str = "__nv_sp_fn_";

/// Internal `shared.wasm` export prefix for shared functions imported by secondary chunks.
pub const SPLIT_SHARED_FN_EXPORT_PREFIX: &str = "__nv_sp_sh_";

/// Internal Primary export prefix for primary globals imported by secondary/shared chunks.
pub const SPLIT_GLOBAL_EXPORT_PREFIX: &str = "__nv_sp_g_";

pub use nativeview_abi::{is_valid_chunk_id, MAX_CHUNK_ID_LEN};

/// Error returned by [`split_wasm_module`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SplitError {
    /// Failed to parse the input WASM binary.
    Parse(String),
    /// A `__nv_split_*` export had an invalid `chunk_id`.
    InvalidChunkId { export_name: String, chunk_id: String },
    /// The input module used a construct not supported by `wasm-split`.
    Unsupported(String),
    /// Failed to encode Primary or a Secondary chunk.
    Encode(String),
    /// `wasmparser::Validator` rejected an emitted module.
    Validation { target: String, message: String },
}

impl fmt::Display for SplitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Parse(msg) => write!(f, "wasm-split parse error: {msg}"),
            Self::InvalidChunkId {
                export_name,
                chunk_id,
            } => write!(
                f,
                "wasm-split invalid chunk_id '{chunk_id}' from export '{export_name}' (allowed: [a-z0-9_-], 1..={MAX_CHUNK_ID_LEN} bytes)"
            ),
            Self::Unsupported(msg) => write!(f, "wasm-split unsupported module feature: {msg}"),
            Self::Encode(msg) => write!(f, "wasm-split encode error: {msg}"),
            Self::Validation { target, message } => {
                write!(f, "wasm-split validation failed for {target}: {message}")
            }
        }
    }
}

impl std::error::Error for SplitError {}

/// One emitted lazy secondary WASM chunk (`chunk_<chunk_id>.wasm`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SplitChunkOutput {
    /// Canonical `chunk_id` (e.g. `"alpha"`).
    pub chunk_id: String,
    /// Validated secondary `.wasm` binary bytes.
    pub wasm: Vec<u8>,
    /// Number of defined functions placed exclusively in this chunk (including the split root).
    pub exclusive_funcs: usize,
    /// Total active linear-memory bytes partitioned out of Primary into this chunk's `DataSection`.
    pub exclusive_data_bytes: usize,
    /// Number of Primary functions imported by this chunk from `"__nv_split_env"`.
    pub imported_primary_funcs: usize,
    /// Number of shared functions imported by this chunk from `"__nv_split_shared"`.
    pub imported_shared_funcs: usize,
    /// Number of Primary globals imported by this chunk from `"__nv_split_env"`.
    pub imported_primary_globals: usize,
    /// Assigned dispatch slot index in `__indirect_function_table`.
    pub table_slot: u32,
    /// Whether this chunk requires `shared.wasm` to be instantiated before it runs (due to
    /// shared function imports, shared `.rodata`, or shared `elem[0]` table slots).
    pub depends_on_shared: bool,
}

/// Emitted lazy common WASM chunk (`shared.wasm`) holding items reachable from `>= 2` lazy chunks
/// and unreachable from Primary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SharedChunkOutput {
    /// Validated `shared.wasm` binary bytes.
    pub wasm: Vec<u8>,
    /// Number of defined functions placed in `shared.wasm`.
    pub shared_funcs: usize,
    /// Total active linear-memory bytes partitioned out of Primary into `shared.wasm`'s `DataSection`.
    pub shared_data_bytes: usize,
    /// Number of `elem[0]` table slots populated by `shared.wasm`.
    pub shared_table_slots: usize,
    /// Number of Primary functions imported by `shared.wasm` from `"__nv_split_env"`.
    pub imported_primary_funcs: usize,
    /// Number of Primary globals imported by `shared.wasm` from `"__nv_split_env"`.
    pub imported_primary_globals: usize,
}

/// Output of splitting a WASM module containing one or more `__nv_split_<chunk_id>` exports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SplitOutput {
    /// Validated rewritten Primary `.wasm` binary bytes.
    pub primary: Vec<u8>,
    /// Optional validated lazy common chunk (`shared.wasm`) for items shared by `>= 2` lazy chunks
    /// and unreachable from Primary. `None` when no such items exist.
    pub shared: Option<SharedChunkOutput>,
    /// Validated lazy secondary chunks keyed by `chunk_id`.
    pub chunks: BTreeMap<String, SplitChunkOutput>,
    /// Total defined functions in the input module.
    pub total_defined_funcs: usize,
    /// Defined functions remaining in Primary (including trampolines).
    pub primary_defined_funcs: usize,
}

/// Result of running [`split_wasm_module`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SplitResult {
    /// Input module contains zero `__nv_split_*` exports (zero-overhead no-op).
    Unsplit,
    /// Input module was split into Primary + one or more lazy secondary chunks.
    Split(SplitOutput),
}

/// Fast byte-level pre-check returning `false` when `wasm` cannot possibly contain any
/// `__nv_split_*` export symbol (allowing callers to skip WASM parsing completely).
#[inline]
#[must_use]
pub fn may_contain_split_exports(wasm: &[u8]) -> bool {
    let needle = SPLIT_SYMBOL_PREFIX.as_bytes();
    wasm.windows(needle.len()).any(|w| w == needle)
}

/// Splits a WebAssembly module along `__nv_split_<chunk_id>` export boundaries.
///
/// Returns [`SplitResult::Unsplit`] immediately when no `__nv_split_*` exports are present.
/// Validates Primary and every Secondary chunk with `wasmparser::Validator` before returning.
pub fn split_wasm_module(wasm: &[u8]) -> Result<SplitResult, SplitError> {
    let parsed = parse::ParsedModule::parse(wasm)?;
    if parsed.split_roots.is_empty() {
        return Ok(SplitResult::Unsplit);
    }

    let plan = graph::partition_call_graph(&parsed)?;
    let output = emit::emit_split_modules(&parsed, &plan)?;

    validate_wasm_bytes("primary", &output.primary)?;
    if let Some(ref shared) = output.shared {
        validate_wasm_bytes(SPLIT_SHARED_FILE_STEM, &shared.wasm)?;
    }
    for (chunk_id, chunk) in &output.chunks {
        validate_wasm_bytes(&format!("{SPLIT_CHUNK_FILE_PREFIX}{chunk_id}"), &chunk.wasm)?;
    }

    Ok(SplitResult::Split(output))
}

fn validate_wasm_bytes(target: &str, bytes: &[u8]) -> Result<(), SplitError> {
    let mut validator = Validator::new_with_features(WasmFeatures::default());
    validator
        .validate_all(bytes)
        .map_err(|e| SplitError::Validation {
            target: target.to_owned(),
            message: e.to_string(),
        })?;
    Ok(())
}
