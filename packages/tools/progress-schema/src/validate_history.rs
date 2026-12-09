//! Internal validity checks for `docs/progress-history.jsonl` and parsed [`HistoryEntry`] rows.

use crate::model::{HistoryEntry, ProgressDoc};
use crate::validate::{ValidationIssue, is_valid_iso_date};
use crate::{PROGRESS_HISTORY_PATH, PROGRESS_JSON_PATH};

fn validate_history_entry_seq<'a>(
    items: impl IntoIterator<Item = (usize, &'a HistoryEntry)>,
    out: &mut Vec<ValidationIssue>,
) -> usize {
    let p = PROGRESS_HISTORY_PATH;
    let mut count = 0usize;
    let mut prev_date: Option<&str> = None;

    for (line_no, entry) in items {
        count += 1;
        if !is_valid_iso_date(&entry.date) {
            out.push(ValidationIssue::new(
                p,
                line_no,
                &entry.date,
                format!("History entry date `{}` is not a valid `YYYY-MM-DD` date", entry.date),
            ));
        }
        if let Some(prev) = prev_date
            && prev >= entry.date.as_str()
        {
            out.push(ValidationIssue::new(
                p,
                line_no,
                &entry.date,
                format!(
                    "`docs/progress-history.jsonl` dates must be strictly ascending (`{prev}` >= `{}`)",
                    entry.date
                ),
            ));
        }
        prev_date = Some(entry.date.as_str());

        let sum = entry.l0 + entry.l1 + entry.l2 + entry.l3 + entry.l4;
        if sum != entry.audited_total {
            out.push(ValidationIssue::new(
                p,
                line_no,
                &entry.date,
                format!(
                    "Level counts sum to {sum} (L0={}..L4={}), expected audited_total={}",
                    entry.l0, entry.l4, entry.audited_total
                ),
            ));
        }
        if entry.ui_t1_done > entry.ui_t1_total {
            out.push(ValidationIssue::new(
                p,
                line_no,
                &entry.date,
                format!(
                    "`ui_t1_done` ({}) exceeds `ui_t1_total` ({})",
                    entry.ui_t1_done, entry.ui_t1_total
                ),
            ));
        }
        if entry.ui_t2_done > entry.ui_t2_total {
            out.push(ValidationIssue::new(
                p,
                line_no,
                &entry.date,
                format!(
                    "`ui_t2_done` ({}) exceeds `ui_t2_total` ({})",
                    entry.ui_t2_done, entry.ui_t2_total
                ),
            ));
        }
        if entry.tracked_dirs == 0 || entry.crates == 0 || entry.modules == 0 || entry.hosts == 0 {
            out.push(ValidationIssue::new(
                p,
                line_no,
                &entry.date,
                "History entry repo counts (`tracked_dirs`, `crates`, `modules`, `hosts`) must be > 0",
            ));
        }
    }
    count
}

/// Validates already-parsed [`HistoryEntry`] rows (non-empty, strictly ascending ISO dates,
/// consistent level sums and bounds) without re-parsing JSONL text.
pub fn validate_history_entries(entries: &[HistoryEntry]) -> Vec<ValidationIssue> {
    let mut out = Vec::new();
    let count = validate_history_entry_seq(
        entries.iter().enumerate().map(|(idx, e)| (idx + 1, e)),
        &mut out,
    );
    if count == 0 {
        out.push(ValidationIssue::new(
            PROGRESS_HISTORY_PATH,
            1,
            "",
            "`docs/progress-history.jsonl` must contain at least one snapshot entry",
        ));
    }
    out
}

