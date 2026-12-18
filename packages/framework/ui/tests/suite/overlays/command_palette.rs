//! Comprehensive zero-allocation fuzzy scoring, state machine, keyboard navigation, WAI-ARIA
//! combobox/listbox semantics, and 2,000-item O(viewport) rendering tests for `CommandPalette`.

use std::hint::black_box;

use nativeview_abi::{EventBatchBuf, SurfaceId, TimestampUs};
use nativeview_accessibility::{A11yGeometryProvider, AccessKitTreeBridge};
use nativeview_backend_web::WebBackend;
use nativeview_reactive::{LocalSignal, Signal};
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::tables::{
    Accessibility, AriaRelations, AriaRole, AriaTriState, DebugId, Interaction, Scroll,
};
use nativeview_ui::prelude::*;
use nativeview_view::{component, view, View};

use crate::common::UiHarness;

struct EmptyGeo;
impl A11yGeometryProvider for EmptyGeo {
    fn layout_rect(&self, _id: NodeId) -> Option<nativeview_engine::LayoutRect> {
        None
    }
}

fn count_test_id_prefix(store: &NodeStore, prefix: &str) -> usize {
    store
        .live_nodes()
        .filter(|&id| {
            store
                .try_row::<DebugId>(id)
                .is_some_and(|d| d.test_id().starts_with(prefix))
        })
        .count()
}

#[test]
fn fuzzy_score_ranking_accuracy_and_zero_alloc_with_positive_control() {
    let (_, probe) = nativeview_test_support::count_allocs(|| black_box(Box::new(1u8)));
    assert!(probe >= 1, "CountingAlloc positive control must observe >= 1 alloc");

    // Populate item and long strings BEFORE count_allocs so the 0-alloc block exercises real
    // cross-field `fuzzy_score_pair`, `keywords`, UTF-8 codepoints, and long queries.
    let item = CommandItem::new("save", "Save Document")
        .with_category("File")
        .with_shortcut("⌘S")
        .with_keywords(["write", "persist", "file save archive"]);
    let long_exact = "a".repeat(200);
    let long_non_contig = format!("{}x{}", "a".repeat(199), "a");
    let huge_query = "a".repeat(4_000);
    let huge_cand = format!("{}x{}", "a".repeat(3_999), "a");

    let (_, allocs) = nativeview_test_support::count_allocs(|| {
        assert_eq!(fuzzy_score("", "Anything"), Some(0));
        assert_eq!(fuzzy_score("   ", "Anything"), Some(0));
        assert_eq!(fuzzy_score("zzzz", "View: Board"), None);
        assert_eq!(fuzzy_score("longquery", "short"), None);

        // UTF-8 multi-byte codepoints must NEVER falsely match across byte boundaries
        // ("é" = [0xC3, 0xA9] vs "ä©" = [0xC3, 0xA4, 0xC2, 0xA9]).
        assert_eq!(fuzzy_score("é", "ä©"), None);
        assert!(fuzzy_score("é", "café").is_some());
        assert!(fuzzy_score("café", "Café Menu").is_some());

        // Exact > prefix > mid-string substring > ordered subsequence.
        let exact = fuzzy_score("board", "Board").unwrap();
        let prefix = fuzzy_score("board", "Board Settings").unwrap();
        let word_sub = fuzzy_score("board", "View: Board").unwrap();
        let subseq = fuzzy_score("brd", "View: Board").unwrap();
        assert!(exact > prefix);
        assert!(prefix > word_sub);
        assert!(word_sub > subseq);

        // No scoring inversion on long queries: exact/contiguous ALWAYS beats non-contiguous.
        let long_exact_score = fuzzy_score(&long_exact, &long_exact).unwrap();
        let long_subseq_score = fuzzy_score(&long_exact, &long_non_contig).unwrap();
        assert!(
            long_exact_score > long_subseq_score,
            "exact ({long_exact_score}) must outrank non-contiguous ({long_subseq_score})"
        );
        // Very long queries never overflow i32/u32.
        let huge_score = fuzzy_score(&huge_query, &huge_cand).unwrap();
        assert!(huge_score > 0);
        assert!(fuzzy_score(&huge_query, &huge_query).unwrap() > huge_score);

        // Word-boundary / camelCase bonus beats scattered mid-word hit.
        let camel = fuzzy_score("cp", "CommandPalette").unwrap();
        let scattered = fuzzy_score("cp", "accent_map").unwrap();
        assert!(camel > scattered);

        // Subsequence start search picks tight word-boundary hit ("Yoga" in "Layout Engine: Yoga").
        let yoga = fuzzy_score("yga", "Layout Engine: Yoga").unwrap();
        assert!(yoga > 0);
        assert!(fuzzy_score("isld", "View: Islands").is_some());
        assert!(fuzzy_score("vlt", "Accent: Violet").is_some());

        // Cross-field match_score exercises `fuzzy_score_pair` + `keywords` with 0 heap allocs.
        let pair_score = item.match_score("file save");
        assert!(pair_score.is_some());
        let kw_score = item.match_score("persist");
        assert!(kw_score.is_some());
        black_box((pair_score, kw_score));
    });
    assert_eq!(allocs, 0, "fuzzy_score and CommandItem::match_score must allocate 0 bytes");
}

