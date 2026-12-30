//! Accessibility comparison model (Internal `SemanticTree` vs OS a11y tree parity diffing) and
//! structured diagnostic ID catalog with clickable repair actions for all `devtools::a11y` checks.

pub mod view;

use std::collections::BTreeMap;

use nativeview_engine::devtools::{A11yNodeWire, DevToolsRequest, DevToolsResponse, PluginValue};
use nativeview_reactive::untrack;

use crate::state::DevToolsState;

/// Well-known plugin id for live OS accessibility tree snapshots (`NSAccessibility` / UIA / ARIA).
pub const OS_A11Y_PLUGIN_ID: &str = "nv.os_a11y";

/// Structured diagnostic metadata & clickable repair action for one `devtools::a11y` rule code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct A11yDiagnosticSpec {
    /// Stable structured diagnostic ID (e.g. `"NV-A11Y-001"`).
    pub diag_id: &'static str,
    /// Corresponding WCAG 2.x success criterion.
    pub wcag: &'static str,
    /// Short repair action button label.
    pub repair_label: &'static str,
    /// Target `NodeStore` table for quick live edit (empty when jump-only).
    pub repair_table: &'static str,
    /// Target `NodeStore` field for quick live edit (empty when jump-only).
    pub repair_field: &'static str,
    /// Suggested initial value pre-filled in the inline editor.
    pub repair_suggested: &'static str,
    /// Documentation anchor link for this diagnostic ID.
    pub docs_ref: &'static str,
}

/// Maps a `devtools::a11y` issue code to its structured diagnostic ID and clickable repair target
/// (polarity-aware for `LOW_CONTRAST`, jump-only for unknown codes).
pub fn diagnostic_spec_for_code(code: &str, dark_mode: bool) -> A11yDiagnosticSpec {
    match code {
        "MISSING_NAME" => A11yDiagnosticSpec {
            diag_id: "NV-A11Y-001",
            wcag: "WCAG 4.1.2",
            repair_label: "Set aria label",
            repair_table: "nv.accessibility",
            repair_field: "label",
            repair_suggested: "Action",
            docs_ref: "docs/accessibility#nv-a11y-001",
        },
        "LOW_CONTRAST" => A11yDiagnosticSpec {
            diag_id: "NV-A11Y-002",
            wcag: "WCAG 1.4.3",
            repair_label: "Fix text color",
            repair_table: "nv.typography",
            repair_field: "color",
            repair_suggested: if dark_mode { "#f8fafc" } else { "#0f172a" },
            docs_ref: "docs/accessibility#nv-a11y-002",
        },
        "SMALL_TOUCH_TARGET" => A11yDiagnosticSpec {
            diag_id: "NV-A11Y-003",
            wcag: "WCAG 2.5.8",
            repair_label: "Grow target >=24pt",
            repair_table: "nv.layout",
            repair_field: "min_width",
            repair_suggested: "24px",
            docs_ref: "docs/accessibility#nv-a11y-003",
        },
        "HEADING_SKIP" => A11yDiagnosticSpec {
            diag_id: "NV-A11Y-004",
            wcag: "WCAG 1.3.1",
            repair_label: "Fix heading level",
            repair_table: "nv.accessibility",
            repair_field: "level",
            repair_suggested: "2",
            docs_ref: "docs/accessibility#nv-a11y-004",
        },
        "HIDDEN_FOCUSABLE" => A11yDiagnosticSpec {
            diag_id: "NV-A11Y-005",
            wcag: "WCAG 4.1.2",
            repair_label: "Disable focusable",
            repair_table: "nv.interaction",
            repair_field: "focusable",
            repair_suggested: "false",
            docs_ref: "docs/accessibility#nv-a11y-005",
        },
        "DUPLICATE_TEST_ID" => A11yDiagnosticSpec {
            diag_id: "NV-A11Y-006",
            wcag: "NV Testability",
            repair_label: "Edit test_id",
            repair_table: "nv.debug_id",
            repair_field: "test_id",
            repair_suggested: "unique-id",
            docs_ref: "docs/accessibility#nv-a11y-006",
        },
        "HIDES_CONTROL" => A11yDiagnosticSpec {
            diag_id: "NV-A11Y-007",
            wcag: "WCAG 4.1.2",
            repair_label: "Make it presentational",
            repair_table: "nv.accessibility",
            repair_field: "role",
            repair_suggested: "presentation",
            docs_ref: "docs/accessibility#nv-a11y-007",
        },
        _ => A11yDiagnosticSpec {
            diag_id: "NV-A11Y-099",
            wcag: "WCAG 2.1",
            repair_label: "Inspect node",
            repair_table: "",
            repair_field: "",
            repair_suggested: "",
            docs_ref: "docs/accessibility",
        },
    }
}

