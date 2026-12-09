//! Validation for `docs/progress.json` against [`RepoInventory`] and internal validity checks
//! for `docs/progress-history.jsonl`.

use std::collections::{BTreeMap, BTreeSet};

use crate::inventory::RepoInventory;
use crate::model::{
    AreaKind, LeafStatus, Level, ModuleEntry, ProgressDisposition, ProgressDoc,
};
use crate::{EXAMPLE_PLATFORM_ALLOWLIST, LEAF_ALLOWLIST, PROGRESS_JSON_PATH, SCHEMA_VERSION};

/// One validation issue reported against `docs/progress.json` or `docs/progress-history.jsonl`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ValidationIssue {
    pub path: String,
    pub line: usize,
    pub snippet: String,
    pub reason: String,
}

impl ValidationIssue {
    pub fn new(
        path: impl Into<String>,
        line: usize,
        snippet: impl Into<String>,
        reason: impl Into<String>,
    ) -> Self {
        Self {
            path: path.into(),
            line,
            snippet: snippet.into(),
            reason: reason.into(),
        }
    }
}

/// Returns `true` iff `s` is a valid calendar date formatted as `YYYY-MM-DD`.
pub fn is_valid_iso_date(s: &str) -> bool {
    let bytes = s.as_bytes();
    if bytes.len() != 10
        || bytes[4] != b'-'
        || bytes[7] != b'-'
        || !bytes[0..4].iter().all(u8::is_ascii_digit)
        || !bytes[5..7].iter().all(u8::is_ascii_digit)
        || !bytes[8..10].iter().all(u8::is_ascii_digit)
    {
        return false;
    }
    let Ok(year) = s[0..4].parse::<u32>() else { return false };
    let Ok(month) = s[5..7].parse::<u32>() else { return false };
    let Ok(day) = s[8..10].parse::<u32>() else { return false };
    if !(2020..=2100).contains(&year) || !(1..=12).contains(&month) {
        return false;
    }
    let max_day = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            let leap = (year.is_multiple_of(4) && !year.is_multiple_of(100))
                || year.is_multiple_of(400);
            if leap { 29 } else { 28 }
        }
        _ => return false,
    };
    (1..=max_day).contains(&day)
}

/// Returns `true` iff `s` is a canonical 16-bit Direct-FFI hex id (`0x0000`..=`0xFFFF`, uppercase).
fn is_canonical_interface_id(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 6
        && b[0] == b'0'
        && b[1] == b'x'
        && b[2..6]
            .iter()
            .all(|&c| c.is_ascii_digit() || matches!(c, b'A'..=b'F'))
}

/// Validates a parsed [`ProgressDoc`] against the live [`RepoInventory`].
pub fn validate_progress_doc(doc: &ProgressDoc, inv: &RepoInventory) -> Vec<ValidationIssue> {
    let mut out = Vec::new();
    let p = PROGRESS_JSON_PATH;

    if doc.schema_version != SCHEMA_VERSION {
        out.push(ValidationIssue::new(
            p,
            1,
            format!("schema_version = {}", doc.schema_version),
            format!("Expected `schema_version = {SCHEMA_VERSION}`"),
        ));
    }
    if !is_valid_iso_date(&doc.updated) {
        out.push(ValidationIssue::new(
            p,
            1,
            &doc.updated,
            "`updated` must be a valid ISO date (`YYYY-MM-DD`)",
        ));
    }
    for level in Level::ALL {
        match doc.rubric.get(&level) {
            None => out.push(ValidationIssue::new(
                p,
                1,
                level.as_str(),
                format!("`rubric` is missing required level `{level}`"),
            )),
            Some(entry) if entry.name.trim().is_empty() || entry.definition.trim().is_empty() => {
                out.push(ValidationIssue::new(
                    p,
                    1,
                    level.as_str(),
                    format!("`rubric.{level}` must have non-empty `name` and `definition`"),
                ));
            }
            Some(_) => {}
        }
    }

    validate_area_entries(AreaKind::Core, &doc.areas.core, inv, &mut out);
    validate_area_entries(AreaKind::Backends, &doc.areas.backends, inv, &mut out);
    validate_area_entries(AreaKind::Framework, &doc.areas.framework, inv, &mut out);
    validate_module_entries(&doc.areas.modules, inv, &mut out);
    validate_area_entries(AreaKind::Tools, &doc.areas.tools, inv, &mut out);
    validate_area_entries(AreaKind::Hosts, &doc.areas.hosts, inv, &mut out);
    validate_area_entries(AreaKind::Examples, &doc.areas.examples, inv, &mut out);
    validate_deferred_modules(doc, inv, &mut out);
    validate_ui_maturity(doc, &mut out);

    out
}