#[test]
fn command_palette_state_filters_skips_disabled_and_handles_keys() {
    let items = vec![
        CommandItem::new("open", "Open File")
            .with_category("File")
            .with_shortcut("⌘O"),
        CommandItem::new("locked", "Open Locked Archive")
            .with_category("File")
            .with_disabled(true),
        CommandItem::new("save", "Save Document")
            .with_category("File")
            .with_shortcut("⌘S")
            .with_keywords(["write", "persist"]),
        CommandItem::new("theme", "Toggle Dark Mode")
            .with_category("Theme")
            .with_keywords(["appearance", "night"]),
    ];

    let mut state = CommandPaletteState::new();
    state.reset(&items);
    assert_eq!(state.filtered_len(), 4);
    assert_eq!(state.selected_filtered(), Some(0));

    // ArrowDown skips disabled row 1 and lands directly on row 2 ("save").
    assert_eq!(
        state.handle_key(&items, "ArrowDown", false),
        CommandPaletteAction::SelectionChanged(2)
    );
    assert_eq!(
        state.handle_key(&items, "End", false),
        CommandPaletteAction::SelectionChanged(3)
    );
    assert_eq!(
        state.handle_key(&items, "Home", false),
        CommandPaletteAction::SelectionChanged(0)
    );

    // Composing IME keys are ignored.
    assert_eq!(
        state.handle_key(&items, "Enter", true),
        CommandPaletteAction::None
    );

    // Enter executes selected item.
    assert_eq!(
        state.handle_key(&items, "Enter", false),
        CommandPaletteAction::Execute(0)
    );

    // Clicking disabled row does nothing.
    assert_eq!(
        state.activate_filtered(&items, 1),
        CommandPaletteAction::None
    );

    // Keyword filtering ("persist" -> "Save Document") and cross-field ("file save").
    state.filter_items(&items, "persist");
    assert_eq!(state.filtered_indices(), &[2]);
    assert_eq!(
        state.handle_key(&items, "Enter", false),
        CommandPaletteAction::Execute(2)
    );

    state.filter_items(&items, "file save");
    assert!(state.filtered_indices().contains(&2));

    // Escape is left to the dialog's close request (`close_on_escape` + `on_close`).
    assert_eq!(
        state.handle_key(&items, "Escape", false),
        CommandPaletteAction::None
    );
}

#[component]
fn CommandPaletteApp() -> impl View {
    let open = Signal::new(true);
    let last_executed = LocalSignal::new(String::new());
    let close_count = Signal::new(0u32);
    let open_change_false_count = Signal::new(0u32);
    let items: Vec<CommandItem> = (0..2_000usize)
        .map(|i| {
            let mut item = CommandItem::new(format!("cmd-{i}"), format!("Command Item {i:04}"))
                .with_category(if i % 2 == 0 { "Action" } else { "View" })
                .with_shortcut(format!("⌘{}", i % 10));
            if i == 1 {
                item = item.with_disabled(true);
            }
            if i == 1_337 {
                item = item.with_keywords(["elite", "special-target"]);
            }
            item
        })
        .collect();

    view! {
        ThemeProvider(theme: Theme::LIGHT) {
            Node {
                Text(test_id: "exec-out", move || last_executed.get())
                Text(test_id: "open-out", move || format!("{}", open.get()))
                Text(test_id: "close-count", move || format!("{}:{}", close_count.get(), open_change_false_count.get()))
                Button(
                    test_id: "btn-reopen",
                    on_press: move |()| open.set(true),
                ) { "Open" }
                CommandPalette(
                    test_id: "pal",
                    open: open,
                    items: items,
                    list_height: 220.0f32,
                    row_height: 44u32,
                    on_open_change: move |next: bool| {
                        if !next {
                            open_change_false_count.set(open_change_false_count.peek() + 1);
                        }
                        open.set(next);
                    },
                    on_close: move |()| close_count.set(close_count.peek() + 1),
                    on_select: move |id: String| last_executed.set(id),
                )
            }
        }
    }
}

