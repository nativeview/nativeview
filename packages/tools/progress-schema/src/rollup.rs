//! Derived rollup statistics and JSON / JSONL parse & format helpers.

use crate::inventory::RepoInventory;
use crate::model::{AreaKind, HistoryEntry, LeafStatus, Level, ProgressDoc, UiStatus};
use crate::SchemaError;

/// Aggregate count of tracked items at each L0–L4 maturity level.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LevelCounts {
    pub l0: usize,
    pub l1: usize,
    pub l2: usize,
    pub l3: usize,
    pub l4: usize,
}

impl LevelCounts {
    pub fn add(&mut self, level: Level) {
        match level {
            Level::L0 => self.l0 += 1,
            Level::L1 => self.l1 += 1,
            Level::L2 => self.l2 += 1,
            Level::L3 => self.l3 += 1,
            Level::L4 => self.l4 += 1,
        }
    }

    pub fn merge(&mut self, other: Self) {
        self.l0 += other.l0;
        self.l1 += other.l1;
        self.l2 += other.l2;
        self.l3 += other.l3;
        self.l4 += other.l4;
    }

    pub const fn total(&self) -> usize {
        self.l0 + self.l1 + self.l2 + self.l3 + self.l4
    }
}

/// Derived level rollup for one workspace area.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AreaStats {
    pub area: AreaKind,
    pub counts: LevelCounts,
}

/// Derived completion counts for one UI maturity tier.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UiTierStats {
    pub tier: u8,
    pub name: String,
    pub done: usize,
    pub partial: usize,
    pub missing: usize,
    pub planned: usize,
    pub total: usize,
}

impl UiTierStats {
    pub fn completion_pct(&self) -> f64 {
        if self.total == 0 {
            return 0.0;
        }
        (self.done as f64 / self.total as f64) * 100.0
    }
}

/// Complete derived rollup computed on the fly from `docs/progress.json`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProgressRollup {
    pub total: LevelCounts,
    pub by_area: Vec<AreaStats>,
    pub ui_tiers: Vec<UiTierStats>,
    pub direct_spec_modules: usize,
    pub total_module_leaves: usize,
    pub verified_leaves: usize,
    pub cross_verified_leaves: usize,
    pub stub_leaves: usize,
}

impl ProgressRollup {
    pub fn ui_tier(&self, tier: u8) -> Option<&UiTierStats> {
        self.ui_tiers.iter().find(|t| t.tier == tier)
    }
}

impl ProgressDoc {
    /// Computes all area, L0–L4, module-leaf, and UI-tier rollups directly from the entries.
    pub fn rollup(&self) -> ProgressRollup {
        let mut total = LevelCounts::default();
        let mut by_area = Vec::with_capacity(AreaKind::ALL.len());

        let count_area = |entries: &[crate::AreaEntry]| {
            let mut c = LevelCounts::default();
            for e in entries {
                c.add(e.level);
            }
            c
        };

        let mut mod_counts = LevelCounts::default();
        let mut direct_spec_modules = 0usize;
        let mut total_module_leaves = 0usize;
        let mut verified_leaves = 0usize;
        let mut cross_verified_leaves = 0usize;
        let mut stub_leaves = 0usize;
        for m in &self.areas.modules {
            mod_counts.add(m.level);
            if m.direct_spec {
                direct_spec_modules += 1;
            }
            for &status in m.leaves.values() {
                total_module_leaves += 1;
                match status {
                    LeafStatus::Verified => verified_leaves += 1,
                    LeafStatus::CrossVerified => cross_verified_leaves += 1,
                    LeafStatus::Stub => stub_leaves += 1,
                }
            }
        }

        for (area, counts) in [
            (AreaKind::Core, count_area(&self.areas.core)),
            (AreaKind::Backends, count_area(&self.areas.backends)),
            (AreaKind::Framework, count_area(&self.areas.framework)),
            (AreaKind::Modules, mod_counts),
            (AreaKind::Tools, count_area(&self.areas.tools)),
            (AreaKind::Hosts, count_area(&self.areas.hosts)),
            (AreaKind::Examples, count_area(&self.areas.examples)),
        ] {
            total.merge(counts);
            by_area.push(AreaStats { area, counts });
        }

        let ui_tiers = self
            .ui_maturity
            .tiers
            .iter()
            .map(|tier| {
                let mut done = 0usize;
                let mut partial = 0usize;
                let mut missing = 0usize;
                let mut planned = 0usize;
                for section in &tier.sections {
                    for item in &section.items {
                        match item.status {
                            UiStatus::Done => done += 1,
                            UiStatus::Partial => partial += 1,
                            UiStatus::Missing => missing += 1,
                            UiStatus::Planned => planned += 1,
                        }
                    }
                }
                let total = done + partial + missing + planned;
                UiTierStats {
                    tier: tier.tier,
                    name: tier.name.clone(),
                    done,
                    partial,
                    missing,
                    planned,
                    total,
                }
            })
            .collect();

        ProgressRollup {
            total,
            by_area,
            ui_tiers,
            direct_spec_modules,
            total_module_leaves,
            verified_leaves,
            cross_verified_leaves,
            stub_leaves,
        }
    }
}

