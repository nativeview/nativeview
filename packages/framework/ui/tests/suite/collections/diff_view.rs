//! Edge-case unit & integration tests for `DiffView` (`compute_line_diff`, `compute_inline_diff`,
//! `DiffViewState`, `use_diff_view`, Unified/Split rendering, collapsible context, Light/Dark,
//! density, and Web SSR).

use std::borrow::Cow;
use std::sync::{Arc, Mutex};

use nativeview_backend_web::WebBackend;
use nativeview_interop::traits::UiDensity;
use nativeview_tables::tables::{Accessibility, AriaRole};
use nativeview_ui::components::diff_view::DiffViewLabels;
use nativeview_ui::{
    compute_inline_diff, compute_line_diff, use_diff_view, DiffBlock, DiffRowKind, DiffSpanKind,
    DiffView, DiffViewHandle, DiffViewMode, DiffViewState, Theme, ThemeProvider,
};
use nativeview_view::{component, view, View};

use crate::common::{subtree_text, TextScope, UiHarness};

#[test]
fn line_diff_handles_empty_and_identical_inputs() {
    let both_empty = compute_line_diff("", "", 3);
    assert_eq!(both_empty.hunk_count(), 0);
    assert_eq!(both_empty.added_lines(), 0);
    assert_eq!(both_empty.removed_lines(), 0);
    assert!(both_empty.blocks.is_empty());

    let added_only = compute_line_diff("", "alpha\nbeta", 2);
    assert_eq!(added_only.hunk_count(), 1);
    assert_eq!(added_only.added_lines(), 2);
    assert_eq!(added_only.removed_lines(), 0);

    let removed_only = compute_line_diff("alpha\nbeta", "", 2);
    assert_eq!(removed_only.hunk_count(), 1);
    assert_eq!(removed_only.added_lines(), 0);
    assert_eq!(removed_only.removed_lines(), 2);

    let identical = compute_line_diff("one\r\ntwo\r\nthree", "one\ntwo\nthree", 1);
    assert!(identical.is_unchanged());
    assert_eq!(identical.collapsed_count(), 1);
}

#[test]
fn line_diff_collapses_huge_unchanged_spans_fast_with_exact_line_numbers() {
    let mut old_lines: Vec<String> = (1..=5_000).map(|i| format!("line-{i}")).collect();
    let mut new_lines = old_lines.clone();
    new_lines[2_499] = "line-2500-updated".to_owned();
    old_lines.push("tail".to_owned());
    new_lines.push("tail".to_owned());

    let doc = compute_line_diff(&old_lines.join("\n"), &new_lines.join("\n"), 2);
    assert_eq!(doc.hunk_count(), 1);
    assert_eq!(doc.added_lines(), 1);
    assert_eq!(doc.removed_lines(), 1);
    assert_eq!(doc.collapsed_count(), 2);

    let hunk = doc.hunks().next().expect("one hunk");
    assert_eq!(hunk.old_start, 2_498);
    assert_eq!(hunk.new_start, 2_498);
    let modified = hunk
        .rows
        .iter()
        .find(|r| r.kind == DiffRowKind::Modified)
        .expect("modified row");
    assert_eq!(modified.old_line, Some(2_500));
    assert_eq!(modified.new_line, Some(2_500));
}

#[test]
fn inline_diff_handles_unicode_multibyte_and_punctuation() {
    let segs = compute_inline_diff(
        "Hello 🌍 café — alpha_1",
        "Hello 🚀 café — beta_2!",
    );
    let deleted: String = segs
        .iter()
        .filter(|s| s.kind == DiffSpanKind::Deleted)
        .map(|s| s.text.as_str())
        .collect();
    let inserted: String = segs
        .iter()
        .filter(|s| s.kind == DiffSpanKind::Inserted)
        .map(|s| s.text.as_str())
        .collect();
    assert!(deleted.contains('🌍'));
    assert!(deleted.contains("alpha_1"));
    assert!(inserted.contains('🚀'));
    assert!(inserted.contains("beta_2!"));

    let cjk = compute_inline_diff("東京の天気は晴れです", "東京の天気は雨です");
    assert!(cjk.iter().any(|s| s.kind == DiffSpanKind::Deleted));
    assert!(cjk.iter().any(|s| s.kind == DiffSpanKind::Inserted));
}