#[test]
fn command_palette_renders_2000_items_in_o_viewport_and_executes_via_keyboard() {
    let mut h = UiHarness::new(|| CommandPaletteApp::builder().build());

    let dialog_id = h.find("pal");
    assert_eq!(
        h.surface.store().try_row::<Accessibility>(dialog_id).map(|a| a.role()),
        Some(Some(AriaRole::Dialog))
    );

    let input_id = h.find("pal-input");
    let list_id = h.find("pal-listbox");
    let row0_id = h.find("pal-listbox-row-0");
    let row1_id = h.find("pal-listbox-row-1");
    let row2_id = h.find("pal-listbox-row-2");

    // 1. Both AccessKit (`DebugId::id()`) and Web SSR (`id="..."`) resolve aria-controls and
    // aria-activedescendant to REAL nodes (no dangling IDREFs).
    let input_a11y = h
        .surface
        .store()
        .try_row::<Accessibility>(input_id)
        .expect("combobox input a11y");
    assert_eq!(input_a11y.role(), Some(AriaRole::ComboBox));
    let rels = h
        .surface
        .store()
        .resource::<AriaRelations>(input_a11y.relations())
        .expect("combobox aria relations");
    assert_eq!(rels.controls(), "pal-listbox");
    assert_eq!(rels.active_descendant(), "pal-listbox-row-0");

    assert_eq!(
        h.surface.store().try_row::<Accessibility>(list_id).map(|a| a.role()),
        Some(Some(AriaRole::ListBox))
    );
    assert_eq!(
        h.surface.store().try_row::<DebugId>(list_id).map(|d| d.id()),
        Some("pal-listbox")
    );
    assert_eq!(
        h.surface.store().try_row::<DebugId>(row0_id).map(|d| d.id()),
        Some("pal-listbox-row-0")
    );

    let mut ak = AccessKitTreeBridge::new();
    ak.activate();
    let update = ak.build_full_tree_update(h.surface.store(), &EmptyGeo, "Palette");
    let input_ak_id = ak.encode_store_node_id(input_id);
    let list_ak_id = ak.encode_store_node_id(list_id);
    let row0_ak_id = ak.encode_store_node_id(row0_id);
    let ak_input = update
        .nodes
        .iter()
        .find(|(id, _)| *id == input_ak_id)
        .map(|(_, n)| n)
        .expect("AccessKit combobox node");
    assert_eq!(ak_input.controls(), &[list_ak_id]);
    assert_eq!(ak_input.active_descendant(), Some(row0_ak_id));

    let web = WebBackend::new();
    let ssr = web.renderer().render_ssr(h.surface.store(), NodeId::ROOT);
    assert!(ssr.contains("aria-controls=\"pal-listbox\""), "missing aria-controls in SSR");
    assert!(ssr.contains("id=\"pal-listbox\""), "missing id=pal-listbox in SSR");
    assert!(
        ssr.contains("aria-activedescendant=\"pal-listbox-row-0\""),
        "missing aria-activedescendant in SSR"
    );
    assert!(
        ssr.contains("id=\"pal-listbox-row-0\""),
        "missing id=pal-listbox-row-0 in SSR"
    );

    // 2. Non-focusable controlled listbox: NO tabindex on listbox or rows, keep_focus_on_press,
    // disabled row has disabled=true + aria-selected="false", and clicking it does nothing.
    let list_inter = h.surface.store().try_row::<Interaction>(list_id).unwrap();
    assert_eq!(list_inter.tab_index(), None);
    assert!(list_inter.keep_focus_on_press());

    let row1_inter = h.surface.store().try_row::<Interaction>(row1_id).unwrap();
    assert_eq!(row1_inter.tab_index(), None);
    assert!(row1_inter.disabled());
    assert!(row1_inter.keep_focus_on_press());
    assert_eq!(
        h.surface.store().try_row::<Accessibility>(row1_id).unwrap().selected(),
        Some(AriaTriState::False)
    );
    h.press("pal-listbox-row-1");
    assert_eq!(h.text_of("exec-out"), "", "clicking disabled row must never execute");
    assert_eq!(h.text_of("open-out"), "true", "clicking disabled row must not close palette");
    assert_eq!(
        h.surface.store().try_row::<Accessibility>(row1_id).unwrap().selected(),
        Some(AriaTriState::False),
        "disabled row must never become aria-selected=true"
    );

    // 2,000 commands virtualized into 220px / 44px = 5 visible + 3 overscan = 8 mounted rows!
    let mounted_rows = count_test_id_prefix(h.surface.store(), "pal-listbox-row-");
    assert!(
        mounted_rows > 0 && mounted_rows <= 20,
        "expected O(viewport) rows for 2,000 commands, got {mounted_rows}"
    );

    // 3. ArrowDown skips disabled item 1 -> active_descendant jumps to row 2, NEVER executes,
    // and does NOT spuriously bump requested_scroll_seq while target row is already visible!
    let seq_before = h
        .surface
        .store()
        .try_row::<Scroll>(list_id)
        .map_or(0, |s| s.requested_scroll_seq());
    h.keydown("pal-input", "ArrowDown", false);
    assert_eq!(h.text_of("exec-out"), "", "ArrowDown must never execute a command");
    let seq_after_in_view = h
        .surface
        .store()
        .try_row::<Scroll>(list_id)
        .map_or(0, |s| s.requested_scroll_seq());
    assert_eq!(
        seq_after_in_view, seq_before,
        "in-viewport ArrowDown must not spuriously bump requested_scroll_seq"
    );

    // ArrowDown on listbox node itself also must never execute a command.
    h.keydown("pal-listbox", "ArrowDown", false);
    assert_eq!(h.text_of("exec-out"), "");

    let input_a11y_after = h.surface.store().try_row::<Accessibility>(input_id).unwrap();
    let rels_after = h
        .surface
        .store()
        .resource::<AriaRelations>(input_a11y_after.relations())
        .unwrap();
    assert_eq!(rels_after.active_descendant(), "pal-listbox-row-2");

    // Verify AccessKit resolves updated active_descendant to real row 2 node.
    let update2 = ak.build_full_tree_update(h.surface.store(), &EmptyGeo, "Palette");
    let row2_ak_id = ak.encode_store_node_id(row2_id);
    let ak_input2 = update2
        .nodes
        .iter()
        .find(|(id, _)| *id == input_ak_id)
        .map(|(_, n)| n)
        .unwrap();
    assert_eq!(ak_input2.active_descendant(), Some(row2_ak_id));

    // Navigating past viewport (PageDown from row 2 -> row 8) DOES bump scroll_seq.
    h.keydown("pal-input", "PageDown", false);
    let seq_after_page = h
        .surface
        .store()
        .try_row::<Scroll>(list_id)
        .map_or(0, |s| s.requested_scroll_seq());
    assert!(
        seq_after_page != seq_before,
        "off-viewport PageDown must scroll active row into view"
    );

    // User wheel-scrolls far down (y=4400 = row 100); pressing ArrowDown (row 8 -> row 9)
    // must scroll back up using the LIVE scroll offset from `on_scroll`!
    let mut scroll_batch = EventBatchBuf::new();
    scroll_batch.push_scroll(nativeview_abi::ScrollEventInput { surface: SurfaceId::ROOT, node: list_id, timestamp: TimestampUs(50), x: 0.0, y: 4400.0, content_width: 0.0, content_height: 0.0 });
    let _ = h.dispatch_events(scroll_batch.as_validated());
    h.render();
    let seq_before_back = h
        .surface
        .store()
        .try_row::<Scroll>(list_id)
        .map_or(0, |s| s.requested_scroll_seq());
    h.keydown("pal-input", "ArrowDown", false);
    let scroll_after_back = h.surface.store().try_row::<Scroll>(list_id).unwrap();
    assert_ne!(
        scroll_after_back.requested_scroll_seq(),
        seq_before_back,
        "ArrowDown after user scrolled away must scroll active row back into view"
    );
    assert!(
        scroll_after_back.requested_scroll_y().unwrap_or(9999.0) < 1000.0,
        "requested_scroll_y should bring row 9 back into view"
    );

    // Empty-state renders when query matches nothing; aria-controls clears so it never dangles.
    h.change_text("pal-input", "no-such-command-xyz");
    assert!(h.maybe_find("pal-empty").is_some());
    assert!(h.maybe_find("pal-listbox").is_none());

    // Filtering by keyword narrows directly to cmd-1337 and Enter executes & closes palette.
    h.change_text("pal-input", "special-target");
    assert!(h.maybe_find("pal-empty").is_none());
    assert_eq!(count_test_id_prefix(h.surface.store(), "pal-listbox-row-"), 1);
    h.keydown("pal-input", "Enter", false);
    assert_eq!(h.text_of("exec-out"), "cmd-1337");
    assert_eq!(h.text_of("open-out"), "false");
    assert_eq!(h.text_of("close-count"), "1:1");

    // 4. Reopen and verify Escape + native `<dialog>` `close` custom event fires callbacks AT MOST ONCE.
    h.press("btn-reopen");
    assert_eq!(h.text_of("open-out"), "true");
    let dialog_id_2 = h.find("pal");
    h.keydown("pal-input", "Escape", false);
    // Simulate Web native `<dialog closedby="any">` close event arriving right after Escape.
    let mut custom_batch = EventBatchBuf::new();
    custom_batch.push_custom(SurfaceId::ROOT, dialog_id_2, TimestampUs(99), "close", &[]);
    let _ = h.dispatch_events(custom_batch.as_validated());
    h.render();
    assert_eq!(h.text_of("open-out"), "false");
    assert_eq!(
        h.text_of("close-count"),
        "2:2",
        "Escape + native dialog close must fire on_close and on_open_change(false) once per cycle"
    );
}
