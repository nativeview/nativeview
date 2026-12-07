//! Comprehensive zero-allocation fuzzy scoring, state machine, keyboard navigation, WAI-ARIA
//! combobox/listbox semantics, and 2,000-item O(viewport) rendering tests for `CommandPalette`.

use std::hint::black_box;

use nativeview_reactive::{LocalSignal, Signal};
use nativeview_store::NodeStore;
use nativeview_tables::tables::{Accessibility, AriaRelations, AriaRole, DebugId};
use nativeview_ui::prelude::*;
use nativeview_view::{component, view, View};

use crate::common::UiHarness;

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

    // Escape closes.
    assert_eq!(
        state.handle_key(&items, "Escape", false),
        CommandPaletteAction::Close
    );
}

#[component]
fn CommandPaletteApp() -> impl View {
    let open = Signal::new(true);
    let last_executed = LocalSignal::new(String::new());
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
                CommandPalette(
                    test_id: "pal",
                    open: open,
                    items: items,
                    list_height: 220.0f32,
                    row_height: 44u32,
                    on_open_change: move |next| open.set(next),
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

    let list_id = h.find("pal-listbox");
    assert_eq!(
        h.surface.store().try_row::<Accessibility>(list_id).map(|a| a.role()),
        Some(Some(AriaRole::ListBox))
    );

    // 2,000 commands virtualized into 220px / 44px = 5 visible + 3 overscan = 8 mounted rows!
    let mounted_rows = count_test_id_prefix(h.surface.store(), "pal-listbox-row-");
    assert!(
        mounted_rows > 0 && mounted_rows <= 20,
        "expected O(viewport) rows for 2,000 commands, got {mounted_rows}"
    );

    // ArrowDown skips disabled item 1 -> active_descendant jumps to row 2.
    h.keydown("pal-input", "ArrowDown", false);
    let input_a11y_after = h.surface.store().try_row::<Accessibility>(input_id).unwrap();
    let rels_after = h
        .surface
        .store()
        .resource::<AriaRelations>(input_a11y_after.relations())
        .unwrap();
    assert_eq!(rels_after.active_descendant(), "pal-listbox-row-2");

    // Empty-state renders when query matches nothing.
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
}
