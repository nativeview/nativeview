//! `CountingAlloc` zero-allocation steady-state proofs for `nativeview_primitives::data_table`
//! (100k-row hierarchy projection, stable multi-column sorting with reusable scratch, column
//! width auto-hide hysteresis, incremental facet toggles, borrowed-key selection lookups, hover
//! guidelines, and top scrollbar geometry).

use std::hint::black_box;

use nativeview_primitives::data_table::*;
use nativeview_test_support::measure_allocs;

nativeview_test_support::install_counting_allocator!();

#[test]
fn data_table_steady_state_projection_sort_facets_selection_and_chrome_are_zero_alloc() {
    let (_, probe) = measure_allocs(|| {
        let b = black_box(Box::new(7u64));
        *b
    });
    assert!(probe.allocs >= 1, "positive control must record >= 1 alloc");

    // 100,000 rows in 100 collapsible groups.
    let mut tree: HierarchyTree<u32> = HierarchyTree::with_capacity(100_100);
    for g in 0..100u32 {
        let gid = tree.push_root(
            g,
            RowKind::Group {
                group_index: g as usize,
                item_count: 1_000,
            },
        );
        for item in 0..1_000u32 {
            let di = (g as usize) * 1_000 + (item as usize);
            tree.push_child(gid, 1_000_000 + di as u32, RowKind::Data { data_index: di });
        }
    }
    let mut proj = HierarchyProjection::new();
    proj.project(&tree);

    let cols: Vec<ColumnSpec> = (0..20)
        .map(|i| {
            ColumnSpec::new(format!("c{i}"), format!("Col {i}"))
                .width(120)
                .priority((i % 5) as u8)
        })
        .collect();
    let mut col_mgr = ColumnManager::new(cols);
    let _ = col_mgr.update_container_width(Some(800));

    let facets = vec![
        FacetDef::new("status", "Status", ["Open", "Pending", "Done"]),
        FacetDef::new("region", "Region", ["NA", "EU", "APAC"]),
    ];
    let mut facet_eng = FacetFilterEngine::new(2_000, facets, |r, f| Some((r + f) % 3));
    let _ = facet_eng.toggle_value(0, 0);

    let mut sort = MultiSortState::new();
    sort.toggle("c0", false);
    sort.toggle("c1", true);
    let mut indices: Vec<usize> = (0..128).collect();
    // Warm up filtered+sorted hierarchy projection scratch once before measuring.
    let _ = proj.project_filtered_sorted(
        &tree,
        Some(|di: usize| di % 2 == 0),
        Some(|a: usize, b: usize| sort.compare_rows(a, b, |_, x, y| x.cmp(&y))),
    );

    let keys: Vec<String> = (0..200).map(|i| format!("row-{i}")).collect();
    let mut sel: RowSelectionState<String> = RowSelectionState::with_capacity(64);
    sel.toggle_row("row-10".into());
    sel.toggle_row("row-20".into());

    let mut hover = RowHoverState::new();
    let mut sw = ResponsiveSwitchState::new(640.0);

    let ((), stats) = measure_allocs(|| {
        for i in 0..100usize {
            let row_len = black_box(proj.project(&tree).len());
            assert_eq!(row_len, 100);
            let win_len = black_box(proj.visible_window(10, 40).len());
            assert_eq!(win_len, 30);
            let filt_len = black_box(
                proj.project_filtered_sorted(
                    &tree,
                    Some(|di: usize| di % 2 == 0),
                    Some(|a: usize, b: usize| sort.compare_rows(a, b, |_, x, y| x.cmp(&y))),
                )
                .len(),
            );
            assert_eq!(filt_len, 100);

            let _ = black_box(col_mgr.update_container_width(Some(600 + ((i % 5) * 150) as u32)));
            let _ = black_box(col_mgr.visible_spec_indices());
            let _ = black_box(col_mgr.resize_column(1, 100 + (i % 40) as u32));

            let _ = black_box(facet_eng.toggle_value(0, 1));
            let _ = black_box(facet_eng.facet_counts(1));
            let _ = black_box(facet_eng.matching_rows().len());

            let _ = black_box(sort.toggle("c0", false));
            let _ = black_box(sort.toggle("c1", true));
            sort.sort_indices_by(&mut indices, |col, a, b| match col {
                "c0" => ((a + i) % 7).cmp(&((b + i) % 7)),
                _ => ((b + i) % 13).cmp(&((a + i) % 13)),
            });
            let _ = black_box(sort.direction_for("c0"));
            let _ = black_box(sort.priority_for("c1"));
            let _ = black_box(sort.aria_sort_for("c0"));

            let _ = black_box(sel.select_all_state(&keys));
            let _ = black_box(sel.select_all_state_iter(keys.iter().map(String::as_str)));
            let _ = black_box(sel.is_selected_key("row-10"));

            let _ = black_box(hover.set_hovered(Some(i % 50)));
            let _ = black_box(hover.bottom_guideline_opacity(i % 50));
            let _ = black_box(sw.update(500.0 + (i % 300) as f32));
            let _ = black_box(TopScrollbarMetrics::compute(
                (i * 17) as f64,
                2400.0,
                800.0,
                800.0,
                36.0,
                i % 2 == 1,
            ));
        }
    });

    assert_eq!(
        stats.allocs, 0,
        "steady-state DataTable headless operations allocated {} times",
        stats.allocs
    );
}
