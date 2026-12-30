//! Exhaustive headless tests and OWASP CSV formula-injection security fuzz cases for
//! `nativeview_primitives::data_table`. (Steady-state `CountingAlloc` zero-allocation proofs
//! live in `data_table_alloc.rs`.)

use std::cmp::Ordering;

use nativeview_primitives::data_table::*;

#[test]
fn multi_column_sort_cycle_priority_aria_and_stable_tie_breaking() {
    let mut sort = MultiSortState::new();
    assert!(sort.is_empty());
    assert_eq!(sort.aria_sort_for("name"), "none");
    assert_eq!(sort.priority_for("name"), None);
    assert!(!sort.show_priority_badges());

    assert_eq!(sort.toggle("dept", false), Some(SortDirection::Ascending));
    assert_eq!(sort.aria_sort_for("dept"), "ascending");
    assert_eq!(sort.priority_for("dept"), Some(1));
    assert!(!sort.show_priority_badges());

    assert_eq!(sort.toggle("dept", false), Some(SortDirection::Descending));
    assert_eq!(sort.aria_sort_for("dept"), "descending");
    assert_eq!(sort.toggle("dept", false), None);
    assert!(sort.is_empty());

    assert_eq!(
        sort.handle_header_key("dept", "Enter", false),
        Some(Some(SortDirection::Ascending))
    );
    assert_eq!(
        sort.handle_header_key("score", " ", true),
        Some(Some(SortDirection::Ascending))
    );
    assert_eq!(
        sort.handle_header_key("score", "Space", true),
        Some(Some(SortDirection::Descending))
    );
    assert_eq!(sort.toggle("name", true), Some(SortDirection::Ascending));

    assert!(sort.show_priority_badges());
    assert_eq!(sort.priority_for("dept"), Some(1));
    assert_eq!(sort.priority_for("score"), Some(2));
    assert_eq!(sort.priority_for("name"), Some(3));

    assert_eq!(sort.toggle("extra", true), Some(SortDirection::Ascending));
    assert_eq!(sort.keys().len(), 3);
    assert_eq!(sort.priority_for("name"), None);
    assert_eq!(sort.priority_for("extra"), Some(3));

    assert_eq!(sort.toggle("name", true), Some(SortDirection::Ascending));
    let rows: [(&str, i32, &str); 6] = [
        ("Eng", 90, "Zoe"),
        ("Eng", 90, "Ada"),
        ("Design", 95, "Lin"),
        ("Eng", 90, "Ada"),
        ("Design", 80, "Max"),
        ("Eng", 95, "Ben"),
    ];
    let mut order: Vec<usize> = (0..rows.len()).collect();
    sort.sort_indices_by(&mut order, |col, a, b| match col {
        "dept" => rows[a].0.cmp(rows[b].0),
        "score" => rows[a].1.cmp(&rows[b].1),
        "name" => rows[a].2.cmp(rows[b].2),
        _ => Ordering::Equal,
    });
    assert_eq!(order, vec![2, 4, 5, 1, 3, 0]);

    assert_eq!(sort.toggle("score", true), None);
    assert_eq!(sort.priority_for("dept"), Some(1));
    assert_eq!(sort.priority_for("name"), Some(2));
}

