//! Shrink-only allowlist for `[INV:single-source-generated-abi]` Rule C (Rules A and B are
//! strictly zero-tolerance with zero allowlist).
//!
//! [`RULE_C_ALLOWED_OFFSET_OF`] is registered in `crate::placement::growth::RATCHET_TABLES`
//! (`ShrinkOnly`) and checked for staleness on every run: new entries fail
//! `placement_tables_only_shrink`, and retired entries fail `single_source_generated_abi` until
//! removed.

/// Shrink-only Rule C allowlist: `(rust_rel, struct_name)` entries permitted to invoke `offset_of!`
/// outside `packages/core/abi/`. Every entry is checked for staleness so retiring debt shrinks it.
pub const RULE_C_ALLOWED_OFFSET_OF: &[(&str, &str)] = &[
    // Internal store parity lock proving `NodeRow` matches `nativeview_abi::NvNodeRow` (`[INV:abi-repr-c-locks]`).
    ("packages/core/store/src/node/row.rs", "NodeRow"),
    ("packages/core/store/src/node/row.rs", "ChildSpan"),
    ("packages/core/store/src/node/row.rs", "NvNodeRow"),
    // Rust-only cache-line & binary wire header locks enforced by `[INV:sync-layout-locks]`.
    ("packages/framework/sync/src/doc/mod.rs", "SyncSlotMeta"),
    ("packages/framework/sync/src/presence/mod.rs", "PresenceSlotMeta"),
    ("packages/framework/sync/src/wire/presence_frame.rs", "PresenceFrameHeader"),
    ("packages/framework/sync/src/wire/presence_frame.rs", "PresenceEntryHeader"),
    // Rust-only binary window-event payload structs (no C struct mirror).
    ("packages/core/tables/src/keyboard.rs", "KeyboardInsets"),
];
