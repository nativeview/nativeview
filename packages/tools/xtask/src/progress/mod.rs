//! `nv progress`: inspect, update, snapshot, and validate `docs/progress.json` and
//! `docs/progress-history.jsonl` (`[INV:progress-ssot-synced]`).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, exit};
use std::time::{SystemTime, UNIX_EPOCH};

use clap::Subcommand;
use nativeview_progress_schema::{
    AreaKind, LeafStatus, Level, PROGRESS_HISTORY_PATH, PROGRESS_JSON_PATH, ProgressDisposition,
    ProgressDoc, RepoInventory, UiStatus, ValidationIssue, build_history_entry,
    format_history_jsonl, is_valid_iso_date, parse_history_jsonl, parse_progress_json,
    upsert_history_entry, validate_doc_history_sync, validate_history_entries,
    validate_history_jsonl, validate_progress_doc,
};

#[derive(Subcommand, Debug, Clone, PartialEq, Eq)]
pub(crate) enum ProgressAction {
    /// Print area rollups, L0-L4 counts, UI Tier 1-3 completion, and top gaps from docs/progress.json.
    Status {
        /// Repository root containing docs/progress.json.
        #[arg(long, default_value = ".")]
        root: PathBuf,
    },
    /// Update an entry (`<area>/<id>`) or a UI maturity item (`--ui <item-id>`) in docs/progress.json.
    Set {
        /// Target tracked directory in `<area>/<id>` form (e.g. `modules/camera`, `hosts/windows-shell`).
        #[arg(value_name = "AREA/ID")]
        target: Option<String>,
        /// New maturity level (`L0`..`L4`).
        #[arg(long)]
        level: Option<Level>,
        /// New architectural disposition (`keep`, `keep-and-harden`, `keep-and-wire`, `implement`, `defer`).
        #[arg(long)]
        disposition: Option<ProgressDisposition>,
        /// Replace the entry's factual summary.
        #[arg(long)]
        summary: Option<String>,
        /// Append one or more gap descriptions to the entry.
        #[arg(long = "add-gap")]
        add_gaps: Vec<String>,
        /// Clear all existing gaps on the entry before applying `--add-gap`.
        #[arg(long, default_value_t = false)]
        clear_gaps: bool,
        /// Update one or more module leaf statuses (`<leaf>=<verified|cross-verified|stub>`).
        #[arg(long = "leaf", value_name = "NAME=STATUS")]
        leaves: Vec<String>,
        /// Target UI maturity item id to update instead of `<area>/<id>`.
        #[arg(long, value_name = "ITEM_ID")]
        ui: Option<String>,
        /// New UI maturity status (`done`, `partial`, `missing`, `planned`) for `--ui`.
        #[arg(long)]
        status: Option<UiStatus>,
        /// Optional updated evidence text for `--ui`.
        #[arg(long)]
        evidence: Option<String>,
        /// Override `updated` ISO date (`YYYY-MM-DD`; defaults to today UTC).
        #[arg(long)]
        date: Option<String>,
        /// Repository root containing docs/progress.json.
        #[arg(long, default_value = ".")]
        root: PathBuf,
    },
    /// Compute live git + docs/progress.json rollup and upsert today's row in docs/progress-history.jsonl.
    Snapshot {
        /// Optional milestone label for the snapshot entry.
        #[arg(long)]
        label: Option<String>,
        /// Override ISO date (`YYYY-MM-DD`; defaults to today UTC).
        #[arg(long)]
        date: Option<String>,
        /// Repository root.
        #[arg(long, default_value = ".")]
        root: PathBuf,
    },
    /// Validate docs/progress.json and docs/progress-history.jsonl against live tracked files.
    Check {
        /// Repository root.
        #[arg(long, default_value = ".")]
        root: PathBuf,
    },
}

pub(crate) fn cmd_progress(action: ProgressAction) {
    let result = match action {
        ProgressAction::Status { root } => run_status(&root),
        ProgressAction::Set {
            target,
            level,
            disposition,
            summary,
            add_gaps,
            clear_gaps,
            leaves,
            ui,
            status,
            evidence,
            date,
            root,
        } => run_set(
            &root,
            target.as_deref(),
            level,
            disposition,
            summary,
            &add_gaps,
            clear_gaps,
            &leaves,
            ui.as_deref(),
            status,
            evidence,
            date,
        ),
        ProgressAction::Snapshot { label, date, root } => run_snapshot(&root, label, date),
        ProgressAction::Check { root } => run_check(&root),
    };
    if let Err(err) = result {
        eprintln!("nv progress: {err}");
        exit(1);
    }
}

fn read_progress_doc(root: &Path) -> Result<ProgressDoc, String> {
    let path = root.join(PROGRESS_JSON_PATH);
    let raw = fs::read_to_string(&path).map_err(|e| format!("read {}: {e}", path.display()))?;
    parse_progress_json(&raw).map_err(|e| e.0)
}