fn validate_area_entries(
    area: AreaKind,
    entries: &[crate::AreaEntry],
    inv: &RepoInventory,
    out: &mut Vec<ValidationIssue>,
) {
    let p = PROGRESS_JSON_PATH;
    let mut prev: Option<&str> = None;
    let mut doc_ids = BTreeSet::new();

    for entry in entries {
        if let Some(prev_id) = prev
            && prev_id >= entry.id.as_str()
        {
            out.push(ValidationIssue::new(
                p,
                0,
                format!("{area}/{}", entry.id),
                format!("`areas.{area}` must be strictly sorted by unique `id` (`{prev_id}` >= `{}`)", entry.id),
            ));
        }
        prev = Some(&entry.id);
        doc_ids.insert(entry.id.as_str());

        if entry.summary.trim().is_empty() {
            out.push(ValidationIssue::new(
                p,
                0,
                format!("{area}/{}", entry.id),
                format!("`areas.{area}.{}` must have a non-empty `summary`", entry.id),
            ));
        }
        if entry.gaps.iter().any(|g| g.trim().is_empty()) {
            out.push(ValidationIssue::new(
                p,
                0,
                format!("{area}/{}", entry.id),
                format!("`areas.{area}.{}.gaps` must not contain empty strings", entry.id),
            ));
        }
        if entry.level >= Level::L2 && entry.disposition == ProgressDisposition::Implement {
            out.push(ValidationIssue::new(
                p,
                0,
                format!("{area}/{}", entry.id),
                format!(
                    "`areas.{area}.{}` is `{}` but still has `disposition = \"implement\"`; use `keep`, `keep-and-harden`, or `keep-and-wire`",
                    entry.id, entry.level
                ),
            ));
        }
    }

    let tracked = inv.area_dirs(area);
    for live in tracked {
        if !doc_ids.contains(live.as_str()) {
            out.push(ValidationIssue::new(
                p,
                0,
                format!("{}/{live}", area.repo_prefix()),
                format!(
                    "Tracked directory `{}/{live}` is missing from `docs/progress.json` (`areas.{area}`)",
                    area.repo_prefix()
                ),
            ));
        }
    }
    for id in doc_ids {
        if !tracked.contains(id) {
            out.push(ValidationIssue::new(
                p,
                0,
                format!("{area}/{id}"),
                format!(
                    "`docs/progress.json` lists stale entry `{area}/{id}` with no tracked files under `{}/{id}`",
                    area.repo_prefix()
                ),
            ));
        }
    }
}