#[test]
fn diff_view_state_navigation_and_context_expansion() {
    let old = (1..=20).map(|i| format!("row {i}")).collect::<Vec<_>>().join("\n");
    let new = (1..=20)
        .map(|i| {
            if i == 2 {
                "row 2 edited".to_owned()
            } else if i == 18 {
                "row 18 edited".to_owned()
            } else {
                format!("row {i}")
            }
        })
        .collect::<Vec<_>>()
        .join("\n");

    let mut state = DiffViewState::new(&old, &new, 1);
    assert_eq!(state.hunk_count(), 2);
    assert_eq!(state.active_hunk(), Some(0));
    assert_eq!(state.next_hunk(), Some(1));
    assert_eq!(state.next_hunk(), Some(0));
    assert_eq!(state.prev_hunk(), Some(1));

    let collapsed_id = match state
        .document()
        .blocks
        .iter()
        .find(|b| matches!(b, DiffBlock::Collapsed(_)))
    {
        Some(DiffBlock::Collapsed(c)) => c.id,
        _ => panic!("expected collapsed range between distant hunks"),
    };
    assert!(!state.is_range_expanded(collapsed_id));
    assert!(state.toggle_range(collapsed_id));
    assert!(state.is_range_expanded(collapsed_id));
    state.collapse_all();
    assert!(!state.is_range_expanded(collapsed_id));

    state.update_texts("same", "same");
    assert_eq!(state.hunk_count(), 0);
    assert_eq!(state.active_hunk(), None);
    assert_eq!(state.next_hunk(), None);
}

