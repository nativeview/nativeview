//! Unit tests for `nve-progress-schema`: canonical serialization, derived rollups,
//! `RepoInventory` extraction, `docs/progress.json` validation, and `docs/progress-history.jsonl`
//! validation.

use std::collections::BTreeMap;

use nve_progress_schema::{
    ArchTrap, AreaEntry, AreaKind, Areas, DeferredModule, HistoryEntry, LeafStatus, Level,
    ModuleCategory, ModuleEntry, ProgressDisposition, ProgressDoc, RepoInventory, RubricEntry,
    TrapPosition, UiItem, UiMaturity, UiSection, UiStatus, UiTier, build_history_entry,
    format_history_jsonl, is_valid_iso_date, parse_history_jsonl, parse_progress_json,
    upsert_history_entry, validate_history_jsonl, validate_progress_doc, SCHEMA_VERSION,
};

fn sample_rubric() -> BTreeMap<Level, RubricEntry> {
    Level::ALL
        .into_iter()
        .map(|lvl| {
            (
                lvl,
                RubricEntry {
                    name: format!("Level {lvl}"),
                    definition: format!("Definition of {lvl}"),
                },
            )
        })
        .collect()
}

fn sample_doc_and_inv() -> (ProgressDoc, RepoInventory) {
    let paths = [
        "packages/core/abi/Cargo.toml",
        "packages/core/abi/src/lib.rs",
        "packages/backends/skia/Cargo.toml",
        "packages/framework/ui/Cargo.toml",
        "packages/modules/camera/Cargo.toml",
        "packages/modules/camera/src/spec.rs",
        "packages/modules/camera/web/Cargo.toml",
        "packages/modules/camera/apple/foo.m",
        "packages/modules/camera/apple/Camera.generated.swift",
        "packages/modules/camera/example/web/index.html",
        "packages/tools/cli/Cargo.toml",
        "hosts/skia-shell/Cargo.toml",
        "examples/kitchen-sink/Cargo.toml",
    ];
    let inv = RepoInventory::from_tracked_paths(paths, |rel| {
        (rel == "packages/modules/camera/src/spec.rs")
            .then(|| "#[nve_hybrid_spec(interface_id = 0x0019)] mod camera {}".to_owned())
    });

    let mut leaves = BTreeMap::new();
    leaves.insert("apple".to_owned(), LeafStatus::Verified);
    leaves.insert("web".to_owned(), LeafStatus::Verified);

    let doc = ProgressDoc {
        schema_version: SCHEMA_VERSION,
        updated: "2026-12-03".to_owned(),
        rubric: sample_rubric(),
        areas: Areas {
            core: vec![AreaEntry {
                id: "abi".to_owned(),
                level: Level::L2,
                disposition: ProgressDisposition::Keep,
                summary: "Core ABI".to_owned(),
                gaps: vec![],
            }],
            backends: vec![AreaEntry {
                id: "skia".to_owned(),
                level: Level::L2,
                disposition: ProgressDisposition::KeepAndHarden,
                summary: "Skia backend".to_owned(),
                gaps: vec!["Vulkan CI".to_owned()],
            }],
            framework: vec![AreaEntry {
                id: "ui".to_owned(),
                level: Level::L2,
                disposition: ProgressDisposition::Keep,
                summary: "UI kit".to_owned(),
                gaps: vec![],
            }],
            modules: vec![ModuleEntry {
                id: "camera".to_owned(),
                category: ModuleCategory::Media,
                level: Level::L2,
                direct_spec: true,
                interface_id: Some("0x0019".to_owned()),
                leaves,
                example_platforms: vec!["web".to_owned()],
                disposition: ProgressDisposition::KeepAndHarden,
                summary: "Camera module".to_owned(),
                gaps: vec![],
            }],
            tools: vec![AreaEntry {
                id: "cli".to_owned(),
                level: Level::L2,
                disposition: ProgressDisposition::Keep,
                summary: "Developer CLI".to_owned(),
                gaps: vec![],
            }],
            hosts: vec![AreaEntry {
                id: "skia-shell".to_owned(),
                level: Level::L2,
                disposition: ProgressDisposition::Keep,
                summary: "Skia shell".to_owned(),
                gaps: vec![],
            }],
            examples: vec![AreaEntry {
                id: "kitchen-sink".to_owned(),
                level: Level::L2,
                disposition: ProgressDisposition::Keep,
                summary: "Kitchen sink".to_owned(),
                gaps: vec![],
            }],
        },
        deferred_modules: vec![DeferredModule {
            id: "audio".to_owned(),
            reason: "Deleted L0 stub".to_owned(),
        }],
        ui_maturity: UiMaturity {
            tiers: vec![
                UiTier {
                    tier: 1,
                    name: "Tier 1".to_owned(),
                    description: "Table stakes".to_owned(),
                    sections: vec![UiSection {
                        id: "text".to_owned(),
                        name: "Text".to_owned(),
                        items: vec![
                            UiItem {
                                id: "ime".to_owned(),
                                name: "IME".to_owned(),
                                status: UiStatus::Done,
                                evidence: "Shipped".to_owned(),
                                edge_cases: "Dead keys".to_owned(),
                            },
                            UiItem {
                                id: "unicode".to_owned(),
                                name: "Unicode".to_owned(),
                                status: UiStatus::Partial,
                                evidence: "In progress".to_owned(),
                                edge_cases: "CJK".to_owned(),
                            },
                        ],
                    }],
                },
                UiTier {
                    tier: 2,
                    name: "Tier 2".to_owned(),
                    description: "Expected".to_owned(),
                    sections: vec![UiSection {
                        id: "forms".to_owned(),
                        name: "Forms".to_owned(),
                        items: vec![UiItem {
                            id: "combobox".to_owned(),
                            name: "Combobox".to_owned(),
                            status: UiStatus::Done,
                            evidence: "Shipped".to_owned(),
                            edge_cases: String::new(),
                        }],
                    }],
                },
                UiTier {
                    tier: 3,
                    name: "Tier 3".to_owned(),
                    description: "Delighters".to_owned(),
                    sections: vec![UiSection {
                        id: "pro".to_owned(),
                        name: "Pro".to_owned(),
                        items: vec![UiItem {
                            id: "datagrid".to_owned(),
                            name: "DataGrid".to_owned(),
                            status: UiStatus::Planned,
                            evidence: "Backlog".to_owned(),
                            edge_cases: String::new(),
                        }],
                    }],
                },
            ],
            traps: (1..=5)
                .map(|id| ArchTrap {
                    id,
                    name: format!("Trap {id}"),
                    position: TrapPosition::Avoided,
                    summary: format!("Avoided trap {id}"),
                })
                .collect(),
        },
    };
    (doc, inv)
}

