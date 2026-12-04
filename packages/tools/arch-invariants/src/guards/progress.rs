//! Mechanical `[INV:progress-ssot-synced]` guard: verifies `docs/progress.json` stays synced
//! 1-to-1 with the tracked repository tree (areas, Direct-FFI specs, `interface_id`, allowlisted
//! module leaves, and allowlisted module example platforms) and verifies `docs/progress-history.jsonl`
//! is internally valid (valid JSONL, strictly ascending ISO dates, consistent level sums).

use nativeview_progress_schema::{
    PROGRESS_HISTORY_PATH, PROGRESS_JSON_PATH, RepoInventory, parse_progress_json,
    validate_history_jsonl, validate_progress_doc,
};

use crate::{RepoIndex, Violation};

/// Enforces `[INV:progress-ssot-synced]` over `idx.tracked` (never `fs::read_dir`).
pub fn check_progress_ssot_synced(idx: &RepoIndex) -> Vec<Violation> {
    let mut violations = Vec::new();

    match idx.read_text(PROGRESS_JSON_PATH) {
        None => violations.push(Violation::new(
            PROGRESS_JSON_PATH,
            0,
            PROGRESS_JSON_PATH,
            "Missing `docs/progress.json` single source of truth ([INV:progress-ssot-synced])",
        )),
        Some(raw) => match parse_progress_json(&raw) {
            Err(err) => violations.push(Violation::new(
                PROGRESS_JSON_PATH,
                1,
                err.0,
                "Failed to parse `docs/progress.json` ([INV:progress-ssot-synced])",
            )),
            Ok(doc) => {
                let inv = RepoInventory::from_tracked_paths(
                    idx.tracked.iter().filter(|rel| idx.is_file(rel)).map(String::as_str),
                    |rel| idx.read_text(rel),
                );
                for issue in validate_progress_doc(&doc, &inv) {
                    violations.push(Violation::new(
                        issue.path,
                        issue.line,
                        issue.snippet,
                        format!("{} ([INV:progress-ssot-synced])", issue.reason),
                    ));
                }
            }
        },
    }

    match idx.read_text(PROGRESS_HISTORY_PATH) {
        None => violations.push(Violation::new(
            PROGRESS_HISTORY_PATH,
            0,
            PROGRESS_HISTORY_PATH,
            "Missing `docs/progress-history.jsonl` history log ([INV:progress-ssot-synced])",
        )),
        Some(raw) => {
            for issue in validate_history_jsonl(&raw) {
                violations.push(Violation::new(
                    issue.path,
                    issue.line,
                    issue.snippet,
                    format!("{} ([INV:progress-ssot-synced])", issue.reason),
                ));
            }
        }
    }

    violations
}