#[test]
fn column_manager_reorder_visibility_priority_auto_hide_hysteresis_rtl_and_resize_reset() {
    let specs = vec![
        ColumnSpec::new("id", "ID")
            .width(80)
            .width_bounds(60, 200)
            .pinned(true)
            .hideable(false)
            .reorderable(false)
            .priority(0),
        ColumnSpec::new("name", "Name")
            .width(180)
            .width_bounds(100, 400)
            .priority(0),
        ColumnSpec::new("status", "Status").width(120).priority(1),
        ColumnSpec::new("owner", "Owner").width(140).priority(2),
        ColumnSpec::new("updated", "Updated").width(140).priority(3),
    ];
    let mut mgr = ColumnManager::new(specs);
    assert_eq!(mgr.visible_spec_indices(), &[0, 1, 2, 3, 4]);
    assert_eq!(mgr.visible_total_width_px(), 660);

    // Manual visibility updates visible_cache even when container_width_px is set.
    assert!(!mgr.set_visible("id", false));
    assert!(mgr.update_container_width(Some(520)));
    assert_eq!(mgr.visible_spec_indices(), &[0, 1, 2, 3]);
    assert!(mgr.is_auto_hidden(4));
    assert!(mgr.set_visible("owner", false));
    assert_eq!(mgr.visible_spec_indices(), &[0, 1, 2, 4]); // updated restores to fill freed 140px!
    assert!(mgr.show_all());
    assert_eq!(mgr.visible_spec_indices(), &[0, 1, 2, 3]);

    // Auto-hide hysteresis: widening by +8px (668 < 660 + 16) does NOT flicker updated back in.
    assert!(!mgr.update_container_width(Some(668)));
    assert!(mgr.is_auto_hidden(4));
    // Widening past 660 + 16 = 676 restores updated cleanly!
    assert!(mgr.update_container_width(Some(680)));
    assert_eq!(mgr.visible_spec_indices(), &[0, 1, 2, 3, 4]);
    assert_eq!(mgr.auto_hidden_count(), 0);

    // Narrower than pinned + primary: keeps at least 1 column.
    assert!(mgr.update_container_width(Some(50)));
    assert!(!mgr.visible_spec_indices().is_empty());

    // Disabling container auto-hide restores all columns.
    assert!(mgr.update_container_width(None));
    assert_eq!(mgr.visible_spec_indices(), &[0, 1, 2, 3, 4]);

    // Keyboard Alt+Arrow reorder in LTR vs RTL.
    assert_eq!(mgr.handle_reorder_key(1, "ArrowLeft", true, false), None);
    let moved_ltr = mgr
        .handle_reorder_key(1, "ArrowRight", true, false)
        .expect("move right in LTR");
    assert_eq!((moved_ltr.from_visible_idx, moved_ltr.to_visible_idx), (1, 2));
    assert_eq!(mgr.visible_spec_indices(), &[0, 2, 1, 3, 4]);

    let moved_rtl = mgr
        .handle_reorder_key(2, "ArrowLeft", true, true)
        .expect("move forward in RTL");
    assert_eq!((moved_rtl.from_visible_idx, moved_rtl.to_visible_idx), (2, 3));
    assert_eq!(mgr.visible_spec_indices(), &[0, 2, 3, 1, 4]);

    assert_eq!(mgr.target_visible_slot_for_drag(1, 260.0, false), Some(3));
    assert_eq!(mgr.target_visible_slot_for_drag(1, -260.0, true), Some(3));

    assert!(mgr.resize_by_delta(1, 180, 45.0, false));
    assert_eq!(mgr.width_of(1), 225);
    assert!(mgr.resize_by_delta(1, 225, -25.0, true));
    assert_eq!(mgr.width_of(1), 250);
    assert!(mgr.reset_column_width(1));
    assert_eq!(mgr.width_of(1), 180);
    assert!(!mgr.reset_column_width(1));
}

#[test]
fn hierarchy_groups_nested_trees_aria_semantics_and_100k_rows() {
    let mut tree: HierarchyTree<String> = HierarchyTree::new();
    let g0 = tree.push_root(
        "grp-eng".into(),
        RowKind::Group {
            group_index: 0,
            item_count: 3,
        },
    );
    let r0 = tree.push_child(g0, "row-0".into(), RowKind::Data { data_index: 0 });
    let _r0_sub = tree.push_child(r0, "row-0-sub".into(), RowKind::Data { data_index: 1 });
    let _r1 = tree.push_child(g0, "row-1".into(), RowKind::Data { data_index: 2 });
    let g1 = tree.push_root(
        "grp-ops".into(),
        RowKind::Group {
            group_index: 1,
            item_count: 1,
        },
    );
    let _r2 = tree.push_child(g1, "row-2".into(), RowKind::Data { data_index: 3 });

    let mut proj = HierarchyProjection::new();
    proj.project(&tree);
    assert_eq!(proj.visible_len(), 2);
    assert_eq!(proj.visible_rows()[0].aria_level(), 1);
    assert_eq!(proj.visible_rows()[0].aria_expanded(), Some(false));
    assert_eq!(proj.visible_rows()[0].pos_in_set, 1);
    assert_eq!(proj.visible_rows()[0].set_size, 2);

    assert_eq!(
        proj.handle_key(0, "ArrowRight", false, &tree),
        Some(HierarchyKeyAction::Expanded(0))
    );
    assert_eq!(proj.visible_len(), 4);
    assert_eq!(proj.visible_rows()[1].aria_level(), 2);
    assert_eq!(proj.visible_rows()[2].aria_expanded(), None);
    assert_eq!(
        proj.handle_key(0, "ArrowRight", false, &tree),
        Some(HierarchyKeyAction::FocusRow(1))
    );

    assert!(proj.expand_all(&tree));
    assert_eq!(proj.visible_len(), 6);
    assert_eq!(proj.visible_rows()[2].aria_level(), 3);
    assert_eq!(
        proj.handle_key(2, "ArrowRight", true, &tree),
        Some(HierarchyKeyAction::FocusRow(1))
    );
    assert!(proj.collapse_all(&tree));
    assert_eq!(proj.visible_len(), 2);

    let mut big: HierarchyTree<u32> = HierarchyTree::with_capacity(100_100);
    for g in 0..100u32 {
        let gid = big.push_root(
            g,
            RowKind::Group {
                group_index: g as usize,
                item_count: 1_000,
            },
        );
        for item in 0..1_000u32 {
            let di = (g as usize) * 1_000 + (item as usize);
            big.push_child(gid, 1_000_000 + di as u32, RowKind::Data { data_index: di });
        }
    }
    let mut big_proj = HierarchyProjection::new();
    big_proj.project(&big);
    assert_eq!(big_proj.visible_len(), 100);
    assert!(big_proj.expand(42, &big));
    assert_eq!(big_proj.visible_len(), 1_100);
}

