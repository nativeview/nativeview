//! Multi-file atomic edits, unified cross-file undo/redo, created-file safety, foreign-save
//! invalidation, patch composition, hunk generation, and randomized multi-file fuzzing.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use nativeview_hash::xxh64;

use crate::{Change, DiskOp, Edit, EditError, Hunk, Patch, Project, StepOp};

fn p(name: &str) -> PathBuf {
    PathBuf::from(name)
}

fn text_patch(doc_text: &str, needle: &str, replacement: &str) -> Patch {
    let start = doc_text.find(needle).expect("needle present");
    Patch::new(vec![Change::new(start..start + needle.len(), replacement)])
}

#[test]
fn multi_file_atomic_edit_undo_redo_restores_exact_bytes() {
    let files = [
        ("src/a.rs", "fn a() { view! { Text(\"alpha\", class: \"p-2\") } }\n"),
        ("src/b.rs", "fn b() { view! { Text(\"beta\", class: \"m-1\") } }\n"),
        ("src/c.rs", "fn c() { view! { Text(\"gamma\", class: \"gap-2\") } }\n"),
        ("src/d.rs", "fn d() { view! { Text(\"delta\", class: \"p-4\") } }\n"),
    ];
    let mut project = Project::new();
    for (name, src) in files {
        project.insert(name, src);
    }

    // Step 1: atomically edit 3 files + create a 4th new file.
    let ops = vec![
        StepOp::Edited { path: p("src/a.rs"), patch: text_patch(files[0].1, "p-2", "p-6") },
        StepOp::Edited { path: p("src/b.rs"), patch: text_patch(files[1].1, "beta", "BETA") },
        StepOp::Edited { path: p("src/c.rs"), patch: text_patch(files[2].1, "gap-2", "gap-4") },
        StepOp::Created { path: p("src/new_comp.rs"), text: "pub fn NewComp() {}\n".into() },
    ];
    let disk = project.apply_step(ops).unwrap();
    assert_eq!(disk.len(), 4);
    assert!(project.can_undo() && !project.can_redo());

    // Step 2: edit 2 existing files + the newly created file.
    let ops2 = vec![
        StepOp::Edited { path: p("src/d.rs"), patch: text_patch(files[3].1, "p-4", "p-8") },
        StepOp::Edited {
            path: p("src/new_comp.rs"),
            patch: text_patch("pub fn NewComp() {}\n", "NewComp", "FancyComp"),
        },
    ];
    project.apply_step(ops2).unwrap();
    let after_step2: BTreeMap<PathBuf, String> =
        project.documents().map(|(k, v)| (k.clone(), v.text().to_owned())).collect();

    // Undo step 2 restores d.rs and new_comp.rs atomically.
    let undone2 = project.undo().unwrap();
    assert_eq!(undone2.len(), 2);
    assert_eq!(project.document(Path::new("src/d.rs")).unwrap().text(), files[3].1);
    assert_eq!(project.document(Path::new("src/new_comp.rs")).unwrap().text(), "pub fn NewComp() {}\n");

    // Undo step 1 restores a.rs, b.rs, c.rs and deletes new_comp.rs atomically.
    let undone1 = project.undo().unwrap();
    assert!(undone1.contains(&DiskOp::Delete { path: p("src/new_comp.rs") }));
    assert!(!project.contains(Path::new("src/new_comp.rs")));
    for (name, src) in files {
        assert_eq!(project.document(Path::new(name)).unwrap().text(), src);
    }
    assert_eq!(project.undo(), None);
    assert!(!project.can_undo() && project.can_redo());

    // Redo both steps restores byte-for-byte state after step 2.
    project.redo().unwrap();
    assert_eq!(project.document(Path::new("src/new_comp.rs")).unwrap().text(), "pub fn NewComp() {}\n");
    project.redo().unwrap();
    let after_redo: BTreeMap<PathBuf, String> =
        project.documents().map(|(k, v)| (k.clone(), v.text().to_owned())).collect();
    assert_eq!(after_redo, after_step2);
    assert_eq!(project.redo(), None);
}

