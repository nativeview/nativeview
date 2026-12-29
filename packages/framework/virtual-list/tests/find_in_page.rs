//! Adversarial edge-case tests for Find-in-Page across virtualized lists (`src/find` and
//! `src/view/find`).

use std::borrow::Cow;

use nativeview_virtual_list::{
    FnFindSource, VirtualFindEngine, VirtualFindOptions, VirtualFindQuery,
};

#[test]
fn unicode_multibyte_char_boundaries_never_slice_mid_char() {
    let rows = vec![
        "İstanbul café CAFÉ 🚀🔥🚀".to_owned(),
        "Straße und GROẞE Straße".to_owned(),
        "ΟΔΥΣΣΕΥΣ σ ς 日本語テスト".to_owned(),
    ];

    let mut engine = VirtualFindEngine::new();

    // 1. ASCII 'i' must NOT mid-slice Turkish dotted 'İ' (U+0130, 2B -> "i\u{0307}").
    engine.search_all(VirtualFindQuery::new("i"), &rows);
    for m in engine.matches() {
        let text = &rows[m.item_index];
        assert!(text.is_char_boundary(m.byte_range.start));
        assert!(text.is_char_boundary(m.byte_range.end));
        assert!(m.slice(text).is_some());
    }
    assert_eq!(engine.match_count(), 0, "'i' must not partially slice U+0130");

    // 2. Searching 'İ' matches full 2-byte char cleanly.
    engine.search_all(VirtualFindQuery::new("İ"), &rows);
    assert_eq!(engine.match_count(), 1);
    let m0 = engine.active_match().expect("active match");
    assert_eq!(m0.item_index, 0);
    assert_eq!(m0.byte_range, 0.."İ".len());
    assert_eq!(m0.slice(&rows[0]), Some("İ"));

    // 3. Accented multi-byte case folding ("café" matches "café" and "CAFÉ").
    engine.search_all(VirtualFindQuery::new("café"), &rows);
    assert_eq!(engine.match_count(), 2);
    assert_eq!(engine.matches()[0].slice(&rows[0]), Some("café"));
    assert_eq!(engine.matches()[1].slice(&rows[0]), Some("CAFÉ"));
    assert_eq!(engine.matches()[0].occurrence_in_item, 0);
    assert_eq!(engine.matches()[1].occurrence_in_item, 1);

    // 4. German sharp S: 'ß' (2 bytes) matches both 'ß' and capital 'ẞ' (3 bytes) with exact original bytes!
    engine.search_all(VirtualFindQuery::new("ß"), &rows);
    assert_eq!(engine.match_count(), 3);
    assert_eq!(engine.matches()[0].slice(&rows[1]), Some("ß"));
    assert_eq!(engine.matches()[1].slice(&rows[1]), Some("ẞ"));
    assert_eq!(engine.matches()[2].slice(&rows[1]), Some("ß"));

    // 5. Greek sigma folding (Σ / σ / ς) + CJK + emoji.
    engine.search_all(VirtualFindQuery::new("Σ"), &rows);
    assert_eq!(engine.match_count(), 5);
    for m in engine.matches() {
        assert!(m.slice(&rows[m.item_index]).is_some());
    }

    engine.search_all(VirtualFindQuery::new("🚀"), &rows);
    assert_eq!(engine.match_count(), 2);
    assert_eq!(engine.matches()[0].slice(&rows[0]), Some("🚀"));
    assert_eq!(engine.matches()[1].slice(&rows[0]), Some("🚀"));

    engine.search_all(VirtualFindQuery::new("日本語"), &rows);
    assert_eq!(engine.match_count(), 1);
    assert_eq!(engine.matches()[0].slice(&rows[2]), Some("日本語"));
}

#[test]
fn case_sensitive_whole_word_and_non_overlapping() {
    let rows = vec![
        "cat catalog bobcat cat_1 _cat (CAT) a cat.".to_owned(),
        "le café! les cafés CAFÉ".to_owned(),
        "aaaa".to_owned(),
    ];
    let mut engine = VirtualFindEngine::new();

    // Whole-word case-insensitive "cat" matches only "cat", "(CAT)", "cat.".
    engine.search_all(
        VirtualFindQuery::with_options("cat", VirtualFindOptions::default().whole_word(true)),
        &rows,
    );
    let slices: Vec<&str> = engine
        .matches()
        .iter()
        .filter_map(|m| m.slice(&rows[m.item_index]))
        .collect();
    assert_eq!(slices, vec!["cat", "CAT", "cat"]);

    // Whole-word + case-sensitive "cat" excludes "CAT".
    engine.search_all(
        VirtualFindQuery::with_options(
            "cat",
            VirtualFindOptions::default()
                .whole_word(true)
                .case_sensitive(true),
        ),
        &rows,
    );
    let slices: Vec<&str> = engine
        .matches()
        .iter()
        .filter_map(|m| m.slice(&rows[m.item_index]))
        .collect();
    assert_eq!(slices, vec!["cat", "cat"]);

    // Unicode whole-word "café" matches "café" and "CAFÉ", NOT "cafés".
    engine.search_all(
        VirtualFindQuery::with_options("café", VirtualFindOptions::default().whole_word(true)),
        &rows,
    );
    let slices: Vec<&str> = engine
        .matches()
        .iter()
        .filter_map(|m| m.slice(&rows[m.item_index]))
        .collect();
    assert_eq!(slices, vec!["café", "CAFÉ"]);

    // Non-overlapping "aa" in "aaaa" -> 2 matches (0..2, 2..4).
    engine.search_all(VirtualFindQuery::new("aa"), &rows);
    assert_eq!(engine.match_count(), 2);
    assert_eq!(engine.matches()[0].byte_range, 0..2);
    assert_eq!(engine.matches()[1].byte_range, 2..4);
}

