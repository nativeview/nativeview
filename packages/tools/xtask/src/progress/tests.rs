//! Behavioral tests for `nv progress` (`run_status`, `run_set`, `run_snapshot`, `run_check`).

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use nativeview_progress_schema::{
    ArchTrap, AreaEntry, Areas, DeferredModule, LeafStatus, Level, ModuleCategory, ModuleEntry,
    PROGRESS_HISTORY_PATH, PROGRESS_JSON_PATH, ProgressDisposition, ProgressDoc, RubricEntry,
    SCHEMA_VERSION, TrapPosition, UiItem, UiMaturity, UiSection, UiStatus, UiTier,
    parse_history_jsonl, parse_progress_json,
};

use super::{run_check, run_set, run_snapshot, run_status};

struct TempRepo(PathBuf);

impl TempRepo {
    fn new(label: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "nv-progress-cli-test-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp repo");
        let repo = Self(dir);
        repo.git(&["init", "-q"]);
        repo.git(&["config", "user.email", "test@example.com"]);
        repo.git(&["config", "user.name", "Test"]);
        repo.seed_valid_repo();
        repo
    }

    fn path(&self) -> &Path {
        &self.0
    }

    fn write(&self, rel: &str, content: &str) {
        let full = self.0.join(rel);
        if let Some(parent) = full.parent() {
            fs::create_dir_all(parent).expect("mkdir");
        }
        fs::write(full, content).expect("write");
    }

    fn git(&self, args: &[&str]) {
        let out = Command::new("git")
            .args(args)
            .current_dir(&self.0)
            .output()
            .expect("spawn git");
        assert!(
            out.status.success(),
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    fn seed_valid_repo(&self) {
        self.write("packages/core/abi/Cargo.toml", "[package]\nname = \"abi\"\n");
        self.write("packages/backends/web/Cargo.toml", "[package]\nname = \"web\"\n");
        self.write("packages/framework/ui/Cargo.toml", "[package]\nname = \"ui\"\n");
        self.write("packages/modules/camera/Cargo.toml", "[package]\nname = \"cam\"\n");
        self.write(
            "packages/modules/camera/src/spec.rs",
            "#[nativeview_hybrid_spec(interface_id = 0x0019)] mod camera {}\n",
        );
        self.write("packages/modules/camera/web/Cargo.toml", "[package]\nname = \"cam-web\"\n");
        self.write("packages/tools/cli/Cargo.toml", "[package]\nname = \"cli\"\n");
        self.write("hosts/skia-shell/Cargo.toml", "[package]\nname = \"shell\"\n");
        self.write("examples/demo/Cargo.toml", "[package]\nname = \"demo\"\n");

        let rubric = Level::ALL
            .into_iter()
            .map(|lvl| {
                (
                    lvl,
                    RubricEntry {
                        name: format!("Level {lvl}"),
                        definition: format!("Definition {lvl}"),
                    },
                )
            })
            .collect();
        let mut leaves = BTreeMap::new();
        leaves.insert("web".to_owned(), LeafStatus::CrossVerified);

        let doc = ProgressDoc {
            schema_version: SCHEMA_VERSION,
            updated: "2026-12-01".to_owned(),
            rubric,
            areas: Areas {
                core: vec![AreaEntry {
                    id: "abi".to_owned(),
                    level: Level::L2,
                    disposition: ProgressDisposition::Keep,
                    summary: "ABI".to_owned(),
                    gaps: vec![],
                }],
                backends: vec![AreaEntry {
                    id: "web".to_owned(),
                    level: Level::L2,
                    disposition: ProgressDisposition::KeepAndHarden,
                    summary: "Web".to_owned(),
                    gaps: vec!["Safari".to_owned()],
                }],
                framework: vec![AreaEntry {
                    id: "ui".to_owned(),
                    level: Level::L2,
                    disposition: ProgressDisposition::Keep,
                    summary: "UI".to_owned(),
                    gaps: vec![],
                }],
                modules: vec![ModuleEntry {
                    id: "camera".to_owned(),
                    category: ModuleCategory::Media,
                    level: Level::L1,
                    direct_spec: true,
                    interface_id: Some("0x0019".to_owned()),
                    leaves,
                    example_platforms: vec![],
                    disposition: ProgressDisposition::KeepAndWire,
                    summary: "Camera".to_owned(),
                    gaps: vec!["Live run".to_owned()],
                }],
                tools: vec![AreaEntry {
                    id: "cli".to_owned(),
                    level: Level::L2,
                    disposition: ProgressDisposition::Keep,
                    summary: "CLI".to_owned(),
                    gaps: vec![],
                }],
                hosts: vec![AreaEntry {
                    id: "skia-shell".to_owned(),
                    level: Level::L2,
                    disposition: ProgressDisposition::Keep,
                    summary: "Shell".to_owned(),
                    gaps: vec![],
                }],
                examples: vec![AreaEntry {
                    id: "demo".to_owned(),
                    level: Level::L2,
                    disposition: ProgressDisposition::Keep,
                    summary: "Demo".to_owned(),
                    gaps: vec![],
                }],
            },
            deferred_modules: vec![DeferredModule {
                id: "audio".to_owned(),
                reason: "Deferred".to_owned(),
            }],
            ui_maturity: UiMaturity {
                tiers: vec![
                    UiTier {
                        tier: 1,
                        name: "T1".to_owned(),
                        description: "T1".to_owned(),
                        sections: vec![UiSection {
                            id: "s1".to_owned(),
                            name: "S1".to_owned(),
                            items: vec![UiItem {
                                id: "ime".to_owned(),
                                name: "IME".to_owned(),
                                status: UiStatus::Partial,
                                evidence: "WIP".to_owned(),
                                edge_cases: String::new(),
                            }],
                        }],
                    },
                    UiTier {
                        tier: 2,
                        name: "T2".to_owned(),
                        description: "T2".to_owned(),
                        sections: vec![UiSection {
                            id: "s2".to_owned(),
                            name: "S2".to_owned(),
                            items: vec![UiItem {
                                id: "combo".to_owned(),
                                name: "Combo".to_owned(),
                                status: UiStatus::Done,
                                evidence: "Done".to_owned(),
                                edge_cases: String::new(),
                            }],
                        }],
                    },
                    UiTier {
                        tier: 3,
                        name: "T3".to_owned(),
                        description: "T3".to_owned(),
                        sections: vec![UiSection {
                            id: "s3".to_owned(),
                            name: "S3".to_owned(),
                            items: vec![UiItem {
                                id: "grid".to_owned(),
                                name: "Grid".to_owned(),
                                status: UiStatus::Planned,
                                evidence: "Later".to_owned(),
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
                        summary: "Avoided".to_owned(),
                    })
                    .collect(),
            },
        };
        self.write(
            PROGRESS_JSON_PATH,
            &doc.to_canonical_json_pretty().expect("serialize doc"),
        );
        self.git(&["add", "."]);
        self.git(&["commit", "-q", "-m", "init"]);
    }
}

impl Drop for TempRepo {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn progress_status_set_snapshot_and_check_end_to_end() {
    let repo = TempRepo::new("e2e");

    // 1. Status runs cleanly on valid docs/progress.json.
    run_status(repo.path()).expect("status");

    // 2. Snapshot creates docs/progress-history.jsonl and upserts idempotently on same date.
    run_snapshot(repo.path(), Some("initial".into()), Some("2026-12-01".into())).expect("snap1");
    run_snapshot(repo.path(), Some("revised".into()), Some("2026-12-01".into())).expect("snap1b");
    run_check(repo.path()).expect("check after snapshot");

    let hist = parse_history_jsonl(
        &fs::read_to_string(repo.path().join(PROGRESS_HISTORY_PATH)).expect("read hist"),
    )
    .expect("parse hist");
    assert_eq!(hist.len(), 1);
    assert_eq!(hist[0].label.as_deref(), Some("revised"));
    assert_eq!(hist[0].l1, 1);
    assert_eq!(hist[0].l2, 6);

    // 3. `set` updates module level, disposition, leaf status, gaps, and UI item cleanly.
    run_set(
        repo.path(),
        Some("modules/camera"),
        Some(Level::L2),
        Some(ProgressDisposition::KeepAndHarden),
        Some("Verified Web camera".into()),
        &[],
        true,
        &["web=verified".into()],
        Some("ime"),
        Some(UiStatus::Done),
        Some("Verified live".into()),
        Some("2026-12-02".into()),
    )
    .expect("set valid");

    let updated = parse_progress_json(
        &fs::read_to_string(repo.path().join(PROGRESS_JSON_PATH)).expect("read doc"),
    )
    .expect("parse updated");
    let cam = &updated.areas.modules[0];
    assert_eq!(cam.level, Level::L2);
    assert_eq!(cam.disposition, ProgressDisposition::KeepAndHarden);
    assert_eq!(cam.leaves.get("web"), Some(&LeafStatus::Verified));
    assert!(cam.gaps.is_empty());
    assert_eq!(
        updated.ui_maturity.tiers[0].sections[0].items[0].status,
        UiStatus::Done
    );

    // 4. Snapshot records the updated counts on the next date.
    run_snapshot(repo.path(), Some("day2".into()), Some("2026-12-02".into())).expect("snap2");
    run_check(repo.path()).expect("check after day2");
    let hist2 = parse_history_jsonl(
        &fs::read_to_string(repo.path().join(PROGRESS_HISTORY_PATH)).expect("read hist"),
    )
    .expect("parse hist2");
    assert_eq!(hist2.len(), 2);
    assert_eq!(hist2[1].l2, 7);
    assert_eq!(hist2[1].ui_t1_done, 1);

    // 5. Advancing `docs/progress.json` date without snapshotting is caught by `run_check`,
    //    snapshotting a date earlier than `doc.updated` is rejected, and snapshotting a newer date
    //    auto-advances `doc.updated` so `run_check` stays green.
    run_set(
        repo.path(),
        Some("modules/camera"),
        None,
        None,
        Some("Refined camera summary".into()),
        &[],
        false,
        &[],
        None,
        None,
        None,
        Some("2026-12-04".into()),
    )
    .expect("set day4");
    let stale_hist = run_check(repo.path()).expect_err("stale history must fail check");
    assert!(stale_hist.contains("validation issue"), "{stale_hist}");
    let back_err = run_snapshot(repo.path(), None, Some("2026-12-03".into()))
        .expect_err("snapshot earlier than doc.updated must fail");
    assert!(back_err.contains("cannot precede"), "{back_err}");
    run_snapshot(repo.path(), Some("day5".into()), Some("2026-12-05".into()))
        .expect("snapshot on newer date advances doc.updated");
    let synced_doc = parse_progress_json(
        &fs::read_to_string(repo.path().join(PROGRESS_JSON_PATH)).expect("read synced doc"),
    )
    .expect("parse synced doc");
    assert_eq!(synced_doc.updated, "2026-12-05");
    run_check(repo.path()).expect("check after synced day5 snapshot");
}

#[test]
fn progress_set_and_snapshot_reject_conflicting_flags_invalid_writes_and_unstaged_deletions() {
    let repo = TempRepo::new("errors");
    run_snapshot(repo.path(), None, Some("2026-12-01".into())).expect("seed history");

    // Unused `--status` without `--ui`.
    let err = run_set(
        repo.path(),
        Some("backends/web"),
        Some(Level::L3),
        None,
        None,
        &[],
        false,
        &[],
        None,
        Some(UiStatus::Done),
        None,
        Some("2026-12-02".into()),
    )
    .expect_err("must reject --status without --ui");
    assert!(err.contains("--ui"), "{err}");

    // Unused `--level` without `<area>/<id>`.
    let err = run_set(
        repo.path(),
        None,
        Some(Level::L3),
        None,
        None,
        &[],
        false,
        &[],
        Some("ime"),
        Some(UiStatus::Done),
        None,
        Some("2026-12-02".into()),
    )
    .expect_err("must reject --level without target");
    assert!(err.contains("<area>/<id>"), "{err}");

    // `--leaf` on non-module target is rejected.
    let err = run_set(
        repo.path(),
        Some("backends/web"),
        None,
        None,
        None,
        &[],
        false,
        &["web=verified".into()],
        None,
        None,
        None,
        Some("2026-12-02".into()),
    )
    .expect_err("must reject --leaf on non-module");
    assert!(err.contains("--leaf"), "{err}");

    // Refuses to write invalid doc (empty summary or phantom leaf).
    let before = fs::read_to_string(repo.path().join(PROGRESS_JSON_PATH)).expect("before");
    let err = run_set(
        repo.path(),
        Some("modules/camera"),
        None,
        None,
        Some("   ".into()),
        &[],
        false,
        &[],
        None,
        None,
        None,
        Some("2026-12-02".into()),
    )
    .expect_err("must refuse empty summary");
    assert!(err.contains("refusing to write invalid"), "{err}");
    assert_eq!(
        fs::read_to_string(repo.path().join(PROGRESS_JSON_PATH)).expect("after"),
        before,
        "failed set must not overwrite docs/progress.json"
    );

    // Unstaged deletion of a tracked directory is caught by both `check` and `snapshot`.
    fs::remove_dir_all(repo.path().join("examples/demo")).expect("delete demo dir");
    let check_err = run_check(repo.path()).expect_err("unstaged deletion must fail check");
    assert!(check_err.contains("validation issue"), "{check_err}");
    let snap_err = run_snapshot(repo.path(), None, Some("2026-12-02".into()))
        .expect_err("snapshot must refuse out-of-sync progress.json");
    assert!(snap_err.contains("out-of-sync"), "{snap_err}");
}
