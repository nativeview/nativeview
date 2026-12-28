//! Production `DataTable` UI integration tests covering real viewport resize events, rendered
//! cell/card HTML updates across sort/filter/same-size-filter/reorder (`KeyedRemount`),
//! `Shift+Space` + Web Shift-click latching, ABI `click_count` double-click reset & edit entry,
//! real `NativeTextInput` `TextInputEvent` change/submit + borrow-safe validators, roving
//! `tabindex` + `autofocus` keyboard navigation, active-drag invalidation (`RowDragCancelled`),
//! filtered+sorted hierarchy treegrid ARIA & keyboard nav, top scrollbar sync & hiding in
//! cards/empty modes, hover guideline fade, OWASP CSV export, and real `DataTableHandle`
//! `CountingAlloc` zero-allocation projection proofs.

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{
    EventBatchBuf, EventFlags, FrameId, InteractionEvent, PointerEventInput, ScrollEventInput,
    SurfaceId, TimestampUs,
};
use nativeview_accessibility::{SetSemantics, TableSemantics, TableSortDirection};
use nativeview_backend_web::WebBackend;
use nativeview_store::NodeId;
use nativeview_tables::tables::Interaction;
use nativeview_tables::TestIdExt;
use nativeview_test_support::measure_allocs;
use nativeview_text_input::TextInputEventBufExt;
use nativeview_ui::prelude::*;
use nativeview_view::{AnyView, ChildrenFn, Node, ReactiveSurface, Text};

fn send_key(surface: &mut ReactiveSurface, target: NodeId, ts: u64, key: &str, flags: EventFlags) {
    let mut batch = EventBatchBuf::new();
    batch.push_key(
        InteractionEvent::KeyDown,
        nativeview_abi::KeyEventInput {
            surface: SurfaceId::ROOT,
            node: target,
            timestamp: TimestampUs(ts),
            key,
            code: key,
            flags,
            key_code: 0,
        },
    );
    surface.dispatch_events(batch.as_validated());
}

fn send_resize(surface: &mut ReactiveSurface, target: NodeId, ts: u64, w: f32, h: f32) {
    let mut batch = EventBatchBuf::new();
    batch.push_resize(SurfaceId::ROOT, target, TimestampUs(ts), w, h);
    surface.dispatch_events(batch.as_validated());
}

fn send_press_detail(surface: &mut ReactiveSurface, target: NodeId, ts: u64, pointer_flags: EventFlags, detail: u32) {
    let mut batch = EventBatchBuf::new();
    batch.push_pointer(PointerEventInput {
        pointer_id: 1, buttons: 1, pointer_type: 0, flags: pointer_flags,
        ..PointerEventInput::at(SurfaceId::ROOT, target, TimestampUs(ts), InteractionEvent::PointerDown, 10.0, 10.0)
    });
    batch.push_pointer(PointerEventInput {
        pointer_id: 1, buttons: 0, pointer_type: 0, flags: pointer_flags,
        ..PointerEventInput::at(SurfaceId::ROOT, target, TimestampUs(ts + 1_000), InteractionEvent::PointerUp, 10.0, 10.0)
    });
    batch.push_press_with_detail(SurfaceId::ROOT, target, TimestampUs(ts + 2_000), 10.0, 10.0, detail);
    surface.dispatch_events(batch.as_validated());
}

