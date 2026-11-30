//! The source guards of the landing gate (`scripts/land-check.sh`): placement growth over
//! `NVE_PLACEMENT_BASE..NVE_PLACEMENT_HEAD` and the backend / host production LOC ratchets.
//!
//! The `placement` tests assert the same library checks. A test target links every
//! dev-dependency (nve-cli, every backend, the UI kit), so building one after a core change
//! recompiles most of the workspace; this binary links only the crate's own dependencies.

use std::process::ExitCode;

use nve_arch_invariants::placement::growth::{growth_violations, GrowthInputs};
use nve_arch_invariants::placement::live;
use nve_arch_invariants::{repo_index, violations_report};

fn main() -> ExitCode {
    let idx = repo_index();
    let checks = [
        growth_violations(&idx.root, GrowthInputs::from_env()),
        ("[INV:backend-prod-loc-ratchet]".into(), live::check_backend_prod_loc(idx)),
        ("[INV:host-prod-loc-ratchet]".into(), live::check_host_prod_loc(idx)),
    ];
    let mut status = ExitCode::SUCCESS;
    for (title, violations) in &checks {
        if violations.is_empty() {
            println!("ok: {title}");
        } else {
            eprintln!("{}", violations_report(title, violations));
            status = ExitCode::FAILURE;
        }
    }
    status
}