#[test]
fn valid_doc_roundtrips_canonically_and_computes_rollups() {
    let (doc, inv) = sample_doc_and_inv();
    assert!(validate_progress_doc(&doc, &inv).is_empty());
    assert_eq!(inv.tracked_dir_count(), 7);
    assert_eq!(inv.crate_count(), 6);

    let json = doc.to_canonical_json_pretty().expect("serialize");
    assert!(json.ends_with('\n'));
    let parsed = parse_progress_json(&json).expect("parse");
    assert_eq!(parsed, doc);

    let rollup = parsed.rollup();
    assert_eq!(rollup.total.total(), 7);
    assert_eq!(rollup.total.l2, 7);
    assert_eq!(rollup.direct_spec_modules, 1);
    assert_eq!(rollup.total_module_leaves, 2);
    assert_eq!(rollup.verified_leaves, 2);
    let t1 = rollup.ui_tier(1).expect("tier 1");
    assert_eq!((t1.done, t1.partial, t1.total), (1, 1, 2));
    assert!((t1.completion_pct() - 50.0).abs() < 1e-6);
}

#[test]
fn validation_catches_drift_and_generated_paths_are_ignored() {
    let (mut doc, inv) = sample_doc_and_inv();
    // Mutate module leaves, interface_id, and add a phantom core entry
    doc.areas.modules[0].interface_id = Some("0x9999".to_owned());
    doc.areas.modules[0].leaves.remove("web");
    doc.areas.modules[0].example_platforms.push("ios".to_owned());
    doc.areas.core.push(AreaEntry {
        id: "phantom".to_owned(),
        level: Level::L0,
        disposition: ProgressDisposition::Implement,
        summary: "Stale".to_owned(),
        gaps: vec![],
    });

    let issues = validate_progress_doc(&doc, &inv);
    let reasons: Vec<&str> = issues.iter().map(|i| i.reason.as_str()).collect();
    assert!(reasons.iter().any(|r| r.contains("interface_id")), "{reasons:#?}");
    assert!(reasons.iter().any(|r| r.contains("missing from `modules.camera.leaves`")), "{reasons:#?}");
    assert!(reasons.iter().any(|r| r.contains("example platform `ios`")), "{reasons:#?}");
    assert!(reasons.iter().any(|r| r.contains("stale entry `core/phantom`")), "{reasons:#?}");

    // Ensure generated-only dirs are never counted as tracked leaves
    let gen_only = RepoInventory::from_tracked_paths(
        ["packages/modules/foo/Cargo.toml", "packages/modules/foo/dart/foo.generated.dart"],
        |_| None,
    );
    assert!(gen_only.module_info("foo").expect("foo").leaves.is_empty());
}