#[test]
fn data_table_sort_reorder_edit_roving_focus_drag_invalidation_and_reusable_show_roundtrips() {
    let actions: Rc<RefCell<Vec<DataTableAction>>> = Rc::new(RefCell::new(Vec::new()));
    let actions_c = Rc::clone(&actions);
    let handle_slot: Rc<RefCell<Option<DataTableHandle>>> = Rc::new(RefCell::new(None));
    let handle_cap = Rc::clone(&handle_slot);

    let names = Rc::new(["Zeta", "Alpha", "Delta", "Beta", "Gamma", "Epsilon"]);
    let names_cmp = Rc::clone(&names);
    let names_cell = Rc::clone(&names);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let cols = vec![
            ColumnSpec::new("id", "ID")
                .width(90)
                .pinned(true)
                .hideable(false)
                .reorderable(false)
                .resizable(false)
                .priority(0),
            ColumnSpec::new("name", "Name").width(180).priority(0),
            ColumnSpec::new("status", "Status").width(120).priority(1),
            ColumnSpec::new("region", "Region").width(140).priority(2),
            ColumnSpec::new("notes", "Notes").width(220).priority(3),
        ];
        let state = DataTableState::new(cols)
            .with_selectable(true)
            .with_editable(true)
            .with_draggable_rows(true)
            .with_card_breakpoint(400.0);
        let table = use_data_table(state);

        let nc = Rc::clone(&names_cmp);
        table.set_sort_comparator(move |col, a, b| {
            // Borrow-safety + live-state proof: comparator observes intact sort_keys & facets!
            let _ = table.displayed_len();
            assert!(!table.sort_keys().is_empty());
            assert!(table.has_facets());
            match col {
                "name" => nc[a].cmp(nc[b]),
                "status" => (a % 2).cmp(&(b % 2)),
                _ => a.cmp(&b),
            }
        });

        let facets = vec![
            FacetDef::new("status", "Status", ["Open", "Closed"]),
            FacetDef::new("region", "Region", ["NA", "EU"]),
        ];
        table.set_facets(FacetFilterEngine::new(6, facets, |r, f| match f {
            0 => Some(r % 2),
            _ => Some((r / 2) % 2),
        }));
        *handle_cap.borrow_mut() = Some(table);
        let acts = Rc::clone(&actions_c);
        let cell_names = Rc::clone(&names_cell);

        ThemeProvider::builder()
            .children(
                DataTable::builder()
                    .table(table)
                    .row_count(6usize)
                    .test_id("orders")
                    .show_top_scrollbar(true)
                    .show_column_controls(true)
                    .show_facet_bar(true)
                    .bulk_actions(ChildrenFn::new(|| AnyView::new(Text("Export selected"))))
                    .edit_value(|(rk, cid): (String, String)| format!("{rk}:{cid}"))
                    .validate_edit(move |(_, _, val): (String, String, String)| {
                        // Borrow-safety proof: validator reads `table` during sync commit!
                        let _ = table.displayed_len();
                        if val.trim().is_empty() {
                            Err("Cannot be empty".to_owned())
                        } else {
                            Ok(())
                        }
                    })
                    .render_footer(|()| AnyView::new(Text("Footer summary")))
                    .render_cell(move |ctx: DataTableCellContext| {
                        let label = match (ctx.data_row, ctx.col_id.as_str()) {
                            (Some(r), "name") => format!("NAME:{}", cell_names[r]),
                            (Some(r), cid) => format!("R{r}:{cid}"),
                            (None, cid) => format!("G:{cid}"),
                        };
                        AnyView::new(Node::new().child(Text(label)))
                    })
                    .on_action(move |a| acts.borrow_mut().push(a))
                    .build(),
            )
            .build()
    });
    let _ = surface.reconcile(FrameId(1));

    // Dispatch real resize event on `orders-body` so VirtualGrid2D mounts non-frozen headers & cells!
    let body = surface.store().find_by_test_id("orders-body").expect("orders-body");
    send_resize(&mut surface, body, 1_000, 840.0, 320.0);
    let _ = surface.reconcile(FrameId(2));

    let table = handle_slot.borrow().expect("DataTableHandle");
    assert_eq!(surface.runtime().run(|| table.layout_mode()), TableLayoutMode::Table);
    // Non-resizable `id` column MUST omit focusable resize separator (`orders-resize-id`)!
    assert!(surface.store().find_by_test_id("orders-resize-id").is_none());
    let html_before = WebBackend::new().render_html(surface.store());
    assert!(html_before.contains("NAME:Zeta"));

    // 1. Multi-column sort via click + Shift+Space physically reorders rendered cell text!
    let hdr_name = surface.store().find_by_test_id("orders-hdr-name").expect("hdr name");
    let hdr_status = surface.store().find_by_test_id("orders-hdr-status").expect("hdr status");
    send_press_detail(&mut surface, hdr_name, 10_000, EventFlags::EMPTY, 1);
    send_key(&mut surface, hdr_status, 20_000, " ", EventFlags::MOD_SHIFT);
    let _ = surface.reconcile(FrameId(3));

    assert_eq!(
        surface.runtime().run(|| table.sort_keys()),
        vec![
            SortKey::new("name", SortDirection::Ascending),
            SortKey::new("status", SortDirection::Ascending),
        ]
    );
    assert_eq!(
        surface.runtime().run(|| table.displayed_row(0).and_then(|r| r.data_row)),
        Some(1)
    );
    // Verify rendered cell order updated via KeyedRemount (NAME:Alpha appears before NAME:Beta,
    // which appears before NAME:Delta, and cell0_name itself contains NAME:Alpha!).
    let cell0_name = surface.store().find_by_test_id("orders-cell-0-name").expect("cell0 name");
    let html_sorted = WebBackend::new().render_html(surface.store());
    let pos_alpha = html_sorted.find("NAME:Alpha").expect("rendered NAME:Alpha");
    let pos_beta = html_sorted.find("NAME:Beta").expect("rendered NAME:Beta");
    let pos_delta = html_sorted.find("NAME:Delta").expect("rendered NAME:Delta");
    assert!(pos_alpha < pos_beta && pos_beta < pos_delta, "rendered cells must follow sorted order");
    assert_eq!(
        surface.store().try_row::<TableSemantics>(hdr_name).and_then(|t| t.sort()),
        Some(TableSortDirection::Ascending)
    );

    // 2. Keyboard Alt+ArrowRight reorders `name` past `status`; reactive test_id tracks `status`!
    send_key(&mut surface, hdr_name, 30_000, "ArrowRight", EventFlags::MOD_ALT);
    let _ = surface.reconcile(FrameId(4));
    assert_eq!(
        surface.runtime().run(|| table.visible_spec_indices()),
        vec![0, 2, 1, 3, 4]
    );
    let resize_status = surface
        .store()
        .find_by_test_id("orders-resize-status")
        .expect("reactive orders-resize-status after reorder");
    send_key(&mut surface, resize_status, 40_000, "ArrowRight", EventFlags::EMPTY);
    let _ = surface.reconcile(FrameId(5));
    assert_eq!(surface.runtime().run(|| table.col_width(2)), 132);
    send_press_detail(&mut surface, resize_status, 50_000, EventFlags::EMPTY, 2);
    let _ = surface.reconcile(FrameId(6));
    assert_eq!(surface.runtime().run(|| table.col_width(2)), 120);

    // 3. Same-size filter switch updates mounted cell content reactively (Open=3 rows vs Closed=3 rows)!
    surface.runtime().run(|| {
        let _ = table.toggle_facet(0, 0); // Open: rows [0, 2, 4] -> sorted [Delta(2), Gamma(4), Zeta(0)]
    });
    let _ = surface.reconcile(FrameId(7));
    assert_eq!(surface.runtime().run(|| table.displayed_len()), 3);
    let html_open = WebBackend::new().render_html(surface.store());
    assert!(html_open.contains("NAME:Delta") && !html_open.contains("NAME:Alpha"));

    surface.runtime().run(|| {
        let _ = table.toggle_facet(0, 0);
        let _ = table.toggle_facet(0, 1); // Closed: rows [1, 3, 5] -> same count (3), different records!
    });
    let _ = surface.reconcile(FrameId(8));
    assert_eq!(surface.runtime().run(|| table.displayed_len()), 3);
    let html_closed = WebBackend::new().render_html(surface.store());
    assert!(
        html_closed.contains("NAME:Alpha") && !html_closed.contains("NAME:Delta"),
        "same-size filter swap MUST remount cell content via KeyedRemount"
    );
    surface.runtime().run(|| {
        let _ = table.clear_all_facets();
    });
    let _ = surface.reconcile(FrameId(9));

    // 4. Roving tabindex + real autofocus transfer across repeated ArrowDown / ArrowRight moves!
    let slot00 = surface.store().find_by_test_id("orders-cell-0-id").expect("slot 0,0");
    let slot10 = surface.store().find_by_test_id("orders-cell-1-id").expect("slot 1,0");
    assert_eq!(surface.store().try_row::<Interaction>(slot00).and_then(|i| i.tab_index()), Some(0));
    assert_eq!(surface.store().try_row::<Interaction>(slot10).and_then(|i| i.tab_index()), Some(-1));
    send_key(&mut surface, slot00, 55_000, "ArrowDown", EventFlags::EMPTY);
    let _ = surface.reconcile(FrameId(10));
    assert_eq!(surface.runtime().run(|| table.focused_cell()), Some((1, 0)));
    assert_eq!(surface.store().try_row::<Interaction>(slot10).and_then(|i| i.tab_index()), Some(0));
    assert!(surface.store().try_row::<Interaction>(slot10).is_some_and(|i| i.autofocus()));
    send_key(&mut surface, slot10, 56_000, "ArrowRight", EventFlags::EMPTY);
    let _ = surface.reconcile(FrameId(11));
    assert_eq!(surface.runtime().run(|| table.focused_cell()), Some((1, 1)));

    // 5. Shift+Space selection & reusable Select -> Clear -> Select cycle mounts bulk bar BOTH times!
    let sel0 = surface.store().find_by_test_id("orders-sel-0").expect("sel 0");
    let sel2 = surface.store().find_by_test_id("orders-sel-2").expect("sel 2");
    send_press_detail(&mut surface, sel0, 60_000, EventFlags::EMPTY, 1);
    send_key(&mut surface, sel2, 62_000, " ", EventFlags::MOD_SHIFT);
    let _ = surface.reconcile(FrameId(12));
    assert_eq!(surface.runtime().run(|| table.selected_count()), 3);
    assert!(surface.store().find_by_test_id("orders-bulk-bar").is_some());
    surface.runtime().run(|| {
        let _ = table.clear_selection();
    });
    let _ = surface.reconcile(FrameId(13));
    assert!(surface.store().find_by_test_id("orders-bulk-bar").is_none());
    send_press_detail(&mut surface, sel0, 70_000, EventFlags::EMPTY, 1);
    let _ = surface.reconcile(FrameId(14));
    assert!(surface.store().find_by_test_id("orders-bulk-bar").is_some());

    // 6. Real NativeTextInput TextInputEvent (Change + Submit + borrow-safe validator + Tab wrap)!
    let _ = cell0_name;
    let cell0_name_now = surface
        .store()
        .find_by_test_id("orders-cell-0-name")
        .expect("cell (0, name)");
    send_press_detail(&mut surface, cell0_name_now, 80_000, EventFlags::EMPTY, 2);
    let _ = surface.reconcile(FrameId(15));
    assert_eq!(surface.runtime().run(|| table.edit_phase()), CellEditPhase::Editing);

    let editor = surface
        .store()
        .find_by_test_id("orders-editor-0-name")
        .expect("NativeTextInput editor");
    let mut bad_edit = EventBatchBuf::new();
    bad_edit.push_text_change(SurfaceId::ROOT, editor, TimestampUs(82_000), "   ");
    bad_edit.push_submit(SurfaceId::ROOT, editor, TimestampUs(83_000), "   ");
    surface.dispatch_events(bad_edit.as_validated());
    let _ = surface.reconcile(FrameId(16));
    assert_eq!(surface.runtime().run(|| table.edit_phase()), CellEditPhase::Invalid);

    let mut good_edit = EventBatchBuf::new();
    good_edit.push_text_change(SurfaceId::ROOT, editor, TimestampUs(86_000), "Alicia");
    good_edit.push_submit(SurfaceId::ROOT, editor, TimestampUs(87_000), "Alicia");
    surface.dispatch_events(good_edit.as_validated());
    let _ = surface.reconcile(FrameId(17));
    assert_eq!(surface.runtime().run(|| table.edit_phase()), CellEditPhase::Idle);
    assert!(actions.borrow().iter().any(|a| matches!(
        a,
        DataTableAction::EditCommitted { col_id, value, .. } if col_id == "name" && value == "Alicia"
    )));

    // Tab from the LAST visible column (`notes`, vis_col 4) wraps cleanly to next row's first col (1, 0)!
    let cell0_last = surface
        .store()
        .find_by_test_id("orders-cell-0-notes")
        .expect("last visible column cell");
    send_press_detail(&mut surface, cell0_last, 88_000, EventFlags::EMPTY, 2);
    let _ = surface.reconcile(FrameId(18));
    let last_editor = surface
        .store()
        .find_by_test_id("orders-editor-0-notes")
        .expect("last col editor");
    send_key(&mut surface, last_editor, 88_500, "Tab", EventFlags::EMPTY);
    let _ = surface.reconcile(FrameId(19));
    assert_eq!(surface.runtime().run(|| table.focused_cell()), Some((1, 0)));

    // 7. Active row drag invalidation mid-drag MUST emit RowDragCancelled (never wrong record)!
    let mut drag_start = EventBatchBuf::new();
    drag_start.push_pointer(PointerEventInput {
        pointer_id: 7, buttons: 1, pointer_type: 0, flags: EventFlags::EMPTY,
        ..PointerEventInput::at(SurfaceId::ROOT, cell0_name_now, TimestampUs(90_000), InteractionEvent::PointerDown, 10.0, 10.0)
    });
    drag_start.push_pointer(PointerEventInput {
        pointer_id: 7, buttons: 1, pointer_type: 0, flags: EventFlags::EMPTY,
        ..PointerEventInput::at(SurfaceId::ROOT, cell0_name_now, TimestampUs(91_000), InteractionEvent::PointerMove, 10.0, 30.0)
    });
    surface.dispatch_events(drag_start.as_validated());
    surface.runtime().run(|| { let _ = table.toggle_sort("name", false); });
    let mut drag_end = EventBatchBuf::new();
    drag_end.push_pointer(PointerEventInput {
        pointer_id: 7, buttons: 0, pointer_type: 0, flags: EventFlags::EMPTY,
        ..PointerEventInput::at(SurfaceId::ROOT, cell0_name_now, TimestampUs(92_000), InteractionEvent::PointerUp, 10.0, 40.0)
    });
    surface.dispatch_events(drag_end.as_validated());
    assert!(actions.borrow().iter().any(|a| matches!(a, DataTableAction::RowDragCancelled(_))));

    // 8. Reusable Table -> Cards -> Table round-trip + explicit first & scrolled last card checks!
    // Step 7 replaced the 2-key sort with single-key `name` Ascending: Alpha (1) first, Zeta (0) last!
    assert_eq!(
        surface.runtime().run(|| table.sort_keys()),
        vec![SortKey::new("name", SortDirection::Ascending)]
    );
    assert_eq!(surface.runtime().run(|| table.displayed_row(0).and_then(|r| r.data_row)), Some(1));
    assert_eq!(surface.runtime().run(|| table.displayed_row(5).and_then(|r| r.data_row)), Some(0));

    let root = surface.store().find_by_test_id("orders").expect("orders root");
    send_resize(&mut surface, root, 95_000, 360.0, 260.0);
    let _ = surface.reconcile(FrameId(20));
    assert_eq!(surface.runtime().run(|| table.layout_mode()), TableLayoutMode::Cards);
    let cards_node = surface.store().find_by_test_id("orders-cards").expect("orders-cards");
    send_resize(&mut surface, cards_node, 95_500, 360.0, 260.0);
    let _ = surface.reconcile(FrameId(21));
    let html_cards_top = WebBackend::new().render_html(surface.store());
    assert!(html_cards_top.contains("data-table-card") && html_cards_top.contains("NAME:Alpha"));
    assert!(surface.store().find_by_test_id("orders-top-scrollbar").is_none());
    // Scroll cards to bottom and verify last card (NAME:Zeta) mounts!
    let mut card_scroll = EventBatchBuf::new();
    card_scroll.push_scroll(ScrollEventInput {
        surface: SurfaceId::ROOT,
        node: cards_node,
        timestamp: TimestampUs(95_800),
        x: 0.0,
        y: 600.0,
        content_width: 360.0,
        content_height: 900.0,
    });
    surface.dispatch_events(card_scroll.as_validated());
    let _ = surface.reconcile(FrameId(22));
    let html_cards_bot = WebBackend::new().render_html(surface.store());
    assert!(html_cards_bot.contains("NAME:Zeta"));

    send_resize(&mut surface, root, 96_000, 840.0, 480.0);
    let _ = surface.reconcile(FrameId(23));
    assert_eq!(surface.runtime().run(|| table.layout_mode()), TableLayoutMode::Table);
    assert!(surface.store().find_by_test_id("orders-body").is_some());

    // 9. Export displayed/selected CSV in spreadsheet-safe format.
    let csv = surface.runtime().run(|| {
        table.export_displayed_csv(
            true,
            |dr, c| if c == 1 { "=CMD|'/C calc'!A0".to_owned() } else { format!("d{dr}_{c}") },
            &CsvExportOptions::excel_for_locale("de-DE"),
        )
    });
    assert!(csv.starts_with('\u{FEFF}'));
    assert!(csv.contains("'=CMD|'/C calc'!A0"));
}

