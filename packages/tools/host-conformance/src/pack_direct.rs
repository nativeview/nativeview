//! Opt-in single-sourced pack-level Direct-FFI & `desktop-menu` conformance suite
//! (`feature = "pack-probes"`, `docs/design/archive/host-conformance.md` §5 Phase 3).
//!
//! Runs strictly outside zero-module backend conformance (`cases()`). Defines one canonical set of
//! `desktop-menu` trees/patches/invalid-DAG wire payloads and Direct-FFI OS module contract vectors
//! (`clipboard`, `filesystem`, `linking`, `system-env`) consumed directly by Rust hosts (`skia-shell`)
//! and emitted into `pack_direct_conformance.generated.hpp` for C++ desktop hosts (`macos`, `gtk`, `qt`).

use nativeview_abi::NvModStatus;
use nativeview_codec::{ByteWriter, NvEncode};
use nativeview_desktop_menu::{MenuItemKind, MenuItemPatch, MenuItemSpec, PredefinedMenuRole};

use crate::hosts::Host;
use crate::runner::Report;

/// Expected observable state of one realized native OS menu item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExpectedMenuItem {
    pub item_id: u32,
    pub label: &'static str,
    pub enabled: bool,
    pub checked: bool,
}

/// Realized native OS menu item snapshot returned by a host probe.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuItemDump {
    pub label: String,
    pub enabled: bool,
    pub checked: bool,
}

/// Theme snapshot returned by a host probe's Direct-FFI `system-env` leaf.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThemeSnapshotDump {
    pub color_scheme: u8,
    pub scale_factor_x100: u16,
    pub font_scale_x1000: u16,
}

