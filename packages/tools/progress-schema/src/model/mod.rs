//! Core data model for `docs/progress.json` and `docs/progress-history.jsonl`.

mod ui;

use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::SchemaError;

pub use ui::{
    ArchTrap, HistoryEntry, TrapPosition, UiItem, UiMaturity, UiSection, UiStatus, UiTier,
};

/// Honest L0–L4 quality & completeness maturity level.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Level {
    L0,
    L1,
    L2,
    L3,
    L4,
}

impl Level {
    pub const ALL: [Self; 5] = [Self::L0, Self::L1, Self::L2, Self::L3, Self::L4];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::L0 => "L0",
            Self::L1 => "L1",
            Self::L2 => "L2",
            Self::L3 => "L3",
            Self::L4 => "L4",
        }
    }
}

impl fmt::Display for Level {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Level {
    type Err = SchemaError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let trimmed = s.trim();
        Self::ALL
            .into_iter()
            .find(|v| v.as_str().eq_ignore_ascii_case(trimmed))
            .ok_or_else(|| {
                SchemaError(format!(
                    "unknown level `{trimmed}` (expected L0, L1, L2, L3, or L4)"
                ))
            })
    }
}

/// Architectural disposition of a tracked workspace directory.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ProgressDisposition {
    Keep,
    KeepAndHarden,
    KeepAndWire,
    Implement,
    Defer,
}

impl ProgressDisposition {
    pub const ALL: [Self; 5] = [
        Self::Keep,
        Self::KeepAndHarden,
        Self::KeepAndWire,
        Self::Implement,
        Self::Defer,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Keep => "keep",
            Self::KeepAndHarden => "keep-and-harden",
            Self::KeepAndWire => "keep-and-wire",
            Self::Implement => "implement",
            Self::Defer => "defer",
        }
    }
}

impl fmt::Display for ProgressDisposition {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for ProgressDisposition {
    type Err = SchemaError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let trimmed = s.trim();
        Self::ALL
            .into_iter()
            .find(|v| v.as_str().eq_ignore_ascii_case(trimmed))
            .ok_or_else(|| {
                SchemaError(format!(
                    "unknown disposition `{trimmed}` (expected keep, keep-and-harden, keep-and-wire, implement, or defer)"
                ))
            })
    }
}

/// Verification maturity of one platform leaf under `packages/modules/<id>/<leaf>/`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LeafStatus {
    /// Verified live on its native target runtime/CI (not mocks only).
    Verified,
    /// Cross-compiled, linted, or tested portably off-target; live native run pending.
    CrossVerified,
    /// Scaffolded or stubbed without real OS/renderer implementation yet.
    Stub,
}

impl LeafStatus {
    pub const ALL: [Self; 3] = [Self::Verified, Self::CrossVerified, Self::Stub];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Verified => "verified",
            Self::CrossVerified => "cross-verified",
            Self::Stub => "stub",
        }
    }
}

impl fmt::Display for LeafStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for LeafStatus {
    type Err = SchemaError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let trimmed = s.trim();
        Self::ALL
            .into_iter()
            .find(|v| v.as_str().eq_ignore_ascii_case(trimmed))
            .ok_or_else(|| {
                SchemaError(format!(
                    "unknown leaf status `{trimmed}` (expected verified, cross-verified, or stub)"
                ))
            })
    }
}

/// High-level functional category of a capability module.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ModuleCategory {
    OsService,
    Media,
    Graphics,
    Input,
    Layout,
    UiPrimitive,
    WebInterop,
    Devtools,
    Storage,
    System,
}

/// One of the seven tracked directory areas in `docs/progress.json`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AreaKind {
    Core,
    Backends,
    Framework,
    Modules,
    Tools,
    Hosts,
    Examples,
}

impl AreaKind {
    pub const ALL: [Self; 7] = [
        Self::Core,
        Self::Backends,
        Self::Framework,
        Self::Modules,
        Self::Tools,
        Self::Hosts,
        Self::Examples,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Core => "core",
            Self::Backends => "backends",
            Self::Framework => "framework",
            Self::Modules => "modules",
            Self::Tools => "tools",
            Self::Hosts => "hosts",
            Self::Examples => "examples",
        }
    }

    pub const fn repo_prefix(self) -> &'static str {
        match self {
            Self::Core => "packages/core",
            Self::Backends => "packages/backends",
            Self::Framework => "packages/framework",
            Self::Modules => "packages/modules",
            Self::Tools => "packages/tools",
            Self::Hosts => "hosts",
            Self::Examples => "examples",
        }
    }
}

impl fmt::Display for AreaKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for AreaKind {
    type Err = SchemaError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|a| a.as_str().eq_ignore_ascii_case(s.trim()))
            .ok_or_else(|| {
                SchemaError(format!(
                    "unknown area `{s}` (expected core, backends, framework, modules, tools, hosts, or examples)"
                ))
            })
    }
}

/// Definition of one L0–L4 rubric tier.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RubricEntry {
    pub name: String,
    pub definition: String,
}

/// Quality entry for a non-module tracked directory (`core`, `backends`, `framework`, `tools`,
/// `hosts`, `examples`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AreaEntry {
    pub id: String,
    pub level: Level,
    pub disposition: ProgressDisposition,
    pub summary: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gaps: Vec<String>,
}

/// Quality entry for one capability module under `packages/modules/<id>/`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModuleEntry {
    pub id: String,
    pub category: ModuleCategory,
    pub level: Level,
    pub direct_spec: bool,
    #[serde(default)]
    pub leaves: BTreeMap<String, LeafStatus>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub example_platforms: Vec<String>,
    pub disposition: ProgressDisposition,
    pub summary: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gaps: Vec<String>,
}

