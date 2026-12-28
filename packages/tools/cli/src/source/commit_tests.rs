//! Multi-file commit atomicity, concurrent-modification guards, directory pruning, and editor
//! display-column conversion tests split from `source/tests.rs`.

use std::fs;
use std::path::PathBuf;

use nativeview_edit::{Change, Patch, StepOp};
use nativeview_engine::devtools::SourcePlace;
use tempfile::TempDir;

use super::SharedSources;

const CARD: &str = "fn card() {\n    view! { Text(\"Plans\", class: \"p-4\") }\n}\n";
const PAGE: &str = "fn page() {\n    view! { Card(title: \"Plans\") }\n}\n";

struct CommitApp {
    dir: TempDir,
    sources: SharedSources,
}

impl CommitApp {
    fn new() -> Self {
        let dir = TempDir::new().unwrap();
        let src = dir.path().join("src");
        fs::create_dir(&src).unwrap();
        fs::write(
            dir.path().join("Cargo.toml"),
            "[package]\nname = \"app\"\n[workspace]\n",
        )
        .unwrap();
        fs::write(src.join("card.rs"), CARD).unwrap();
        fs::write(src.join("page.rs"), PAGE).unwrap();
        let sources = SharedSources::new(&[src]);
        let card = dir.path().join("src/card.rs").canonicalize().unwrap();
        let page = dir.path().join("src/page.rs").canonicalize().unwrap();
        sources
            .lock()
            .adopt_build([(&card, &CARD.to_owned()), (&page, &PAGE.to_owned())]);
        Self { dir, sources }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir
            .path()
            .join("src")
            .join(name)
            .canonicalize()
            .unwrap()
    }

    fn text(&self, name: &str) -> String {
        fs::read_to_string(self.path(name)).unwrap()
    }
}

#[test]
fn created_file_made_during_build_retains_undo_history_after_adopt_build() {
    let app = CommitApp::new();
    let card_path = app.path("card.rs");
    let page_path = app.path("page.rs");
    let extra_path = app.dir.path().join("src/created_mid_build.rs");

    let build_files = vec![
        (card_path.clone(), CARD.to_owned()),
        (page_path.clone(), PAGE.to_owned()),
    ];
    app.sources
        .lock()
        .apply_step(vec![StepOp::Created {
            path: extra_path.clone(),
            text: "pub fn mid() {}\n".into(),
        }])
        .unwrap();
    assert!(extra_path.exists());

    app.sources
        .lock()
        .adopt_build(build_files.iter().map(|(k, v)| (k, v)));
    assert!(app.sources.lock().answer(&[], None).can_undo);
    app.sources.lock().step_back(false).unwrap();
    assert!(!extra_path.exists());
}

#[test]
fn concurrent_save_before_apply_step_and_transient_read_error_preserve_safety() {
    let app = CommitApp::new();
    let card_path = app.path("card.rs");
    let p_card = Patch::new(vec![Change::new(
        CARD.find("p-4").unwrap()..CARD.find("p-4").unwrap() + 3,
        "p-8",
    )]);
    fs::write(&card_path, format!("{CARD}// Concurrent\n")).unwrap();
    let err = app
        .sources
        .lock()
        .apply_step(vec![StepOp::Edited {
            path: card_path.clone(),
            patch: p_card,
        }])
        .unwrap_err();
    assert!(err.contains("changed on disk"), "{err}");
    assert!(
        app.text("card.rs").contains("Concurrent"),
        "concurrent save must not be clobbered"
    );

    let page_path = app.path("page.rs");
    let p_page = Patch::new(vec![Change::new(
        PAGE.find("Plans").unwrap()..PAGE.find("Plans").unwrap() + 5,
        "Teams",
    )]);
    app.sources
        .lock()
        .apply_step(vec![StepOp::Edited {
            path: page_path.clone(),
            patch: p_page,
        }])
        .unwrap();
    assert!(app.sources.lock().answer(&[], None).can_undo);
    fs::write(&page_path, [0xFFu8, 0xFE, 0xFD]).unwrap();
    let err_utf8 = app.sources.lock().step_back(false).unwrap_err();
    assert!(err_utf8.contains("cannot read"), "{err_utf8}");
    assert!(
        app.sources.lock().answer(&[], None).can_undo,
        "transient read error must not drop undo history"
    );
}