/// Single-sourced Direct-FFI + `desktop-menu` conformance vectors shared across Rust and C++ hosts.
#[derive(Debug, Clone)]
pub struct DirectPackVectors {
    pub menu_items_wire: Vec<u8>,
    pub menu_patch_wire: Vec<u8>,
    pub invalid_menu_wires: Vec<(&'static str, Vec<u8>)>,
    pub expected_menu_initial: Vec<ExpectedMenuItem>,
    pub expected_menu_patched: Vec<ExpectedMenuItem>,
    pub clipboard_utf8: &'static str,
    pub clipboard_large_len: usize,
    pub clipboard_nul: &'static [u8],
    pub standard_path_kinds: Vec<u8>,
    pub linking_valid_url: &'static str,
    pub linking_invalid_can_open_urls: Vec<&'static str>,
    pub linking_blocked_open_url: &'static str,
}

/// Canonical 6-item `desktop-menu` tree (Submenu, Action, Checkbox, 2x Radio in group 1, Separator).
#[must_use]
pub fn canonical_menu_items() -> Vec<MenuItemSpec> {
    vec![
        MenuItemSpec {
            id: 1,
            parent_id: 0,
            kind: MenuItemKind::Submenu,
            role: PredefinedMenuRole::None,
            label: "File".to_owned(),
            accelerator: String::new(),
            enabled: true,
            checked: false,
            radio_group: 0,
        },
        MenuItemSpec {
            id: 10,
            parent_id: 1,
            kind: MenuItemKind::Action,
            role: PredefinedMenuRole::None,
            label: "New".to_owned(),
            accelerator: "CmdOrCtrl+N".to_owned(),
            enabled: true,
            checked: false,
            radio_group: 0,
        },
        MenuItemSpec {
            id: 11,
            parent_id: 1,
            kind: MenuItemKind::Checkbox,
            role: PredefinedMenuRole::None,
            label: "Preview".to_owned(),
            accelerator: "Meta+P".to_owned(),
            enabled: true,
            checked: false,
            radio_group: 0,
        },
        MenuItemSpec {
            id: 12,
            parent_id: 1,
            kind: MenuItemKind::Radio,
            role: PredefinedMenuRole::None,
            label: "Light".to_owned(),
            accelerator: String::new(),
            enabled: true,
            checked: true,
            radio_group: 1,
        },
        MenuItemSpec {
            id: 13,
            parent_id: 1,
            kind: MenuItemKind::Radio,
            role: PredefinedMenuRole::None,
            label: "Dark".to_owned(),
            accelerator: String::new(),
            enabled: true,
            checked: false,
            radio_group: 1,
        },
        MenuItemSpec {
            id: 14,
            parent_id: 1,
            kind: MenuItemKind::Separator,
            role: PredefinedMenuRole::None,
            label: String::new(),
            accelerator: String::new(),
            enabled: true,
            checked: false,
            radio_group: 0,
        },
    ]
}

/// Canonical incremental patch updating item `11` (`Preview` -> `Live Preview`, disabled, checked).
#[must_use]
pub fn canonical_menu_patch() -> MenuItemPatch {
    MenuItemPatch {
        item_id: 11,
        label: Some("Live Preview".to_owned()),
        enabled: Some(false),
        checked: Some(true),
    }
}

fn encode_items_wire(items: &[MenuItemSpec]) -> Vec<u8> {
    let mut w = ByteWriter::new();
    items.to_vec().encode(&mut w).expect("canonical menu items encode cleanly");
    w.into_bytes()
}

fn encode_patch_wire(patch: &MenuItemPatch) -> Vec<u8> {
    let mut w = ByteWriter::new();
    patch.encode(&mut w).expect("canonical menu patch encodes cleanly");
    w.into_bytes()
}

/// Invalid DAG menu payloads that every desktop host MUST reject with `NV_MOD_INVALID_ARG`.
#[must_use]
pub fn canonical_invalid_menu_trees() -> Vec<(&'static str, Vec<MenuItemSpec>)> {
    let item = |id: u32, parent_id: u32, kind: MenuItemKind, label: &str| MenuItemSpec {
        id,
        parent_id,
        kind,
        role: PredefinedMenuRole::None,
        label: label.to_owned(),
        accelerator: String::new(),
        enabled: true,
        checked: false,
        radio_group: 0,
    };
    vec![
        (
            "duplicate_id",
            vec![
                item(1, 0, MenuItemKind::Submenu, "A"),
                item(1, 0, MenuItemKind::Submenu, "B"),
            ],
        ),
        ("missing_parent", vec![item(10, 999, MenuItemKind::Action, "Orphan")]),
        (
            "cycle",
            vec![
                item(1, 2, MenuItemKind::Submenu, "A"),
                item(2, 1, MenuItemKind::Submenu, "B"),
            ],
        ),
    ]
}

/// Evaluates the complete single-sourced Direct-FFI + `desktop-menu` conformance vectors.
#[must_use]
pub fn direct_pack_vectors() -> DirectPackVectors {
    let items = canonical_menu_items();
    let patch = canonical_menu_patch();
    let invalid_menu_wires = canonical_invalid_menu_trees()
        .into_iter()
        .map(|(name, tree)| (name, encode_items_wire(&tree)))
        .collect();
    DirectPackVectors {
        menu_items_wire: encode_items_wire(&items),
        menu_patch_wire: encode_patch_wire(&patch),
        invalid_menu_wires,
        expected_menu_initial: vec![
            ExpectedMenuItem { item_id: 10, label: "New", enabled: true, checked: false },
            ExpectedMenuItem { item_id: 11, label: "Preview", enabled: true, checked: false },
            ExpectedMenuItem { item_id: 12, label: "Light", enabled: true, checked: true },
            ExpectedMenuItem { item_id: 13, label: "Dark", enabled: true, checked: false },
        ],
        expected_menu_patched: vec![
            ExpectedMenuItem { item_id: 10, label: "New", enabled: true, checked: false },
            ExpectedMenuItem { item_id: 11, label: "Live Preview", enabled: false, checked: true },
            ExpectedMenuItem { item_id: 12, label: "Light", enabled: true, checked: true },
            ExpectedMenuItem { item_id: 13, label: "Dark", enabled: true, checked: false },
        ],
        clipboard_utf8: "nv-pack-conformance-\u{1F680}",
        clipboard_large_len: 20_000,
        clipboard_nul: b"abc\0def",
        standard_path_kinds: vec![1, 2, 3, 4, 5, 6],
        linking_valid_url: "https://example.com",
        linking_invalid_can_open_urls: vec!["", "not a url", "mailto:", "https://example.com/a\nb"],
        linking_blocked_open_url: "javascript:alert(1)",
    }
}

/// Host probe interface for the Direct-FFI + `desktop-menu` pack conformance suite (Rust hosts).
pub trait DirectPackProbe {
    fn set_app_menu(&mut self, items: Vec<MenuItemSpec>) -> Result<(), NvModStatus>;
    fn update_menu_item(&mut self, patch: MenuItemPatch) -> Result<(), NvModStatus>;
    fn inspect_menu_item(&mut self, item_id: u32) -> Option<MenuItemDump>;