/// All seven tracked directory areas.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Areas {
    pub core: Vec<AreaEntry>,
    pub backends: Vec<AreaEntry>,
    pub framework: Vec<AreaEntry>,
    pub modules: Vec<ModuleEntry>,
    pub tools: Vec<AreaEntry>,
    pub hosts: Vec<AreaEntry>,
    pub examples: Vec<AreaEntry>,
}

/// A deleted pure-L0 module deferred to the backlog until backed by real OS APIs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeferredModule {
    pub id: String,
    pub reason: String,
}

/// Root document stored in `docs/progress.json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProgressDoc {
    pub schema_version: u32,
    pub updated: String,
    pub rubric: BTreeMap<Level, RubricEntry>,
    pub areas: Areas,
    pub deferred_modules: Vec<DeferredModule>,
    pub ui_maturity: UiMaturity,
}

impl ProgressDoc {
    /// Sorts every ordered collection into canonical order (`id` / `tier` ascending).
    pub fn canonicalize(&mut self) {
        self.areas.core.sort_by(|a, b| a.id.cmp(&b.id));
        self.areas.backends.sort_by(|a, b| a.id.cmp(&b.id));
        self.areas.framework.sort_by(|a, b| a.id.cmp(&b.id));
        self.areas.modules.sort_by(|a, b| a.id.cmp(&b.id));
        for module in &mut self.areas.modules {
            module.example_platforms.sort();
            module.example_platforms.dedup();
        }
        self.areas.tools.sort_by(|a, b| a.id.cmp(&b.id));
        self.areas.hosts.sort_by(|a, b| a.id.cmp(&b.id));
        self.areas.examples.sort_by(|a, b| a.id.cmp(&b.id));
        self.deferred_modules.sort_by(|a, b| a.id.cmp(&b.id));
        self.ui_maturity.tiers.sort_by_key(|t| t.tier);
        self.ui_maturity.traps.sort_by_key(|t| t.id);
    }

    /// Returns a canonical pretty-printed JSON string with sorted entries and a trailing newline.
    pub fn to_canonical_json_pretty(&self) -> Result<String, SchemaError> {
        let mut copy = self.clone();
        copy.canonicalize();
        let mut out = serde_json::to_string_pretty(&copy)
            .map_err(|e| SchemaError(format!("serialize progress.json: {e}")))?;
        out.push('\n');
        Ok(out)
    }

    /// Updates a tracked entry in `<area>/<id>`. Returns an error if not found or if `leaf_updates`
    /// is passed for a non-module area.
    #[expect(
        clippy::too_many_arguments,
        reason = "mirrors the atomic fields of one `nv progress set` mutation"
    )]
    pub fn update_entry(
        &mut self,
        area: AreaKind,
        id: &str,
        level: Option<Level>,
        disposition: Option<ProgressDisposition>,
        summary: Option<String>,
        add_gaps: &[String],
        clear_gaps: bool,
        leaf_updates: &[(String, LeafStatus)],
    ) -> Result<(), SchemaError> {
        let apply = |entry_level: &mut Level,
                     entry_disposition: &mut ProgressDisposition,
                     entry_summary: &mut String,
                     entry_gaps: &mut Vec<String>| {
            if let Some(lvl) = level {
                *entry_level = lvl;
            }
            if let Some(disp) = disposition {
                *entry_disposition = disp;
            }
            if let Some(sum) = summary {
                *entry_summary = sum;
            }
            if clear_gaps {
                entry_gaps.clear();
            }
            for gap in add_gaps {
                if !entry_gaps.contains(gap) {
                    entry_gaps.push(gap.clone());
                }
            }
        };

        if area == AreaKind::Modules {
            let entry = self
                .areas
                .modules
                .iter_mut()
                .find(|m| m.id == id)
                .ok_or_else(|| SchemaError(format!("module `{id}` not found in docs/progress.json")))?;
            apply(
                &mut entry.level,
                &mut entry.disposition,
                &mut entry.summary,
                &mut entry.gaps,
            );
            for (leaf, status) in leaf_updates {
                entry.leaves.insert(leaf.clone(), *status);
            }
            return Ok(());
        }

        if !leaf_updates.is_empty() {
            return Err(SchemaError(format!(
                "`--leaf` is only valid for `modules/<id>`, not `{area}/{id}`"
            )));
        }

        let entries = match area {
            AreaKind::Core => &mut self.areas.core,
            AreaKind::Backends => &mut self.areas.backends,
            AreaKind::Framework => &mut self.areas.framework,
            AreaKind::Tools => &mut self.areas.tools,
            AreaKind::Hosts => &mut self.areas.hosts,
            AreaKind::Examples => &mut self.areas.examples,
            AreaKind::Modules => unreachable!(),
        };
        let entry = entries
            .iter_mut()
            .find(|e| e.id == id)
            .ok_or_else(|| SchemaError(format!("`{area}/{id}` not found in docs/progress.json")))?;
        apply(
            &mut entry.level,
            &mut entry.disposition,
            &mut entry.summary,
            &mut entry.gaps,
        );
        Ok(())
    }

    /// Updates a `ui_maturity` item by its unique kebab-case `id`.
    pub fn update_ui_item(
        &mut self,
        item_id: &str,
        status: UiStatus,
        evidence: Option<String>,
    ) -> Result<(), SchemaError> {
        for tier in &mut self.ui_maturity.tiers {
            for section in &mut tier.sections {
                if let Some(item) = section.items.iter_mut().find(|i| i.id == item_id) {
                    item.status = status;
                    if let Some(ev) = evidence {
                        item.evidence = ev;
                    }
                    return Ok(());
                }
            }
        }
        Err(SchemaError(format!(
            "UI maturity item `{item_id}` not found in docs/progress.json"
        )))
    }
}
