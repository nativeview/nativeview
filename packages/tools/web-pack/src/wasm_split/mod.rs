//! Pure-Rust multi-chunk WebAssembly splitter (`wasm-split`) for `nativeview-web-pack`.
//!
//! Consumes the single-source `__nv_split_<chunk_id>` export contract from `nativeview-view`:
//! - Discovers every exported function named `__nv_split_<chunk_id>`.
//! - Partitions the module's call/table/data graph into:
//!   1. **Primary** (boot core + split-root trampolines — zero non-boot shared bloat),
//!   2. **Shared multi-route chunks** (deterministic, content-hashed DAG of common chunks for
//!      functions/slots/`.rodata` reachable from `>= min_shared_routes` lazy routes, bounded by
//!      `max_shared_chunks` and `min_shared_bytes`), and
//!   3. **Route-exclusive chunks** (`chunk_<chunk_id>.wasm` with zero code duplication).
//! - Validates Primary, every Shared chunk, and every Secondary route chunk with
//!   `wasmparser::Validator`.

mod bitset;
mod cluster;
mod code_refs;
mod data_emit;
mod emit;
mod graph;
mod graph_helpers;
mod incremental;
mod ops;
mod parse;
mod plan;
mod reloc_parse;
mod shared_emit;
mod table_slots;
pub mod runtime_js;

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};
use wasmparser::{Validator, WasmFeatures};

pub use self::code_refs::attach_code_refs;
pub use self::incremental::{SplitDelta, split_wasm_module_incremental};
pub use self::runtime_js::{
    render_chunk_loader_js, render_chunk_loader_js_full, render_chunk_loader_js_with_deps,
    render_chunk_loader_js_with_sri,
};

/// Canonical WASM export prefix for split view root functions (matches `nativeview-view`).
pub const SPLIT_SYMBOL_PREFIX: &str = "__nv_split_";

/// Canonical filename prefix for emitted WASM split chunks (`chunk_<chunk_id>.<hash>.wasm`).
pub const SPLIT_CHUNK_FILE_PREFIX: &str = "chunk_";

/// Reserved chunk key for the single lazy common chunk (`shared.<hash>.wasm`).
pub const SPLIT_SHARED_CHUNK_ID: &str = "__shared";

/// Reserved chunk key prefix for multi-shared lazy common chunks (`__shared_<8hex>`).
pub const SPLIT_SHARED_CHUNK_PREFIX: &str = "__shared_";

/// Canonical filename stem for the lazy common chunk (`shared.<hash>.wasm`).
pub const SPLIT_SHARED_FILE_STEM: &str = "shared";

/// Import module name used by secondary and shared chunks to bind Primary's memory, table,
/// and symbols.
pub const SPLIT_ENV_MODULE: &str = "__nv_split_env";

/// Import module name (and prefix for multi-shared chunks) used to bind symbols exported by
/// shared WASM chunks.
pub const SPLIT_SHARED_MODULE: &str = "__nv_split_shared";

/// Canonical export/import name for the shared indirect function table.
pub const SPLIT_TABLE_EXPORT: &str = "__indirect_function_table";

/// Canonical export/import name for the shared linear memory.
pub const SPLIT_MEMORY_EXPORT: &str = "memory";

/// Internal Primary export prefix for primary functions imported by secondary/shared chunks.
pub const SPLIT_FN_EXPORT_PREFIX: &str = "__nv_sp_fn_";

/// Internal shared-chunk export prefix for shared functions imported by downstream chunks.
pub const SPLIT_SHARED_FN_EXPORT_PREFIX: &str = "__nv_sp_sh_";

/// Internal Primary export prefix for primary globals imported by secondary/shared chunks.
pub const SPLIT_GLOBAL_EXPORT_PREFIX: &str = "__nv_sp_g_";

/// Default minimum number of lazy routes sharing an item for shared-chunk extraction.
pub const DEFAULT_MIN_SHARED_ROUTES: usize = 2;