#[test]
fn apply_step_is_atomic_on_error() {
    let mut project = Project::new();
    project.insert("src/a.rs", "fn a() {}\n");
    let err = project
        .apply_step(vec![
            StepOp::Edited { path: p("src/a.rs"), patch: text_patch("fn a() {}\n", "a", "b") },
            StepOp::Edited { path: p("src/missing.rs"), patch: Patch::new(vec![Change::new(0..0, "x")]) },
        ])
        .unwrap_err();
    assert_eq!(err, EditError::MissingFile(p("src/missing.rs")));
    assert_eq!(project.document(Path::new("src/a.rs")).unwrap().text(), "fn a() {}\n");
    assert!(!project.can_undo());

    let err2 = project
        .apply_step(vec![
            StepOp::Created { path: p("src/new.rs"), text: "ok".into() },
            StepOp::Created { path: p("src/a.rs"), text: "dup".into() },
        ])
        .unwrap_err();
    assert_eq!(err2, EditError::FileExists(p("src/a.rs")));
    assert!(!project.contains(Path::new("src/new.rs")));
    assert!(!project.can_undo());
}

#[test]
fn created_file_undo_deletes_when_unchanged_and_drops_when_externally_modified() {
    let mut project = Project::new();
    project.insert("src/main.rs", "mod a;\n");

    // Case 1: created file unchanged -> undo deletes it cleanly.
    project
        .apply_step(vec![
            StepOp::Edited { path: p("src/main.rs"), patch: text_patch("mod a;\n", "mod a;\n", "mod a;\nmod b;\n") },
            StepOp::Created { path: p("src/b.rs"), text: "pub fn b() {}\n".into() },
        ])
        .unwrap();
    let undone = project.undo().unwrap();
    assert!(undone.contains(&DiskOp::Delete { path: p("src/b.rs") }));
    assert!(!project.contains(Path::new("src/b.rs")));
    assert_eq!(project.document(Path::new("src/main.rs")).unwrap().text(), "mod a;\n");

    // Case 2: redo recreates it; then external edit modifies src/b.rs -> whole step is dropped
    // so main.rs is NOT half-undone and b.rs is NOT deleted!
    project.redo().unwrap();
    project.external_save(Path::new("src/b.rs"), "pub fn b() { /* user edit */ }\n");
    assert!(!project.can_undo(), "step containing externally modified created file must be dropped");
    assert_eq!(project.undo(), None);
    assert_eq!(project.document(Path::new("src/main.rs")).unwrap().text(), "mod a;\nmod b;\n");
    assert_eq!(project.document(Path::new("src/b.rs")).unwrap().text(), "pub fn b() { /* user edit */ }\n");
}

#[test]
fn external_creation_blocks_redo_of_created_file() {
    let mut project = Project::new();
    project.insert("src/main.rs", "mod a;\n");
    project
        .apply_step(vec![
            StepOp::Edited { path: p("src/main.rs"), patch: text_patch("mod a;\n", "a", "b") },
            StepOp::Created { path: p("src/b.rs"), text: "pub fn b() {}\n".into() },
        ])
        .unwrap();
    project.undo().unwrap();
    assert!(project.can_redo());
    // Somebody else created src/b.rs on disk while the step was on the redo stack.
    project.external_save(Path::new("src/b.rs"), "// user's own b.rs\n");
    assert!(!project.can_redo());
    assert_eq!(project.redo(), None);
}

