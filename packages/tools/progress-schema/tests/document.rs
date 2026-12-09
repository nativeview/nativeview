//! Unit tests for `nativeview-progress-schema`: canonical serialization, derived rollups,
//! `RepoInventory` extraction, `docs/progress.json` validation, and `docs/progress-history.jsonl`
//! validation.

use std::collections::BTreeMap;

use nativeview_progress_schema::{
    ArchTrap, AreaEntry, AreaKind, Areas, DeferredModule, HistoryEntry, LeafStatus, Level,
    ModuleCategory, ModuleEntry, ProgressDisposition, ProgressDoc, RepoInventory, RubricEntry,
    TrapPosition, UiItem, UiMaturity, UiSection, UiStatus, UiTier, build_history_entry,
    extract_interface_id, format_history_jsonl, is_valid_iso_date, parse_history_jsonl,
    parse_progress_json, upsert_history_entry, validate_doc_history_sync,
    validate_history_entries, validate_history_jsonl, validate_progress_doc, SCHEMA_VERSION,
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
            .then(|| "#[nativeview_hybrid_spec(interface_id = 0x0019)] mod camera {}".to_owned())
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
    let e1 = build_history_entry("2026-12-01".into(), Some("aaaa1111".into()), Some("first".into()), &doc, &inv, 420_000);
    let e2 = build_history_entry("2026-12-03".into(), Some("bbbb2222".into()), None, &doc, &inv, 980_000);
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
        Some(ProgressDisposition::Keep),
        Some("Hardened".into()),
        &["New gap".into()],
        true,
        &[],
    )
    .expect("update backend");
    assert_eq!(doc.areas.backends[0].level, Level::L3);
    assert_eq!(doc.areas.backends[0].disposition, ProgressDisposition::Keep);
    assert_eq!(doc.areas.backends[0].gaps, ["New gap"]);

    doc.update_entry(
        AreaKind::Modules,
        "camera",
        None,
        None,
        None,
        &[],
        false,
        &[("web".to_owned(), LeafStatus::CrossVerified)],
    )
    .expect("update module leaf");
    assert_eq!(
        doc.areas.modules[0].leaves.get("web"),
        Some(&LeafStatus::CrossVerified)
    );
    assert!(
        doc.update_entry(
            AreaKind::Core,
            "abi",
            None,
            None,
            None,
            &[],
            false,
            &[("web".to_owned(), LeafStatus::Verified)],
        )
        .is_err()
    );

    doc.update_ui_item("unicode", UiStatus::Done, Some("All scripts".into()))
        .expect("update ui");
    assert_eq!(doc.ui_maturity.tiers[0].sections[0].items[1].status, UiStatus::Done);
    assert!(doc.update_entry(AreaKind::Core, "missing", None, None, None, &[], false, &[]).is_err());
    assert!(doc.update_ui_item("missing", UiStatus::Done, None).is_err());
}