#[test]
fn faceted_filter_engine_matches_bruteforce_oracle_and_updates_incrementally() {
    let facets = vec![
        FacetDef::new("status", "Status", ["Open", "In Progress", "Closed"]),
        FacetDef::new("region", "Region", ["NA", "EU", "APAC", "LATAM"]),
        FacetDef::new("priority", "Priority", ["P0", "P1", "P2"]),
    ];
    let n = 600usize;
    let data: Vec<[usize; 3]> = (0..n)
        .map(|r| [(r * 7 + 1) % 3, (r * 13 + 2) % 4, (r * 5 + 3) % 3])
        .collect();

    let mut engine = FacetFilterEngine::new(n, facets.clone(), |r, f| Some(data[r][f]));
    let assert_oracle = |eng: &FacetFilterEngine, search_even_only: bool| {
        let mut expected_rows = Vec::new();
        for (r, row) in data.iter().enumerate() {
            if search_even_only && r % 2 != 0 {
                continue;
            }
            let ok = (0..3).all(|f| {
                let any_sel = (0..facets[f].options.len()).any(|v| eng.is_selected(f, v));
                !any_sel || eng.is_selected(f, row[f])
            });
            if ok {
                expected_rows.push(r);
            }
        }
        assert_eq!(eng.matching_rows(), expected_rows.as_slice());

        for f in 0..3 {
            for v in 0..facets[f].options.len() {
                let count = (0..n)
                    .filter(|&r| {
                        (!search_even_only || r % 2 == 0)
                            && data[r][f] == v
                            && (0..3).filter(|&g| g != f).all(|g| {
                                let any_sel =
                                    (0..facets[g].options.len()).any(|ov| eng.is_selected(g, ov));
                                !any_sel || eng.is_selected(g, data[r][g])
                            })
                    })
                    .count();
                assert_eq!(eng.facet_count_of(f, v), count);
            }
        }
    };

    assert_oracle(&engine, false);
    for &(f, v) in &[(0, 0), (0, 1), (1, 2), (2, 0), (1, 0), (0, 0), (2, 1)] {
        engine.toggle_value(f, v);
        assert_oracle(&engine, false);
    }
    assert!(engine.set_search_mask(|r| r % 2 == 0));
    assert_oracle(&engine, true);
    engine.toggle_value(0, 2);
    assert_oracle(&engine, true);
    assert!(engine.clear_facet(0));
    assert_oracle(&engine, true);
    assert!(engine.clear_all());
    assert_oracle(&engine, true);
}

