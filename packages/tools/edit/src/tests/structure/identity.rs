//! Exhaustive identity-tracking and line-level [`PlaceMove`] verification across swaps, wraps,
//! unwraps, multiline raw strings, tabs, wide Unicode emoji, nested `view!` sites, external saves,
//! and undo/redo.

use std::collections::HashMap;
use std::path::Path;

use nativeview_view_syntax::{ByteSpan, LexTables};

use crate::change::display_position;
use crate::{
    Change, Document, Hunk, MovedRange, Patch, PlaceMove, Project, StepOp, ViewForest,
    compute_place_moves,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Remapped {
    Unchanged,
    Moved(u32, u32),
    Replaced,
}

/// Exact replica of `nativeview_abi::FilePlaceRemap::map_to_old` verifying `moves`-before-`hunks`.
fn map_to_old(moves: &[PlaceMove], hunks: &[Hunk], new_line: u32, new_col: u32) -> Remapped {
    for m in moves {
        if let Some((old_line, old_col)) = m.map_to_old(new_line, new_col) {
            return if (old_line, old_col) == (new_line, new_col) {
                Remapped::Unchanged
            } else {
                Remapped::Moved(old_line, old_col)
            };
        }
    }
    if hunks.is_empty() {
        return Remapped::Unchanged;
    }
    let pos = (new_line, new_col);
    let idx = hunks.partition_point(|h| h.new_start <= pos);
    if idx == 0 {
        return Remapped::Unchanged;
    }
    let h = &hunks[idx - 1];
    if pos < h.new_end {
        return Remapped::Replaced;
    }
    let (old_line, old_col) = if new_line == h.new_end.0 {
        (
            h.old_end.0,
            h.old_end.1.saturating_add(new_col - h.new_end.1),
        )
    } else {
        (h.old_end.0.saturating_add(new_line - h.new_end.0), new_col)
    };
    if (old_line, old_col) == pos {
        Remapped::Unchanged
    } else {
        Remapped::Moved(old_line, old_col)
    }
}

/// Asserts that EVERY token inside `needle` in `now_text` maps via `(moves, hunks)` back to its
/// EXACT `(old_line, old_col)` in `built_text`!
fn assert_every_token_remaps(
    built_text: &str,
    now_text: &str,
    moves: &[PlaceMove],
    hunks: &[Hunk],
    old_needle: &str,
    new_needle: &str,
) {
    let old_base = built_text
        .find(old_needle)
        .unwrap_or_else(|| panic!("old needle `{old_needle}` not found"));
    let new_base = now_text
        .find(new_needle)
        .unwrap_or_else(|| panic!("new needle `{new_needle}` not found"));

    let old_tables = LexTables::tokenize(old_needle).expect("lex old");
    let new_tables = LexTables::tokenize(new_needle).expect("lex new");
    let old_lex = old_tables.lex(old_needle);
    let new_lex = new_tables.lex(new_needle);
    assert_eq!(old_lex.len(), new_lex.len(), "token counts must match");

    for i in 0..old_lex.len() {
        assert_eq!(old_lex.text(i), new_lex.text(i));
        let old_pos = display_position(built_text, old_base + old_lex.tokens[i].start);
        let new_pos = display_position(now_text, new_base + new_lex.tokens[i].start);
        let mapped = map_to_old(moves, hunks, new_pos.0, new_pos.1);
        let expected = if old_pos == new_pos {
            Remapped::Unchanged
        } else {
            Remapped::Moved(old_pos.0, old_pos.1)
        };
        assert_eq!(
            mapped,
            expected,
            "token `{}` at new {:?} must map to old {:?} (moves: {moves:?})",
            new_lex.text(i),
            new_pos,
            old_pos
        );
    }
}

#[test]
fn view_forest_handles_nested_view_sites_and_navigation() {
    let src = r#"
fn outer() {
    view! {
        Node(test_id: "root") {
            Text("Header")
            Card(footer: view! {
                Node(test_id: "nested") {
                    Text("Footer")
                }
            })
        }
    }
}
"#;
    let forest = ViewForest::parse(src);
    assert_eq!(forest.sites().len(), 2);
    assert_eq!(forest.sites()[0].parent_site, None);
    assert_eq!(forest.sites()[1].parent_site, Some(0));
    assert_eq!(forest.sites()[0].enclosing_fn.as_deref(), Some("outer"));
    assert_eq!(forest.sites()[1].enclosing_fn.as_deref(), Some("outer"));

    // Innermost lookup at `"Footer"` hits the nested `Text("Footer")`, not outer `Card`.
    let footer_off = src.find(r#"Text("Footer")"#).unwrap();
    let footer_node = forest.innermost_at_offset(footer_off).unwrap();
    assert_eq!(
        forest.get(footer_node).unwrap().static_text.as_deref(),
        Some("Footer")
    );
    assert_eq!(forest.get(footer_node).unwrap().site_index, 1);

    // Sibling navigation in outer block.
    let header_off = src.find(r#"Text("Header")"#).unwrap();
    let header_id = forest.innermost_at_offset(header_off).unwrap();
    let card_id = forest.next_sibling(header_id).unwrap();
    assert_eq!(forest.get(card_id).unwrap().tag.as_deref(), Some("Card"));
    assert_eq!(forest.prev_sibling(card_id), Some(header_id));
}

#[test]
fn swap_wrap_unwrap_and_multiline_raw_strings_remap_every_callsite_exactly() {
    let built = r##"fn page() {
    view! {
        Node(test_id: "col") {
            Counter(test_id: "a", label: r#"line one
raw unindented line
end"#)
            Counter(test_id: "b", label: "🔥 second")
        }
    }
}
"##;

    // 1. Swap A and B, wrap A inside a new Node with +4 indent (raw string lines stay unindented!),
    //    and indent B with a tab + emoji prefix on its line!
    let now = r##"fn page() {
    view! {
        Node(test_id: "col") {
	/* 🚀 */ Counter(test_id: "b", label: "🔥 second")
            Node(class: "p-4") {
                Counter(test_id: "a", label: r#"line one
raw unindented line
end"#)
            }
        }
    }
}
"##;

    let mut doc = Document::new(built);
    doc.built(1);
    let id_a_before = doc
        .element_at(built.find(r#"Counter(test_id: "a""#).unwrap())
        .unwrap();
    let id_b_before = doc
        .element_at(built.find(r#"Counter(test_id: "b""#).unwrap())
        .unwrap();

    // External save carrying identities through Phase 2 unique fingerprint matching!
    let patch = doc.replace(now);
    let hunks = patch.hunks(built);
    let moves = doc.place_moves_since(1).unwrap();

    let id_a_after = doc
        .element_at(now.find(r#"Counter(test_id: "a""#).unwrap())
        .unwrap();
    let id_b_after = doc
        .element_at(now.find(r#"Counter(test_id: "b""#).unwrap())
        .unwrap();
    assert_eq!(
        id_a_before, id_a_after,
        "Counter A keeps ElementId across swap + wrap"
    );
    assert_eq!(
        id_b_before, id_b_after,
        "Counter B keeps ElementId across swap + tab/emoji shift"
    );

    // Verify EVERY token inside Counter A (including raw string) and Counter B (after tab + emoji).
    let a_snippet = "Counter(test_id: \"a\", label: r#\"line one\nraw unindented line\nend\"#)";
    let b_snippet = "Counter(test_id: \"b\", label: \"🔥 second\")";
    assert_every_token_remaps(built, now, &moves, &hunks, a_snippet, a_snippet);
    assert_every_token_remaps(built, now, &moves, &hunks, b_snippet, b_snippet);

    // Specifically verify the raw-string continuation lines have `col_delta == 0`!
    let raw_line_num = display_position(now, now.find("raw unindented line").unwrap()).0;
    let raw_move = moves
        .iter()
        .find(|m| m.new_line == raw_line_num)
        .expect("PlaceMove for raw string continuation line");
    assert_eq!(
        raw_move.col_delta, 0,
        "raw string continuation line must keep col_delta == 0"
    );
    assert_eq!(raw_move.new_col_from, 1);

    // 2. Unwrap A back to outer level and verify exact remapping back to Build 1.
    let unwrapped = r##"fn page() {
    view! {
        Node(test_id: "col") {
            Counter(test_id: "b", label: "🔥 second")
            Counter(test_id: "a", label: r#"line one
raw unindented line
end"#)
        }
    }
}
"##;
    let _ = doc.replace(unwrapped);
    assert_eq!(
        doc.element_at(unwrapped.find(r#"Counter(test_id: "a""#).unwrap()),
        Some(id_a_before)
    );
    let patch2 = Patch::between(built, unwrapped);
    let hunks2 = patch2.hunks(built);
    let moves2 = doc.place_moves(1);
    assert_every_token_remaps(built, unwrapped, &moves2, &hunks2, a_snippet, a_snippet);
    assert_every_token_remaps(built, unwrapped, &moves2, &hunks2, b_snippet, b_snippet);
}

#[test]
fn ambiguous_duplicate_siblings_under_external_save_get_fresh_element_ids() {
    let built = r#"fn list() {
    view! {
        Node {
            Text("Same")
            Text("Same")
        }
    }
}
"#;
    let edited = r#"fn list() {
    view! {
        Node {
            Text("Inserted")
            Text("Same")
            Text("Same")
        }
    }
}
"#;
    let mut doc = Document::new(built);
    doc.built(1);
    let first_off = built.find(r#"Text("Same")"#).unwrap();
    let second_off = built.rfind(r#"Text("Same")"#).unwrap();
    let old_1 = doc.element_at(first_off).unwrap();
    let old_2 = doc.element_at(second_off).unwrap();
    assert_ne!(old_1, old_2);

    // External save that replaces both lines (making offset mapping fail on both duplicates):
    // force a replacement hunk covering both lines (e.g. reindenting both inside a wrapper).
    let wrapped = r#"fn list() {
    view! {
        Node {
            Node {
                Text("Same")
                Text("Same")
            }
        }
    }
}
"#;
    let _ = doc.replace(wrapped);
    let new_1 = doc
        .element_at(wrapped.find(r#"Text("Same")"#).unwrap())
        .unwrap();
    let new_2 = doc
        .element_at(wrapped.rfind(r#"Text("Same")"#).unwrap())
        .unwrap();
    assert_ne!(new_1, old_1, "ambiguous duplicate must NOT be guessed");
    assert_ne!(new_1, old_2, "ambiguous duplicate must NOT be guessed");
    assert_ne!(new_2, old_1, "ambiguous duplicate must NOT be guessed");
    assert_ne!(new_2, old_2, "ambiguous duplicate must NOT be guessed");
    assert_ne!(new_1, new_2);

    // In contrast, an insertion strictly BEFORE untouched lines still maps via Phase 1 (`Patch::map`).
    let mut doc2 = Document::new(built);
    let o1 = doc2.element_at(first_off).unwrap();
    let o2 = doc2.element_at(second_off).unwrap();
    let _ = doc2.replace(edited);
    assert_eq!(
        doc2.element_at(edited.find(r#"Text("Same")"#).unwrap()),
        Some(o1)
    );
    assert_eq!(
        doc2.element_at(edited.rfind(r#"Text("Same")"#).unwrap()),
        Some(o2)
    );
}

#[test]
fn explicit_moved_ranges_preserve_duplicate_identities_across_apply_undo_and_redo() {
    let src = "fn app() {\n    view! {\n        Node {\n            Text(\"Dup\")\n            Text(\"Dup\")\n        }\n    }\n}\n";
    let path = Path::new("src/app.rs");
    let mut project = Project::new();
    project.insert(path, src);
    project.built(1);

    let first_start = src.find(r#"Text("Dup")"#).unwrap();
    let first_end = first_start + r#"Text("Dup")"#.len();
    let second_start = src.rfind(r#"Text("Dup")"#).unwrap();
    let second_end = second_start + r#"Text("Dup")"#.len();

    let id_first = project
        .document(path)
        .unwrap()
        .element_at(first_start)
        .unwrap();
    let id_second = project
        .document(path)
        .unwrap()
        .element_at(second_start)
        .unwrap();
    assert_ne!(id_first, id_second);

    // Studio explicitly swaps the two identical duplicate siblings via `MovedRange`s!
    let new_src = "fn app() {\n    view! {\n        Node {\n            /* swapped */ Text(\"Dup\")\n            Text(\"Dup\")\n        }\n    }\n}\n";
    let new_first_start = new_src.find(r#"Text("Dup")"#).unwrap();
    let new_first_end = new_first_start + r#"Text("Dup")"#.len();
    let new_second_start = new_src.rfind(r#"Text("Dup")"#).unwrap();
    let new_second_end = new_second_start + r#"Text("Dup")"#.len();

    let patch = Patch::new(vec![Change::new(
        first_start..second_end,
        &new_src[first_start..new_second_end],
    )]);
    let mut moves = HashMap::new();
    moves.insert(
        path.to_path_buf(),
        vec![
            MovedRange {
                old_start: first_start,
                old_end: first_end,
                new_start: new_second_start,
                new_end: new_second_end,
            },
            MovedRange {
                old_start: second_start,
                old_end: second_end,
                new_start: new_first_start,
                new_end: new_first_end,
            },
        ],
    );
    project
        .apply_step_with_moves(
            vec![StepOp::Edited {
                path: path.to_path_buf(),
                patch,
            }],
            moves,
        )
        .unwrap();

    // After swap: `id_second` is now first, `id_first` is now second!
    assert_eq!(
        project.document(path).unwrap().element_at(new_first_start),
        Some(id_second)
    );
    assert_eq!(
        project.document(path).unwrap().element_at(new_second_start),
        Some(id_first)
    );

    // Undo restores EXACT original identities on both duplicates!
    project.undo().unwrap();
    assert_eq!(
        project.document(path).unwrap().element_at(first_start),
        Some(id_first)
    );
    assert_eq!(
        project.document(path).unwrap().element_at(second_start),
        Some(id_second)
    );

    // Redo replays the exact swap identities again!
    project.redo().unwrap();
    assert_eq!(
        project.document(path).unwrap().element_at(new_first_start),
        Some(id_second)
    );
    assert_eq!(
        project.document(path).unwrap().element_at(new_second_start),
        Some(id_first)
    );
}

#[test]
fn compute_place_moves_handles_first_line_vs_body_indent_and_nested_moves() {
    let built = "view! {\n    Node {\n        Text(\"A\")\n        Text(\"B\")\n    }\n}\n";
    let now = "view! {\n    Node { Node {\n            Text(\"B\")\n            Text(\"A\")\n        } }\n}\n";
    let span = |text: &str, needle: &str| {
        let s = text.find(needle).unwrap();
        ByteSpan::new(s, s + needle.len())
    };
    let pairs = vec![
        (
            span(
                built,
                "Node {\n        Text(\"A\")\n        Text(\"B\")\n    }",
            ),
            span(
                now,
                "Node {\n            Text(\"B\")\n            Text(\"A\")\n        }",
            ),
        ),
        (span(built, r#"Text("A")"#), span(now, r#"Text("A")"#)),
        (span(built, r#"Text("B")"#), span(now, r#"Text("B")"#)),
    ];
    let moves = compute_place_moves(built, now, &pairs);
    let hunks = Patch::between(built, now).hunks(built);
    assert_every_token_remaps(built, now, &moves, &hunks, r#"Text("A")"#, r#"Text("A")"#);
    assert_every_token_remaps(built, now, &moves, &hunks, r#"Text("B")"#, r#"Text("B")"#);
    // Outer `Node {` on line 2 moved from col 5 -> col 12 (+7)!
    assert_eq!(map_to_old(&moves, &hunks, 2, 12), Remapped::Moved(2, 5));
}

#[test]
fn delete_first_and_append_last_in_same_line_count_container_never_aliases_old_place() {
    let built = "fn list() {\n    view! {\n        Col {\n            Text(\"a\")\n            Text(\"b\")\n            Text(\"c\")\n        }\n    }\n}\n";
    let now = "fn list() {\n    view! {\n        Col {\n            Text(\"b\")\n            Text(\"c\")\n            Text(\"d\")\n        }\n    }\n}\n";

    let mut doc = Document::new(built);
    doc.built(1);
    let patch = doc.replace(now);
    let hunks = patch.hunks(built);
    let moves = doc.place_moves_since(1).unwrap();

    // Surviving `Text("b")` and `Text("c")` remap cleanly to their exact built lines.
    assert_every_token_remaps(built, now, &moves, &hunks, r#"Text("b")"#, r#"Text("b")"#);
    assert_every_token_remaps(built, now, &moves, &hunks, r#"Text("c")"#, r#"Text("c")"#);

    // Newly appended `Text("d")` MUST NOT alias `Text("c")`'s old line/col!
    let d_pos = display_position(now, now.find(r#"Text("d")"#).unwrap());
    let c_old_pos = display_position(built, built.find(r#"Text("c")"#).unwrap());
    let d_mapped = map_to_old(&moves, &hunks, d_pos.0, d_pos.1);
    assert_ne!(
        d_mapped,
        Remapped::Moved(c_old_pos.0, c_old_pos.1),
        "new Text(\"d\") must never map to Text(\"c\")'s old slot; moves={moves:?}"
    );
    assert_eq!(d_mapped, Remapped::Replaced);

    // Every emitted `PlaceMove` column must map to a strictly unique `(old_line, old_col)`.
    let mut seen_old = std::collections::HashSet::new();
    for m in &moves {
        for col in m.new_col_from..=m.new_col_to {
            let old = m.map_to_old(m.new_line, col).expect("valid old col");
            assert!(
                seen_old.insert(old),
                "duplicate mapping onto old position {old:?} in moves={moves:?}"
            );
        }
    }
}

#[test]
fn line_index_matches_display_position_and_lazy_document_tracks_across_many_edits() {
    use crate::change::LineIndex;

    let sample = "\u{feff}fn x() {\r\n\t/* 🚀 */\n    Text(\"a\u{0301}🔥\")\n\n}\n";
    let idx = LineIndex::new(sample);
    for (off, _) in sample.char_indices() {
        let expected = display_position(sample, off);
        assert_eq!(idx.position(sample, off), expected, "offset {off}");
        assert_eq!(idx.col_on_line(sample, expected.0, off), expected.1);
    }

    // Never query `elements()` until after multiple keystroke-level edits; coalescing must produce
    // identical `place_moves` to eager tracking!
    let built = "fn p() {\n    view! {\n        Node {\n            Counter(test_id: \"a\")\n            Counter(test_id: \"b\")\n        }\n    }\n}\n";
    let step1 = format!("// note 1\n{built}");
    let step2 = step1.replace(
        "            Counter(test_id: \"a\")\n            Counter(test_id: \"b\")",
        "            Counter(test_id: \"b\")\n            Counter(test_id: \"a\")",
    );
    let step3 = format!("// note 2\n{step2}");

    let mut lazy_doc = Document::new(built);
    lazy_doc.built(1);
    lazy_doc.replace(&step1);
    lazy_doc.replace(&step2);
    lazy_doc.replace(&step3);
    let lazy_moves = lazy_doc.place_moves_since(1).unwrap();

    let mut eager_doc = Document::new(built);
    let _ = eager_doc.elements();
    eager_doc.built(1);
    eager_doc.replace(&step1);
    let _ = eager_doc.elements();
    eager_doc.replace(&step2);
    let _ = eager_doc.elements();
    eager_doc.replace(&step3);
    let eager_moves = eager_doc.place_moves_since(1).unwrap();

    assert_eq!(lazy_moves, eager_moves);
    let hunks = Patch::between(built, &step3).hunks(built);
    assert_every_token_remaps(
        built,
        &step3,
        &lazy_moves,
        &hunks,
        r#"Counter(test_id: "a")"#,
        r#"Counter(test_id: "a")"#,
    );
    assert_every_token_remaps(
        built,
        &step3,
        &lazy_moves,
        &hunks,
        r#"Counter(test_id: "b")"#,
        r#"Counter(test_id: "b")"#,
    );
}

#[test]
fn delete_then_undo_and_external_rebase_restore_exact_element_ids() {
    let src = "fn app() {\n    view! {\n        Node {\n            Text(\"Keep\")\n            Text(\"Gone\")\n        }\n    }\n}\n";
    let path = Path::new("src/app.rs");
    let mut project = Project::new();
    project.insert(path, src);

    let gone_start = src.find("            Text(\"Gone\")\n").unwrap();
    let gone_end = gone_start + "            Text(\"Gone\")\n".len();
    let gone_node_off = src.find(r#"Text("Gone")"#).unwrap();
    let orig_id = project
        .document(path)
        .unwrap()
        .element_at(gone_node_off)
        .unwrap();

    // Delete `Text("Gone")`.
    let del_patch = Patch::new(vec![Change::new(gone_start..gone_end, "")]);
    project
        .apply_step(vec![StepOp::Edited {
            path: path.to_path_buf(),
            patch: del_patch,
        }])
        .unwrap();
    assert!(
        project
            .document(path)
            .unwrap()
            .text()
            .find(r#"Text("Gone")"#)
            .is_none()
    );

    // Direct undo restores the EXACT original `ElementId`!
    project.undo().unwrap();
    assert_eq!(
        project.document(path).unwrap().element_at(gone_node_off),
        Some(orig_id),
        "Delete -> Undo must restore exact original ElementId"
    );

    // Redo deletes again, then an unrelated external save prepends a comment (`rebase_steps`),
    // then undo STILL restores the exact original `ElementId` at the shifted offset!
    project.redo().unwrap();
    let prefixed = format!(
        "// header comment\n{}",
        project.document(path).unwrap().text()
    );
    project.external_save(path, &prefixed);
    project.undo().unwrap();
    let shifted_off = project
        .document(path)
        .unwrap()
        .text()
        .find(r#"Text("Gone")"#)
        .unwrap();
    assert_eq!(
        project.document(path).unwrap().element_at(shifted_off),
        Some(orig_id),
        "Delete -> external_save rebase -> Undo must still restore exact ElementId"
    );
}

#[test]
fn rollback_step_and_external_save_preserve_rebased_moved_ranges_on_duplicates() {
    let src = "fn app() {\n    view! {\n        Node {\n            Text(\"Dup\")\n            Text(\"Dup\")\n        }\n    }\n}\n";
    let path = Path::new("src/app.rs");
    let mut project = Project::new();
    project.insert(path, src);

    let first_start = src.find(r#"Text("Dup")"#).unwrap();
    let first_end = first_start + r#"Text("Dup")"#.len();
    let second_start = src.rfind(r#"Text("Dup")"#).unwrap();
    let second_end = second_start + r#"Text("Dup")"#.len();
    let id_first = project
        .document(path)
        .unwrap()
        .element_at(first_start)
        .unwrap();
    let id_second = project
        .document(path)
        .unwrap()
        .element_at(second_start)
        .unwrap();

    // Step 1: Studio swaps the two identical duplicates with explicit `MovedRange`s.
    let swapped = "fn app() {\n    view! {\n        Node {\n            /* sw */ Text(\"Dup\")\n            Text(\"Dup\")\n        }\n    }\n}\n";
    let sw_first = swapped.find(r#"Text("Dup")"#).unwrap();
    let sw_second = swapped.rfind(r#"Text("Dup")"#).unwrap();
    let swap_patch = Patch::new(vec![Change::new(
        first_start..second_end,
        &swapped[first_start..sw_second + r#"Text("Dup")"#.len()],
    )]);
    let mut swap_moves = HashMap::new();
    swap_moves.insert(
        path.to_path_buf(),
        vec![
            MovedRange {
                old_start: first_start,
                old_end: first_end,
                new_start: sw_second,
                new_end: sw_second + r#"Text("Dup")"#.len(),
            },
            MovedRange {
                old_start: second_start,
                old_end: second_end,
                new_start: sw_first,
                new_end: sw_first + r#"Text("Dup")"#.len(),
            },
        ],
    );
    let (swap_step_id, _) = project
        .apply_step_with_moves(
            vec![StepOp::Edited {
                path: path.to_path_buf(),
                patch: swap_patch,
            }],
            swap_moves,
        )
        .unwrap();
    let swap_step_id = swap_step_id.unwrap();
    assert_eq!(
        project.document(path).unwrap().element_at(sw_first),
        Some(id_second)
    );
    assert_eq!(
        project.document(path).unwrap().element_at(sw_second),
        Some(id_first)
    );

    // Step 2: Non-overlapping comment prepended at byte 0.
    let (comment_step_id, _) = project
        .apply_step(vec![StepOp::Edited {
            path: path.to_path_buf(),
            patch: Patch::new(vec![Change::new(0..0, "// top banner\n")]),
        }])
        .unwrap();
    let _ = comment_step_id.unwrap();

    // Selective rollback of Step 1 (keeping Step 2's comment!) must rebase & apply Step 1's
    // `MovedRange`s so both identical duplicates get back their exact original `ElementId`s!
    let outcome = project.rollback_step(swap_step_id);
    assert!(matches!(outcome, crate::RollbackOutcome::Reverted(_)));
    let cur = project.document(path).unwrap();
    assert!(cur.text().starts_with("// top banner\n"));
    let restored_first = cur.text().find(r#"Text("Dup")"#).unwrap();
    let restored_second = cur.text().rfind(r#"Text("Dup")"#).unwrap();
    assert_eq!(cur.element_at(restored_first), Some(id_first));
    assert_eq!(cur.element_at(restored_second), Some(id_second));
}

#[test]
fn external_swap_and_wrap_with_shared_prefix_never_cross_pairs_siblings() {
    let built = r#"fn page() -> impl View {
    view! {
        Node(test_id: "col") {
            Counter(test_id: "a", class: "p-2")
            Counter(test_id: "b", class: "p-2")
            Text("Alpha")
            Text("Beta")
        }
    }
}
"#;
    // External save (no explicit MovedRange): swaps Counter("a") & Counter("b"), wraps Counter("a")
    // AND edits its class, and swaps Text("Alpha") & Text("Beta"). Byte-diff aligns shared prefixes
    // `Counter(test_id: "` and `Text("`, so fuzzy offset matching must NEVER steal identities from
    // unique fingerprints or unique test_ids!
    let swapped = r#"fn page() -> impl View {
    view! {
        Node(test_id: "col") {
            Counter(test_id: "b", class: "p-2")
            Node(class: "p-4") {
                Counter(test_id: "a", class: "p-6")
            }
            Text("Beta")
            Text("Alpha")
        }
    }
}
"#;

    let mut doc = Document::new(built);
    let build = 1;
    doc.built(build);
    let id_a = doc
        .element_at(built.find(r#"Counter(test_id: "a""#).unwrap())
        .unwrap();
    let id_b = doc
        .element_at(built.find(r#"Counter(test_id: "b""#).unwrap())
        .unwrap();
    let id_alpha = doc
        .element_at(built.find(r#"Text("Alpha")"#).unwrap())
        .unwrap();
    let id_beta = doc
        .element_at(built.find(r#"Text("Beta")"#).unwrap())
        .unwrap();

    let patch = Patch::between(built, swapped);
    doc.apply(&patch);
    assert_eq!(
        doc.element_at(swapped.find(r#"Counter(test_id: "a""#).unwrap()),
        Some(id_a)
    );
    assert_eq!(
        doc.element_at(swapped.find(r#"Counter(test_id: "b""#).unwrap()),
        Some(id_b)
    );
    assert_eq!(
        doc.element_at(swapped.find(r#"Text("Alpha")"#).unwrap()),
        Some(id_alpha)
    );
    assert_eq!(
        doc.element_at(swapped.find(r#"Text("Beta")"#).unwrap()),
        Some(id_beta)
    );

    let moves = doc.place_moves_since(build).expect("moves since build");
    let hunks = patch.hunks(built);
    assert_eq!(
        map_to_old(&moves, &hunks, 6, 17),
        Remapped::Moved(4, 13),
        "Counter(a) wrapped at line 6 col 17 must map back to line 4 col 13"
    );
    assert_eq!(
        map_to_old(&moves, &hunks, 4, 13),
        Remapped::Moved(5, 13),
        "Counter(b) moved to line 4 col 13 must map back to line 5 col 13"
    );
    assert_eq!(
        map_to_old(&moves, &hunks, 8, 13),
        Remapped::Moved(7, 13),
        "Text(Beta) moved to line 8 col 13 must map back to line 7 col 13"
    );
    assert_eq!(
        map_to_old(&moves, &hunks, 9, 13),
        Remapped::Moved(6, 13),
        "Text(Alpha) moved to line 9 col 13 must map back to line 6 col 13"
    );
}

#[test]
fn lazy_element_map_does_not_coalesce_across_build_snapshot_boundaries() {
    let initial = r#"fn page() -> impl View {
    view! {
        Node(class: "p-4") {
            Text("Plans")
        }
    }
}
"#;
    let built = r#"fn page() -> impl View {
    view! {
        Node(test_id: "col") {
            Counter(test_id: "a")
            Counter(test_id: "b")
        }
    }
}
"#;
    let swapped = r#"fn page() -> impl View {
    view! {
        Node(test_id: "col") {
            Counter(test_id: "b")
            Node(class: "p-4") {
                Counter(test_id: "a")
            }
        }
    }
}
"#;

    // Deliberately never call `elements()` or `element_at()` until `place_moves_since(2)` so
    // Build 1 -> edit -> Build 2 -> edit all stay completely lazy!
    let mut doc = Document::new(initial);
    doc.built(1);
    doc.replace(built);
    doc.built(2);
    doc.replace(swapped);

    let moves = doc.place_moves_since(2).expect("moves since build 2");
    let hunks = Patch::between(built, swapped).hunks(built);
    assert_eq!(
        map_to_old(&moves, &hunks, 6, 17),
        Remapped::Moved(4, 13),
        "Counter(a) at line 6 col 17 must map to Build 2 line 4 col 13"
    );
    assert_eq!(
        map_to_old(&moves, &hunks, 4, 13),
        Remapped::Moved(5, 13),
        "Counter(b) at line 4 col 13 must map to Build 2 line 5 col 13"
    );
}

#[test]
fn top_of_stack_rollback_step_restores_deleted_element_id() {
    use crate::{Patch, Project, RollbackOutcome, StepOp};
    use std::path::PathBuf;

    let before = "fn page() -> impl View {\n    view! {\n        Node {\n            Text(\"Keep\")\n            Text(\"Drop\")\n        }\n    }\n}\n";
    let after = "fn page() -> impl View {\n    view! {\n        Node {\n            Text(\"Keep\")\n        }\n    }\n}\n";
    let path = PathBuf::from("src/lib.rs");
    let mut project = Project::new();
    project.insert(path.clone(), before);

    let drop_off = before.find("Text(\"Drop\")").unwrap();
    let orig_id = project
        .document(&path)
        .unwrap()
        .element_at(drop_off)
        .expect("original ElementId for Text(\"Drop\")");

    let patch = Patch::between(before, after);
    let (step_id, _) = project
        .apply_step(vec![StepOp::Edited {
            path: path.clone(),
            patch,
        }])
        .expect("apply delete step");
    let step_id = step_id.expect("delete step produces StepId");

    let outcome = project.rollback_step(step_id);
    assert!(
        matches!(outcome, RollbackOutcome::Reverted(_)),
        "expected Reverted, got {outcome:?}"
    );
    let restored_id = project
        .document(&path)
        .unwrap()
        .element_at(drop_off)
        .expect("restored ElementId for Text(\"Drop\")");
    assert_eq!(
        restored_id, orig_id,
        "top-of-stack rollback_step must restore deleted element's original ElementId"
    );
}