#[test]
fn negative_schema_inventory_and_validation_edge_cases() {
    // 1. Strict ISO date digit validation rejects signed integers like `2026-+1-+2`.
    assert!(!is_valid_iso_date("2026-+1-+2"));
    assert!(!is_valid_iso_date("+026-01-02"));
    assert!(!is_valid_iso_date("2026-01- 2"));

    // 2. Unknown fields are rejected via `#[serde(deny_unknown_fields)]`.
    let (doc, inv) = sample_doc_and_inv();
    let json = doc.to_canonical_json_pretty().expect("serialize");
    let with_unknown = json.replacen(
        "\"schema_version\": 1,",
        "\"schema_version\": 1,\n  \"unexpected_field\": true,",
        1,
    );
    assert!(parse_progress_json(&with_unknown).is_err(), "unknown top-level field must fail");

    // 3. Direct files under `packages/<area>/<file>` are never misclassified as directories.
    let direct_file_inv = RepoInventory::from_tracked_paths(
        [
            "packages/core/README.md",
            "packages/modules/README.md",
            "packages/core/abi/Cargo.toml",
        ],
        |_| None,
    );
    assert!(!direct_file_inv.area_dirs(AreaKind::Core).contains("README.md"));
    assert!(!direct_file_inv.area_dirs(AreaKind::Modules).contains("README.md"));
    assert!(direct_file_inv.area_dirs(AreaKind::Core).contains("abi"));

    // 4. Hardened `extract_interface_id` skips comments/strings and parses whitespace + underscores.
    let spec_src = r#"
        // interface_id = 0x9999
        /* outer /* nested interface_id = 0x8888 */ interface_id = 0x7777 */
        const DOC: &str = "interface_id = 0x6666";
        const my_interface_id: u16 = 0x5555;
        #[nativeview_hybrid_spec(interface_id  =  0x00_1E)]
        mod demo {}
    "#;
    assert_eq!(extract_interface_id(spec_src), Some(0x001E));
    assert_eq!(extract_interface_id("// interface_id = 0x0010"), None);

    // 5. Validation catches missing `interface_id` when `direct_spec: true`, duplicate `interface_id`,
    //    empty strings in `gaps`, empty `deferred_modules.reason`, and duplicate `section.id`.
    let mut bad = doc.clone();
    bad.areas.core[0].gaps.push("   ".to_owned());
    bad.areas.modules[0].gaps.push(String::new());
    bad.areas.modules[0].interface_id = None;
    bad.deferred_modules[0].reason = "  ".to_owned();
    bad.ui_maturity.tiers[1].sections[0].id = "text".to_owned(); // duplicates tier 1's `text`

    let issues = validate_progress_doc(&bad, &inv);
    let reasons: Vec<&str> = issues.iter().map(|i| i.reason.as_str()).collect();
    assert!(reasons.iter().any(|r| r.contains("core.abi.gaps")), "{reasons:#?}");
    assert!(reasons.iter().any(|r| r.contains("modules.camera.gaps")), "{reasons:#?}");
    assert!(reasons.iter().any(|r| r.contains("interface_id` is required")), "{reasons:#?}");
    assert!(reasons.iter().any(|r| r.contains("deferred_modules.audio")), "{reasons:#?}");
    assert!(reasons.iter().any(|r| r.contains("section id `text`")), "{reasons:#?}");

    // Duplicate `interface_id` across two Direct-FFI modules.
    let mut dup = doc.clone();
    let mut clone_mod = dup.areas.modules[0].clone();
    clone_mod.id = "camera2".to_owned();
    dup.areas.modules.push(clone_mod);
    let dup_issues = validate_progress_doc(&dup, &inv);
    assert!(
        dup_issues.iter().any(|i| i.reason.contains("Duplicate `interface_id` `0x0019`")),
        "{dup_issues:#?}"
    );

    // 6. `validate_history_entries` and corrupted `progress-history.jsonl` (unknown field / bad JSON).
    assert!(!validate_history_entries(&[]).is_empty());
    let entry = build_history_entry("2026-12-03".into(), None, None, &doc, &inv, 980_000);
    assert!(validate_history_entries(std::slice::from_ref(&entry)).is_empty());
    let bad_jsonl = format!(
        "{}\n{{\"date\":\"2026-12-04\",\"bogus\":1}}\n",
        serde_json::to_string(&entry).expect("ser")
    );
    let hist_issues = validate_history_jsonl(&bad_jsonl);
    assert!(
        hist_issues.iter().any(|i| i.reason.contains("Invalid JSONL object")),
        "{hist_issues:#?}"
    );
}