#[test]
fn row_selection_non_contiguous_shift_range_and_filter_aware_indeterminate_select_all() {
    let mut sel: RowSelectionState<String> = RowSelectionState::new();
    let all_rows: Vec<String> = (0..6).map(|i| format!("r{i}")).collect();
    assert_eq!(sel.select_all_state(&all_rows), SelectAllState::Unchecked);
    assert_eq!(sel.select_all_state(&[]), SelectAllState::Unchecked);

    assert!(sel.toggle_row("r1".into()));
    assert!(sel.is_selected_key("r1"));
    assert_eq!(sel.select_all_state(&all_rows), SelectAllState::Indeterminate);
    assert_eq!(sel.select_all_state(&all_rows).as_aria_str(), "mixed");

    assert_eq!(sel.select_row_interaction("r3".into(), true, &all_rows), 3);
    assert!(sel.is_selected_key("r1") && sel.is_selected_key("r2") && sel.is_selected_key("r3"));

    assert!(sel.toggle_row("r5".into()));
    assert_eq!(sel.select_row_interaction("r4".into(), true, &all_rows), 5);

    let filtered = vec!["r1".to_owned(), "r2".to_owned(), "r3".to_owned()];
    assert_eq!(sel.select_all_state(&filtered), SelectAllState::Checked);
    assert_eq!(sel.toggle_select_all(&filtered), SelectAllState::Unchecked);
    assert_eq!(sel.selected_count(), 2);
    assert!(sel.is_selected_key("r4") && sel.is_selected_key("r5"));
    assert!(sel.clear());
    assert_eq!(sel.anchor(), None);
    assert_eq!(sel.focus(), None);
}

#[test]
fn hierarchy_filtered_and_sibling_sorted_projection_preserves_ancestors_subtrees_and_aria() {
    let mut tree: HierarchyTree<String> = HierarchyTree::new();
    let g_empty = tree.push_root("g-empty".into(), RowKind::Group { group_index: 0, item_count: 1 });
    tree.push_child(g_empty, "d0".into(), RowKind::Data { data_index: 0 });
    let g_keep = tree.push_root("g-keep".into(), RowKind::Group { group_index: 1, item_count: 3 });
    let parent_b = tree.push_child(g_keep, "parent-b".into(), RowKind::Data { data_index: 1 });
    tree.push_child(parent_b, "child-b1".into(), RowKind::Data { data_index: 2 });
    let parent_a = tree.push_child(g_keep, "parent-a".into(), RowKind::Data { data_index: 3 });
    tree.push_child(parent_a, "child-a1".into(), RowKind::Data { data_index: 4 });

    let mut proj = HierarchyProjection::<String>::new().with_expanded([
        "g-empty".into(),
        "g-keep".into(),
        "parent-b".into(),
        "parent-a".into(),
    ]);
    // Keep only descendant data_index 2 (under parent-b) and data_index 4 (under parent-a),
    // and sort siblings by descending data_index so parent-a (3) comes BEFORE parent-b (1) WITH
    // its child-a1 subtree attached!
    let rows = proj.project_filtered_sorted(
        &tree,
        Some(|di: usize| di == 2 || di == 4),
        Some(|a: usize, b: usize| b.cmp(&a)),
    );
    let keys: Vec<&str> = rows.iter().map(|r| tree.nodes()[r.node_index].key.as_str()).collect();
    assert_eq!(keys, vec!["g-keep", "parent-a", "child-a1", "parent-b", "child-b1"]);
    // Exact recomputed WAI-ARIA coordinates:
    assert_eq!((rows[0].pos_in_set, rows[0].set_size, rows[0].parent_visible_index), (1, 1, None));
    assert_eq!((rows[1].pos_in_set, rows[1].set_size, rows[1].parent_visible_index), (1, 2, Some(0)));
    assert_eq!((rows[2].pos_in_set, rows[2].set_size, rows[2].parent_visible_index), (1, 1, Some(1)));
    assert_eq!((rows[3].pos_in_set, rows[3].set_size, rows[3].parent_visible_index), (2, 2, Some(0)));
    assert_eq!((rows[4].pos_in_set, rows[4].set_size, rows[4].parent_visible_index), (1, 1, Some(3)));
    // Filtered ArrowLeft from child-b1 (vis_idx 4) focuses its filtered parent parent-b (vis_idx 3)!
    assert_eq!(
        proj.handle_key_in_current_view(4, "ArrowLeft", false, &tree, false),
        Some(HierarchyKeyAction::FocusRow(3))
    );
}