/// One node read from the host OS accessibility tree (`NSAccessibility`, UIA, TalkBack, Web ARIA).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OsA11yNode {
    /// Linked NativeView `NodeId` raw value (`0` if an OS-only synthetic node).
    pub node_id: u32,
    /// Tree nesting depth.
    pub depth: u16,
    /// Native OS role name (e.g. `"AXButton"`, `"AXStaticText"`, `"button"`).
    pub os_role: String,
    /// Normalized canonical ARIA role for parity comparison (e.g. `"button"`, `"text"`).
    pub normalized_role: String,
    /// Accessible title / label exposed to assistive technologies.
    pub name: String,
    /// Whether the OS exposes this element as focusable/interactive.
    pub focusable: bool,
    /// Native OS trait / state tags.
    pub traits: Vec<String>,
}

/// Snapshot of the host OS accessibility tree.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OsA11yTreeSnapshot {
    /// Platform bridge name (e.g. `"macOS NSAccessibility"`, `"Web ARIA DOM"`, `"Projected OS Bridge"`).
    pub platform: String,
    /// `true` when captured live from the host OS bridge (`nv.os_a11y` plugin); `false` when
    /// projected deterministically from the internal `SemanticTree`.
    pub is_live: bool,
    /// Flat pre-order list of OS accessibility nodes.
    pub nodes: Vec<OsA11yNode>,
}

/// Parity status between an internal `SemanticTree` node and its OS accessibility counterpart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum A11yParityStatus {
    /// Role and accessible name verified identical against a live OS accessibility bridge.
    Matched,
    /// Projected preview only (host has not published a live `nv.os_a11y` bridge snapshot).
    Projected,
    /// OS exposed a different semantic role than internal `SemanticTree`.
    RoleMismatch,
    /// OS exposed a different accessible name/label than internal `SemanticTree`.
    NameMismatch,
    /// Node exists in internal `SemanticTree` but is absent from the OS accessibility tree.
    MissingInOs,
    /// Node exists only in the OS accessibility tree (or is a duplicate OS `node_id` entry).
    ExtraInOs,
}

impl A11yParityStatus {
    /// Short badge text for side-by-side comparison rows.
    #[inline]
    pub const fn badge(self) -> &'static str {
        match self {
            Self::Matched => "MATCH",
            Self::Projected => "PROJECTED",
            Self::RoleMismatch => "ROLE DIFF",
            Self::NameMismatch => "NAME DIFF",
            Self::MissingInOs => "MISSING IN OS",
            Self::ExtraInOs => "EXTRA OS",
        }
    }

    /// Returns `true` when this row represents a verified divergence between internal and live OS trees.
    #[inline]
    pub const fn is_diff(self) -> bool {
        matches!(
            self,
            Self::RoleMismatch | Self::NameMismatch | Self::MissingInOs | Self::ExtraInOs
        )
    }
}

/// One aligned row in the side-by-side internal `SemanticTree` vs OS accessibility tree table.
#[derive(Debug, Clone, PartialEq)]
pub struct A11yComparisonRow {
    /// Shared `NodeId` raw value (`0` for unlinked OS-only nodes).
    pub node_id: u32,
    /// Internal `SemanticTree` node, if present.
    pub internal: Option<A11yNodeWire>,
    /// OS accessibility tree node, if present.
    pub os: Option<OsA11yNode>,
    /// Computed parity status.
    pub status: A11yParityStatus,
}