#[test]
fn creating_two_files_in_new_directory_and_undoing_removes_both_and_directory() {
    let app = CommitApp::new();
    let card_dir = app.dir.path().join("src/card");
    let a = card_dir.join("a.rs");
    let b = card_dir.join("b.rs");

    app.sources
        .lock()
        .apply_step(vec![
            StepOp::Created {
                path: a.clone(),
                text: "pub fn a() {}\n".into(),
            },
            StepOp::Created {
                path: b.clone(),
                text: "pub fn b() {}\n".into(),
            },
        ])
        .unwrap();
    assert!(a.exists() && b.exists() && card_dir.exists());

    app.sources.lock().step_back(false).unwrap();
    assert!(!a.exists() && !b.exists());
    assert!(
        !card_dir.exists(),
        "newly created directory must be removed when both files are undone"
    );

    let err = super::commit::commit_disk_ops_with(
        &[
            nativeview_edit::DiskOp::Create {
                path: a.clone(),
                text: "a\n".into(),
            },
            nativeview_edit::DiskOp::Create {
                path: b.clone(),
                text: "b\n".into(),
            },
        ],
        &std::collections::HashMap::new(),
        |from, to| fs::rename(from, to),
        |_, _| {
            Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "fail create a",
            ))
        },
        |path| fs::remove_file(path),
    )
    .unwrap_err();
    assert!(err.to_string().contains("fail create a"), "{err}");
    assert!(
        !card_dir.exists(),
        "rollback must prune created dir after removing sibling temp files"
    );

    let sub_dir = card_dir.join("sub");
    let sub_b = sub_dir.join("b.rs");
    let err2 = super::commit::commit_disk_ops_with(
        &[
            nativeview_edit::DiskOp::Create {
                path: a.clone(),
                text: "a\n".into(),
            },
            nativeview_edit::DiskOp::Create {
                path: sub_b.clone(),
                text: "b\n".into(),
            },
        ],
        &std::collections::HashMap::new(),
        |from, to| fs::rename(from, to),
        |from, to| {
            if to == sub_b.as_path() {
                Err(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    "fail create sub_b",
                ))
            } else {
                fs::hard_link(from, to)
            }
        },
        |path| fs::remove_file(path),
    )
    .unwrap_err();
    assert!(err2.to_string().contains("fail create sub_b"), "{err2}");
    assert!(
        !sub_dir.exists() && !card_dir.exists(),
        "nested rollback must remove both sub/ and card/"
    );

    let z = app.dir.path().join("src/z.rs");
    let err3 = super::commit::commit_disk_ops_with(
        &[
            nativeview_edit::DiskOp::Create {
                path: z.clone(),
                text: "z\n".into(),
            },
            nativeview_edit::DiskOp::Create {
                path: a.clone(),
                text: "a\n".into(),
            },
            nativeview_edit::DiskOp::Create {
                path: sub_b.clone(),
                text: "b\n".into(),
            },
        ],
        &std::collections::HashMap::new(),
        |from, to| fs::rename(from, to),
        |_, _| {
            Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "fail create z",
            ))
        },
        |path| fs::remove_file(path),
    )
    .unwrap_err();
    assert!(err3.to_string().contains("fail create z"), "{err3}");
    assert!(
        !z.exists() && !sub_dir.exists() && !card_dir.exists(),
        "strict reverse cleanup must leave zero leaked dirs"
    );
}

#[test]
fn editor_position_converts_rustc_display_column_to_character_column() {
    let app = CommitApp::new();
    let wide = "\t/*中文*/ fn target() {}\n";
    let wide_path = app.dir.path().join("src/wide.rs");
    fs::write(&wide_path, wide).unwrap();
    app.sources
        .lock()
        .adopt_build([(&wide_path, &wide.to_owned())]);

    let target_off = wide.find("fn target").unwrap();
    let display_pos = nativeview_edit::Document::new(wide).position(target_off);
    assert_eq!(display_pos, (1, 14));

    let place = SourcePlace {
        file: "src/wide.rs".into(),
        line: display_pos.0,
        col: display_pos.1,
        code: None,
        value: None,
        now: None,
    };
    let editor_pos = app
        .sources
        .lock()
        .editor_position(&place, &wide_path)
        .unwrap();
    assert_eq!(
        editor_pos,
        (1, 9),
        "external editors expect 1-based Unicode character columns"
    );
}

mod disk_commit_unit_tests {
    use super::super::commit::*;
    use nativeview_edit::DiskOp;
    use std::collections::HashMap;
    use std::fs;
    #[cfg(unix)]
    use std::fs::Permissions;
    use std::io::ErrorKind;
    use std::path::PathBuf;

    #[test]
    fn create_over_existing_untracked_file_fails_without_clobbering_or_stray_temps() {
        let dir = tempfile::tempdir().unwrap();
        let existing = dir.path().join("untracked.rs");
        fs::write(&existing, "// user's untracked file\n").unwrap();

        let err = commit_disk_ops(
            &[DiskOp::Create {
                path: existing.clone(),
                text: "// overwritten\n".into(),
            }],
            &HashMap::new(),
        )
        .unwrap_err();
        assert_eq!(err, CommitError::FileExists(existing.clone()));
        assert_eq!(
            fs::read_to_string(&existing).unwrap(),
            "// user's untracked file\n"
        );

        // Also verify race condition where the file appears between Phase 1 and Phase 2 (hard_link).
        let raced = dir.path().join("raced.rs");
        let err_race = commit_disk_ops_with(
            &[DiskOp::Create {
                path: raced.clone(),
                text: "new\n".into(),
            }],
            &HashMap::new(),
            |from, to| fs::rename(from, to),
            |from, to| {
                fs::write(to, "// appeared mid-commit\n")?;
                create_link_no_clobber(from, to)
            },
            |path| fs::remove_file(path),
        )
        .unwrap_err();
        assert_eq!(err_race, CommitError::FileExists(raced.clone()));
        assert_eq!(
            fs::read_to_string(&raced).unwrap(),
            "// appeared mid-commit\n"
        );
        let temps: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
            .collect();
        assert!(temps.is_empty(), "stray temp files: {temps:?}");
    }