#[test]
fn data_table_hierarchy_filtered_sorted_top_scrollbar_hover_empty_and_zero_alloc_projection() {
    let handle_slot: Rc<RefCell<Option<DataTableHandle>>> = Rc::new(RefCell::new(None));
    let handle_cap = Rc::clone(&handle_slot);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let cols = vec![
            ColumnSpec::new("item", "Item").width(240).priority(0),
            ColumnSpec::new("owner", "Owner").width(240).priority(1),
            ColumnSpec::new("budget", "Budget").width(240).priority(2),
        ];
        let table = use_data_table(
            DataTableState::new(cols)
                .with_selectable(true)
                .with_card_breakpoint(0.0),
        );
        table.set_sort_comparator(|col, a, b| match col {
            "item" => b.cmp(&a),
            _ => a.cmp(&b),
        });

        let mut tree: HierarchyTree<String> = HierarchyTree::new();
        let g_drop = tree.push_root(
            "g-drop".into(),
            RowKind::Group {
                group_index: 0,
                item_count: 1,
            },
        );
        tree.push_child(g_drop, "d-drop".into(), RowKind::Data { data_index: 0 });
        let grp = tree.push_root(
            "g-platform".into(),
            RowKind::Group {
                group_index: 1,
                item_count: 2,
            },
        );
        let r1 = tree.push_child(grp, "t-1".into(), RowKind::Data { data_index: 1 });
        let _sub = tree.push_child(r1, "t-1-a".into(), RowKind::Data { data_index: 2 });
        table.set_hierarchy(tree, &["g-drop", "g-platform", "t-1"]);

        let facets = vec![FacetDef::new("tag", "Tag", ["Hidden", "Match"])];
        table.set_facets(FacetFilterEngine::new(3, facets, |r, _| {
            Some(usize::from(r == 2))
        }));
        *handle_cap.borrow_mut() = Some(table);

        ThemeProvider::builder()
            .theme(Theme::DARK)
            .children(
                DataTable::builder()
                    .table(table)
                    .test_id("treegrid")
                    .auto_hide_columns(false)
                    .show_top_scrollbar(true)
                    .render_empty(|()| AnyView::new(Text("Nothing to display")))
                    .render_cell(|ctx: DataTableCellContext| AnyView::new(Text(ctx.row_key)))
                    .build(),
            )
            .build()
    });
    let _ = surface.reconcile(FrameId(1));

    let body = surface.store().find_by_test_id("treegrid-body").expect("treegrid-body");
    send_resize(&mut surface, body, 1_000, 400.0, 260.0);
    let _ = surface.reconcile(FrameId(2));

    let table = handle_slot.borrow().expect("treegrid handle");
    // Activate facet `Match` (only data_index 2 = `t-1-a` matches):
    // `g-drop` is hidden, while ancestor path `g-platform` -> `t-1` -> `t-1-a` is preserved!
    surface.runtime().run(|| {
        let _ = table.toggle_facet(0, 1);
    });
    let _ = surface.reconcile(FrameId(3));
    assert_eq!(surface.runtime().run(|| table.displayed_len()), 3);
    assert_eq!(
        surface.runtime().run(|| table.displayed_row(0).map(|r| r.row_key)),
        Some("g-platform".into())
    );
    assert_eq!(
        surface.runtime().run(|| table.displayed_row(2).map(|r| r.row_key)),
        Some("t-1-a".into())
    );

    // Group row 0 omits checkbox; data row 1 mounts checkbox!
    assert!(surface.store().find_by_test_id("treegrid-sel-0").is_none());
    assert!(surface.store().find_by_test_id("treegrid-sel-1").is_some());

    let child_cell = surface
        .store()
        .find_by_test_id("treegrid-cell-2-item")
        .expect("descendant row cell");
    let set_sem = surface
        .store()
        .try_row::<SetSemantics>(child_cell)
        .expect("SetSemantics attached");
    assert_eq!((set_sem.pos_in_set(), set_sem.set_size()), (1, 1));
    // Filtered ArrowLeft on `t-1-a` (vis_row 2) focuses filtered parent `t-1` (vis_row 1)!
    send_key(&mut surface, child_cell, 20_000, "ArrowLeft", EventFlags::EMPTY);
    let _ = surface.reconcile(FrameId(4));
    assert_eq!(surface.runtime().run(|| table.focused_cell()), Some((1, 0)));

    // Top scrollbar accounts for 40px selection col (720 + 40 = 760px) and syncs 1:1 with scroll!
    assert!(surface.store().find_by_test_id("treegrid-top-scrollbar").is_some());
    let mut scroll_ev = EventBatchBuf::new();
    scroll_ev.push_scroll(ScrollEventInput {
        surface: SurfaceId::ROOT,
        node: body,
        timestamp: TimestampUs(50_000),
        x: 180.0,
        y: 0.0,
        content_width: 760.0,
        content_height: 120.0,
    });
    surface.dispatch_events(scroll_ev.as_validated());
    let _ = surface.reconcile(FrameId(5));
    assert!((surface.runtime().run(|| table.scroll_x()) - 180.0).abs() < 1e-3);

    // Hover guidelines fade under hovered row 2 AND row 1 above it.
    let mut hover_ev = EventBatchBuf::new();
    hover_ev.push_pointer(PointerEventInput::at(
        SurfaceId::ROOT,
        child_cell,
        TimestampUs(60_000),
        InteractionEvent::PointerEnter,
        10.0,
        10.0,
    ));
    surface.dispatch_events(hover_ev.as_validated());
    let _ = surface.reconcile(FrameId(6));
    assert_eq!(surface.runtime().run(|| table.bottom_guideline_opacity(1)), 0.0);
    assert_eq!(surface.runtime().run(|| table.bottom_guideline_opacity(2)), 0.0);

    // Real DataTableHandle steady-state warmed sort + facet + search mask + selection reads = 0 allocs!
    nativeview_reactive::ReactiveRuntime::new().run(|| {
        let h_cols = vec![
            ColumnSpec::new("item", "Item").width(200),
            ColumnSpec::new("tag", "Tag").width(120),
        ];
        let bench_handle = use_data_table(DataTableState::new(h_cols).with_selectable(true));
        bench_handle.set_sort_comparator(|col, a, b| match col {
            "item" => b.cmp(&a),
            _ => a.cmp(&b),
        });
        let f_defs = vec![FacetDef::new("tag", "Tag", ["A", "B"])];
        bench_handle.set_facets(FacetFilterEngine::new(64, f_defs, |r, _| Some(r % 2)));
        // Warm buffers + sort key slot + search mask buffer once before measuring:
        let _ = bench_handle.toggle_sort("item", false);
        let _ = bench_handle.toggle_facet(0, 1);
        let _ = bench_handle.set_facet_search_mask(|r| r % 2 == 0);
        let ((), stats) = measure_allocs(|| {
            for iter in 0..20usize {
                let parity = iter % 2;
                let _ = bench_handle.toggle_sort("item", false);
                let _ = bench_handle.toggle_facet(0, 1);
                let _ = bench_handle.set_facet_search_mask(|r| r % 2 == parity);
                let _ = bench_handle.select_all_state();
                let _ = bench_handle.is_displayed_row_selected(0);
                let _ = bench_handle.displayed_len();
            }
        });
        assert_eq!(
            stats.allocs, 0,
            "steady-state DataTableHandle sort/facet/search/selection projection allocated {} times",
            stats.allocs
        );

        // Reentrant search predicate replacing facets on first invocation must NOT panic on
        // `scratch` borrow conflict, and stale mask must be rejected via `dataset_gen`!
        let mut fired = false;
        let applied = bench_handle.set_facet_search_mask(|r| {
            if !fired {
                fired = true;
                let replacement = vec![FacetDef::new("tag", "Tag", ["X", "Y"])];
                bench_handle.set_facets(FacetFilterEngine::new(4, replacement, |idx, _| {
                    Some(idx % 2)
                }));
            }
            r == 0
        });
        assert!(!applied, "stale mask after reentrant set_facets must be rejected");
        assert_eq!(bench_handle.displayed_len(), 4);

        // Shared `next_editable_cell` skips non-editable group header rows forward AND backward!
        let mut gtree: HierarchyTree<String> = HierarchyTree::new();
        let g0 = gtree.push_root("g0".into(), RowKind::Group { group_index: 0, item_count: 1 });
        gtree.push_child(g0, "d0".into(), RowKind::Data { data_index: 0 });
        let g1 = gtree.push_root("g1".into(), RowKind::Group { group_index: 1, item_count: 1 });
        gtree.push_child(g1, "d1".into(), RowKind::Data { data_index: 1 });
        bench_handle.set_hierarchy(gtree, &["g0", "g1"]);
        // Layout: vis 0=g0, vis 1=d0, vis 2=g1, vis 3=d1 (2 visible columns: 0, 1).
        assert_eq!(bench_handle.next_editable_cell(1, 1, 1), Some((3, 0)));
        assert_eq!(bench_handle.next_editable_cell(3, 0, -1), Some((1, 1)));

        // P1-1 regression: comparator calling `clear_sort()` MUST NOT be overwritten by stale outer sort!
        let reent = use_data_table(DataTableState::new(vec![ColumnSpec::new("k", "K").width(120)]));
        reent.set_row_count(4);
        let cleared = std::cell::Cell::new(false);
        reent.set_sort_comparator(move |_, a, b| {
            if !cleared.replace(true) {
                let _ = reent.clear_sort();
            }
            b.cmp(&a)
        });
        let _ = reent.toggle_sort("k", false);
        assert!(reent.sort_keys().is_empty());
        let order: Vec<Option<usize>> = (0..4).map(|r| reent.displayed_row(r).and_then(|d| d.data_row)).collect();
        assert_eq!(order, vec![Some(0), Some(1), Some(2), Some(3)]);

        // P1-2 regression: post-commit Shift+Tab after EditCommitted shrinks 6 rows -> 2 MUST NOT panic!
        let shrink = use_data_table(DataTableState::new(vec![
            ColumnSpec::new("a", "A").width(100),
            ColumnSpec::new("b", "B").width(100),
        ]));
        shrink.set_row_count(6);
        // Simulate EditCommitted shrinking displayed rows from 6 down to 2 while committing row 5:
        shrink.set_row_count(2);
        assert_eq!(shrink.next_editable_cell_after_commit("row-5", 5, "a", 0, -1), Some((1, 1)));
        assert_eq!(shrink.next_editable_cell(5, 0, -1), Some((1, 1)));
        assert_eq!(shrink.next_editable_cell(0, usize::MAX, 1), Some((1, 0)));
        shrink.set_row_count(0);
        assert_eq!(shrink.next_editable_cell_after_commit("row-5", 5, "a", 0, -1), None);

        // Pass 7 P1 regression: row-key mapper installing a 1-row hierarchy during a 4-row flat
        // rebuild MUST abort the stale outer flat rebuild and preserve the hierarchy intact!
        let rkm = use_data_table(DataTableState::new(vec![ColumnSpec::new("k", "K").width(120)]));
        let installed = std::cell::Cell::new(false);
        rkm.set_row_key_fn(move |dr| {
            if !installed.replace(true) {
                let mut h: HierarchyTree<String> = HierarchyTree::new();
                h.push_root("h-only".into(), RowKind::Data { data_index: 0 });
                rkm.set_hierarchy(h, &[]);
            }
            format!("flat-{dr}")
        });
        rkm.set_row_count(4);
        assert_eq!(rkm.displayed_len(), 1);
        let surviving = rkm.displayed_row(0).expect("surviving hierarchy row");
        assert_eq!(surviving.row_key, "h-only");
        assert!(surviving.projected.is_some());
    });

    // Empty hierarchy shows sticky empty slot and hides top scrollbar!
    surface.runtime().run(|| {
        table.set_hierarchy(HierarchyTree::new(), &[]);
    });
    let _ = surface.reconcile(FrameId(7));
    assert!(surface.store().find_by_test_id("treegrid-empty").is_some());
    assert!(surface.store().find_by_test_id("treegrid-top-scrollbar").is_none());
}