fn run_status(root: &Path) -> Result<(), String> {
    let doc = read_progress_doc(root)?;
    let rollup = doc.rollup();

    println!(
        "NV Progress Snapshot (schema v{}, updated {})",
        doc.schema_version, doc.updated
    );
    println!();
    println!(
        "{:<12} {:>5} {:>4} {:>4} {:>4} {:>4} {:>4}",
        "Area", "Total", "L0", "L1", "L2", "L3", "L4"
    );
    println!("{}", "-".repeat(44));
    for stat in &rollup.by_area {
        let c = stat.counts;
        println!(
            "{:<12} {:>5} {:>4} {:>4} {:>4} {:>4} {:>4}",
            stat.area.as_str(),
            c.total(),
            c.l0,
            c.l1,
            c.l2,
            c.l3,
            c.l4
        );
    }
    println!("{}", "-".repeat(44));
    let t = rollup.total;
    println!(
        "{:<12} {:>5} {:>4} {:>4} {:>4} {:>4} {:>4}",
        "Total",
        t.total(),
        t.l0,
        t.l1,
        t.l2,
        t.l3,
        t.l4
    );
    println!();
    println!(
        "Modules: {} Direct-FFI specs | {} tracked leaves ({} verified, {} cross-verified, {} stub) | {} deferred",
        rollup.direct_spec_modules,
        rollup.total_module_leaves,
        rollup.verified_leaves,
        rollup.cross_verified_leaves,
        rollup.stub_leaves,
        doc.deferred_modules.len()
    );
    println!();
    println!("UI Maturity:");
    for tier in &rollup.ui_tiers {
        println!(
            "  Tier {} ({}): {}/{} done ({:.0}%) — {} partial, {} missing, {} planned",
            tier.tier,
            tier.name,
            tier.done,
            tier.total,
            tier.completion_pct(),
            tier.partial,
            tier.missing,
            tier.planned
        );
    }

    let mut gaps: Vec<(String, Level, String)> = Vec::new();
    for (area, entries) in [
        (AreaKind::Core, doc.areas.core.as_slice()),
        (AreaKind::Backends, doc.areas.backends.as_slice()),
        (AreaKind::Framework, doc.areas.framework.as_slice()),
        (AreaKind::Tools, doc.areas.tools.as_slice()),
        (AreaKind::Hosts, doc.areas.hosts.as_slice()),
        (AreaKind::Examples, doc.areas.examples.as_slice()),
    ] {
        for e in entries {
            for g in &e.gaps {
                gaps.push((format!("{area}/{}", e.id), e.level, g.clone()));
            }
        }
    }
    for m in &doc.areas.modules {
        for g in &m.gaps {
            gaps.push((format!("modules/{}", m.id), m.level, g.clone()));
        }
    }
    gaps.sort_by_key(|(_, level, _)| *level);

    if !gaps.is_empty() {
        println!();
        println!("Top Open Gaps ({} total):", gaps.len());
        for (item, level, gap) in gaps.iter().take(10) {
            println!("  [{level}] {item}: {gap}");
        }
    }
    Ok(())
}

fn format_issues(issues: &[ValidationIssue]) -> String {
    issues
        .iter()
        .map(|i| {
            if i.line > 0 {
                format!("{}:{}: {} [{}]", i.path, i.line, i.reason, i.snippet)
            } else {
                format!("{}: {} [{}]", i.path, i.reason, i.snippet)
            }
        })
        .collect::<Vec<_>>()
        .join("\n  ")
}

fn parse_leaf_updates(raw: &[String]) -> Result<Vec<(String, LeafStatus)>, String> {
    let mut parsed = Vec::with_capacity(raw.len());
    for spec in raw {
        let (name, status_raw) = spec.split_once('=').ok_or_else(|| {
            format!("`--leaf {spec}` must use `<name>=<verified|cross-verified|stub>`")
        })?;
        let name = name.trim();
        if name.is_empty() {
            return Err(format!("`--leaf {spec}` is missing a leaf name"));
        }
        let status: LeafStatus = status_raw
            .parse()
            .map_err(|e: nativeview_progress_schema::SchemaError| e.0)?;
        parsed.push((name.to_owned(), status));
    }
    Ok(parsed)
}

