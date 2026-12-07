//! Standalone shrink-only placement-table guard for push CI (`.github/workflows/placement-growth.yml`).
//!
//! Runs as a binary target so Cargo compiles only `nativeview-arch-invariants`'s pure-Rust
//! `[dependencies]`, avoiding `[dev-dependencies]` (Skia, FreeType, Fontconfig, Yoga) entirely.

use std::process::ExitCode;

use nativeview_arch_invariants::placement::growth::{
    check_ratchet_tables_parse, growth_violations, GrowthInputs,
};
use nativeview_arch_invariants::{repo_root, violations_report};

fn main() -> ExitCode {
    let root = repo_root();
    let parse_violations = check_ratchet_tables_parse(&root);
    if !parse_violations.is_empty() {
        eprintln!(
            "{}",
            violations_report("ratcheted placement tables parse completely", &parse_violations)
        );
        return ExitCode::FAILURE;
    }
    let (title, violations) = growth_violations(&root, GrowthInputs::from_env());
    if !violations.is_empty() {
        eprintln!("{}", violations_report(&title, &violations));
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