#[test]
fn multi_sort_retain_larger_capacity_keeps_both_states_valid_and_transfers_warm_slots() {
    // Case 1: donor has larger backing Vec than empty receiver — both remain valid & empty after swap.
    let mut recv = MultiSortState::new();
    let mut donor = MultiSortState::new();
    let _ = donor.toggle("department_name", false);
    let _ = donor.toggle("created_timestamp", true);
    recv.retain_larger_capacity_from(&mut donor);
    assert!(recv.keys().is_empty() && recv.is_empty());
    assert!(donor.keys().is_empty() && donor.is_empty());

    // Case 2: equal outer capacity (e.g. 4), receiver has 1 initialized slot, donor has 3 —
    // unmatched warmed slots transfer from donor to receiver without panicking or dropping slots.
    let mut r2 = MultiSortState::new();
    let _ = r2.toggle("a", false);
    let mut d2 = MultiSortState::new();
    let _ = d2.toggle("col_zero_warm", false);
    let _ = d2.toggle("col_one_warm", true);
    let _ = d2.toggle("col_two_warm", true);
    r2.retain_larger_capacity_from(&mut d2);
    assert!(r2.keys().is_empty());
    assert!(d2.keys().is_empty());
    // Re-populating 3 keys into r2 reuses all 3 transferred warm slots cleanly.
    assert_eq!(r2.toggle("x", false), Some(SortDirection::Ascending));
    assert_eq!(r2.toggle("y", true), Some(SortDirection::Ascending));
    assert_eq!(r2.toggle("z", true), Some(SortDirection::Ascending));
    assert_eq!(r2.keys().len(), 3);
}

#[test]
fn inline_cell_edit_lifecycle_stable_key_sync_and_async_stale_token_validation() {
    let mut edit = CellEditState::new();
    assert_eq!(edit.phase(), CellEditPhase::Idle);
    assert_eq!(edit.handle_key("Enter", false, false), CellEditKeyAction::StartEdit);
    assert_eq!(edit.handle_key("F2", false, false), CellEditKeyAction::StartEdit);
    assert_eq!(edit.handle_key("Enter", false, true), CellEditKeyAction::None);

    assert!(edit.start("row-2", "status", "initial"));
    assert!(edit.is_editing_cell("row-2", "status"));
    assert!(!edit.is_editing_cell("row-0", "status"));
    assert_eq!(
        edit.handle_key("Tab", true, false),
        CellEditKeyAction::Commit {
            move_col_delta: Some(-1)
        }
    );

    assert!(edit.update_draft("bad"));
    let failed = edit.commit_sync(None, |_, _, v| {
        if v == "bad" {
            Err("Invalid value".into())
        } else {
            Ok(())
        }
    });
    assert_eq!(
        failed,
        CellEditCommitOutcome::Invalid {
            row_key: "row-2".into(),
            col_id: "status".into(),
            error: "Invalid value".into(),
        }
    );
    assert_eq!(edit.phase(), CellEditPhase::Invalid);

    assert!(edit.update_draft("good"));
    let ok = edit.commit_sync(Some(1), |_, _, _| Ok(()));
    assert_eq!(
        ok,
        CellEditCommitOutcome::Committed {
            row_key: "row-2".into(),
            col_id: "status".into(),
            value: "good".into(),
            move_col_delta: Some(1),
        }
    );

    assert!(edit.start("row-0", "name", "v1"));
    assert!(edit.update_draft("v2"));
    let req1 = edit.begin_commit(None).expect("async commit req");
    assert!(edit.update_draft("v3"));
    assert_eq!(
        edit.resolve_async(req1.token, Ok(())),
        CellEditCommitOutcome::StaleIgnored
    );
    let req2 = edit.begin_commit(None).expect("second async commit");
    assert_eq!(
        edit.resolve_async(req2.token, Ok(())),
        CellEditCommitOutcome::Committed {
            row_key: "row-0".into(),
            col_id: "name".into(),
            value: "v3".into(),
            move_col_delta: None,
        }
    );
}