#[test]
fn diff_view_renders_unified_split_expand_hunk_nav_themes_and_ssr() {
    let hunk_events = Arc::new(Mutex::new(Vec::<usize>::new()));
    let mode_events = Arc::new(Mutex::new(Vec::<DiffViewMode>::new()));
    let hunk_cb = Arc::clone(&hunk_events);
    let mode_cb = Arc::clone(&mode_events);
    let handle_slot: Arc<Mutex<Option<DiffViewHandle>>> = Arc::new(Mutex::new(None));
    let slot_cb = Arc::clone(&handle_slot);

    let old = (1..=16).map(|i| format!("item {i}")).collect::<Vec<_>>().join("\n");
    let new = (1..=16)
        .map(|i| {
            if i == 2 {
                "item 2 changed".to_owned()
            } else if i == 15 {
                "item 15 changed".to_owned()
            } else {
                format!("item {i}")
            }
        })
        .collect::<Vec<_>>()
        .join("\n");

    #[component]
    fn DiffApp(
        old_text: String,
        new_text: String,
        dark: bool,
        density: UiDensity,
        hunk_cb: Arc<Mutex<Vec<usize>>>,
        mode_cb: Arc<Mutex<Vec<DiffViewMode>>>,
        slot_cb: Arc<Mutex<Option<DiffViewHandle>>>,
    ) -> impl View {
        let handle = use_diff_view(&old_text, &new_text, 1);
        *slot_cb.lock().unwrap() = Some(handle);
        let theme = if dark { Theme::DARK } else { Theme::LIGHT };
        view! {
            ThemeProvider(theme: theme) {
                DiffView(
                    test_id: "diff-root",
                    handle: handle,
                    old_label: "v1.txt",
                    new_label: "v2.txt",
                    density: density,
                    on_hunk_change: move |idx: usize| {
                        hunk_cb.lock().unwrap().push(idx);
                    },
                    on_mode_change: move |m: DiffViewMode| {
                        mode_cb.lock().unwrap().push(m);
                    },
                )
            }
        }
    }

    let mut h = UiHarness::new({
        let old = old.clone();
        let new = new.clone();
        move || {
            DiffApp::builder()
                .old_text(old)
                .new_text(new)
                .dark(true)
                .density(UiDensity::Compact)
                .hunk_cb(hunk_cb)
                .mode_cb(mode_cb)
                .slot_cb(slot_cb)
                .build()
        }
    });

    let root = h.find("diff-root");
    assert_eq!(
        h.surface
            .store()
            .try_row::<Accessibility>(root)
            .and_then(|a| a.role()),
        Some(AriaRole::Region)
    );
    assert_eq!(subtree_text(h.surface.store(), h.find("diff-stat-added"), TextScope::All), "+2");
    assert_eq!(subtree_text(h.surface.store(), h.find("diff-stat-removed"), TextScope::All), "-2");
    assert_eq!(
        subtree_text(h.surface.store(), h.find("diff-hunk-counter"), TextScope::All),
        "Hunk 1 / 2"
    );

    // Next hunk button advances counter and fires callback.
    h.press("diff-next-hunk");
    assert_eq!(
        subtree_text(h.surface.store(), h.find("diff-hunk-counter"), TextScope::All),
        "Hunk 2 / 2"
    );
    assert_eq!(*hunk_events.lock().unwrap(), vec![1]);

    // Expand collapsed unchanged block via keyboard Enter.
    assert!(!subtree_text(h.surface.store(), root, TextScope::All).contains("item 8"));
    h.keydown("diff-expand-0", "Enter", false);
    assert!(subtree_text(h.surface.store(), root, TextScope::All).contains("item 8"));

    // Switch to Split view and verify labels + Web SSR output.
    h.press("diff-mode-split");
    assert_eq!(*mode_events.lock().unwrap(), vec![DiffViewMode::Split]);
    let split_text = subtree_text(h.surface.store(), root, TextScope::All);
    assert!(split_text.contains("v1.txt"));
    assert!(split_text.contains("v2.txt"));

    let ssr_dark = WebBackend::new().render_html(h.surface.store());
    assert!(ssr_dark.contains("role=\"region\""));
    assert!(ssr_dark.contains("item 2"));

    // Light theme + Comfortable density renders cleanly with distinct surface color.
    let light_h = UiHarness::new(move || {
        DiffApp::builder()
            .old_text(old)
            .new_text(new)
            .dark(false)
            .density(UiDensity::Comfortable)
            .hunk_cb(Arc::new(Mutex::new(Vec::new())))
            .mode_cb(Arc::new(Mutex::new(Vec::new())))
            .slot_cb(Arc::new(Mutex::new(None)))
            .build()
    });
    assert_ne!(h.bg(root), light_h.bg(light_h.find("diff-root")));
}