#[test]
fn history_jsonl_validation_and_upsert() {
    let (doc, inv) = sample_doc_and_inv();
    let e1 = build_history_entry("2026-12-01".into(), Some("aaaa1111".into()), Some("first".into()), &doc, &inv);
    let e2 = build_history_entry("2026-12-03".into(), Some("bbbb2222".into()), None, &doc, &inv);
    let mut entries = vec![e1.clone()];
    upsert_history_entry(&mut entries, e2);
    upsert_history_entry(
        &mut entries,
        HistoryEntry {
            label: Some("updated".into()),
            ..e1
        },
    );
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].label.as_deref(), Some("updated"));

    let raw = format_history_jsonl(&entries).expect("format");
    assert!(validate_history_jsonl(&raw).is_empty());
    assert_eq!(parse_history_jsonl(&raw).expect("parse"), entries);

    // Non-ascending dates and mismatched level sum must fail
    let bad = format!(
        "{}\n{}\n",
        serde_json::to_string(&entries[1]).expect("s"),
        serde_json::to_string(&HistoryEntry { l0: 5, ..entries[0].clone() }).expect("s")
    );
    let issues = validate_history_jsonl(&bad);
    assert!(issues.iter().any(|i| i.reason.contains("strictly ascending")), "{issues:#?}");
    assert!(issues.iter().any(|i| i.reason.contains("Level counts sum")), "{issues:#?}");

    assert!(is_valid_iso_date("2024-02-29"));
    assert!(!is_valid_iso_date("2026-02-29"));
    assert!(!is_valid_iso_date("2026-13-01"));
}

#[test]
fn mutations_update_area_and_ui_items() {
    let (mut doc, _) = sample_doc_and_inv();
    doc.update_entry(
        AreaKind::Backends,
        "skia",
        Some(Level::L3),
        Some("Hardened".into()),
        &["New gap".into()],
        true,
    )
    .expect("update backend");
    assert_eq!(doc.areas.backends[0].level, Level::L3);
    assert_eq!(doc.areas.backends[0].gaps, ["New gap"]);

    doc.update_ui_item("unicode", UiStatus::Done, Some("All scripts".into()))
        .expect("update ui");
    assert_eq!(doc.ui_maturity.tiers[0].sections[0].items[1].status, UiStatus::Done);
    assert!(doc.update_entry(AreaKind::Core, "missing", None, None, &[], false).is_err());
    assert!(doc.update_ui_item("missing", UiStatus::Done, None).is_err());
}