#[test]
fn csv_export_bom_locales_rfc4180_and_exhaustive_owasp_formula_injection_fuzz() {
    assert_eq!(CsvDelimiter::for_locale("en-US"), CsvDelimiter::Comma);
    assert_eq!(CsvDelimiter::for_locale("de-DE"), CsvDelimiter::Semicolon);
    assert_eq!(CsvDelimiter::for_locale("fr"), CsvDelimiter::Semicolon);

    let dangerous_payloads = [
        "=1+1",
        "=CMD|' /C calc'!A0",
        "=HYPERLINK(\"http://evil.test\",\"Click\")",
        "+1+1",
        "+cmd|' /C calc'!A0",
        "-2+3+cmd|' /C calc'!A0",
        "-42.5",
        "@SUM(1+1)*cmd|' /C calc'!A0",
        "\t=1+1",
        "\r=1+1",
        "\r\n=1+1",
        "\n=1+1",
        "   =1+1",
        " \t +cmd|' /C calc'!A0",
        "\u{000B}=1+1",
        "\u{000C}@SUM(A1)",
        "\u{FEFF}=1+1",
        "  -2+3",
        "\"=1+1",
        " \"+cmd|' /C calc'!A0",
        "\"\"=HYPERLINK(\"x\")",
    ];
    for payload in dangerous_payloads {
        assert!(
            needs_formula_neutralization(payload, FormulaGuard::Neutralize),
            "OWASP payload MUST be neutralized: {payload:?}"
        );
        let safe = sanitize_csv_cell(payload, FormulaGuard::Neutralize);
        assert!(safe.starts_with('\''), "payload {payload:?} -> {safe:?}");
    }

    assert!(!needs_formula_neutralization(
        "-42.5",
        FormulaGuard::NeutralizePreserveNumbers
    ));
    assert!(needs_formula_neutralization(
        "-2+3",
        FormulaGuard::NeutralizePreserveNumbers
    ));
    for safe in ["Alice", "123.45", "hello, world", "line1\nline2", ""] {
        assert!(!needs_formula_neutralization(safe, FormulaGuard::Neutralize));
        assert_eq!(sanitize_csv_cell(safe, FormulaGuard::Neutralize), safe);
    }

    let opts = CsvExportOptions::excel_for_locale("de-DE");
    let headers = ["Name", "=BadHeader", "Notes"];
    let rows = [
        ["Müller; GmbH", "=SUM(A1:A2)", "Line 1\n\"Quoted\""],
        ["Normal", "\t+cmd|' /C calc'!A0", "\"=1+1"],
    ];
    let csv = export_csv(&headers, rows.len(), 3, |r, c| rows[r][c].to_owned(), &opts);
    assert!(csv.starts_with('\u{FEFF}'));
    assert!(csv.contains("\r\n"));
    let parsed = parse_delimited_cells(&csv, b';');
    assert_eq!(parsed[0], vec!["Name", "'=BadHeader", "Notes"]);
    assert_eq!(
        parsed[2],
        vec!["Normal", "'\t+cmd|' /C calc'!A0", "'\"=1+1"]
    );
}

#[test]
fn responsive_switch_top_scrollbar_narrow_safety_hover_guidelines_and_row_drag_slop() {
    let mut sw = ResponsiveSwitchState::new(640.0).with_hysteresis(16.0);
    assert_eq!(sw.update(635.0), TableLayoutMode::Table);
    assert_eq!(sw.update(630.0), TableLayoutMode::Cards);
    assert_eq!(sw.update(642.0), TableLayoutMode::Cards);
    assert_eq!(sw.update(650.0), TableLayoutMode::Table);

    // Narrow track_width < 8.0 must NEVER panic in clamp(min, max).
    let tiny = TopScrollbarMetrics::compute(10.0, 2000.0, 100.0, 4.0, 36.0, false);
    assert!(tiny.visible);
    assert!((tiny.thumb_width_px - 4.0).abs() < 1e-3);

    // DataTableState accounts for selectable leading 40px column in top scrollbar width.
    let mut dt = DataTableState::new(vec![ColumnSpec::new("a", "A").width(200)])
        .with_selectable(true);
    let _ = dt.on_container_resize(220.0, 200.0, false);
    let m_sel = dt.top_scrollbar_metrics(220.0, false);
    assert!(m_sel.visible, "200 + 40 = 240px > 220px viewport must show top scrollbar");

    let m_ltr = TopScrollbarMetrics::compute(500.0, 2000.0, 1000.0, 400.0, 36.0, false);
    assert!((m_ltr.thumb_width_px - 200.0).abs() < 1e-3);
    assert!((m_ltr.thumb_offset_px - 100.0).abs() < 1e-3);
    let dragged_rtl = TopScrollbarMetrics::scroll_x_for_drag_delta(
        0.0, -50.0, 2000.0, 1000.0, 400.0, 36.0, true,
    );
    assert!((dragged_rtl - 250.0).abs() < 1e-3);

    let mut hover = RowHoverState::new();
    assert!(hover.set_hovered(Some(3)));
    assert_eq!(hover.bottom_guideline_opacity(2), 0.0);
    assert_eq!(hover.bottom_guideline_opacity(3), 0.0);
    assert_eq!(hover.bottom_guideline_opacity(4), 1.0);
    assert_eq!(RowHoverState::transition_ms(true), 0);

    let mut drag = RowDragTracker::new(6.0);
    drag.arm(4, 100.0, 100.0);
    assert_eq!(drag.update(103.0, 102.0), None);
    assert_eq!(drag.update(108.0, 100.0), Some((4, true)));
    assert_eq!(drag.finish(), Some(4));
}