#[test]
fn diff_view_default_labels_preserve_exact_english_copy() {
    let defaults = DiffViewLabels::default();
    assert_eq!(defaults.prev, "Prev");
    assert_eq!(defaults.prev_aria, "Previous change hunk");
    assert_eq!(defaults.next, "Next");
    assert_eq!(defaults.next_aria, "Next change hunk");
    assert_eq!(defaults.unified, "Unified");
    assert_eq!(defaults.unified_aria, "Unified diff view");
    assert_eq!(defaults.split, "Split");
    assert_eq!(defaults.split_aria, "Split diff view");
    assert_eq!(defaults.controls_aria, "Diff controls");
    assert_eq!(defaults.hunk, "Hunk");
    assert_eq!(defaults.no_changes, "No changes");
    assert_eq!(defaults.empty, "No differences");
    assert_eq!(defaults.default_old_label, "Original");
    assert_eq!(defaults.default_new_label, "Modified");
    assert_eq!(defaults.default_aria_label, "Diff view");
    assert_eq!(defaults.format_hunk_counter(None, 0), "No changes");
    assert_eq!(defaults.format_hunk_counter(Some(1), 3), "Hunk 2 / 3");
    assert_eq!(defaults.format_expand(1), "Expand 1 unchanged line");
    assert_eq!(defaults.format_expand(5), "Expand 5 unchanged lines");
    assert_eq!(defaults.format_collapse(1), "Collapse 1 unchanged line");
    assert_eq!(defaults.format_collapse(5), "Collapse 5 unchanged lines");

    let empty_h = UiHarness::new(|| {
        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                DiffView(test_id: "diff-default-empty", before: "", after: "")
            }
        }
    });
    assert_eq!(
        empty_h.raw_str(empty_h.find("diff-default-empty"), "accessibilityLabel"),
        Some("Diff view")
    );
    assert_eq!(
        empty_h.raw_str(empty_h.find("diff-view-toolbar"), "accessibilityLabel"),
        Some("Diff controls")
    );
    assert_eq!(empty_h.text_of("diff-prev-hunk"), "Prev");
    assert_eq!(empty_h.text_of("diff-next-hunk"), "Next");
    assert_eq!(empty_h.text_of("diff-mode-unified"), "Unified");
    assert_eq!(empty_h.text_of("diff-mode-split"), "Split");
    assert_eq!(empty_h.text_of("diff-hunk-counter"), "No changes");
    assert_eq!(empty_h.text_of("diff-view-empty"), "No differences");
}