#[test]
fn foreign_save_touching_one_file_of_multi_file_step_invalidates_whole_step_and_dependent_older_steps() {
    let mut project = Project::new();
    project.insert("a.rs", "let a = 1;\n");
    project.insert("b.rs", "let b = 1;\n");
    project.insert("c.rs", "let c = 1;\n");

    // Step 0: unrelated file c.rs
    project.apply_step(vec![StepOp::Edited { path: p("c.rs"), patch: text_patch("let c = 1;\n", "1", "2") }]).unwrap();
    // Step 1: file b.rs
    project.apply_step(vec![StepOp::Edited { path: p("b.rs"), patch: text_patch("let b = 1;\n", "1", "2") }]).unwrap();
    // Step 2: multi-file step touching a.rs and b.rs
    project
        .apply_step(vec![
            StepOp::Edited { path: p("a.rs"), patch: text_patch("let a = 1;\n", "1", "2") },
            StepOp::Edited { path: p("b.rs"), patch: text_patch("let b = 2;\n", "2", "3") },
        ])
        .unwrap();

    // Foreign save collides with Step 2's edit in a.rs.
    // Step 2 MUST be dropped as a whole (never half-undone on b.rs!), AND Step 1 (which depends on
    // b.rs before Step 2) MUST also be dropped, while Step 0 on unrelated c.rs SURVIVES!
    project.external_save(Path::new("a.rs"), "let a = 99;\n");
    let undone = project.undo().expect("unrelated step on c.rs survives");
    assert_eq!(undone, vec![DiskOp::Write { path: p("c.rs"), text: "let c = 1;\n".into() }]);
    assert_eq!(project.undo(), None);
    assert_eq!(project.document(Path::new("a.rs")).unwrap().text(), "let a = 99;\n");
    assert_eq!(project.document(Path::new("b.rs")).unwrap().text(), "let b = 3;\n");
    assert_eq!(project.document(Path::new("c.rs")).unwrap().text(), "let c = 1;\n");
}

#[test]
fn multiple_edits_to_same_file_in_one_step_compose_cleanly() {
    let mut project = Project::new();
    let orig = "fn card() {\n    view! { Text(\"Plans\", class: \"p-4\") }\n}\n";
    project.insert("card.rs", orig);
    let p1 = text_patch(orig, "fn card()", "recipe! { Card {} }\n\nfn card()");
    let after1 = p1.apply(orig);
    let p2 = text_patch(&after1, "p-4", "p-6");
    let expected = p2.apply(&after1);

    project
        .apply_step(vec![
            StepOp::Edited { path: p("card.rs"), patch: p1 },
            StepOp::Edited { path: p("card.rs"), patch: p2 },
        ])
        .unwrap();
    assert_eq!(project.document(Path::new("card.rs")).unwrap().text(), expected);
    assert_eq!(project.step_count(false), 1);

    project.undo().unwrap();
    assert_eq!(project.document(Path::new("card.rs")).unwrap().text(), orig);
    assert_eq!(project.undo(), None);
    project.redo().unwrap();
    assert_eq!(project.document(Path::new("card.rs")).unwrap().text(), expected);
}

#[test]
fn patch_hunks_track_multiline_and_same_line_utf8_shifts() {
    let old = "fn a() {\n    let x = Signal::new(0); // café 😀\n    let y = Signal::new(1);\n}\n";
    let new = "// header 1\n// header 2\nfn a() {\n    let counter = Signal::new(0); // café 😀\n    let y = Signal::new(1);\n}\n";
    let patch = Patch::between(old, new);
    let hunks = patch.hunks(old);
    assert_eq!(
        hunks,
        vec![
            Hunk { old_start: (1, 1), old_end: (1, 1), new_start: (1, 1), new_end: (3, 1) },
            Hunk { old_start: (2, 9), old_end: (2, 10), new_start: (4, 9), new_end: (4, 16) },
        ]
    );
}