#[expect(
    clippy::too_many_arguments,
    reason = "maps CLI flags of `nv progress set` directly into one atomic write"
)]
fn run_set(
    root: &Path,
    target: Option<&str>,
    level: Option<Level>,
    disposition: Option<ProgressDisposition>,
    summary: Option<String>,
    add_gaps: &[String],
    clear_gaps: bool,
    leaves: &[String],
    ui: Option<&str>,
    status: Option<UiStatus>,
    evidence: Option<String>,
    date: Option<String>,
) -> Result<(), String> {
    if target.is_none() && ui.is_none() {
        return Err("provide `<area>/<id>` or `--ui <item-id> --status <status>`".into());
    }
    let has_entry_flags = level.is_some()
        || disposition.is_some()
        || summary.is_some()
        || !add_gaps.is_empty()
        || clear_gaps
        || !leaves.is_empty();
    if target.is_none() && has_entry_flags {
        return Err(
            "`--level`, `--disposition`, `--summary`, `--add-gap`, `--clear-gaps`, and `--leaf` require an `<area>/<id>` target".into(),
        );
    }
    if ui.is_none() && (status.is_some() || evidence.is_some()) {
        return Err("`--status` and `--evidence` require `--ui <item-id>`".into());
    }

    let updated_date = resolve_iso_date(date)?;
    let leaf_updates = parse_leaf_updates(leaves)?;
    let mut doc = read_progress_doc(root)?;

    if let Some(target_str) = target {
        let (area_raw, id) = target_str.split_once('/').ok_or_else(|| {
            format!("target `{target_str}` must be `<area>/<id>` (e.g. `modules/camera`)")
        })?;
        let area: AreaKind = area_raw
            .parse()
            .map_err(|e: nativeview_progress_schema::SchemaError| e.0)?;
        if !has_entry_flags {
            return Err(
                "nothing to update: pass --level, --disposition, --summary, --add-gap, --clear-gaps, or --leaf".into(),
            );
        }
        doc.update_entry(
            area,
            id,
            level,
            disposition,
            summary,
            add_gaps,
            clear_gaps,
            &leaf_updates,
        )
        .map_err(|e| e.0)?;
        println!("updated {area}/{id} in {PROGRESS_JSON_PATH}");
    }

    if let Some(item_id) = ui {
        let st = status.ok_or_else(|| {
            "`--ui <item-id>` requires `--status <done|partial|missing|planned>`".to_owned()
        })?;
        doc.update_ui_item(item_id, st, evidence).map_err(|e| e.0)?;
        println!("updated UI item `{item_id}` -> {st} in {PROGRESS_JSON_PATH}");
    }

    doc.updated = updated_date;
    doc.canonicalize();
    let inv = live_repo_inventory(root)?;
    let issues = validate_progress_doc(&doc, &inv);
    if !issues.is_empty() {
        return Err(format!(
            "refusing to write invalid {PROGRESS_JSON_PATH}:\n  {}",
            format_issues(&issues)
        ));
    }
    let content = doc.to_canonical_json_pretty().map_err(|e| e.0)?;
    let path = root.join(PROGRESS_JSON_PATH);
    fs::write(&path, content).map_err(|e| format!("write {}: {e}", path.display()))?;
    Ok(())
}

fn run_snapshot(root: &Path, label: Option<String>, date: Option<String>) -> Result<(), String> {
    let date = resolve_iso_date(date)?;
    let mut doc = read_progress_doc(root)?;
    let inv = live_repo_inventory(root)?;
    let doc_issues = validate_progress_doc(&doc, &inv);
    if !doc_issues.is_empty() {
        return Err(format!(
            "refusing to snapshot out-of-sync {PROGRESS_JSON_PATH}:\n  {}",
            format_issues(&doc_issues)
        ));
    }
    if date.as_str() < doc.updated.as_str() {
        return Err(format!(
            "snapshot date `{date}` cannot precede {PROGRESS_JSON_PATH} `updated` date `{}`",
            doc.updated
        ));
    }
    if doc.updated.as_str() < date.as_str() {
        doc.updated = date.clone();
        let content = doc.to_canonical_json_pretty().map_err(|e| e.0)?;
        let path = root.join(PROGRESS_JSON_PATH);
        fs::write(&path, content).map_err(|e| format!("write {}: {e}", path.display()))?;
    }
    let commit = git_head_short(root);
    let source_loc = nativeview_progress_schema::count_repo_source_loc(root);
    let entry = build_history_entry(date, commit, label, &doc, &inv, source_loc);

    let history_path = root.join(PROGRESS_HISTORY_PATH);
    let mut entries = if history_path.is_file() {
        let raw = fs::read_to_string(&history_path)
            .map_err(|e| format!("read {}: {e}", history_path.display()))?;
        parse_history_jsonl(&raw).map_err(|e| e.0)?
    } else {
        Vec::new()
    };
    upsert_history_entry(&mut entries, entry.clone());
    let issues = validate_history_entries(&entries);
    if !issues.is_empty() {
        return Err(format!(
            "snapshot produced invalid history:\n  {}",
            format_issues(&issues)
        ));
    }
    let formatted = format_history_jsonl(&entries).map_err(|e| e.0)?;
    fs::write(&history_path, formatted)
        .map_err(|e| format!("write {}: {e}", history_path.display()))?;
    println!(
        "recorded {} snapshot in {} (dirs={}, crates={}, loc={}, L0={} L1={} L2={} L3={} L4={}, T1={}/{}, T2={}/{})",
        entry.date,
        PROGRESS_HISTORY_PATH,
        entry.tracked_dirs,
        entry.crates,
        entry.source_loc,
        entry.l0,
        entry.l1,
        entry.l2,
        entry.l3,
        entry.l4,
        entry.ui_t1_done,
        entry.ui_t1_total,
        entry.ui_t2_done,
        entry.ui_t2_total
    );
    Ok(())
}