    fn clipboard_clear(&mut self) -> Result<(), NvModStatus>;
    fn clipboard_has_text(&mut self) -> Result<bool, NvModStatus>;
    fn clipboard_read_text(&mut self) -> Result<Option<String>, NvModStatus>;
    fn clipboard_write_text_raw(&mut self, bytes: &[u8]) -> Result<(), NvModStatus>;

    fn filesystem_standard_path(&mut self, kind: u8) -> Result<String, NvModStatus>;

    fn linking_can_open_url(&mut self, url: &str) -> Result<bool, NvModStatus>;
    fn linking_open_url(&mut self, url: &str) -> Result<(), NvModStatus>;

    fn system_env_theme(&mut self) -> Result<ThemeSnapshotDump, NvModStatus>;
    fn system_env_locale(&mut self) -> Result<String, NvModStatus>;
}

fn check_menu_dump(
    case: &str,
    phase: &str,
    expected: &[ExpectedMenuItem],
    probe: &mut dyn DirectPackProbe,
    failures: &mut Vec<String>,
) {
    for e in expected {
        match probe.inspect_menu_item(e.item_id) {
            None => failures.push(format!("{case} ({phase}): missing menu item {}", e.item_id)),
            Some(got) => {
                if got.label != e.label || got.enabled != e.enabled || got.checked != e.checked {
                    failures.push(format!(
                        "{case} ({phase}): item {} got ({:?}, enabled={}, checked={}), want ({:?}, enabled={}, checked={})",
                        e.item_id, got.label, got.enabled, got.checked, e.label, e.enabled, e.checked
                    ));
                }
            }
        }
    }
}

/// Runs all 5 single-sourced Direct-FFI & `desktop-menu` pack conformance cases on `host`.
#[must_use]
pub fn run_direct_pack(_host: Host, probe: &mut dyn DirectPackProbe) -> Report {
    let v = direct_pack_vectors();
    let mut report = Report { cases: 5, ran: 0, skipped: Vec::new(), failures: Vec::new() };

    // 1. desktop-menu structure dump, live item patch, and invalid-DAG rejection.
    {
        let case = "pack_direct/desktop_menu_structure_and_patch";
        let before = report.failures.len();
        if let Err(st) = probe.set_app_menu(canonical_menu_items()) {
            report.failures.push(format!("{case}: set_app_menu failed ({st:?})"));
        } else {
            check_menu_dump(case, "initial", &v.expected_menu_initial, probe, &mut report.failures);
            if let Err(st) = probe.update_menu_item(canonical_menu_patch()) {
                report.failures.push(format!("{case}: update_menu_item failed ({st:?})"));
            } else {
                check_menu_dump(case, "patched", &v.expected_menu_patched, probe, &mut report.failures);
            }
        }
        for (name, bad) in canonical_invalid_menu_trees() {
            match probe.set_app_menu(bad) {
                Err(NvModStatus::InvalidArg) => {}
                other => report.failures.push(format!("{case}: invalid tree `{name}` returned {other:?}, want InvalidArg")),
            }
        }
        if report.failures.len() == before {
            report.ran += 1;
        }
    }

    // 2. clipboard UTF-8, >16 KiB, empty string, embedded-NUL rejection, and clear.
    {
        let case = "pack_direct/clipboard_roundtrip_and_validation";
        let before = report.failures.len();
        if let Err(st) = probe.clipboard_clear() {
            report.failures.push(format!("{case}: initial clear failed ({st:?})"));
        }
        if probe.clipboard_has_text() != Ok(false) || probe.clipboard_read_text() != Ok(None) {
            report.failures.push(format!("{case}: cleared clipboard must report has_text=false and read_text=None"));
        }
        if let Err(st) = probe.clipboard_write_text_raw(v.clipboard_utf8.as_bytes()) {
            report.failures.push(format!("{case}: write_text UTF-8 failed ({st:?})"));
        } else if probe.clipboard_has_text() != Ok(true)
            || probe.clipboard_read_text().ok().flatten().as_deref() != Some(v.clipboard_utf8)
        {
            report.failures.push(format!("{case}: UTF-8 round-trip mismatch"));
        }
        let large = "N".repeat(v.clipboard_large_len);
        if let Err(st) = probe.clipboard_write_text_raw(large.as_bytes()) {
            report.failures.push(format!("{case}: write_text >16 KiB failed ({st:?})"));
        } else if probe.clipboard_read_text().ok().flatten().as_deref() != Some(large.as_str()) {
            report.failures.push(format!("{case}: >16 KiB payload truncated or mismatched"));
        }
        if let Err(st) = probe.clipboard_write_text_raw(b"") {
            report.failures.push(format!("{case}: write_text empty failed ({st:?})"));
        } else if probe.clipboard_has_text() != Ok(false)
            || probe.clipboard_read_text().ok().flatten().as_deref() != Some("")
        {
            report.failures.push(format!("{case}: empty string contract mismatch"));
        }
        match probe.clipboard_write_text_raw(v.clipboard_nul) {
            Err(NvModStatus::InvalidArg) => {}
            other => report.failures.push(format!("{case}: embedded NUL returned {other:?}, want InvalidArg")),
        }
        if probe.clipboard_clear().is_err() || probe.clipboard_has_text() != Ok(false) {
            report.failures.push(format!("{case}: final clear failed"));
        }
        if report.failures.len() == before {
            report.ran += 1;
        }
    }

    // 3. filesystem all 6 StandardPathKind values resolve to non-empty paths.
    {
        let case = "pack_direct/filesystem_standard_paths";
        let before = report.failures.len();
        for &kind in &v.standard_path_kinds {
            match probe.filesystem_standard_path(kind) {
                Ok(p) if !p.is_empty() => {}
                other => report.failures.push(format!("{case}: standard_path({kind}) returned {other:?}")),
            }
        }
        if report.failures.len() == before {
            report.ran += 1;
        }
    }

    // 4. linking URL syntax validation and blocked-scheme rejection.
    {
        let case = "pack_direct/linking_url_validation";
        let before = report.failures.len();
        if let Err(st) = probe.linking_can_open_url(v.linking_valid_url) {
            report.failures.push(format!("{case}: can_open_url({}) failed ({st:?})", v.linking_valid_url));
        }
        for &bad in &v.linking_invalid_can_open_urls {
            match probe.linking_can_open_url(bad) {
                Err(NvModStatus::InvalidArg) => {}
                other => report.failures.push(format!("{case}: can_open_url({bad:?}) returned {other:?}, want InvalidArg")),
            }
        }
        match probe.linking_can_open_url(v.linking_blocked_open_url) {
            Ok(false) => {}
            other => report.failures.push(format!(
                "{case}: can_open_url({:?}) returned {other:?}, want Ok(false)",
                v.linking_blocked_open_url
            )),
        }
        match probe.linking_open_url(v.linking_blocked_open_url) {
            Err(NvModStatus::InvalidArg | NvModStatus::PermissionDenied) => {}
            other => report.failures.push(format!(
                "{case}: open_url({:?}) returned {other:?}, want InvalidArg or PermissionDenied",
                v.linking_blocked_open_url
            )),
        }
        if report.failures.len() == before {
            report.ran += 1;
        }
    }

    // 5. system-env theme & locale snapshots.
    {
        let case = "pack_direct/system_env_snapshots";
        let before = report.failures.len();
        match probe.system_env_theme() {
            Ok(t) if t.color_scheme <= 2 && t.scale_factor_x100 >= 50 && t.font_scale_x1000 >= 500 => {}
            other => report.failures.push(format!("{case}: invalid theme snapshot {other:?}")),
        }
        match probe.system_env_locale() {
            Ok(loc) if !loc.is_empty() => {}
            other => report.failures.push(format!("{case}: invalid locale snapshot {other:?}")),
        }
        if report.failures.len() == before {
            report.ran += 1;
        }
    }

    report
}
