//! UI maturity inventory, architectural trap scorecard, and history snapshot models.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::SchemaError;

/// Maturity status of one clean-slate UI capability item.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum UiStatus {
    Done,
    Partial,
    Missing,
    Planned,
}

impl UiStatus {
    pub const ALL: [Self; 4] = [Self::Done, Self::Partial, Self::Missing, Self::Planned];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Done => "done",
            Self::Partial => "partial",
            Self::Missing => "missing",
            Self::Planned => "planned",
        }
    }
}

impl fmt::Display for UiStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for UiStatus {
    type Err = SchemaError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let trimmed = s.trim();
        Self::ALL
            .into_iter()
            .find(|v| v.as_str().eq_ignore_ascii_case(trimmed))
            .ok_or_else(|| {
                SchemaError(format!(
                    "unknown UI status `{trimmed}` (expected done, partial, missing, or planned)"
                ))
            })
    }
}

/// One UI capability item in the Tier 1–3 maturity inventory.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UiItem {
    pub id: String,
    pub name: String,
    pub status: UiStatus,
    pub evidence: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub edge_cases: String,
}

/// Grouped section inside a UI maturity tier.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UiSection {
    pub id: String,
    pub name: String,
    pub items: Vec<UiItem>,
}

/// Tier 1, 2, or 3 of the clean-slate UI maturity inventory.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UiTier {
    pub tier: u8,
    pub name: String,
    pub description: String,
    pub sections: Vec<UiSection>,
}

/// Architectural position against one of the five classic cross-platform UI traps.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TrapPosition {
    Avoided,
    PartiallyAvoided,
    ActionNeeded,
}

/// One entry in the 5-trap architectural scorecard.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArchTrap {
    pub id: u8,
    pub name: String,
    pub position: TrapPosition,
    pub summary: String,
}

/// Structured Tier 1–3 UI maturity inventory and 5-trap scorecard.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UiMaturity {
    pub tiers: Vec<UiTier>,
    pub traps: Vec<ArchTrap>,
}

/// One append-only snapshot line in `docs/progress-history.jsonl`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HistoryEntry {
    pub date: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    pub tracked_dirs: usize,
    pub crates: usize,
    pub modules: usize,
    pub hosts: usize,
    #[serde(default)]
    pub source_loc: u64,
    pub audited_total: usize,
    pub l0: usize,
    pub l1: usize,
    pub l2: usize,
    pub l3: usize,
    pub l4: usize,
    pub ui_t1_done: usize,
    pub ui_t1_total: usize,
    pub ui_t2_done: usize,
    pub ui_t2_total: usize,
}