/// Maps a canonical WAI-ARIA role to its standard macOS `NSAccessibility` role name.
pub fn aria_to_projected_os_role(aria_role: &str) -> &'static str {
    match aria_role {
        "root" => "AXWindow",
        "button" => "AXButton",
        "link" => "AXLink",
        "heading" => "AXHeading",
        "text" => "AXStaticText",
        "textbox" | "searchbox" => "AXTextField",
        "checkbox" => "AXCheckBox",
        "switch" => "AXCheckBox[switch]",
        "radio" => "AXRadioButton",
        "slider" => "AXSlider",
        "img" => "AXImage",
        "dialog" | "alertdialog" => "AXSheet",
        "tab" => "AXRadioButton[tab]",
        "tablist" => "AXTabGroup",
        "list" => "AXList",
        "listitem" => "AXGroup[item]",
        _ => "AXGroup",
    }
}

/// Normalizes an OS accessibility role (`NSAccessibility`, UIA, Android, ARIA) to a canonical
/// ARIA role for parity diffing.
pub fn normalize_os_role(os_role: &str) -> String {
    match os_role {
        "AXWindow" | "AXApplication" | "UIA_WindowControlTypeId" => "root".to_owned(),
        "AXButton" | "UIA_ButtonControlTypeId" | "android.widget.Button" => "button".to_owned(),
        "AXLink" | "UIA_HyperlinkControlTypeId" => "link".to_owned(),
        "AXHeading" => "heading".to_owned(),
        "AXStaticText" | "UIA_TextControlTypeId" | "android.widget.TextView" => "text".to_owned(),
        "AXTextField" | "AXTextArea" | "UIA_EditControlTypeId" | "android.widget.EditText" => {
            "textbox".to_owned()
        }
        "AXCheckBox" | "UIA_CheckBoxControlTypeId" | "android.widget.CheckBox" => {
            "checkbox".to_owned()
        }
        "AXCheckBox[switch]" | "android.widget.Switch" => "switch".to_owned(),
        "AXRadioButton" | "UIA_RadioButtonControlTypeId" | "android.widget.RadioButton" => {
            "radio".to_owned()
        }
        "AXRadioButton[tab]" | "UIA_TabItemControlTypeId" => "tab".to_owned(),
        "AXTabGroup" | "UIA_TabControlTypeId" => "tablist".to_owned(),
        "AXSlider" | "UIA_SliderControlTypeId" | "android.widget.SeekBar" => "slider".to_owned(),
        "AXImage" | "UIA_ImageControlTypeId" | "android.widget.ImageView" => "img".to_owned(),
        "AXSheet" | "AXDialog" => "dialog".to_owned(),
        "AXList" | "UIA_ListControlTypeId" => "list".to_owned(),
        "AXGroup[item]" | "UIA_ListItemControlTypeId" => "listitem".to_owned(),
        "AXGroup" | "UIA_GroupControlTypeId" => "generic".to_owned(),
        other => other.chars().map(|c| c.to_ascii_lowercase()).collect(),
    }
}

/// Projects a deterministic OS accessibility tree preview from internal `SemanticTree` nodes when
/// the host has not registered a live `nv.os_a11y` bridge snapshot plugin.
pub fn project_os_a11y_fallback(internal: &[A11yNodeWire]) -> OsA11yTreeSnapshot {
    let nodes = internal
        .iter()
        .map(|n| OsA11yNode {
            node_id: n.node_id.raw(),
            depth: n.depth,
            os_role: aria_to_projected_os_role(&n.role).to_owned(),
            normalized_role: n.role.clone(),
            name: n.name.clone(),
            focusable: n.focusable,
            traits: n.states.clone(),
        })
        .collect();
    OsA11yTreeSnapshot {
        platform: "Projected OS Bridge (no live nv.os_a11y)".to_owned(),
        is_live: false,
        nodes,
    }
}