/// Default minimum estimated bytes per shared chunk (`0` extracts all eligible shared subsets).
pub const DEFAULT_MIN_SHARED_BYTES: usize = 0;

/// Default HTTP/2 request-fragmentation budget for extracted shared chunks.
pub const DEFAULT_MAX_SHARED_CHUNKS: usize = 8;

pub use nativeview_abi::{MAX_CHUNK_ID_LEN, is_valid_chunk_id};

/// Maps a shared chunk ID (`"__shared"` or `"__shared_<tag>"`) to its WASM import module name
/// (`"__nv_split_shared"` or `"__nv_split_shared_<tag>"`).
#[must_use]
pub fn shared_import_module_name(shared_chunk_id: &str) -> String {
    if shared_chunk_id == SPLIT_SHARED_CHUNK_ID {
        SPLIT_SHARED_MODULE.to_owned()
    } else if let Some(suffix) = shared_chunk_id.strip_prefix(SPLIT_SHARED_CHUNK_PREFIX) {
        format!("{SPLIT_SHARED_MODULE}_{suffix}")
    } else {
        format!("{SPLIT_SHARED_MODULE}_{shared_chunk_id}")
    }
}

/// Maps a shared chunk ID (`"__shared"` or `"__shared_<tag>"`) to its emitted file stem
/// (`"shared"` or `"shared_<tag>"`).
#[must_use]
pub fn shared_file_stem(shared_chunk_id: &str) -> String {
    if shared_chunk_id == SPLIT_SHARED_CHUNK_ID {
        SPLIT_SHARED_FILE_STEM.to_owned()
    } else if let Some(suffix) = shared_chunk_id.strip_prefix(SPLIT_SHARED_CHUNK_PREFIX) {
        format!("{SPLIT_SHARED_FILE_STEM}_{suffix}")
    } else {
        format!("{SPLIT_SHARED_FILE_STEM}_{shared_chunk_id}")
    }
}

/// Configuration controlling shared multi-route WASM chunk extraction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SplitOptions {
    /// Minimum number of distinct lazy routes referencing an item for shared-chunk extraction
    /// (default: `2`; values `< 2` are clamped to `2`).
    pub min_shared_routes: usize,
    /// Minimum estimated code + data bytes a shared subset must reach to warrant a standalone
    /// shared chunk (default: `0`). Smaller subsets are merged into compatible shared chunks; if
    /// total shared bytes stay below this threshold, shared items remain in Primary.
    pub min_shared_bytes: usize,
    /// Maximum number of emitted shared chunks to avoid HTTP/2 request fragmentation
    /// (default: `8`). Set `0` to disable shared-chunk extraction.
    pub max_shared_chunks: usize,
}

impl Default for SplitOptions {
    fn default() -> Self {
        Self {
            min_shared_routes: DEFAULT_MIN_SHARED_ROUTES,
            min_shared_bytes: DEFAULT_MIN_SHARED_BYTES,
            max_shared_chunks: DEFAULT_MAX_SHARED_CHUNKS,
        }
    }
}

/// Error returned by [`split_wasm_module`] and [`split_wasm_module_with_options`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SplitError {
    /// Failed to parse the input WASM binary.
    Parse(String),
    /// A `__nv_split_*` export had an invalid `chunk_id`.
    InvalidChunkId { export_name: String, chunk_id: String },
    /// The input module used a construct not supported by `wasm-split`.
    Unsupported(String),
    /// Cache publication failed.
    Cache(String),
    /// Failed to encode Primary, a Shared chunk, or a Secondary route chunk.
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
                "wasm-split invalid chunk_id '{chunk_id}' from export '{export_name}' (allowed: [a-z0-9_-], 1..={MAX_CHUNK_ID_LEN} bytes, not reserved __shared*)"
            ),
            Self::Unsupported(msg) => write!(f, "wasm-split unsupported module feature: {msg}"),
            Self::Cache(msg) => write!(f, "wasm-split cache error: {msg}"),
            Self::Encode(msg) => write!(f, "wasm-split encode error: {msg}"),
            Self::Validation { target, message } => {
                write!(f, "wasm-split validation failed for {target}: {message}")
            }
        }
    }
}