/// Parses `docs/progress.json`.
pub fn parse_progress_json(raw: &str) -> Result<ProgressDoc, SchemaError> {
    serde_json::from_str(raw).map_err(|e| SchemaError(format!("parse docs/progress.json: {e}")))
}

/// Parses `docs/progress-history.jsonl` (one JSON object per non-empty line).
pub fn parse_history_jsonl(raw: &str) -> Result<Vec<HistoryEntry>, SchemaError> {
    let mut out = Vec::new();
    for (idx, line) in raw.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let entry: HistoryEntry = serde_json::from_str(trimmed).map_err(|e| {
            SchemaError(format!(
                "parse docs/progress-history.jsonl line {}: {e}",
                idx + 1
            ))
        })?;
        out.push(entry);
    }
    Ok(out)
}

/// Formats history entries as compact single-line JSONL with a trailing newline.
pub fn format_history_jsonl(entries: &[HistoryEntry]) -> Result<String, SchemaError> {
    let mut out = String::new();
    for (idx, entry) in entries.iter().enumerate() {
        let line = serde_json::to_string(entry).map_err(|e| {
            SchemaError(format!(
                "serialize docs/progress-history.jsonl entry {}: {e}",
                idx + 1
            ))
        })?;
        out.push_str(&line);
        out.push('\n');
    }
    Ok(out)
}

/// Inserts or replaces the same-day entry in `entries`, preserving ascending date order.
pub fn upsert_history_entry(entries: &mut Vec<HistoryEntry>, entry: HistoryEntry) {
    if let Some(existing) = entries.iter_mut().find(|e| e.date == entry.date) {
        *existing = entry;
    } else {
        entries.push(entry);
    }
    entries.sort_by(|a, b| a.date.cmp(&b.date));
}

/// Builds a [`HistoryEntry`] from a parsed [`ProgressDoc`] and a live [`RepoInventory`].
pub fn build_history_entry(
    date: String,
    commit: Option<String>,
    label: Option<String>,
    doc: &ProgressDoc,
    inv: &RepoInventory,
    source_loc: u64,
) -> HistoryEntry {
    let rollup = doc.rollup();
    let t1 = rollup.ui_tier(1);
    let t2 = rollup.ui_tier(2);
    HistoryEntry {
        date,
        commit,
        label,
        tracked_dirs: inv.tracked_dir_count(),
        crates: inv.crate_count(),
        modules: inv.area_dirs(AreaKind::Modules).len(),
        hosts: inv.area_dirs(AreaKind::Hosts).len(),
        source_loc,
        audited_total: rollup.total.total(),
        l0: rollup.total.l0,
        l1: rollup.total.l1,
        l2: rollup.total.l2,
        l3: rollup.total.l3,
        l4: rollup.total.l4,
        ui_t1_done: t1.map_or(0, |t| t.done),
        ui_t1_total: t1.map_or(0, |t| t.total),
        ui_t2_done: t2.map_or(0, |t| t.done),
        ui_t2_total: t2.map_or(0, |t| t.total),
    }
}