/// Aligns internal `SemanticTree` nodes against `os_tree` by slice index (so duplicate OS
/// `node_id`s are never silently dropped and surface as [`A11yParityStatus::ExtraInOs`]).
pub fn compute_a11y_comparison(
    internal: &[A11yNodeWire],
    os_tree: &OsA11yTreeSnapshot,
) -> Vec<A11yComparisonRow> {
    let mut os_indices_by_id: BTreeMap<u32, Vec<usize>> = BTreeMap::new();
    for (idx, os_n) in os_tree.nodes.iter().enumerate() {
        if os_n.node_id != 0 {
            os_indices_by_id.entry(os_n.node_id).or_default().push(idx);
        }
    }
    let mut consumed = vec![false; os_tree.nodes.len()];
    let mut rows = Vec::with_capacity(internal.len() + os_tree.nodes.len());

    for int_n in internal {
        let matched_idx = os_indices_by_id
            .get(&int_n.node_id.raw())
            .and_then(|indices| indices.iter().copied().find(|&i| !consumed[i]));
        match matched_idx {
            Some(os_idx) => {
                consumed[os_idx] = true;
                let os_n = &os_tree.nodes[os_idx];
                let status = if !os_tree.is_live {
                    A11yParityStatus::Projected
                } else {
                    let role_eq = os_n.normalized_role.eq_ignore_ascii_case(&int_n.role);
                    let name_eq = os_n.name.trim() == int_n.name.trim();
                    if !role_eq {
                        A11yParityStatus::RoleMismatch
                    } else if !name_eq {
                        A11yParityStatus::NameMismatch
                    } else {
                        A11yParityStatus::Matched
                    }
                };
                rows.push(A11yComparisonRow {
                    node_id: int_n.node_id.raw(),
                    internal: Some(int_n.clone()),
                    os: Some(os_n.clone()),
                    status,
                });
            }
            None => rows.push(A11yComparisonRow {
                node_id: int_n.node_id.raw(),
                internal: Some(int_n.clone()),
                os: None,
                status: if os_tree.is_live {
                    A11yParityStatus::MissingInOs
                } else {
                    A11yParityStatus::Projected
                },
            }),
        }
    }

    for (idx, os_n) in os_tree.nodes.iter().enumerate() {
        if !consumed[idx] {
            rows.push(A11yComparisonRow {
                node_id: os_n.node_id,
                internal: None,
                os: Some(os_n.clone()),
                status: A11yParityStatus::ExtraInOs,
            });
        }
    }
    rows
}

/// Parses a live [`OsA11yTreeSnapshot`] from an `nv.os_a11y` [`PluginValue`].
pub fn parse_os_a11y_plugin(value: &PluginValue) -> OsA11yTreeSnapshot {
    let platform = value
        .get("platform")
        .and_then(PluginValue::as_str)
        .unwrap_or("Live OS A11y")
        .to_owned();
    let mut nodes = Vec::new();
    if let Some(PluginValue::List(list)) = value.get("nodes") {
        for item in list {
            let node_id = item
                .get("node_id")
                .and_then(PluginValue::as_i64)
                .and_then(|n| u32::try_from(n).ok())
                .unwrap_or(0);
            let depth = item
                .get("depth")
                .and_then(PluginValue::as_i64)
                .and_then(|n| u16::try_from(n).ok())
                .unwrap_or(0);
            let os_role = item
                .get("os_role")
                .and_then(PluginValue::as_str)
                .unwrap_or("AXGroup")
                .to_owned();
            let normalized_role = item
                .get("normalized_role")
                .and_then(PluginValue::as_str)
                .map(str::to_owned)
                .unwrap_or_else(|| normalize_os_role(&os_role));
            let name = item
                .get("name")
                .and_then(PluginValue::as_str)
                .unwrap_or("")
                .to_owned();
            let focusable = item
                .get("focusable")
                .and_then(PluginValue::as_bool)
                .unwrap_or(false);
            let traits = match item.get("traits") {
                Some(PluginValue::List(t)) => t
                    .iter()
                    .filter_map(PluginValue::as_str)
                    .map(str::to_owned)
                    .collect(),
                _ => Vec::new(),
            };
            nodes.push(OsA11yNode {
                node_id,
                depth,
                os_role,
                normalized_role,
                name,
                focusable,
                traits,
            });
        }
    }
    OsA11yTreeSnapshot {
        platform,
        is_live: true,
        nodes,
    }
}

