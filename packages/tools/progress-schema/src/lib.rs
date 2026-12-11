//! Shared schema, canonical JSON serializer, derived rollups, and repository-parity validators
//! for `docs/progress.json` and `docs/progress-history.jsonl` (`[INV:progress-ssot-synced]`).
#![cfg_attr(doctest, doc = include_str!("../README.md"))]

mod inventory;
mod loc;
mod model;
mod rollup;
mod validate;
mod validate_history;

use std::fmt;

pub use inventory::{RepoInventory, TrackedModuleInfo, extract_interface_id, is_ident_byte};
pub use loc::{
    COUNTED_SOURCE_ROOTS, count_dir_source_loc, count_repo_source_loc, is_counted_source_file,
};
pub use model::{
    ArchTrap, AreaEntry, AreaKind, Areas, DeferredModule, HistoryEntry, LeafStatus, Level,
    ModuleCategory, ModuleEntry, ProgressDisposition, ProgressDoc, RubricEntry, TrapPosition,
    UiItem, UiMaturity, UiSection, UiStatus, UiTier,
};
pub use rollup::{
    AreaStats, LevelCounts, ProgressRollup, UiTierStats, build_history_entry, format_history_jsonl,
    parse_history_jsonl, parse_progress_json, upsert_history_entry,
};
pub use validate::{ValidationIssue, is_valid_iso_date, validate_progress_doc};
pub use validate_history::{
    validate_doc_history_sync, validate_history_entries, validate_history_jsonl,
};

/// Repository-relative path to the machine-readable progress single source of truth.
pub const PROGRESS_JSON_PATH: &str = "docs/progress.json";

/// Repository-relative path to the append-only progress history log.
pub const PROGRESS_HISTORY_PATH: &str = "docs/progress-history.jsonl";

/// Current `docs/progress.json` schema version.
pub const SCHEMA_VERSION: u32 = 1;

/// Tracked immediate subdirectories under `packages/modules/<id>/` that count as platform leaves.
pub const LEAF_ALLOWLIST: &[&str] = &[
    "android", "apple", "compose", "cxx", "dart", "flutter", "gtk", "linux", "qt", "skia", "tui",
    "web", "windows",
];

/// Tracked immediate subdirectories under `packages/modules/<id>/example/` that count as runnable
/// platform example apps.
pub const EXAMPLE_PLATFORM_ALLOWLIST: &[&str] = &[
    "android", "ios", "linux", "macos", "web", "windows",
];

/// Parse, serialization, or lookup error returned by `nativeview-progress-schema`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SchemaError(pub String);

impl fmt::Display for SchemaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for SchemaError {}