/// Validates `docs/progress-history.jsonl` for internal validity only (valid JSONL, strictly
/// ascending ISO dates, consistent level sums and bounds). Cross-file freshness and same-day
/// rollup parity against `docs/progress.json` are enforced by [`validate_doc_history_sync`].
pub fn validate_history_jsonl(raw: &str) -> Vec<ValidationIssue> {
    let p = PROGRESS_HISTORY_PATH;
    let mut out = Vec::new();
    let mut parsed: Vec<(usize, HistoryEntry)> = Vec::new();
    let mut non_blank_lines = 0usize;

    for (idx, line) in raw.lines().enumerate() {
        let line_no = idx + 1;
        if line.trim().is_empty() {
            out.push(ValidationIssue::new(
                p,
                line_no,
                line,
                "Blank line inside `docs/progress-history.jsonl` is not allowed",
            ));
            continue;
        }
        non_blank_lines += 1;
        match serde_json::from_str::<HistoryEntry>(line) {
            Ok(e) => parsed.push((line_no, e)),
            Err(e) => out.push(ValidationIssue::new(
                p,
                line_no,
                line,
                format!("Invalid JSONL object in `docs/progress-history.jsonl`: {e}"),
            )),
        }
    }

    validate_history_entry_seq(parsed.iter().map(|(ln, e)| (*ln, e)), &mut out);
    if non_blank_lines == 0 {
        out.push(ValidationIssue::new(
            p,
            1,
            "",
            "`docs/progress-history.jsonl` must contain at least one snapshot entry",
        ));
    }

    out
}

/// Validates cross-file freshness between `docs/progress.json` (`updated`, rollup counts) and the
/// latest snapshot in `docs/progress-history.jsonl` so neither file silently drifts ahead of the
/// other—either across dates or via same-day level/count mutations.
pub fn validate_doc_history_sync(
    doc: &ProgressDoc,
    entries: &[HistoryEntry],
) -> Vec<ValidationIssue> {
    let mut out = Vec::new();
    let Some(latest) = entries.last() else {
        return out;
    };
    if !is_valid_iso_date(&doc.updated) || !is_valid_iso_date(&latest.date) {
        return out;
    }
    if doc.updated.as_str() < latest.date.as_str() {
        out.push(ValidationIssue::new(
            PROGRESS_JSON_PATH,
            1,
            &doc.updated,
            format!(
                "`docs/progress.json` `updated` date (`{}`) is behind latest `docs/progress-history.jsonl` snapshot (`{}`); sync `docs/progress.json`",
                doc.updated, latest.date
            ),
        ));
    } else if doc.updated.as_str() > latest.date.as_str() {
        out.push(ValidationIssue::new(
            PROGRESS_HISTORY_PATH,
            entries.len(),
            &latest.date,
            format!(
                "Latest `docs/progress-history.jsonl` snapshot (`{}`) is behind `docs/progress.json` `updated` date (`{}`); run `cargo xtask progress snapshot`",
                latest.date, doc.updated
            ),
        ));
    } else {
        let rollup = doc.rollup();
        let t1 = rollup.ui_tier(1);
        let t2 = rollup.ui_tier(2);
        let expected_total = rollup.total.total();
        let checks = [
            ("tracked_dirs", latest.tracked_dirs, expected_total),
            ("modules", latest.modules, doc.areas.modules.len()),
            ("hosts", latest.hosts, doc.areas.hosts.len()),
            ("audited_total", latest.audited_total, expected_total),
            ("l0", latest.l0, rollup.total.l0),
            ("l1", latest.l1, rollup.total.l1),
            ("l2", latest.l2, rollup.total.l2),
            ("l3", latest.l3, rollup.total.l3),
            ("l4", latest.l4, rollup.total.l4),
            ("ui_t1_done", latest.ui_t1_done, t1.map_or(0, |t| t.done)),
            ("ui_t1_total", latest.ui_t1_total, t1.map_or(0, |t| t.total)),
            ("ui_t2_done", latest.ui_t2_done, t2.map_or(0, |t| t.done)),
            ("ui_t2_total", latest.ui_t2_total, t2.map_or(0, |t| t.total)),
        ];
        let diffs: Vec<String> = checks
            .into_iter()
            .filter(|(_, hist, cur)| hist != cur)
            .map(|(field, hist, cur)| format!("{field} (history={hist}, doc={cur})"))
            .collect();
        if !diffs.is_empty() {
            out.push(ValidationIssue::new(
                PROGRESS_HISTORY_PATH,
                entries.len(),
                &latest.date,
                format!(
                    "Latest `docs/progress-history.jsonl` snapshot (`{}`) is out of sync with `docs/progress.json` ({}); run `cargo xtask progress snapshot`",
                    latest.date,
                    diffs.join(", ")
                ),
            ));
        }
    }
    out
}