/// Encodes an [`OsA11yTreeSnapshot`] into the canonical `nv.os_a11y` [`PluginValue`].
pub fn os_a11y_to_plugin_value(snap: &OsA11yTreeSnapshot) -> PluginValue {
    let nodes: Vec<PluginValue> = snap
        .nodes
        .iter()
        .map(|n| {
            PluginValue::map([
                ("node_id", PluginValue::Int(i64::from(n.node_id))),
                ("depth", PluginValue::Int(i64::from(n.depth))),
                ("os_role", PluginValue::Str(n.os_role.clone())),
                (
                    "normalized_role",
                    PluginValue::Str(n.normalized_role.clone()),
                ),
                ("name", PluginValue::Str(n.name.clone())),
                ("focusable", PluginValue::Bool(n.focusable)),
                (
                    "traits",
                    PluginValue::List(n.traits.iter().cloned().map(PluginValue::Str).collect()),
                ),
            ])
        })
        .collect();
    PluginValue::map([
        ("platform", PluginValue::Str(snap.platform.clone())),
        ("nodes", PluginValue::List(nodes)),
    ])
}

impl DevToolsState {
    /// Refreshes the OS a11y tree via `nv.os_a11y` plugin snapshot, falling back to an honest
    /// projected preview when no live OS bridge snapshot is published.
    pub fn refresh_os_a11y(&self) {
        if let DevToolsResponse::PluginData { value, .. } =
            self.request(&DevToolsRequest::GetPluginSnapshot {
                plugin_id: OS_A11Y_PLUGIN_ID.to_owned(),
            })
        {
            self.os_a11y.set(parse_os_a11y_plugin(&value));
            return;
        }
        let audit = untrack(|| self.a11y.get());
        self.os_a11y.set(project_os_a11y_fallback(&audit.nodes));
    }