    #[cfg(unix)]
    #[test]
    fn commit_preserves_file_permissions_and_rejects_readonly_targets() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let exec = dir.path().join("script.rs");
        fs::write(&exec, "old").unwrap();
        fs::set_permissions(&exec, Permissions::from_mode(0o750)).unwrap();

        commit_disk_ops(
            &[DiskOp::Replace {
                path: exec.clone(),
                expected: "old".into(),
                text: "new".into(),
            }],
            &HashMap::new(),
        )
        .unwrap();
        assert_eq!(
            fs::metadata(&exec).unwrap().permissions().mode() & 0o777,
            0o750
        );

        let ro = dir.path().join("readonly.rs");
        fs::write(&ro, "locked").unwrap();
        fs::set_permissions(&ro, Permissions::from_mode(0o444)).unwrap();

        let err = commit_disk_ops(
            &[DiskOp::Replace {
                path: ro.clone(),
                expected: "locked".into(),
                text: "hacked".into(),
            }],
            &HashMap::new(),
        )
        .unwrap_err();
        assert_eq!(err, CommitError::ReadOnly(ro.clone()));
        assert_eq!(fs::read_to_string(&ro).unwrap(), "locked");
        // Restore write bit so tempdir cleanup succeeds cleanly.
        fs::set_permissions(&ro, Permissions::from_mode(0o644)).unwrap();
    }

    #[test]
    fn create_in_new_directory_rolls_back_and_undo_prunes_empty_dirs() {
        let dir = tempfile::tempdir().unwrap();
        let nested = dir.path().join("components/cards/badge.rs");
        let failing = dir.path().join("b.rs");
        fs::write(&failing, "b0").unwrap();

        let err = commit_disk_ops_with(
            &[
                DiskOp::Create {
                    path: nested.clone(),
                    text: "pub fn badge() {}\n".into(),
                },
                DiskOp::Replace {
                    path: failing.clone(),
                    expected: "b0".into(),
                    text: "b1".into(),
                },
            ],
            &HashMap::new(),
            |_, _| Err(std::io::Error::new(ErrorKind::PermissionDenied, "boom")),
            |from, to| create_link_no_clobber(from, to),
            |p| fs::remove_file(p),
        )
        .unwrap_err();
        assert!(err.to_string().contains("boom"));
        assert!(
            !dir.path().join("components").exists(),
            "created parent dirs must roll back"
        );

        let outcome = commit_disk_ops(
            &[DiskOp::Create {
                path: nested.clone(),
                text: "pub fn badge() {}\n".into(),
            }],
            &HashMap::new(),
        )
        .unwrap();
        assert!(nested.exists());
        let prune: HashMap<PathBuf, Vec<PathBuf>> = outcome.created_dirs.into_iter().collect();
        assert_eq!(prune.get(&nested).map(Vec::len), Some(2));
        commit_disk_ops(
            &[DiskOp::Delete {
                path: nested.clone(),
                expected: "pub fn badge() {}\n".into(),
            }],
            &prune,
        )
        .unwrap();
        assert!(!nested.exists() && !dir.path().join("components").exists());
    }

    #[test]
    fn concurrent_modification_is_rejected_and_rollback_failures_are_surfaced() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a.rs");
        fs::write(&a, "edited-by-user").unwrap();
        let err = commit_disk_ops(
            &[DiskOp::Replace {
                path: a.clone(),
                expected: "stale".into(),
                text: "tool".into(),
            }],
            &HashMap::new(),
        )
        .unwrap_err();
        assert_eq!(err, CommitError::ConcurrentModification(a.clone()));
        assert_eq!(fs::read_to_string(&a).unwrap(), "edited-by-user");

        // Verify rollback failures are surfaced in the compound error (L2).
        let b = dir.path().join("b.rs");
        let c = dir.path().join("c.rs");
        fs::write(&b, "b0").unwrap();
        fs::write(&c, "c0").unwrap();
        let err2 = commit_disk_ops_with(
            &[
                DiskOp::Replace {
                    path: b.clone(),
                    expected: "b0".into(),
                    text: "b1".into(),
                },
                DiskOp::Replace {
                    path: c.clone(),
                    expected: "c0".into(),
                    text: "c1".into(),
                },
            ],
            &HashMap::new(),
            |from, to| {
                if to == c {
                    // Replace `b` with a directory so rolling back `b` fails and gets reported.
                    let _ = fs::remove_file(&b);
                    let _ = fs::create_dir(&b);
                    return Err(std::io::Error::new(ErrorKind::Other, "fail c"));
                }
                fs::rename(from, to)
            },
            |from, to| create_link_no_clobber(from, to),
            |p| fs::remove_file(p),
        )
        .unwrap_err();
        let msg = err2.to_string();
        assert!(
            msg.contains("fail c") && msg.contains("rollback failures"),
            "{msg}"
        );
        let _ = fs::remove_dir(&b);
    }
}
