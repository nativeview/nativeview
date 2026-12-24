//! Shrink-only baselines of `[INV:no-near-duplicate-functions]`, one table per language group,
//! each registered in `placement::growth::RATCHET_TABLES`. A row is a sorted pair of
//! `path::function`; delete it once both share one helper.

mod c_family;
mod managed;
mod rust;
mod swift;

use crate::dup_functions::Family;
use crate::ratchet::Baseline;

pub use c_family::NEAR_DUP_C_FAMILY_ALLOWLIST;
pub use managed::NEAR_DUP_MANAGED_ALLOWLIST;
pub use rust::NEAR_DUP_RUST_ALLOWLIST;
pub use swift::NEAR_DUP_SWIFT_ALLOWLIST;

/// `(path::function, path::function)`.
pub type Pair = (&'static str, &'static str);

/// The allowed pairs of some language families.
#[derive(Clone, Copy, Debug)]
pub struct NearDupTable<'a> {
    pub families: &'a [Family],
    pub baseline: Baseline,
    pub rows: &'a [(&'a str, &'a str)],
}

const fn table(families: &'static [Family], file: &'static str, constant: &'static str, rows: &'static [Pair]) -> NearDupTable<'static> {
    NearDupTable { families, baseline: Baseline { file, constant, invariant: "[INV:no-near-duplicate-functions]" }, rows }
}

/// Every table; each [`Family`] is in exactly one.
pub const NEAR_DUP_TABLES: &[NearDupTable<'static>] = &[
    table(
        &[Family::C],
        "packages/tools/arch-invariants/src/dup_functions/near/baseline/c_family.rs",
        "NEAR_DUP_C_FAMILY_ALLOWLIST",
        NEAR_DUP_C_FAMILY_ALLOWLIST,
    ),
    table(
        &[Family::Java, Family::Kotlin, Family::Dart, Family::CSharp, Family::Script],
        "packages/tools/arch-invariants/src/dup_functions/near/baseline/managed.rs",
        "NEAR_DUP_MANAGED_ALLOWLIST",
        NEAR_DUP_MANAGED_ALLOWLIST,
    ),
    table(
        &[Family::Rust],
        "packages/tools/arch-invariants/src/dup_functions/near/baseline/rust.rs",
        "NEAR_DUP_RUST_ALLOWLIST",
        NEAR_DUP_RUST_ALLOWLIST,
    ),
    table(
        &[Family::Swift],
        "packages/tools/arch-invariants/src/dup_functions/near/baseline/swift.rs",
        "NEAR_DUP_SWIFT_ALLOWLIST",
        NEAR_DUP_SWIFT_ALLOWLIST,
    ),
];