impl std::error::Error for SplitError {}

/// One emitted lazy secondary route WASM chunk (`chunk_<chunk_id>.wasm`).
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
    /// Number of shared functions imported by this chunk across all shared chunk dependencies.
    pub imported_shared_funcs: usize,
    /// Number of Primary globals imported by this chunk from `"__nv_split_env"`.
    pub imported_primary_globals: usize,
    /// Assigned dispatch slot index in `__indirect_function_table`.
    pub table_slot: u32,
    /// Whether this chunk requires one or more shared chunks to be instantiated before it runs.
    pub depends_on_shared: bool,
    /// Deterministic, topologically ordered shared chunk IDs required before instantiating this
    /// route chunk.
    pub shared_deps: Vec<String>,
}

/// One emitted lazy shared WASM chunk (`shared.wasm` or `shared_<8hex>.wasm`) holding items
/// reachable from `>= min_shared_routes` lazy routes and unreachable from Primary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SharedChunkOutput {
    /// Deterministic content-hashed chunk ID (`"__shared"` or `"__shared_<8hex>"`).
    pub chunk_id: String,
    /// Deterministic 12-hex `xxh64` content hash of `wasm`.
    pub content_hash: String,
    /// Validated shared `.wasm` binary bytes.
    pub wasm: Vec<u8>,
    /// Number of defined functions placed in this shared chunk.
    pub shared_funcs: usize,
    /// Total active linear-memory bytes partitioned out of Primary into this chunk's `DataSection`.
    pub shared_data_bytes: usize,
    /// Number of `elem[0]` table slots populated by this shared chunk.
    pub shared_table_slots: usize,
    /// Number of Primary functions imported by this chunk from `"__nv_split_env"`.
    pub imported_primary_funcs: usize,
    /// Number of upstream shared functions imported by this chunk from earlier DAG shared chunks.
    pub imported_shared_funcs: usize,
    /// Number of Primary globals imported by this chunk from `"__nv_split_env"`.
    pub imported_primary_globals: usize,
    /// Upstream shared chunk IDs required before instantiating this shared chunk (topological order).
    pub shared_deps: Vec<String>,
    /// Sorted route chunk IDs that depend on this shared chunk.
    pub route_users: Vec<String>,
}

/// Serializable metadata describing one shared chunk inside [`SplitChunkManifest`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SharedChunkMeta {
    pub content_hash: String,
    pub wasm_bytes: usize,
    pub shared_funcs: usize,
    pub shared_data_bytes: usize,
    pub shared_table_slots: usize,
    pub shared_deps: Vec<String>,
    pub route_users: Vec<String>,
}

/// Serializable metadata describing one route chunk inside [`SplitChunkManifest`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RouteChunkMeta {
    pub wasm_bytes: usize,
    pub exclusive_funcs: usize,
    pub exclusive_data_bytes: usize,
    pub table_slot: u32,
    pub shared_deps: Vec<String>,
}

/// Deterministic dependency manifest for a split WASM output.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SplitChunkManifest {
    pub shared_order: Vec<String>,
    pub shared_chunks: BTreeMap<String, SharedChunkMeta>,
    pub routes: BTreeMap<String, RouteChunkMeta>,
}