#[test]
fn adversarial_bounded_cap_and_incremental_100k_rows() {
    let source = FnFindSource::new(
        || 100_000usize,
        |idx| Some(Cow::Owned(format!("row-{idx:06} aaaaaaaaaa"))),
    );
    let mut engine = VirtualFindEngine::new();
    let opts = VirtualFindOptions::default()
        .max_matches(250)
        .chunk_size(1_000);
    engine.start(VirtualFindQuery::with_options("a", opts), 100_000);
    let more = engine.step(&source, 1_000);
    assert!(!more, "should stop immediately once cap reached");
    assert_eq!(engine.match_count(), 250);
    assert!(engine.status().truncated);
    assert!(!engine.status().is_searching);
    assert!(
        engine.status().scanned_items <= 30,
        "must stop scanning early instead of walking all 100k rows"
    );

    // Sparse incremental scan across 10,000 rows in chunks of 1,000.
    let sparse = FnFindSource::new(
        || 10_000usize,
        |idx| {
            if idx % 2_500 == 123 {
                Some(Cow::Borrowed("special needle here"))
            } else {
                Some(Cow::Borrowed("ordinary line"))
            }
        },
    );
    engine.start(
        VirtualFindQuery::with_options("needle", VirtualFindOptions::default().chunk_size(1_000)),
        10_000,
    );
    let mut chunks = 0usize;
    while engine.step(&sparse, 1_000) {
        chunks += 1;
    }
    chunks += 1;
    assert_eq!(chunks, 10);
    assert_eq!(engine.status().scanned_items, 10_000);
    assert!(!engine.status().truncated);
    assert_eq!(engine.match_count(), 4);
    assert_eq!(engine.matches_for_item(123).len(), 1);
    assert_eq!(engine.matches_for_item(124).len(), 0);

    // Wrap-around navigation & OOB guard.
    assert_eq!(engine.active_index(), Some(0));
    assert_eq!(engine.prev_match().map(|m| m.item_index), Some(7_623));
    assert_eq!(engine.next_match().map(|m| m.item_index), Some(123));
    assert!(engine.jump_to_match(999).is_none());
    assert_eq!(engine.active_index(), Some(0));

    // Empty query & empty list safety.
    engine.search_all(VirtualFindQuery::new(""), &sparse);
    assert_eq!(engine.match_count(), 0);
    assert_eq!(engine.active_index(), None);
    assert!(engine.next_match().is_none());
    assert!(engine.prev_match().is_none());
}

#[test]
fn exact_match_cap_sets_truncated_only_when_extra_match_exists() {
    let mut engine = VirtualFindEngine::new();
    let opts = VirtualFindOptions::default().max_matches(2).chunk_size(0);

    // Row 0 has 2 matches (exact cap), rows 1..2 have 0 matches -> NOT truncated, all 3 scanned!
    let rows_exact = vec![
        "hit and hit".to_owned(),
        "plain one".to_owned(),
        "plain two".to_owned(),
    ];
    engine.search_all(VirtualFindQuery::with_options("hit", opts), &rows_exact);
    assert_eq!(engine.match_count(), 2);
    assert!(!engine.status().truncated, "exact cap with 0 remaining matches must not truncate");
    assert_eq!(engine.status().scanned_items, 3);
    assert!(!engine.status().is_searching);

    // Row 0 has 2 matches and row 1 has a 3rd match -> truncated == true and scanned_items == 1!
    let rows_over = vec![
        "hit and hit".to_owned(),
        "third hit".to_owned(),
        "plain two".to_owned(),
    ];
    engine.search_all(VirtualFindQuery::with_options("hit", opts), &rows_over);
    assert_eq!(engine.match_count(), 2);
    assert!(engine.status().truncated, "3rd match beyond cap=2 must set truncated=true");
    assert_eq!(
        engine.status().scanned_items,
        1,
        "row 1 stopped early before completion so scanned_items must not overcount"
    );
}

#[test]
fn whole_word_treats_combining_marks_as_word_chars() {
    let rows = vec!["cafe\u{0301} and cafe and cafe\u{0308}".to_owned()];
    let mut engine = VirtualFindEngine::new();
    engine.search_all(
        VirtualFindQuery::with_options("cafe", VirtualFindOptions::default().whole_word(true)),
        &rows,
    );
    assert_eq!(
        engine.match_count(),
        1,
        "whole-word 'cafe' must not match prefix of NFD 'cafe\\u{{0301}}' or 'cafe\\u{{0308}}'"
    );
    let m = engine.active_match().expect("middle plain cafe");
    assert_eq!(m.slice(&rows[0]), Some("cafe"));
    assert_eq!(m.byte_range, "cafe\u{0301} and ".len().."cafe\u{0301} and cafe".len());
}

#[cfg(feature = "view")]
mod headless_view_tests {
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    use nativeview_abi::{
        EventBatchBuf, EventFlags, FrameId, KeyEventInput, NodeId, SurfaceId, TimestampUs,
    };
    use nativeview_backend_headless::HeadlessBackend;
    use nativeview_engine::{StoreBackend, Viewport};
    use nativeview_reactive::{LocalSignal, untrack};
    use nativeview_style::TypedStyle;
    use nativeview_tables::TestIdExt;
    use nativeview_tables::tables::{FocusRequestToken, Interaction};
    use nativeview_test_support::text::{TextScope, subtree_text};
    use nativeview_view::{IntoAnyView, Node, ReactiveSurface, Show, Text, View};
    use nativeview_virtual_list::{
        OverscanConfig, Px16, RecycledSlot, RowContent, ScrollAlign, StickyMode, StickySpec,
        UserScrollState, VirtualFindController, VirtualFindOptions, VirtualFindQuery, VirtualList,
        VirtualListController, VirtualListControllerConfig, sticky_specs_from_indices,
        use_recycled_find_highlights, use_virtual_find_highlights,
    };

    const NO_OVERSCAN: OverscanConfig = OverscanConfig {
        base_px16: Px16::ZERO,
        trailing_px16: Px16::ZERO,
        max_leading_px16: Px16::ZERO,
        lookahead_secs: 0.0,
    };

    struct Harness {
        surface: ReactiveSurface,
        backend: HeadlessBackend,
        frame_id: FrameId,
        ts_us: u64,
        layout_buf: EventBatchBuf,
    }

    impl Harness {
        fn new<V: View + 'static>(
            width: f32,
            height: f32,
            root: impl FnOnce() -> V + 'static,
        ) -> Self {
            let mut backend = HeadlessBackend::new();
            backend.set_viewport(
                SurfaceId::ROOT,
                Viewport {
                    width,
                    height,
                    scale_factor: 1.0,
                },
            );
            let mut h = Self {
                surface: ReactiveSurface::new(SurfaceId::ROOT, root),
                backend,
                frame_id: FrameId::ZERO,
                ts_us: 16_000,
                layout_buf: EventBatchBuf::new(),
            };
            h.render();
            h.pump_layout(4);
            h
        }

        fn render(&mut self) {
            self.frame_id = self.frame_id.next();
            self.surface
                .commit_to(self.frame_id, &mut self.backend)
                .expect("commit_to succeeded");
        }