fn validate_module_entries(
    modules: &[ModuleEntry],
    inv: &RepoInventory,
    out: &mut Vec<ValidationIssue>,
) {
    let p = PROGRESS_JSON_PATH;
    let mut prev: Option<&str> = None;
    let mut doc_ids = BTreeSet::new();
    let mut seen_interface_ids: BTreeMap<&str, &str> = BTreeMap::new();

    for m in modules {
        if let Some(prev_id) = prev
            && prev_id >= m.id.as_str()
        {
            out.push(ValidationIssue::new(
                p,
                0,
                format!("modules/{}", m.id),
                format!(
                    "`areas.modules` must be strictly sorted by unique `id` (`{prev_id}` >= `{}`)",
                    m.id
                ),
            ));
        }
        prev = Some(&m.id);
        doc_ids.insert(m.id.as_str());

        if m.summary.trim().is_empty() {
            out.push(ValidationIssue::new(
                p,
                0,
                format!("modules/{}", m.id),
                format!("`areas.modules.{}` must have a non-empty `summary`", m.id),
            ));
        }
        if m.gaps.iter().any(|g| g.trim().is_empty()) {
            out.push(ValidationIssue::new(
                p,
                0,
                format!("modules/{}", m.id),
                format!("`areas.modules.{}.gaps` must not contain empty strings", m.id),
            ));
        }

        if m.direct_spec {
            match m.interface_id.as_deref() {
                None => out.push(ValidationIssue::new(
                    p,
                    0,
                    format!("modules/{}", m.id),
                    format!(
                        "`modules.{}.interface_id` is required when `direct_spec` is true",
                        m.id
                    ),
                )),
                Some(iface) => {
                    if !is_canonical_interface_id(iface) {
                        out.push(ValidationIssue::new(
                            p,
                            0,
                            format!("modules/{}", m.id),
                            format!(
                                "`modules.{}.interface_id` `{iface}` must use canonical 4-digit uppercase hex (`0xXXXX`)",
                                m.id
                            ),
                        ));
                    }
                    if let Some(&prev_mod) = seen_interface_ids.get(iface) {
                        out.push(ValidationIssue::new(
                            p,
                            0,
                            format!("modules/{}", m.id),
                            format!(
                                "Duplicate `interface_id` `{iface}` shared by `modules.{prev_mod}` and `modules.{}`",
                                m.id
                            ),
                        ));
                    } else {
                        seen_interface_ids.insert(iface, m.id.as_str());
                    }
                }
            }
        } else if m.interface_id.is_some() {
            out.push(ValidationIssue::new(
                p,
                0,
                format!("modules/{}", m.id),
                format!(
                    "`modules.{}.interface_id` must be omitted when `direct_spec` is false",
                    m.id
                ),
            ));
        }

        let verified_leaves = m
            .leaves
            .values()
            .filter(|&&status| status == LeafStatus::Verified)
            .count();
        let stub_leaves = m
            .leaves
            .values()
            .filter(|&&status| status == LeafStatus::Stub)
            .count();
        if m.level == Level::L0 && verified_leaves > 0 {
            out.push(ValidationIssue::new(
                p,
                0,
                format!("modules/{}", m.id),
                format!(
                    "`modules.{}` is marked `L0` (zero real OS/GPU/browser execution) but lists {verified_leaves} `verified` leaf(s); promote its level or mark unverified leaves `stub`/`cross-verified`",
                    m.id
                ),
            ));
        } else if matches!(m.level, Level::L0 | Level::L1)
            && m.disposition == ProgressDisposition::Implement
            && verified_leaves >= 2
        {
            out.push(ValidationIssue::new(
                p,
                0,
                format!("modules/{}", m.id),
                format!(
                    "`modules.{}` is still `{}` with `disposition = \"implement\"` despite having {verified_leaves} `verified` platform leaves; promote to `L2`+ and update `disposition`/`gaps`",
                    m.id, m.level
                ),
            ));
        }
        if m.level >= Level::L2 && m.disposition == ProgressDisposition::Implement {
            out.push(ValidationIssue::new(
                p,
                0,
                format!("modules/{}", m.id),
                format!(
                    "`modules.{}` is `{}` but still has `disposition = \"implement\"`; use `keep`, `keep-and-harden`, or `keep-and-wire`",
                    m.id, m.level
                ),
            ));
        }
        if m.level >= Level::L2 && !m.leaves.is_empty() && verified_leaves == 0 {
            out.push(ValidationIssue::new(
                p,
                0,
                format!("modules/{}", m.id),
                format!(
                    "`modules.{}` is `{}` with tracked leaves but zero `verified` real-target leaves",
                    m.id, m.level
                ),
            ));
        }
        if m.level >= Level::L3 && stub_leaves > 0 {
            out.push(ValidationIssue::new(
                p,
                0,
                format!("modules/{}", m.id),
                format!(
                    "`modules.{}` is `{}` (zero stubs per rubric) but still lists {stub_leaves} `stub` leaf(s)",
                    m.id, m.level
                ),
            ));
        }

        if let Some(info) = inv.module_info(&m.id) {
            if m.direct_spec != info.direct_spec {
                out.push(ValidationIssue::new(
                    p,
                    0,
                    format!("modules/{}", m.id),
                    format!(
                        "`modules.{}.direct_spec` is {} but `packages/modules/{}/src/spec.rs` presence is {}",
                        m.id, m.direct_spec, m.id, info.direct_spec
                    ),
                ));
            }
            if m.direct_spec && m.interface_id != info.interface_id {
                out.push(ValidationIssue::new(
                    p,
                    0,
                    format!("modules/{}", m.id),
                    format!(
                        "`modules.{}.interface_id` is {:?} but `src/spec.rs` declares {:?}",
                        m.id, m.interface_id, info.interface_id
                    ),
                ));
            }

            let doc_leaves: BTreeSet<&str> = m.leaves.keys().map(String::as_str).collect();
            for &leaf in &doc_leaves {
                if !LEAF_ALLOWLIST.contains(&leaf) {
                    out.push(ValidationIssue::new(
                        p,
                        0,
                        format!("modules/{}/{}", m.id, leaf),
                        format!("Unknown leaf `{leaf}` on `modules.{}` (not in LEAF_ALLOWLIST)", m.id),
                    ));
                } else if !info.leaves.contains(leaf) {
                    out.push(ValidationIssue::new(
                        p,
                        0,
                        format!("modules/{}/{}", m.id, leaf),
                        format!(
                            "`modules.{}` lists leaf `{leaf}` but no tracked non-generated files exist under `packages/modules/{}/{leaf}/`",
                            m.id, m.id
                        ),
                    ));
                }
            }
            for live_leaf in &info.leaves {
                if !doc_leaves.contains(live_leaf.as_str()) {
                    out.push(ValidationIssue::new(
                        p,
                        0,
                        format!("packages/modules/{}/{live_leaf}", m.id),
                        format!(
                            "Tracked leaf `packages/modules/{}/{live_leaf}` is missing from `modules.{}.leaves`",
                            m.id, m.id
                        ),
                    ));
                }
            }

            if m.example_platforms.windows(2).any(|w| w[0] >= w[1]) {
                out.push(ValidationIssue::new(
                    p,
                    0,
                    format!("modules/{}", m.id),
                    format!("`modules.{}.example_platforms` must be strictly sorted and unique", m.id),
                ));
            }
            let doc_ex: BTreeSet<&str> = m.example_platforms.iter().map(String::as_str).collect();
            for &plat in &doc_ex {
                if !EXAMPLE_PLATFORM_ALLOWLIST.contains(&plat) {
                    out.push(ValidationIssue::new(
                        p,
                        0,
                        format!("modules/{}/example/{plat}", m.id),
                        format!(
                            "Unknown example platform `{plat}` on `modules.{}` (not in EXAMPLE_PLATFORM_ALLOWLIST)",
                            m.id
                        ),
                    ));
                } else if !info.example_platforms.contains(plat) {
                    out.push(ValidationIssue::new(
                        p,
                        0,
                        format!("modules/{}/example/{plat}", m.id),
                        format!(
                            "`modules.{}` lists example platform `{plat}` with no tracked files under `packages/modules/{}/example/{plat}/`",
                            m.id, m.id
                        ),
                    ));
                }
            }
            for live_plat in &info.example_platforms {
                if !doc_ex.contains(live_plat.as_str()) {
                    out.push(ValidationIssue::new(
                        p,
                        0,
                        format!("packages/modules/{}/example/{live_plat}", m.id),
                        format!(
                            "Tracked example platform `packages/modules/{}/example/{live_plat}` is missing from `modules.{}.example_platforms`",
                            m.id, m.id
                        ),
                    ));
                }
            }
        }
    }

    let tracked = inv.area_dirs(AreaKind::Modules);
    for live in tracked {
        if !doc_ids.contains(live.as_str()) {
            out.push(ValidationIssue::new(
                p,
                0,
                format!("packages/modules/{live}"),
                format!("Tracked module `packages/modules/{live}` is missing from `docs/progress.json` (`areas.modules`)"),
            ));
        }
    }
    for id in doc_ids {
        if !tracked.contains(id) {
            out.push(ValidationIssue::new(
                p,
                0,
                format!("modules/{id}"),
                format!("`docs/progress.json` lists stale module `{id}` with no tracked files under `packages/modules/{id}`"),
            ));
        }
    }
}