#[test]
fn freshness_and_level_leaf_consistency_invariants() {
    let (doc, inv) = sample_doc_and_inv();

    // 1. Any non-deferred L1 module with >= 2 verified leaves is rejected as stale
    //    (whether disposition is `implement`, `keep-and-harden`, or `keep-and-wire`).
    let mut stale_l1 = doc.clone();
    stale_l1.areas.modules[0].level = Level::L1;
    for disp in [
        ProgressDisposition::Implement,
        ProgressDisposition::KeepAndHarden,
        ProgressDisposition::KeepAndWire,
    ] {
        stale_l1.areas.modules[0].disposition = disp;
        let issues = validate_progress_doc(&stale_l1, &inv);
        assert!(
            issues
                .iter()
                .any(|i| i.reason.contains("still `L1`") && i.reason.contains("2 `verified`")),
            "stale L1 ({disp}) must fail: {issues:#?}"
        );
    }

    // 2. Deferred L1 or L1 with <= 1 verified leaf passes.
    let mut deferred_l1 = stale_l1.clone();
    deferred_l1.areas.modules[0].disposition = ProgressDisposition::Defer;
    assert!(validate_progress_doc(&deferred_l1, &inv).is_empty());

    let mut single_verified_l1 = stale_l1.clone();
    single_verified_l1.areas.modules[0].disposition = ProgressDisposition::KeepAndHarden;
    single_verified_l1.areas.modules[0]
        .leaves
        .insert("apple".to_owned(), LeafStatus::CrossVerified);
    assert!(validate_progress_doc(&single_verified_l1, &inv).is_empty());
    single_verified_l1.areas.modules[0].disposition = ProgressDisposition::Implement;
    assert!(validate_progress_doc(&single_verified_l1, &inv).is_empty());

    // 3. L0 module with any `verified` leaf is rejected; L0 with all `stub` leaves passes.
    let mut bad_l0 = doc.clone();
    bad_l0.areas.modules[0].level = Level::L0;
    bad_l0.areas.modules[0].disposition = ProgressDisposition::Implement;
    bad_l0.areas.modules[0]
        .leaves
        .insert("apple".to_owned(), LeafStatus::Stub);
    let l0_issues = validate_progress_doc(&bad_l0, &inv);
    assert!(
        l0_issues.iter().any(|i| i.reason.contains("marked `L0`") && i.reason.contains("1 `verified`")),
        "L0 with verified leaf must fail: {l0_issues:#?}"
    );
    bad_l0.areas.modules[0]
        .leaves
        .insert("web".to_owned(), LeafStatus::Stub);
    assert!(validate_progress_doc(&bad_l0, &inv).is_empty());

    // 4. L2+ with `disposition = implement` is rejected for both modules and non-module areas.
    let mut l2_impl = doc.clone();
    l2_impl.areas.modules[0].disposition = ProgressDisposition::Implement;
    l2_impl.areas.core[0].disposition = ProgressDisposition::Implement;
    let l2_impl_issues = validate_progress_doc(&l2_impl, &inv);
    assert!(
        l2_impl_issues.iter().any(|i| i.reason.contains("modules.camera") && i.reason.contains("implement")),
        "{l2_impl_issues:#?}"
    );
    assert!(
        l2_impl_issues.iter().any(|i| i.reason.contains("areas.core.abi") && i.reason.contains("implement")),
        "{l2_impl_issues:#?}"
    );

    // 5. L2+ module with tracked leaves but zero `verified` leaves is rejected.
    let mut l2_unverified = doc.clone();
    for status in l2_unverified.areas.modules[0].leaves.values_mut() {
        *status = LeafStatus::CrossVerified;
    }
    let l2_unverified_issues = validate_progress_doc(&l2_unverified, &inv);
    assert!(
        l2_unverified_issues.iter().any(|i| i.reason.contains("zero `verified`")),
        "{l2_unverified_issues:#?}"
    );

    // 6. L3 module with a `stub` leaf is rejected.
    let mut l3_stub = doc.clone();
    l3_stub.areas.modules[0].level = Level::L3;
    l3_stub.areas.modules[0]
        .leaves
        .insert("apple".to_owned(), LeafStatus::Stub);
    let l3_stub_issues = validate_progress_doc(&l3_stub, &inv);
    assert!(
        l3_stub_issues.iter().any(|i| i.reason.contains("`stub` leaf")),
        "{l3_stub_issues:#?}"
    );

    // 7. Non-canonical lowercase `interface_id` is rejected.
    let mut bad_hex = doc.clone();
    bad_hex.areas.modules[0].interface_id = Some("0x001a".to_owned());
    let hex_issues = validate_progress_doc(&bad_hex, &inv);
    assert!(
        hex_issues.iter().any(|i| i.reason.contains("canonical 4-digit uppercase hex")),
        "{hex_issues:#?}"
    );

    // 8. Cross-file `docs/progress.json` `updated` vs `docs/progress-history.jsonl` date sync.
    let hist_same = vec![build_history_entry(
        "2026-12-03".into(),
        None,
        None,
        &doc,
        &inv,
        100_000,
    )];
    assert!(validate_doc_history_sync(&doc, &hist_same).is_empty());

    let hist_ahead = vec![build_history_entry(
        "2026-12-05".into(),
        None,
        None,
        &doc,
        &inv,
        100_000,
    )];
    let behind_issues = validate_doc_history_sync(&doc, &hist_ahead);
    assert_eq!(behind_issues.len(), 1, "{behind_issues:#?}");
    assert_eq!(behind_issues[0].path, "docs/progress.json");
    assert!(behind_issues[0].reason.contains("is behind latest"));

    let hist_behind = vec![build_history_entry(
        "2026-12-01".into(),
        None,
        None,
        &doc,
        &inv,
        100_000,
    )];
    let stale_hist_issues = validate_doc_history_sync(&doc, &hist_behind);
    assert_eq!(stale_hist_issues.len(), 1, "{stale_hist_issues:#?}");
    assert_eq!(stale_hist_issues[0].path, "docs/progress-history.jsonl");
    assert!(stale_hist_issues[0].reason.contains("cargo xtask progress snapshot"));

    // 9. Same-day level/count drift between `docs/progress.json` and `docs/progress-history.jsonl`
    //    fails `validate_doc_history_sync`, while non-deterministic `commit`/`source_loc` differences
    //    do not cause false positives.
    let mut same_day_meta_only = hist_same.clone();
    same_day_meta_only[0].commit = Some("deadbeef".into());
    same_day_meta_only[0].source_loc = 999_999;
    assert!(
        validate_doc_history_sync(&doc, &same_day_meta_only).is_empty(),
        "commit/source_loc changes alone must not fail same-day sync"
    );

    let mut drifted_doc = doc.clone();
    drifted_doc.areas.modules[0].level = Level::L3;
    drifted_doc.ui_maturity.tiers[0].sections[0].items[1].status = UiStatus::Done;
    let drift_issues = validate_doc_history_sync(&drifted_doc, &hist_same);
    assert_eq!(drift_issues.len(), 1, "{drift_issues:#?}");
    assert_eq!(drift_issues[0].path, "docs/progress-history.jsonl");
    assert!(drift_issues[0].reason.contains("l2 (history=7, doc=6)"), "{drift_issues:#?}");
    assert!(drift_issues[0].reason.contains("l3 (history=0, doc=1)"), "{drift_issues:#?}");
    assert!(drift_issues[0].reason.contains("ui_t1_done (history=1, doc=2)"), "{drift_issues:#?}");
    assert!(drift_issues[0].reason.contains("cargo xtask progress snapshot"), "{drift_issues:#?}");
}