fn run_check(root: &Path) -> Result<(), String> {
    let doc = read_progress_doc(root)?;
    let inv = live_repo_inventory(root)?;
    let mut issues = validate_progress_doc(&doc, &inv);

    let history_path = root.join(PROGRESS_HISTORY_PATH);
    match fs::read_to_string(&history_path) {
        Ok(raw) => {
            let hist_issues = validate_history_jsonl(&raw);
            if hist_issues.is_empty()
                && let Ok(entries) = parse_history_jsonl(&raw)
            {
                issues.extend(validate_doc_history_sync(&doc, &entries));
            }
            issues.extend(hist_issues);
        }
        Err(e) => {
            return Err(format!("read {}: {e}", history_path.display()));
        }
    }

    if !issues.is_empty() {
        for issue in &issues {
            if issue.line > 0 {
                eprintln!("  - {}:{}: {} [{}]", issue.path, issue.line, issue.reason, issue.snippet);
            } else {
                eprintln!("  - {}: {} [{}]", issue.path, issue.reason, issue.snippet);
            }
        }
        return Err(format!(
            "{} progress SSoT validation issue(s) found",
            issues.len()
        ));
    }

    let rollup = doc.rollup();
    println!(
        "OK: {} ({} tracked dirs, {} crates, L0={} L1={} L2={} L3={} L4={}) and {} are synced.",
        PROGRESS_JSON_PATH,
        inv.tracked_dir_count(),
        inv.crate_count(),
        rollup.total.l0,
        rollup.total.l1,
        rollup.total.l2,
        rollup.total.l3,
        rollup.total.l4,
        PROGRESS_HISTORY_PATH
    );
    Ok(())
}

fn live_repo_inventory(root: &Path) -> Result<RepoInventory, String> {
    let out = Command::new("git")
        .args(["ls-files", "-z"])
        .current_dir(root)
        .output()
        .map_err(|e| format!("run `git ls-files`: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "`git ls-files` failed in {}: {}",
            root.display(),
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    let mut tracked: Vec<String> = out
        .stdout
        .split(|&b| b == 0)
        .filter(|s| !s.is_empty())
        .map(|s| String::from_utf8_lossy(s).replace('\\', "/"))
        .collect();
    tracked.retain(|rel| root.join(rel).is_file());
    tracked.sort();
    tracked.dedup();
    Ok(RepoInventory::from_tracked_paths(
        tracked.iter().map(String::as_str),
        |rel| fs::read_to_string(root.join(rel)).ok(),
    ))
}

pub(crate) fn git_head_short(root: &Path) -> Option<String> {
    let out = Command::new("git")
        .args(["rev-parse", "--short=8", "HEAD"])
        .current_dir(root)
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned())
        .filter(|s| !s.is_empty())
}

fn resolve_iso_date(explicit: Option<String>) -> Result<String, String> {
    if let Some(d) = explicit {
        if !is_valid_iso_date(&d) {
            return Err(format!("`{d}` is not a valid ISO date (`YYYY-MM-DD`)"));
        }
        return Ok(d);
    }
    Ok(today_utc_iso())
}

/// Howard Hinnant's civil-from-days algorithm: UTC `(year, month, day, hour, min, sec)`.
pub(crate) fn now_utc_parts() -> (i64, u64, u64, u64, u64, u64) {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let hour = rem / 3_600;
    let min = (rem % 3_600) / 60;
    let sec = rem % 60;
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + i64::from(m <= 2);
    (year, m, d, hour, min, sec)
}

/// UTC `YYYY-MM-DD` with zero extra dependencies.
pub(crate) fn today_utc_iso() -> String {
    let (year, m, d, _, _, _) = now_utc_parts();
    format!("{year:04}-{m:02}-{d:02}")
}

/// UTC RFC-3339 timestamp `YYYY-MM-DDTHH:MM:SSZ`.
pub(crate) fn now_utc_timestamp() -> String {
    let (year, m, d, hour, min, sec) = now_utc_parts();
    format!("{year:04}-{m:02}-{d:02}T{hour:02}:{min:02}:{sec:02}Z")
}

#[cfg(test)]
mod tests;