fn validate_deferred_modules(
    doc: &ProgressDoc,
    inv: &RepoInventory,
    out: &mut Vec<ValidationIssue>,
) {
    let p = PROGRESS_JSON_PATH;
    let tracked_mods = inv.area_dirs(AreaKind::Modules);
    let mut prev: Option<&str> = None;
    for d in &doc.deferred_modules {
        if let Some(prev_id) = prev
            && prev_id >= d.id.as_str()
        {
            out.push(ValidationIssue::new(
                p,
                0,
                format!("deferred_modules/{}", d.id),
                format!("`deferred_modules` must be strictly sorted by unique `id` (`{prev_id}` >= `{}`)", d.id),
            ));
        }
        prev = Some(&d.id);
        if d.id.trim().is_empty() || d.reason.trim().is_empty() {
            out.push(ValidationIssue::new(
                p,
                0,
                format!("deferred_modules/{}", d.id),
                format!("`deferred_modules.{}` must have non-empty `id` and `reason`", d.id),
            ));
        }
        if tracked_mods.contains(&d.id) {
            out.push(ValidationIssue::new(
                p,
                0,
                format!("deferred_modules/{}", d.id),
                format!(
                    "`deferred_modules` still lists `{}` even though `packages/modules/{}` exists in the repo",
                    d.id, d.id
                ),
            ));
        }
    }
}