#[test]
fn randomized_multi_file_edit_foreign_save_and_undo_redo_fuzz() {
    struct Rng(u64);
    impl Rng {
        fn next(&mut self, bound: usize) -> usize {
            self.0 = xxh64(&self.0.to_le_bytes(), 0x51A3);
            (self.0 % bound.max(1) as u64) as usize
        }
    }

    let mut rng = Rng(0xC0FFEE);
    let paths = [p("f0.rs"), p("f1.rs"), p("f2.rs"), p("f3.rs")];
    let init = |i: usize| {
        format!(
            "fn f{i}() {{\n    view! {{\n        Node(class: \"p-4 gap-2\") {{\n            Text(\"item-{i}-a\")\n            Text(\"item-{i}-b\")\n        }}\n    }}\n}}\n"
        )
    };

    for seed in 0..25u64 {
        rng.0 ^= seed.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        let mut project = Project::new();
        for (i, path) in paths.iter().enumerate() {
            project.insert(path.clone(), init(i));
        }

        // Track exact expected snapshots before each clean undo step (cleared whenever a foreign
        // save happens, then re-verified on clean multi-file sequences).
        let mut clean_snapshots: Vec<BTreeMap<PathBuf, String>> = Vec::new();
        let snapshot = |proj: &Project| -> BTreeMap<PathBuf, String> {
            proj.documents().map(|(k, v)| (k.clone(), v.text().to_owned())).collect()
        };

        // Phase 1: Pure multi-file steps (2-4 files + occasional Created) -> full undo/redo must
        // restore EVERY SINGLE BYTE of EVERY SINGLE FILE at every step!
        clean_snapshots.push(snapshot(&project));
        let mut created_counter = 0usize;
        for step_idx in 0..18 {
            let count = 1 + rng.next(3);
            let mut ops = Vec::new();
            let mut chosen = Vec::new();
            for _ in 0..count {
                let target = paths[rng.next(paths.len())].clone();
                if chosen.contains(&target) {
                    continue;
                }
                chosen.push(target.clone());
                let doc = project.document(&target).unwrap();
                let text = doc.text();
                let (needle, repl) = match rng.next(3) {
                    0 => {
                        let at = text.find("Text(\"").unwrap() + "Text(".len();
                        let patch = doc.patch(at, &[], &Edit::Text(format!("val-{step_idx}-{}", rng.next(99)))).unwrap();
                        ops.push(StepOp::Edited { path: target, patch });
                        continue;
                    }
                    1 => ("p-4", "p-6"),
                    _ => ("p-6", "p-4"),
                };
                if let Some(pos) = text.find(needle) {
                    ops.push(StepOp::Edited {
                        path: target,
                        patch: Patch::new(vec![Change::new(pos..pos + needle.len(), repl)]),
                    });
                }
            }
            if rng.next(5) == 0 {
                created_counter += 1;
                ops.push(StepOp::Created {
                    path: p(&format!("gen_{created_counter}.rs")),
                    text: format!("pub const GEN_{created_counter}: u32 = {step_idx};\n"),
                });
            }
            let disk = project.apply_step(ops).unwrap();
            if !disk.is_empty() {
                clean_snapshots.push(snapshot(&project));
            }
        }

        // Undo every step and verify byte-exact equality across all files.
        for expected in clean_snapshots.iter().rev().skip(1) {
            project.undo().expect("undo step exists");
            assert_eq!(&snapshot(&project), expected, "seed {seed} undo mismatch");
        }
        assert_eq!(project.undo(), None);
        // Redo every step and verify byte-exact equality across all files.
        for expected in clean_snapshots.iter().skip(1) {
            project.redo().expect("redo step exists");
            assert_eq!(&snapshot(&project), expected, "seed {seed} redo mismatch");
        }
        assert_eq!(project.redo(), None);

        // Phase 2: Interleave random foreign saves (some disjoint header inserts, some colliding
        // replacements) with multi-file undo/redo — must NEVER panic, NEVER produce invalid UTF-8
        // or out-of-bounds patches, and any remaining undo followed by redo must round-trip!
        for k in 0..20 {
            match rng.next(4) {
                0 => {
                    let target = &paths[rng.next(paths.len())];
                    let text = project.document(target).unwrap().text().to_owned();
                    let next = if rng.next(2) == 0 {
                        format!("// foreign header {k}\n{text}")
                    } else {
                        text.replacen("Text(", "Label(", 1)
                    };
                    project.external_save(target, &next);
                }
                1 => {
                    let before = snapshot(&project);
                    if project.undo().is_some() {
                        let undone = snapshot(&project);
                        project.redo().expect("immediately redoing an undo must succeed");
                        assert_eq!(snapshot(&project), before, "seed {seed} step {k} undo/redo roundtrip");
                        project.undo().unwrap();
                        assert_eq!(snapshot(&project), undone);
                    }
                }
                2 => {
                    let _ = project.redo();
                }
                _ => {
                    let target = paths[rng.next(paths.len())].clone();
                    let text = project.document(&target).unwrap().text().to_owned();
                    if let Some(pos) = text.find("gap-2") {
                        let _ = project.apply_step(vec![StepOp::Edited {
                            path: target,
                            patch: Patch::new(vec![Change::new(pos..pos + 5, format!("gap-{}", 3 + (k % 5)))]),
                        }]);
                    }
                }
            }
        }
    }
}