        fn pump_layout(&mut self, max_passes: usize) {
            for _ in 0..max_passes {
                self.ts_us += 16_000;
                self.layout_buf.clear();
                let pushed = self.backend.scene_mut().push_changed_layout_events(
                    self.surface.store(),
                    self.surface.last_changes(),
                    SurfaceId::ROOT,
                    TimestampUs(self.ts_us),
                    &mut self.layout_buf,
                );
                if pushed == 0 {
                    break;
                }
                let dirty = self.surface.dispatch_events(self.layout_buf.as_validated());
                if dirty || self.surface.has_dirty_work() {
                    self.render();
                } else {
                    break;
                }
            }
        }

        fn tick_ms(&mut self, dt_ms: u64) {
            self.ts_us += dt_ms * 1_000;
            let now_ms = self.ts_us / 1_000;
            let _ = self.surface.tick(now_ms);
            self.render();
        }

        fn dispatch_key(&mut self, node: NodeId, key: &str, flags: EventFlags) {
            self.dispatch_key_with_code(node, key, 0, flags);
        }

        fn dispatch_key_with_code(
            &mut self,
            node: NodeId,
            key: &str,
            key_code: u32,
            flags: EventFlags,
        ) {
            self.ts_us += 16_000;
            let mut buf = EventBatchBuf::new();
            buf.push_key_down(KeyEventInput {
                surface: SurfaceId::ROOT,
                node,
                timestamp: TimestampUs(self.ts_us),
                key_code,
                key,
                code: key,
                flags,
            });
            let _ = self.surface.dispatch_events(buf.as_validated());
            self.render();
        }

        fn find(&self, tid: &str) -> NodeId {
            let found = self.surface.store().find_by_test_id(tid);
            assert!(found.is_some(), "missing test_id '{tid}'");
            found.expect("test_id verified present")
        }