fn validate_ui_maturity(doc: &ProgressDoc, out: &mut Vec<ValidationIssue>) {
    let p = PROGRESS_JSON_PATH;
    let tier_nums: Vec<u8> = doc.ui_maturity.tiers.iter().map(|t| t.tier).collect();
    if tier_nums != [1, 2, 3] {
        out.push(ValidationIssue::new(
            p,
            0,
            format!("ui_maturity.tiers = {tier_nums:?}"),
            "`ui_maturity.tiers` must list tiers `[1, 2, 3]` in ascending order",
        ));
    }

    let mut seen_section_ids = BTreeSet::new();
    let mut seen_ids = BTreeSet::new();
    for tier in &doc.ui_maturity.tiers {
        if tier.sections.is_empty() {
            out.push(ValidationIssue::new(
                p,
                0,
                format!("tier {}", tier.tier),
                format!("`ui_maturity` tier {} must contain at least one section", tier.tier),
            ));
        }
        for section in &tier.sections {
            if section.id.trim().is_empty() || !seen_section_ids.insert(section.id.as_str()) {
                out.push(ValidationIssue::new(
                    p,
                    0,
                    format!("tier {}.{}", tier.tier, section.id),
                    format!("`ui_maturity` section id `{}` is empty or duplicated", section.id),
                ));
            }
            if section.items.is_empty() {
                out.push(ValidationIssue::new(
                    p,
                    0,
                    format!("tier {}.{}", tier.tier, section.id),
                    format!("`ui_maturity` section `{}` must contain at least one item", section.id),
                ));
            }
            for item in &section.items {
                if item.id.trim().is_empty() || !seen_ids.insert(item.id.as_str()) {
                    out.push(ValidationIssue::new(
                        p,
                        0,
                        &item.id,
                        format!("`ui_maturity` item id `{}` is empty or duplicated", item.id),
                    ));
                }
                if item.name.trim().is_empty() || item.evidence.trim().is_empty() {
                    out.push(ValidationIssue::new(
                        p,
                        0,
                        &item.id,
                        format!("`ui_maturity` item `{}` must have non-empty `name` and `evidence`", item.id),
                    ));
                }
            }
        }
    }

    let trap_ids: Vec<u8> = doc.ui_maturity.traps.iter().map(|t| t.id).collect();
    if trap_ids != [1, 2, 3, 4, 5] {
        out.push(ValidationIssue::new(
            p,
            0,
            format!("ui_maturity.traps = {trap_ids:?}"),
            "`ui_maturity.traps` must contain traps `[1, 2, 3, 4, 5]` in ascending order",
        ));
    }
    for trap in &doc.ui_maturity.traps {
        if trap.name.trim().is_empty() || trap.summary.trim().is_empty() {
            out.push(ValidationIssue::new(
                p,
                0,
                format!("trap {}", trap.id),
                format!("`ui_maturity.traps` entry {} must have non-empty `name` and `summary`", trap.id),
            ));
        }
    }
}