/// Output of splitting a WASM module containing one or more `__nv_split_<chunk_id>` exports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SplitOutput {
    /// Validated rewritten Primary `.wasm` binary bytes.
    pub primary: Vec<u8>,
    /// Single shared chunk when exactly one shared chunk (`"__shared"`) was emitted; `None` when
    /// zero or multiple shared chunks exist (inspect [`Self::shared_chunks`] for all shared chunks).
    pub shared: Option<Box<SharedChunkOutput>>,
    /// All validated lazy shared chunks keyed by deterministic `chunk_id`.
    pub shared_chunks: BTreeMap<String, SharedChunkOutput>,
    /// Topological instantiation order of [`Self::shared_chunks`] (dependencies before dependents).
    pub shared_order: Vec<String>,
    /// Validated lazy secondary route chunks keyed by `chunk_id`.
    pub chunks: BTreeMap<String, SplitChunkOutput>,
    /// Total defined functions in the input module.
    pub total_defined_funcs: usize,
    /// Defined functions remaining in Primary (including trampolines).
    pub primary_defined_funcs: usize,
}

impl SplitOutput {
    /// Builds the deterministic dependency manifest for this split output.
    #[must_use]
    pub fn chunk_manifest(&self) -> SplitChunkManifest {
        let shared_chunks = self
            .shared_chunks
            .iter()
            .map(|(id, sc)| {
                (
                    id.clone(),
                    SharedChunkMeta {
                        content_hash: sc.content_hash.clone(),
                        wasm_bytes: sc.wasm.len(),
                        shared_funcs: sc.shared_funcs,
                        shared_data_bytes: sc.shared_data_bytes,
                        shared_table_slots: sc.shared_table_slots,
                        shared_deps: sc.shared_deps.clone(),
                        route_users: sc.route_users.clone(),
                    },
                )
            })
            .collect();
        let routes = self
            .chunks
            .iter()
            .map(|(id, rc)| {
                (
                    id.clone(),
                    RouteChunkMeta {
                        wasm_bytes: rc.wasm.len(),
                        exclusive_funcs: rc.exclusive_funcs,
                        exclusive_data_bytes: rc.exclusive_data_bytes,
                        table_slot: rc.table_slot,
                        shared_deps: rc.shared_deps.clone(),
                    },
                )
            })
            .collect();
        SplitChunkManifest {
            shared_order: self.shared_order.clone(),
            shared_chunks,
            routes,
        }
    }
}

/// Result of running [`split_wasm_module`] or [`split_wasm_module_with_options`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SplitResult {
    /// Input module contains zero `__nv_split_*` exports (zero-overhead no-op).
    Unsplit,
    /// Input module was split into Primary + optional shared chunks + lazy route chunks.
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

/// Splits a WebAssembly module along `__nv_split_<chunk_id>` export boundaries using
/// [`SplitOptions::default`].
pub fn split_wasm_module(wasm: &[u8]) -> Result<SplitResult, SplitError> {
    split_wasm_module_with_options(wasm, &SplitOptions::default())
}

/// Splits a WebAssembly module along `__nv_split_<chunk_id>` export boundaries using `opts`.
///
/// Returns [`SplitResult::Unsplit`] immediately when no `__nv_split_*` exports are present.
/// Validates Primary, every Shared chunk, and every Secondary route chunk with
/// `wasmparser::Validator` before returning.
pub fn split_wasm_module_with_options(
    wasm: &[u8],
    opts: &SplitOptions,
) -> Result<SplitResult, SplitError> {
    split(wasm, opts, None)
}

fn split(
    wasm: &[u8],
    opts: &SplitOptions,
    cache: Option<&mut incremental::SplitCache<'_>>,
) -> Result<SplitResult, SplitError> {
    let parsed = parse::ParsedModule::parse(wasm)?;
    if parsed.split_roots.is_empty() {
        return Ok(SplitResult::Unsplit);
    }

    let plan = graph::partition_call_graph(&parsed, opts)?;
    emit::emit_split_modules(&parsed, &plan, cache).map(SplitResult::Split)
}

pub(crate) fn clear_split_cache(dir: &std::path::Path) -> Result<(), SplitError> {
    incremental::SplitCache::open(dir).commit(&SplitResult::Unsplit)?;
    Ok(())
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