        fn text_of(&self, node: NodeId) -> String {
            subtree_text(self.surface.store(), node, TextScope::All)
        }
    }

    #[test]
    fn offscreen_match_scroll_into_view_and_wrap_around_on_10k_list() {
        let list_slot: Rc<Cell<Option<VirtualListController>>> = Rc::default();
        let find_slot: Rc<Cell<Option<VirtualFindController>>> = Rc::default();
        let (lc, fc) = (Rc::clone(&list_slot), Rc::clone(&find_slot));

        let mut h = Harness::new(400.0, 400.0, move || {
            let list = VirtualListController::new(VirtualListControllerConfig {
                item_count: 10_000,
                fixed_item_size: Some(40.0),
                overscan: NO_OVERSCAN,
                row_content: RowContent::Exact,
                ..VirtualListControllerConfig::default()
            });
            let find = VirtualFindController::with_extractor(list, |idx| match idx {
                5 => std::borrow::Cow::Borrowed("alpha target row"),
                4_200 => std::borrow::Cow::Borrowed("middle TARGET offscreen"),
                9_800 => std::borrow::Cow::Borrowed("deep Target near end"),
                _ => std::borrow::Cow::Borrowed("plain row"),
            });
            find.set_reduced_motion_override(Some(true));
            lc.set(Some(list));
            fc.set(Some(find));
            VirtualList::builder()
                .controller(list)
                .viewport_override(400.0)
                .test_id("find-list")
                .render_item(|idx: usize| Text(format!("Row {idx}")).into_any_view())
                .build()
        });

        let list = list_slot.get().expect("list");
        let find = find_slot.get().expect("find");

        h.surface.in_root_scope(|| {
            find.set_query(VirtualFindQuery::with_options(
                "target",
                VirtualFindOptions::default().chunk_size(0),
            ));
        });
        h.render();

        h.surface.in_root_scope(|| {
            assert_eq!(find.match_count(), 3);
            assert_eq!(find.active_index().get(), Some(0));
            assert_eq!(find.active_match().map(|m| m.item_index), Some(5));
            assert!(list.visible_range().get().contains(&5));

            // Jump to offscreen row 4,200.
            let m1 = find.next_match().expect("second match");
            assert_eq!(m1.item_index, 4_200);
            assert!(list.visible_range().get().contains(&4_200));

            // Jump to deep offscreen row 9,800.
            let m2 = find.next_match().expect("third match");
            assert_eq!(m2.item_index, 9_800);
            assert!(list.visible_range().get().contains(&9_800));

            // Wrap forward back to row 5.
            let wrapped = find.next_match().expect("wrapped match");
            assert_eq!(wrapped.item_index, 5);
            assert_eq!(find.active_index().get(), Some(0));

            // Wrap backward back to row 9,800.
            let prev = find.prev_match().expect("prev wrapped");
            assert_eq!(prev.item_index, 9_800);
            assert_eq!(find.active_index().get(), Some(2));
        });
    }

    #[test]
    fn pinned_sticky_header_clearance_push_and_stack() {
        // 1. StickyMode::Push with 60px header at index 0.
        let list_slot: Rc<Cell<Option<VirtualListController>>> = Rc::default();
        let find_slot: Rc<Cell<Option<VirtualFindController>>> = Rc::default();
        let (lc, fc) = (Rc::clone(&list_slot), Rc::clone(&find_slot));

        let mut h = Harness::new(400.0, 400.0, move || {
            let list = VirtualListController::new(VirtualListControllerConfig {
                item_count: 100,
                overscan: NO_OVERSCAN,
                sticky_mode: StickyMode::Push,
                row_content: RowContent::Exact,
                ..VirtualListControllerConfig::default()
            });
            let find = VirtualFindController::with_extractor(list, |idx| {
                if idx == 25 {
                    std::borrow::Cow::Borrowed("pinned-clearance-hit")
                } else {
                    std::borrow::Cow::Borrowed("other")
                }
            });
            find.set_reduced_motion_override(Some(true));
            lc.set(Some(list));
            fc.set(Some(find));
            VirtualList::builder()
                .controller(list)
                .viewport_override(400.0)
                .get_item_size(|idx: usize| if idx == 0 { 60.0 } else { 40.0 })
                .sticky_headers(sticky_specs_from_indices(&[0]))
                .render_sticky_header(|_| Node::new().into_any_view())
                .render_item(|idx: usize| Text(format!("r{idx}")).into_any_view())
                .build()
        });

        let list = list_slot.get().expect("list");
        let find = find_slot.get().expect("find");
        h.surface.in_root_scope(|| {
            find.set_query(VirtualFindQuery::with_options(
                "pinned-clearance-hit",
                VirtualFindOptions::default()
                    .scroll_align(ScrollAlign::Start)
                    .chunk_size(0),
            ));
        });
        h.render();
        // Item 25 natural offset = 60 + 24 * 40 = 1020. With 60px pinned header at top,
        // scroll_offset must be 1020 - 60 = 960 so item 25 renders at visual Y = 60px (not under header!).
        let off = h.surface.in_root_scope(|| list.scroll_offset().get());
        assert!(
            (off - 960.0).abs() <= 0.5,
            "expected Push sticky clearance scroll_offset=960.0, got {off}"
        );

        // 2. StickyMode::Stack { max_depth: 2 } with level-0 (50px) + level-1 (40px) = 90px cover.
        let list2_slot: Rc<Cell<Option<VirtualListController>>> = Rc::default();
        let find2_slot: Rc<Cell<Option<VirtualFindController>>> = Rc::default();
        let (lc2, fc2) = (Rc::clone(&list2_slot), Rc::clone(&find2_slot));
        let mut h2 = Harness::new(400.0, 400.0, move || {
            let list = VirtualListController::new(VirtualListControllerConfig {
                item_count: 100,
                overscan: NO_OVERSCAN,
                sticky_mode: StickyMode::Stack { max_depth: 2 },
                row_content: RowContent::Exact,
                ..VirtualListControllerConfig::default()
            });
            let find = VirtualFindController::with_extractor(list, |idx| {
                if idx == 30 {
                    std::borrow::Cow::Borrowed("stacked-hit")
                } else {
                    std::borrow::Cow::Borrowed("other")
                }
            });
            find.set_reduced_motion_override(Some(true));
            lc2.set(Some(list));
            fc2.set(Some(find));
            let specs: std::sync::Arc<[StickySpec]> = std::sync::Arc::from([
                StickySpec { index: 0, level: 0 },
                StickySpec { index: 5, level: 1 },
            ]);
            VirtualList::builder()
                .controller(list)
                .viewport_override(400.0)
                .get_item_size(|idx: usize| match idx {
                    0 => 50.0,
                    5 => 40.0,
                    _ => 40.0,
                })
                .sticky_headers(specs)
                .render_sticky_header(|_| Node::new().into_any_view())
                .render_item(|idx: usize| Text(format!("r{idx}")).into_any_view())
                .build()
        });
        let list2 = list2_slot.get().expect("list2");
        let find2 = find2_slot.get().expect("find2");
        h2.surface.in_root_scope(|| {
            find2.set_query(VirtualFindQuery::with_options(
                "stacked-hit",
                VirtualFindOptions::default()
                    .scroll_align(ScrollAlign::Start)
                    .chunk_size(0),
            ));
        });
        h2.render();
        // Item 30 natural offset = 50 + 29 * 40 = 1210. Stacked headers cover 50 + 40 = 90px.
        // Scroll offset must be 1210 - 90 = 1120.
        let off2 = h2.surface.in_root_scope(|| list2.scroll_offset().get());
        assert!(
            (off2 - 1120.0).abs() <= 0.5,
            "expected Stack sticky clearance scroll_offset=1120.0, got {off2}"
        );
    }

    #[test]
    fn recycled_slots_reflect_highlights_without_stale_bleed() {
        let list_slot: Rc<Cell<Option<VirtualListController>>> = Rc::default();
        let find_slot: Rc<Cell<Option<VirtualFindController>>> = Rc::default();
        let (lc, fc) = (Rc::clone(&list_slot), Rc::clone(&find_slot));

        let mut h = Harness::new(400.0, 200.0, move || {
            let list = VirtualListController::new(VirtualListControllerConfig {
                item_count: 200,
                fixed_item_size: Some(40.0),
                overscan: NO_OVERSCAN,
                row_content: RowContent::Exact,
                ..VirtualListControllerConfig::default()
            });
            let find = VirtualFindController::with_extractor(list, |idx| match idx {
                2 => std::borrow::Cow::Borrowed("row 2 needle"),
                4 => std::borrow::Cow::Borrowed("row 4 needle"),
                80 => std::borrow::Cow::Borrowed("needle and needle"),
                82 => std::borrow::Cow::Borrowed("row 82 needle"),
                _ => std::borrow::Cow::Borrowed("plain item"),
            });
            find.set_reduced_motion_override(Some(true));
            lc.set(Some(list));
            fc.set(Some(find));

            VirtualList::builder()
                .controller(list)
                .viewport_override(200.0)
                .test_id("recycled-find")
                .render_recycled_item(move |slot: RecycledSlot| {
                    let hl = use_recycled_find_highlights(find, slot);
                    Text(move || {
                        if !slot.active.get() {
                            return String::from("POOLED");
                        }
                        let idx = slot.index.get();
                        let h = hl.get();
                        format!("idx={idx}:hits={}:active={:?}", h.matches.len(), h.active_local_index)
                    })
                    .into_any_view()
                })
                .build()
        });

        let list = list_slot.get().expect("list");
        let find = find_slot.get().expect("find");

        h.surface.in_root_scope(|| {
            find.set_query(VirtualFindQuery::with_options(
                "needle",
                VirtualFindOptions::default().chunk_size(0),
            ));
        });
        h.render();

        let collect_active_slot_texts = |h: &Harness| -> Vec<String> {
            let slots = h.surface.in_root_scope(|| list.active_slots());
            slots
                .iter()
                .map(|s| {
                    let node = h.find(&format!("recycled-find-slot-{}", s.slot_id.raw()));
                    h.text_of(node)
                })
                .collect()
        };

        let texts = collect_active_slot_texts(&h);
        assert!(texts.iter().any(|t| t == "idx=2:hits=1:active=Some(0)"), "got {texts:?}");
        assert!(texts.iter().any(|t| t == "idx=4:hits=1:active=None"), "got {texts:?}");
        assert!(texts.iter().any(|t| t == "idx=3:hits=0:active=None"), "got {texts:?}");

        // Move active match to row 4 -> row 2 drops active emphasis, row 4 gains it.
        h.surface.in_root_scope(|| {
            let _ = find.next_match();
        });
        h.render();
        let texts = collect_active_slot_texts(&h);
        assert!(texts.iter().any(|t| t == "idx=2:hits=1:active=None"), "got {texts:?}");
        assert!(texts.iter().any(|t| t == "idx=4:hits=1:active=Some(0)"), "got {texts:?}");

        // Jump far offscreen to row 80 (1st occurrence) -> physical slots recycle from 0..5 to ~78..83!
        h.surface.in_root_scope(|| {
            let _ = find.next_match();
        });
        h.render();
        let texts = collect_active_slot_texts(&h);
        assert!(texts.iter().any(|t| t == "idx=80:hits=2:active=Some(0)"), "got {texts:?}");
        assert!(texts.iter().any(|t| t == "idx=82:hits=1:active=None"), "got {texts:?}");
        assert!(texts.iter().any(|t| t == "idx=81:hits=0:active=None"), "got {texts:?}");
        // Verify ZERO stale highlight bleed onto unmatched recycled rows!
        for t in &texts {
            if !t.starts_with("idx=80:") && !t.starts_with("idx=82:") {
                assert!(
                    t.ends_with(":hits=0:active=None"),
                    "stale highlight bleed on recycled slot: {t}"
                );
            }
        }

        // Next match moves to 2nd occurrence within the SAME row 80!
        h.surface.in_root_scope(|| {
            let _ = find.next_match();
        });
        h.render();
        let texts = collect_active_slot_texts(&h);
        assert!(texts.iter().any(|t| t == "idx=80:hits=2:active=Some(1)"), "got {texts:?}");
    }

    #[test]
    fn list_shrink_and_reorder_via_replace_items_reindexes_safely() {
        let rows_data: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(
            (0..100)
                .map(|i| {
                    if i == 10 || i == 90 {
                        format!("match row {i}")
                    } else {
                        format!("plain {i}")
                    }
                })
                .collect(),
        ));
        let rows_for_find = Rc::clone(&rows_data);
        let list_slot: Rc<Cell<Option<VirtualListController>>> = Rc::default();
        let find_slot: Rc<Cell<Option<VirtualFindController>>> = Rc::default();
        let (lc, fc) = (Rc::clone(&list_slot), Rc::clone(&find_slot));

        let mut h = Harness::new(400.0, 400.0, move || {
            let list = VirtualListController::new(VirtualListControllerConfig {
                item_count: 100,
                fixed_item_size: Some(40.0),
                ..VirtualListControllerConfig::default()
            });
            let find = VirtualFindController::with_visitor(list, move |idx, visit| {
                if let Some(text) = rows_for_find.borrow().get(idx) {
                    visit(text.as_str());
                }
            });
            find.set_reduced_motion_override(Some(true));
            lc.set(Some(list));
            fc.set(Some(find));
            VirtualList::builder()
                .controller(list)
                .viewport_override(400.0)
                .render_item(|idx: usize| Text(format!("r{idx}")).into_any_view())
                .build()
        });

        let list = list_slot.get().expect("list");
        let find = find_slot.get().expect("find");

        h.surface.in_root_scope(|| {
            find.set_query(VirtualFindQuery::with_options(
                "match",
                VirtualFindOptions::default().chunk_size(0),
            ));
            let _ = find.jump_to_match(1); // active on item 90
            assert_eq!(find.active_match().map(|m| m.item_index), Some(90));
        });
        h.render();

        // 1. Shrink from 100 -> 20 items (item 90 vanishes!).
        {
            let mut v = rows_data.borrow_mut();
            v.truncate(20);
        }
        h.surface.in_root_scope(|| {
            list.replace_items(20);
        });
        h.render();
        h.surface.in_root_scope(|| {
            assert_eq!(find.match_count(), 1);
            assert_eq!(find.active_index().get(), Some(0));
            assert_eq!(find.active_match().map(|m| m.item_index), Some(10));
            for m in find.matches().get().iter() {
                assert!(m.item_index < 20, "out-of-bounds match leaked after shrink");
            }
        });

        // 2. Same-count reorder (20 -> 20): match moves from index 10 to index 3!
        {
            let mut v = rows_data.borrow_mut();
            v[10] = "plain moved".to_owned();
            v[3] = "match reordered".to_owned();
        }
        h.surface.in_root_scope(|| {
            list.replace_items(20);
        });
        h.render();
        h.surface.in_root_scope(|| {
            assert_eq!(find.match_count(), 1);
            assert_eq!(find.active_match().map(|m| m.item_index), Some(3));
        });

        // 3. Empty list (20 -> 0).
        rows_data.borrow_mut().clear();
        h.surface.in_root_scope(|| {
            list.replace_items(0);
        });
        h.render();
        h.surface.in_root_scope(|| {
            assert_eq!(find.match_count(), 0);
            assert_eq!(find.active_index().get(), None);
            assert!(find.next_match().is_none());
        });
    }

    #[test]
    fn keyboard_shortcuts_and_focus_restoration_on_escape() {
        let find_slot: Rc<Cell<Option<VirtualFindController>>> = Rc::default();
        let fc = Rc::clone(&find_slot);

        let mut h = Harness::new(400.0, 400.0, move || {
            let list = VirtualListController::new(VirtualListControllerConfig {
                item_count: 50,
                fixed_item_size: Some(40.0),
                ..VirtualListControllerConfig::default()
            });
            let find = VirtualFindController::with_extractor(list, |idx| {
                if idx == 2 || idx == 20 || idx == 40 {
                    std::borrow::Cow::Borrowed("hit")
                } else {
                    std::borrow::Cow::Borrowed("nope")
                }
            });
            find.set_reduced_motion_override(Some(true));
            fc.set(Some(find));
            Node::new()
                .test_id("find-shell")
                .with(find.key_shortcuts())
                .child(Node::new().test_id("find-input").with(find.focus_input_modifier()))
                .child(
                    VirtualList::builder()
                        .controller(list)
                        .viewport_override(400.0)
                        .render_item(|idx: usize| Text(format!("r{idx}")).into_any_view())
                        .build(),
                )
        });

        let find = find_slot.get().expect("find");
        let shell = h.find("find-shell");
        let input = h.find("find-input");

        assert!(!h.surface.in_root_scope(|| find.is_open().get()));

        // Cmd+F opens find and requests focus on find input.
        h.dispatch_key(shell, "f", EventFlags::MOD_META);
        assert!(h.surface.in_root_scope(|| find.is_open().get()));
        let input_focus = h
            .surface
            .store()
            .try_row::<Interaction>(input)
            .map(|r| r.focus_request());
        assert_eq!(input_focus, Some(FocusRequestToken::A));

        h.surface.in_root_scope(|| {
            find.set_query(VirtualFindQuery::with_options(
                "hit",
                VirtualFindOptions::default().chunk_size(0),
            ));
        });
        h.render();
        assert_eq!(h.surface.in_root_scope(|| find.active_index().get()), Some(0));

        // Enter -> 1, F3 -> 2, Shift+Enter -> 1, Shift+F3 -> 0.
        h.dispatch_key(shell, "Enter", EventFlags::EMPTY);
        assert_eq!(h.surface.in_root_scope(|| find.active_index().get()), Some(1));
        h.dispatch_key(shell, "F3", EventFlags::EMPTY);
        assert_eq!(h.surface.in_root_scope(|| find.active_index().get()), Some(2));
        h.dispatch_key(shell, "Enter", EventFlags::MOD_SHIFT);
        assert_eq!(h.surface.in_root_scope(|| find.active_index().get()), Some(1));
        h.dispatch_key(shell, "F3", EventFlags::MOD_SHIFT);
        assert_eq!(h.surface.in_root_scope(|| find.active_index().get()), Some(0));

        // IME composing Escape must be ignored.
        h.dispatch_key(shell, "Escape", EventFlags::COMPOSING);
        assert!(h.surface.in_root_scope(|| find.is_open().get()));

        // Real Escape closes find and restores focus onto shell via FocusRequestToken.
        h.dispatch_key(shell, "Escape", EventFlags::EMPTY);
        assert!(!h.surface.in_root_scope(|| find.is_open().get()));
        let restored = h
            .surface
            .store()
            .try_row::<Interaction>(shell)
            .map(|r| r.focus_request());
        assert_eq!(restored, Some(FocusRequestToken::A));

        // Ctrl+F also opens find and cycles focus token.
        h.dispatch_key(shell, "F", EventFlags::MOD_CTRL);
        assert!(h.surface.in_root_scope(|| find.is_open().get()));
        let input_focus2 = h
            .surface
            .store()
            .try_row::<Interaction>(input)
            .map(|r| r.focus_request());
        assert_eq!(input_focus2, Some(FocusRequestToken::B));
    }

    #[test]
    fn smooth_scroll_eases_when_motion_enabled_and_snaps_under_reduced_motion() {
        let list_slot: Rc<Cell<Option<VirtualListController>>> = Rc::default();
        let find_slot: Rc<Cell<Option<VirtualFindController>>> = Rc::default();
        let (lc, fc) = (Rc::clone(&list_slot), Rc::clone(&find_slot));

        let mut h = Harness::new(400.0, 400.0, move || {
            let list = VirtualListController::new(VirtualListControllerConfig {
                item_count: 500,
                fixed_item_size: Some(40.0),
                ..VirtualListControllerConfig::default()
            });
            let find = VirtualFindController::with_extractor(list, |idx| {
                if idx == 30 || idx == 200 {
                    std::borrow::Cow::Borrowed("motion-hit")
                } else {
                    std::borrow::Cow::Borrowed("other")
                }
            });
            find.set_reduced_motion_override(Some(false));
            lc.set(Some(list));
            fc.set(Some(find));
            VirtualList::builder()
                .controller(list)
                .viewport_override(400.0)
                .nv_style(TypedStyle::new().width_px(400.0).height_px(400.0))
                .render_item(|idx: usize| Text(format!("r{idx}")).into_any_view())
                .build()
        });

        let list = list_slot.get().expect("list");
        let find = find_slot.get().expect("find");

        // Start smooth jump to item 30 (Start offset = 1200, Center offset = 1200 + 20 - 200 = 1020).
        h.surface.in_root_scope(|| {
            find.set_query(VirtualFindQuery::with_options(
                "motion-hit",
                VirtualFindOptions::default()
                    .scroll_align(ScrollAlign::Start)
                    .smooth_scroll(true)
                    .chunk_size(0),
            ));
        });
        h.render();
        assert!(h.surface.in_root_scope(|| find.is_smooth_scrolling().get()));

        // Mid-animation ticks should move progressively toward 1200.0.
        h.tick_ms(16); // first frame (dt=0)
        h.tick_ms(60); // 60ms elapsed
        let mid_off = h.surface.in_root_scope(|| list.scroll_offset().get());
        assert!(
            mid_off > 0.0 && mid_off < 1200.0,
            "expected smooth intermediate scroll offset in (0, 1200), got {mid_off}"
        );

        // Finish animation (>180ms total).
        for _ in 0..8 {
            h.tick_ms(40);
        }
        assert!(!h.surface.in_root_scope(|| find.is_smooth_scrolling().get()));
        let settled = h.surface.in_root_scope(|| list.scroll_offset().get());
        assert!(
            (settled - 1200.0).abs() <= 1.0,
            "expected settled offset 1200.0, got {settled}"
        );

        // Enabling reduced motion snaps immediately to item 200 (offset 8000.0) in 0 ticks!
        h.surface.in_root_scope(|| {
            find.set_reduced_motion_override(Some(true));
            let _ = find.next_match();
        });
        h.render();
        assert!(!h.surface.in_root_scope(|| find.is_smooth_scrolling().get()));
        let snapped = h.surface.in_root_scope(|| list.scroll_offset().get());
        assert!(
            (snapped - 8000.0).abs() <= 1.0,
            "reduced motion must jump instantaneously to 8000.0, got {snapped}"
        );
    }

    #[test]
    fn reactive_signal_source_is_unused_warning_free_check() {
        // Verify LocalSignal integration works seamlessly with with_visitor.
        let mut h = Harness::new(200.0, 200.0, || {
            let items = LocalSignal::new(vec!["hello".to_owned(), "world".to_owned()]);
            let list = VirtualListController::with_count(2);
            let find = VirtualFindController::with_visitor(list, move |idx, visit| {
                untrack(|| {
                    items.with(|v| {
                        if let Some(s) = v.get(idx) {
                            visit(s.as_str());
                        }
                    });
                });
            });
            find.set_reduced_motion_override(Some(true));
            find.set_query_text("world");
            assert_eq!(untrack(|| find.match_count()), 1);
            Node::new()
        });
        h.render();
    }

    #[test]
    fn disposed_scope_controller_hooks_and_keyboard_never_panic() {
        let show_find_slot: Rc<Cell<Option<LocalSignal<bool>>>> = Rc::default();
        let show_list_slot: Rc<Cell<Option<LocalSignal<bool>>>> = Rc::default();
        let find_slot: Rc<Cell<Option<VirtualFindController>>> = Rc::default();
        let list_slot: Rc<Cell<Option<VirtualListController>>> = Rc::default();
        let hl_slot: Rc<Cell<Option<nativeview_reactive::Memo<nativeview_virtual_list::ItemFindHighlights>>>> =
            Rc::default();
        let (sf, sl, fs, ls, hs) = (
            Rc::clone(&show_find_slot),
            Rc::clone(&show_list_slot),
            Rc::clone(&find_slot),
            Rc::clone(&list_slot),
            Rc::clone(&hl_slot),
        );

        let mut h = Harness::new(400.0, 400.0, move || {
            let show_find = LocalSignal::new(true);
            let show_list = LocalSignal::new(true);
            sf.set(Some(show_find));
            sl.set(Some(show_list));
            let outer_list = VirtualListController::with_count(20);

            Node::new()
                .child(Show::new(
                    move || show_find.get(),
                    move || {
                        let find = VirtualFindController::with_extractor(outer_list, |i| {
                            if i == 3 {
                                std::borrow::Cow::Borrowed("needle")
                            } else {
                                std::borrow::Cow::Borrowed("other")
                            }
                        });
                        find.set_reduced_motion_override(Some(true));
                        find.set_query_text("needle");
                        let hl = use_virtual_find_highlights(find, 3usize);
                        fs.set(Some(find));
                        hs.set(Some(hl));
                        Node::new()
                            .test_id("disposable-find-shell")
                            .with(find.key_shortcuts())
                            .with(find.focus_input_modifier())
                            .into_any_view()
                    },
                ))
                .child(Show::new(
                    move || show_list.get(),
                    move || {
                        let inner_list = VirtualListController::with_count(10);
                        ls.set(Some(inner_list));
                        Node::new().into_any_view()
                    },
                ))
        });

        let show_find = show_find_slot.get().expect("show_find");
        let show_list = show_list_slot.get().expect("show_list");
        let find = find_slot.get().expect("find");
        let inner_list = list_slot.get().expect("inner_list");
        let hl = hl_slot.get().expect("hl");

        // Dispose `find`'s child scope and call every method -> zero panics, clean defaults.
        h.surface.in_root_scope(|| show_find.set(false));
        h.render();
        h.surface.in_root_scope(|| {
            let _ = find.list();
            assert_eq!(find.match_count(), 0);
            assert!(find.active_match().is_none());
            assert_eq!(find.with_matches_for_item(3, <[nativeview_virtual_list::VirtualFindMatch]>::len), 0);
            assert!(find.matches_for_item(3).is_empty());
            assert!(find.highlights_for_item(3).is_empty());
            assert!(hl.try_read().is_err());
            find.open();
            find.close();
            find.set_query_text("needle");
            find.set_options(VirtualFindOptions::default());
            find.clear();
            find.reindex();
            assert!(!find.step_search());
            find.finish_search();
            assert!(find.next_match().is_none());
            assert!(find.prev_match().is_none());
            assert!(find.jump_to_match(0).is_none());
            find.set_reduced_motion_override(Some(true));
        });

        // Dispose `inner_list`'s child scope while a `VirtualFindController` bound to it survives.
        let orphan_find: Rc<Cell<Option<VirtualFindController>>> = Rc::default();
        let of = Rc::clone(&orphan_find);
        h.surface.in_root_scope(|| {
            let f = VirtualFindController::with_extractor(inner_list, |_| {
                std::borrow::Cow::Borrowed("needle")
            });
            of.set(Some(f));
            show_list.set(false);
        });
        h.render();
        let orphan = orphan_find.get().expect("orphan_find");
        h.surface.in_root_scope(|| {
            orphan.set_query_text("needle");
            assert_eq!(orphan.match_count(), 0);
            assert!(orphan.next_match().is_none());
            inner_list.scroll_to_index(0, ScrollAlign::Start);
            inner_list.scroll_to_offset(100.0);
            inner_list.set_user_scroll_state(UserScrollState::Idle);
            assert_eq!(inner_list.user_scroll_state(), UserScrollState::Idle);
        });
    }

    #[test]
    fn chunked_search_scrolls_to_first_match_in_later_chunk() {
        let list_slot: Rc<Cell<Option<VirtualListController>>> = Rc::default();
        let find_slot: Rc<Cell<Option<VirtualFindController>>> = Rc::default();
        let (lc, fc) = (Rc::clone(&list_slot), Rc::clone(&find_slot));

        let mut h = Harness::new(400.0, 400.0, move || {
            let list = VirtualListController::new(VirtualListControllerConfig {
                item_count: 5_000,
                fixed_item_size: Some(40.0),
                overscan: NO_OVERSCAN,
                row_content: RowContent::Exact,
                ..VirtualListControllerConfig::default()
            });
            let find = VirtualFindController::with_extractor(list, |idx| {
                if idx == 4_200 {
                    std::borrow::Cow::Borrowed("deep-chunk-needle")
                } else {
                    std::borrow::Cow::Borrowed("ordinary row")
                }
            });
            find.set_reduced_motion_override(Some(true));
            lc.set(Some(list));
            fc.set(Some(find));
            VirtualList::builder()
                .controller(list)
                .viewport_override(400.0)
                .render_item(|idx: usize| Text(format!("Row {idx}")).into_any_view())
                .build()
        });

        let list = list_slot.get().expect("list");
        let find = find_slot.get().expect("find");

        // Default chunk_size = 2_048: chunk 1 scans 0..2048 (0 hits), chunk 2 scans 2048..4096,
        // chunk 3 scans 4096..5000 -> finds row 4_200 and MUST auto-scroll row 4_200 into view!
        h.surface.in_root_scope(|| {
            find.set_query(VirtualFindQuery::new("deep-chunk-needle"));
            assert_eq!(find.match_count(), 0);
            assert!(find.status().get().is_searching);
            assert!(list.visible_range().get().contains(&0));
        });
        h.render();

        h.surface.in_root_scope(|| {
            assert!(find.step_search(), "chunk 2 still has rows remaining");
            assert_eq!(find.match_count(), 0);
            assert!(!find.step_search(), "chunk 3 finishes search");
            assert_eq!(find.match_count(), 1);
            assert_eq!(find.active_match().map(|m| m.item_index), Some(4_200));
            assert!(
                list.visible_range().get().contains(&4_200),
                "chunk 3 discovery must auto-scroll row 4_200 into visible_range, got {:?}",
                list.visible_range().get()
            );
        });
    }

    #[test]
    fn smooth_find_scroll_overrides_flinging_state() {
        let list_slot: Rc<Cell<Option<VirtualListController>>> = Rc::default();
        let find_slot: Rc<Cell<Option<VirtualFindController>>> = Rc::default();
        let (lc, fc) = (Rc::clone(&list_slot), Rc::clone(&find_slot));

        let mut h = Harness::new(400.0, 400.0, move || {
            let list = VirtualListController::new(VirtualListControllerConfig {
                item_count: 500,
                fixed_item_size: Some(40.0),
                ..VirtualListControllerConfig::default()
            });
            let find = VirtualFindController::with_extractor(list, |idx| {
                if idx == 40 {
                    std::borrow::Cow::Borrowed("fling-target")
                } else {
                    std::borrow::Cow::Borrowed("plain")
                }
            });
            find.set_reduced_motion_override(Some(false));
            lc.set(Some(list));
            fc.set(Some(find));
            VirtualList::builder()
                .controller(list)
                .viewport_override(400.0)
                .render_item(|idx: usize| Text(format!("r{idx}")).into_any_view())
                .build()
        });

        let list = list_slot.get().expect("list");
        let find = find_slot.get().expect("find");

        h.surface.in_root_scope(|| {
            list.set_user_scroll_state(UserScrollState::Flinging);
            find.set_query(VirtualFindQuery::with_options(
                "fling-target",
                VirtualFindOptions::default()
                    .scroll_align(ScrollAlign::Start)
                    .smooth_scroll(true)
                    .chunk_size(0),
            ));
            assert_eq!(list.user_scroll_state(), UserScrollState::Idle);
            assert!(find.is_smooth_scrolling().get());
        });
        h.render();
        h.tick_ms(16);
        h.tick_ms(60);
        let mid = h.surface.in_root_scope(|| list.scroll_offset().get());
        assert!(mid > 0.0, "smooth scroll must not abort on frame 1 after Flinging, got {mid}");
        for _ in 0..8 {
            h.tick_ms(40);
        }
        let settled = h.surface.in_root_scope(|| list.scroll_offset().get());
        assert!(
            (settled - 1600.0).abs() <= 1.0,
            "expected settled offset 1600.0, got {settled}"
        );
    }

    #[test]
    fn keyboard_guards_ime_interactive_control_and_modified_escape() {
        let find_slot: Rc<Cell<Option<VirtualFindController>>> = Rc::default();
        let fc = Rc::clone(&find_slot);

        let mut h = Harness::new(400.0, 400.0, move || {
            let list = VirtualListController::with_count(20);
            let find = VirtualFindController::with_extractor(list, |idx| {
                if idx == 1 || idx == 5 {
                    std::borrow::Cow::Borrowed("hit")
                } else {
                    std::borrow::Cow::Borrowed("nope")
                }
            });
            find.set_reduced_motion_override(Some(true));
            fc.set(Some(find));
            Node::new().test_id("shell").with(find.key_shortcuts())
        });

        let find = find_slot.get().expect("find");
        let shell = h.find("shell");
        h.surface.in_root_scope(|| {
            find.open();
            find.set_query(VirtualFindQuery::with_options(
                "hit",
                VirtualFindOptions::default().chunk_size(0),
            ));
            assert_eq!(find.active_index().get(), Some(0));
        });
        h.render();

        // Full IME guards: key_code 229, "Process", "Dead" must never navigate or close.
        h.dispatch_key_with_code(shell, "Enter", 229, EventFlags::EMPTY);
        h.dispatch_key_with_code(shell, "Process", 0, EventFlags::EMPTY);
        h.dispatch_key_with_code(shell, "Dead", 0, EventFlags::EMPTY);
        assert_eq!(h.surface.in_root_scope(|| find.active_index().get()), Some(0));

        // Enter on IN_INTERACTIVE_CONTROL yields (does NOT advance), while F3 still advances!
        h.dispatch_key(shell, "Enter", EventFlags::IN_INTERACTIVE_CONTROL);
        assert_eq!(h.surface.in_root_scope(|| find.active_index().get()), Some(0));
        h.dispatch_key(shell, "F3", EventFlags::IN_INTERACTIVE_CONTROL);
        assert_eq!(h.surface.in_root_scope(|| find.active_index().get()), Some(1));

        // Modified Escape (Shift+Escape, Cmd+Escape, Alt+Escape) must NOT close find.
        h.dispatch_key(shell, "Escape", EventFlags::MOD_SHIFT);
        h.dispatch_key(shell, "Escape", EventFlags::MOD_META);
        h.dispatch_key(shell, "Escape", EventFlags::MOD_ALT);
        assert!(h.surface.in_root_scope(|| find.is_open().get()));

        // Plain Escape closes find cleanly.
        h.dispatch_key(shell, "Escape", EventFlags::EMPTY);
        assert!(!h.surface.in_root_scope(|| find.is_open().get()));
    }

    #[test]
    fn close_cancels_in_progress_search_status() {
        let find_slot: Rc<Cell<Option<VirtualFindController>>> = Rc::default();
        let fc = Rc::clone(&find_slot);

        let h = Harness::new(400.0, 400.0, move || {
            let list = VirtualListController::with_count(5_000);
            let find = VirtualFindController::with_extractor(list, |_| {
                std::borrow::Cow::Borrowed("plain")
            });
            find.set_reduced_motion_override(Some(true));
            fc.set(Some(find));
            Node::new()
        });

        let find = find_slot.get().expect("find");
        h.surface.in_root_scope(|| {
            find.open();
            find.set_query(VirtualFindQuery::with_options(
                "needle",
                VirtualFindOptions::default().chunk_size(500),
            ));
            assert!(find.status().get().is_searching);
            find.close();
            assert!(
                !find.status().get().is_searching,
                "close() must immediately set status.is_searching = false"
            );
            assert!(!find.step_search(), "cancelled search must not resume");
        });
    }

    #[test]
    fn synchronous_next_match_after_replace_items_reindexes_immediately() {
        let rows_data: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(
            (0..50)
                .map(|i| {
                    if i == 2 || i == 45 {
                        format!("sync-hit {i}")
                    } else {
                        format!("plain {i}")
                    }
                })
                .collect(),
        ));
        let rows_for_find = Rc::clone(&rows_data);
        let list_slot: Rc<Cell<Option<VirtualListController>>> = Rc::default();
        let find_slot: Rc<Cell<Option<VirtualFindController>>> = Rc::default();
        let (lc, fc) = (Rc::clone(&list_slot), Rc::clone(&find_slot));

        let h = Harness::new(400.0, 400.0, move || {
            let list = VirtualListController::with_count(50);
            let find = VirtualFindController::with_visitor(list, move |idx, visit| {
                if let Some(s) = rows_for_find.borrow().get(idx) {
                    visit(s.as_str());
                }
            });
            find.set_reduced_motion_override(Some(true));
            lc.set(Some(list));
            fc.set(Some(find));
            Node::new()
        });

        let list = list_slot.get().expect("list");
        let find = find_slot.get().expect("find");
        h.surface.in_root_scope(|| {
            find.set_query(VirtualFindQuery::with_options(
                "sync-hit",
                VirtualFindOptions::default().chunk_size(0),
            ));
            assert_eq!(find.match_count(), 2);
            assert_eq!(find.active_match().map(|m| m.item_index), Some(2));

            // Shrink dataset and call `next_match()` SYNCHRONOUSLY before any `render()` / effect flush!
            rows_data.borrow_mut().truncate(10);
            rows_data.borrow_mut()[7] = "sync-hit 7".to_owned();
            list.replace_items(10);

            let next = find.next_match().expect("valid reindexed match");
            assert!(
                next.item_index < 10,
                "synchronous next_match must not return stale OOB item_index {}",
                next.item_index
            );
            assert_eq!(next.item_index, 7);
        });
    }
}