    /// Executes a clickable repair link for an accessibility finding: navigates to `node_id` in
    /// the Elements tab and opens the inline field editor when the diagnostic code maps to a
    /// concrete field (unknown codes jump to the node without opening a bogus editor).
    pub fn repair_a11y_issue(&self, node_id: u32, code: &str) {
        let dark = untrack(|| self.dark_mode.get());
        let spec = diagnostic_spec_for_code(code, dark);
        self.jump_to_node(node_id);
        if !spec.repair_table.is_empty() && !spec.repair_field.is_empty() {
            self.begin_edit(
                spec.repair_table.to_owned(),
                spec.repair_field.to_owned(),
                spec.repair_suggested.to_owned(),
            );
            self.status_note.set(Some(format!(
                "{} ({}) · editing {}.{} on #{node_id}",
                spec.diag_id, spec.wcag, spec.repair_table, spec.repair_field
            )));
        } else {
            self.status_note.set(Some(format!(
                "{} ({}) · inspecting #{node_id}",
                spec.diag_id, spec.wcag
            )));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a11y_comparison_detects_all_parity_states_duplicate_os_ids_and_projected_fallback() {
        let internal = vec![
            A11yNodeWire {
                node_id: nativeview_abi::NodeId::from_raw_or_null(1),
                depth: 0,
                role: "button".to_owned(),
                name: "Save".to_owned(),
                focusable: true,
                disabled: false,
                level: None,
                states: vec![],
                rect: None,
            },
            A11yNodeWire {
                node_id: nativeview_abi::NodeId::from_raw_or_null(2),
                depth: 1,
                role: "heading".to_owned(),
                name: "Settings".to_owned(),
                focusable: false,
                disabled: false,
                level: Some(1),
                states: vec![],
                rect: None,
            },
            A11yNodeWire {
                node_id: nativeview_abi::NodeId::from_raw_or_null(3),
                depth: 1,
                role: "button".to_owned(),
                name: "Close".to_owned(),
                focusable: true,
                disabled: false,
                level: None,
                states: vec![],
                rect: None,
            },
            A11yNodeWire {
                node_id: nativeview_abi::NodeId::from_raw_or_null(4),
                depth: 1,
                role: "link".to_owned(),
                name: "Docs".to_owned(),
                focusable: true,
                disabled: false,
                level: None,
                states: vec![],
                rect: None,
            },
        ];

        // Projected fallback must report `Projected`, never `Matched`!
        let proj = project_os_a11y_fallback(&internal);
        assert!(!proj.is_live);
        let proj_rows = compute_a11y_comparison(&internal, &proj);
        assert!(
            proj_rows
                .iter()
                .all(|r| r.status == A11yParityStatus::Projected)
        );

        // Live OS tree with duplicate node_id=1 surfaces second entry as ExtraInOs
        let os = OsA11yTreeSnapshot {
            platform: "macOS NSAccessibility".to_owned(),
            is_live: true,
            nodes: vec![
                OsA11yNode {
                    node_id: 1,
                    depth: 0,
                    os_role: "AXButton".to_owned(),
                    normalized_role: "button".to_owned(),
                    name: "Save".to_owned(),
                    focusable: true,
                    traits: vec![],
                },
                OsA11yNode {
                    node_id: 1,
                    depth: 0,
                    os_role: "AXButton".to_owned(),
                    normalized_role: "button".to_owned(),
                    name: "Duplicate Save".to_owned(),
                    focusable: true,
                    traits: vec![],
                },
                OsA11yNode {
                    node_id: 2,
                    depth: 1,
                    os_role: "AXStaticText".to_owned(),
                    normalized_role: "text".to_owned(),
                    name: "Settings".to_owned(),
                    focusable: false,
                    traits: vec![],
                },
                OsA11yNode {
                    node_id: 3,
                    depth: 1,
                    os_role: "AXButton".to_owned(),
                    normalized_role: "button".to_owned(),
                    name: "".to_owned(),
                    focusable: true,
                    traits: vec![],
                },
                OsA11yNode {
                    node_id: 0,
                    depth: 1,
                    os_role: "AXScrollBar".to_owned(),
                    normalized_role: "scrollbar".to_owned(),
                    name: "".to_owned(),
                    focusable: false,
                    traits: vec![],
                },
            ],
        };
        let decoded = parse_os_a11y_plugin(&os_a11y_to_plugin_value(&os));
        assert_eq!(decoded, os);

        let rows = compute_a11y_comparison(&internal, &decoded);
        assert_eq!(rows.len(), 6);
        assert_eq!(rows[0].status, A11yParityStatus::Matched);
        assert_eq!(rows[1].status, A11yParityStatus::RoleMismatch);
        assert_eq!(rows[2].status, A11yParityStatus::NameMismatch);
        assert_eq!(rows[3].status, A11yParityStatus::MissingInOs);
        assert_eq!(rows[4].status, A11yParityStatus::ExtraInOs);
        assert_eq!(rows[5].status, A11yParityStatus::ExtraInOs);

        // Every projected AX role round-trips through normalize_os_role
        for role in [
            "root", "button", "link", "heading", "text", "textbox", "checkbox", "switch", "radio",
            "slider", "img", "dialog", "tab", "tablist", "list", "listitem", "generic",
        ] {
            let os_role = aria_to_projected_os_role(role);
            assert_eq!(
                normalize_os_role(os_role),
                role,
                "roundtrip failed for {role} -> {os_role}"
            );
        }

        // Polarity-aware LOW_CONTRAST and jump-only unknown diagnostic
        assert_eq!(
            diagnostic_spec_for_code("LOW_CONTRAST", true).repair_suggested,
            "#f8fafc"
        );
        assert_eq!(
            diagnostic_spec_for_code("LOW_CONTRAST", false).repair_suggested,
            "#0f172a"
        );
        assert!(
            diagnostic_spec_for_code("UNKNOWN_RULE", true)
                .repair_table
                .is_empty()
        );
    }
}