#[test]
fn diff_view_custom_labels_render_across_toolbar_empty_split_and_collapsed_ranges() {
    let custom_labels = DiffViewLabels {
        prev: Cow::Borrowed("Back"),
        prev_aria: Cow::Borrowed("Previous section"),
        next: Cow::Borrowed("Forward"),
        next_aria: Cow::Borrowed("Next section"),
        unified: Cow::Borrowed("Combined"),
        unified_aria: Cow::Borrowed("Combined view"),
        split: Cow::Borrowed("Side-by-side"),
        split_aria: Cow::Borrowed("Side-by-side view"),
        controls_aria: Cow::Borrowed("Comparison controls"),
        hunk: Cow::Borrowed("Section"),
        no_changes: Cow::Borrowed("Unchanged"),
        empty: Cow::Borrowed("Identical"),
        default_old_label: Cow::Borrowed("Before"),
        default_new_label: Cow::Borrowed("After"),
        default_aria_label: Cow::Borrowed("Comparison region"),
        expand_one: Cow::Borrowed("Show 1 hidden line"),
        expand_many: Cow::Borrowed("Show {count} hidden lines"),
        collapse_one: Cow::Borrowed("Hide 1 hidden line"),
        collapse_many: Cow::Borrowed("Hide {count} hidden lines"),
    };

    // Build an input that produces both a 1-line collapsed range (between hunk 0 and hunk 1)
    // and a multi-line collapsed range (trailing 4 lines) with context_lines = 1.
    // Lines: 1 (changed), 2 (ctx), 3 (collapsed: 1 line), 4 (ctx), 5 (changed), 6 (ctx), 7..=10 (collapsed: 4 lines)
    let old = (1..=10).map(|i| format!("line {i}")).collect::<Vec<_>>().join("\n");
    let new = (1..=10)
        .map(|i| {
            if i == 1 || i == 5 {
                format!("line {i} updated")
            } else {
                format!("line {i}")
            }
        })
        .collect::<Vec<_>>()
        .join("\n");

    let mut h = UiHarness::new({
        let labels = custom_labels.clone();
        let old = old.clone();
        let new = new.clone();
        move || {
            view! {
                ThemeProvider(theme: Theme::LIGHT) {
                    DiffView(
                        test_id: "diff-custom",
                        before: old,
                        after: new,
                        context_lines: 1,
                        mode: DiffViewMode::Split,
                        old_label: "Base",
                        labels: labels,
                    )
                }
            }
        }
    });

    // Region & toolbar ARIA + visible labels.
    assert_eq!(
        h.raw_str(h.find("diff-custom"), "accessibilityLabel"),
        Some("Comparison region")
    );
    assert_eq!(
        h.raw_str(h.find("diff-view-toolbar"), "accessibilityLabel"),
        Some("Comparison controls")
    );
    assert_eq!(h.text_of("diff-prev-hunk"), "Back");
    assert_eq!(
        h.raw_str(h.find("diff-prev-hunk"), "accessibilityLabel"),
        Some("Previous section")
    );
    assert_eq!(h.text_of("diff-next-hunk"), "Forward");
    assert_eq!(
        h.raw_str(h.find("diff-next-hunk"), "accessibilityLabel"),
        Some("Next section")
    );
    assert_eq!(h.text_of("diff-mode-unified"), "Combined");
    assert_eq!(
        h.raw_str(h.find("diff-mode-unified"), "accessibilityLabel"),
        Some("Combined view")
    );
    assert_eq!(h.text_of("diff-mode-split"), "Side-by-side");
    assert_eq!(
        h.raw_str(h.find("diff-mode-split"), "accessibilityLabel"),
        Some("Side-by-side view")
    );
    assert_eq!(h.text_of("diff-hunk-counter"), "Section 1 / 2");

    // Split headers: explicit old_label + localized fallback default_new_label ("After").
    let root_text = h.text_of("diff-custom");
    assert!(root_text.contains("Base"));
    assert!(root_text.contains("After"));

    // Single-line collapsed toggle (range 0) and multi-line collapsed toggle (range 1).
    assert_eq!(h.text_of("diff-expand-0"), "Show 1 hidden line");
    assert_eq!(
        h.raw_str(h.find("diff-expand-0"), "accessibilityLabel"),
        Some("Show 1 hidden line")
    );
    assert_eq!(h.text_of("diff-expand-1"), "Show 4 hidden lines");
    assert_eq!(
        h.raw_str(h.find("diff-expand-1"), "accessibilityLabel"),
        Some("Show 4 hidden lines")
    );

    // Expanding flips both text and ARIA label to collapse templates.
    h.press("diff-expand-0");
    h.press("diff-expand-1");
    assert_eq!(h.text_of("diff-expand-0"), "Hide 1 hidden line");
    assert_eq!(
        h.raw_str(h.find("diff-expand-0"), "accessibilityLabel"),
        Some("Hide 1 hidden line")
    );
    assert_eq!(h.text_of("diff-expand-1"), "Hide 4 hidden lines");
    assert_eq!(
        h.raw_str(h.find("diff-expand-1"), "accessibilityLabel"),
        Some("Hide 4 hidden lines")
    );

    // Split fallback default_old_label ("Before") when only new_label is passed.
    let old_fallback_h = UiHarness::new({
        let labels = custom_labels.clone();
        move || {
            view! {
                ThemeProvider(theme: Theme::LIGHT) {
                    DiffView(
                        test_id: "diff-old-fallback",
                        before: "a",
                        after: "b",
                        mode: DiffViewMode::Split,
                        new_label: "Target",
                        labels: labels,
                    )
                }
            }
        }
    });
    let old_fallback_text = old_fallback_h.text_of("diff-old-fallback");
    assert!(old_fallback_text.contains("Before"));
    assert!(old_fallback_text.contains("Target"));

    // Empty state uses custom empty + no_changes labels.
    let empty_h = UiHarness::new(move || {
        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                DiffView(
                    test_id: "diff-custom-empty",
                    before: "",
                    after: "",
                    labels: custom_labels,
                )
            }
        }
    });
    assert_eq!(empty_h.text_of("diff-view-empty"), "Identical");
    assert_eq!(empty_h.text_of("diff-hunk-counter"), "Unchanged");
}
