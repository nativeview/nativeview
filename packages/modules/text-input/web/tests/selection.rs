//! Controlled selection sync tests for `nativeview-text-input-web` (`InputSyncTracker` +
//! `TextInputWebSystem` commits): `selection_gen` application and `n -> 0 -> n` re-arming, echo
//! suppression, IME deferral (commit consumes / cancel replays), and the atomic `compositionend`
//! `Change` selection payload.

#![cfg(not(target_arch = "wasm32"))]

nativeview_test_support::install_counting_allocator!();

use nativeview_abi::{EventBatchBuf, SurfaceId, TimestampUs};
use nativeview_backend_web::{WebBackend, WebTableSystem};
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_test_support::alloc::count_allocs;
use nativeview_text_input::{
    text_input_event, text_input_selection, TextInput, TextInputEvent, TextInputEventBufExt,
    TextSelection,
};
use nativeview_text_input_web::{
    web_composition_end, web_composition_start, CompositionEndReplay, ImeCompositionGuard,
    InputSyncTracker, TextInputWebSystem,
};

const NODE: NodeId = NodeId::new(7, 0);

fn new_web() -> (WebBackend, TextInputWebSystem) {
    let mut web = WebBackend::new();
    let sys = TextInputWebSystem::new();
    web.register_table_system(sys.clone());
    (web, sys)
}

/// Controlled `<input>` (plus a sibling control on the same surface) whose value / selection
/// request each commit rewrites.
struct Harness {
    store: NodeStore,
    web: WebBackend,
    sys: TextInputWebSystem,
    inp: NodeId,
    sib: NodeId,
}

impl Harness {
    fn new(value: &str) -> Self {
        let (web, sys) = new_web();
        let mut h = Self {
            store: NodeStore::new(),
            web,
            sys,
            inp: NodeId::ROOT,
            sib: NodeId::ROOT,
        };
        let mut changes = ChangeSet::default();
        let mut tx = h.store.tx();
        h.inp = tx.create();
        h.sib = tx.create();
        tx.set_children(NodeId::ROOT, &[h.inp, h.sib]);
        tx.edit::<TextInput>(h.inp).value(value);
        tx.edit::<TextInput>(h.sib).value(value);
        tx.commit_into(&mut changes);
        h.web.commit(&h.store, &changes).expect("commit");
        h
    }

    fn request(&mut self, value: &str, sel: TextSelection, selection_gen: u32) {
        self.request_on(self.inp, value, sel, selection_gen);
    }

    fn request_on(&mut self, node: NodeId, value: &str, sel: TextSelection, selection_gen: u32) {
        let mut changes = ChangeSet::default();
        let mut tx = self.store.tx();
        tx.edit::<TextInput>(node)
            .value(value)
            .selection_start(sel.anchor)
            .selection_end(sel.focus)
            .selection_gen(selection_gen);
        tx.commit_into(&mut changes);
        self.web.commit(&self.store, &changes).expect("commit");
    }

    fn applied_gen(&self) -> u32 {
        self.sys.lock_sync_tracker().applied_selection_gen(self.inp)
    }

    fn user_selects(&self, sel: TextSelection) -> Option<TextSelection> {
        self.sys.lock_sync_tracker().on_selection_event(self.inp, sel, false)
    }
}

fn events_of(buf: &EventBatchBuf) -> Vec<(TextInputEvent, String, Option<TextSelection>)> {
    buf.as_validated()
        .iter()
        .filter_map(|ev| {
            Some((text_input_event(&ev)?, ev.text().to_owned(), text_input_selection(&ev)))
        })
        .collect()
}

#[test]
fn selection_gen_applies_suppresses_echo_and_only_bumps_reapply() {
    let mut h = Harness::new("a🚀你b");
    // Mid-emoji anchor clamps to the grapheme start.
    h.request("a🚀你b", TextSelection::new(2, 8), 1);
    assert_eq!(h.applied_gen(), 1);
    assert_eq!(h.sys.lock_sync_tracker().last_selection(h.inp), Some(TextSelection::new(1, 8)));
    assert_eq!(h.user_selects(TextSelection::new(1, 8)), None, "echo of the applied selection");
    assert_eq!(h.user_selects(TextSelection::collapsed(5)), Some(TextSelection::collapsed(5)));
    assert_eq!(
        h.sys.lock_sync_tracker().on_selection_event(h.inp, TextSelection::collapsed(9), true),
        None,
        "suppressed while composing"
    );

    let mut t = h.sys.lock_sync_tracker();
    assert!(!t.on_backend_selection_commit(h.inp, TextSelection::collapsed(0), 1, false, false));
    assert!(!t.on_backend_selection_commit(h.inp, TextSelection::new(8, 1), 2, true, false),
        "hydration-deferred controls never take a selection");
    assert!(t.on_backend_selection_commit(h.inp, TextSelection::new(8, 1), 2, false, false));
    assert_eq!(t.on_selection_event(h.inp, TextSelection::new(8, 1), false), None);
    drop(t);

    // Removing the node forgets every baseline.
    let mut t = h.sys.lock_sync_tracker();
    t.remove(h.inp);
    assert_eq!(t.applied_selection_gen(h.inp), 0);
    assert_eq!(t.last_selection(h.inp), None);
}

#[test]
fn selection_gen_one_zero_one_reapplies_after_user_moved_caret() {
    let mut h = Harness::new("hello world");
    h.request("hello world", TextSelection::new(0, 5), 1);
    assert_eq!(h.applied_gen(), 1);
    assert_eq!(h.user_selects(TextSelection::collapsed(11)), Some(TextSelection::collapsed(11)));

    // Request withdrawn: the applied baseline resets instead of sticking at 1.
    h.request("hello world", TextSelection::default(), 0);
    assert_eq!(h.applied_gen(), 0);
    assert_eq!(h.sys.lock_sync_tracker().last_selection(h.inp), Some(TextSelection::collapsed(11)));

    // Same gen 1 again is a new request and must be applied over the user's caret.
    h.request("hello world", TextSelection::new(6, 11), 1);
    assert_eq!(h.applied_gen(), 1);
    assert_eq!(h.sys.lock_sync_tracker().last_selection(h.inp), Some(TextSelection::new(6, 11)));
    assert_eq!(h.user_selects(TextSelection::new(6, 11)), None);

    // Repeating gen 1 does not re-apply (user caret stays authoritative).
    assert_eq!(h.user_selects(TextSelection::collapsed(3)), Some(TextSelection::collapsed(3)));
    h.request("hello world", TextSelection::new(6, 11), 1);
    assert_eq!(h.sys.lock_sync_tracker().last_selection(h.inp), Some(TextSelection::collapsed(3)));

    // A withdrawn request also drops anything deferred while composing.
    let mut t = h.sys.lock_sync_tracker();
    assert!(!t.on_backend_selection_commit(h.inp, TextSelection::collapsed(1), 2, false, true));
    assert!(t.pending_selection(h.inp).is_some());
    assert!(!t.on_backend_selection_commit(h.inp, TextSelection::default(), 0, false, true));
    assert_eq!(t.pending_selection(h.inp), None);
    assert_eq!(t.applied_selection_gen(h.inp), 0);
}

#[test]
fn request_during_composition_is_deferred_then_replayed_on_cancel() {
    let mut h = Harness::new("hello");
    let mut buf = EventBatchBuf::new();
    web_composition_start(h.sys.ime_guard(), SurfaceId::ROOT, h.inp, TimestampUs(1), &mut buf);

    // Applying under the active preedit would corrupt it: deferred, not applied.
    h.request("hello", TextSelection::new(1, 3), 4);
    assert_eq!(h.applied_gen(), 0);
    assert_eq!(
        h.sys.lock_sync_tracker().pending_selection(h.inp),
        Some((TextSelection::new(1, 3), 4))
    );
    // A newer request while still composing replaces the deferred one.
    h.request("hello", TextSelection::new(2, 4), 5);
    assert_eq!(
        h.sys.lock_sync_tracker().pending_selection(h.inp),
        Some((TextSelection::new(2, 4), 5))
    );

    // `compositionend` with an unchanged value = cancelled preedit: replay, and no `Change`.
    let mut out = EventBatchBuf::new();
    let replay = {
        let mut t = h.sys.lock_sync_tracker();
        web_composition_end(
            h.sys.ime_guard(),
            &mut t,
            SurfaceId::ROOT,
            h.inp,
            TimestampUs(2),
            "",
            "hello",
            Some(TextSelection::collapsed(5)),
            &mut out,
        )
    };
    assert_eq!(
        replay,
        CompositionEndReplay {
            value: None,
            selection: Some(TextSelection::new(2, 4)),
        }
    );
    assert!(!h.sys.ime_guard().is_composing());
    assert_eq!(h.applied_gen(), 5);
    assert_eq!(h.sys.lock_sync_tracker().pending_selection(h.inp), None);
    assert_eq!(
        events_of(&out),
        vec![(TextInputEvent::CompositionEnd, String::new(), None)]
    );
    // The replayed selection is the echo baseline; re-committing gen 5 is a no-op.
    assert_eq!(h.user_selects(TextSelection::new(2, 4)), None);
    h.request("hello", TextSelection::new(2, 4), 5);
    assert_eq!(h.applied_gen(), 5);
}

#[test]
fn composition_on_one_input_never_defers_a_sibling_request() {
    let mut h = Harness::new("hello");
    let mut buf = EventBatchBuf::new();
    web_composition_start(h.sys.ime_guard(), SurfaceId::ROOT, h.inp, TimestampUs(1), &mut buf);

    // The sibling is not composing: its request applies at once and is never parked.
    h.request_on(h.sib, "hello", TextSelection::new(4, 1), 2);
    let t = h.sys.lock_sync_tracker();
    assert_eq!(t.applied_selection_gen(h.sib), 2);
    assert_eq!(t.pending_selection(h.sib), None);
    assert_eq!(t.last_selection(h.sib), Some(TextSelection::new(4, 1)));
    // The sibling's own selection events still report (only the composing control is gated).
    let mut t = t;
    assert_eq!(
        t.on_selection_event(h.sib, TextSelection::collapsed(0), h.sys.ime_guard().is_composing_node(h.sib)),
        Some(TextSelection::collapsed(0))
    );
    drop(t);

    // The composing input still defers its own request.
    h.request("hello", TextSelection::collapsed(2), 7);
    assert_eq!(h.applied_gen(), 0);
    assert_eq!(
        h.sys.lock_sync_tracker().pending_selection(h.inp),
        Some((TextSelection::collapsed(2), 7))
    );
    assert!(h.sys.ime_guard().is_composing_node(h.inp));

    // Ending the composition settles only the composing input; the sibling keeps its state.
    let mut out = EventBatchBuf::new();
    let replay = {
        let mut t = h.sys.lock_sync_tracker();
        web_composition_end(
            h.sys.ime_guard(),
            &mut t,
            SurfaceId::ROOT,
            h.inp,
            TimestampUs(2),
            "",
            "hello",
            None,
            &mut out,
        )
    };
    assert_eq!(
        replay,
        CompositionEndReplay {
            value: None,
            selection: Some(TextSelection::collapsed(2)),
        }
    );
    assert!(!h.sys.ime_guard().is_composing());
    let t = h.sys.lock_sync_tracker();
    assert_eq!(t.applied_selection_gen(h.inp), 7);
    assert_eq!(t.applied_selection_gen(h.sib), 2);
    assert_eq!(t.pending_selection(h.sib), None);
    drop(t);

    // A composition on the sibling now gates the sibling, not the first input.
    web_composition_start(h.sys.ime_guard(), SurfaceId::ROOT, h.sib, TimestampUs(3), &mut buf);
    h.request("hello", TextSelection::collapsed(1), 8);
    assert_eq!(h.applied_gen(), 8);
    h.request_on(h.sib, "hello", TextSelection::collapsed(3), 3);
    assert_eq!(
        h.sys.lock_sync_tracker().pending_selection(h.sib),
        Some((TextSelection::collapsed(3), 3))
    );
}

#[test]
fn request_during_composition_is_consumed_when_text_commits() {
    let mut h = Harness::new("ab");
    let mut buf = EventBatchBuf::new();
    web_composition_start(h.sys.ime_guard(), SurfaceId::ROOT, h.inp, TimestampUs(1), &mut buf);
    h.request("ab", TextSelection::new(0, 2), 9);
    assert_eq!(h.applied_gen(), 0);

    let mut out = EventBatchBuf::new();
    let committed_caret = TextSelection::collapsed("ab日本".len() as u32);
    let replay = {
        let mut t = h.sys.lock_sync_tracker();
        web_composition_end(
            h.sys.ime_guard(),
            &mut t,
            SurfaceId::ROOT,
            h.inp,
            TimestampUs(2),
            "日本",
            "ab日本",
            Some(committed_caret),
            &mut out,
        )
    };
    assert_eq!(replay, CompositionEndReplay::default(), "committed text keeps the user's caret");
    assert_eq!(h.applied_gen(), 9, "the deferred gen is consumed, never replayed later");
    assert_eq!(h.sys.lock_sync_tracker().pending_selection(h.inp), None);
    assert_eq!(
        events_of(&out),
        vec![
            (TextInputEvent::CompositionEnd, "日本".into(), None),
            (TextInputEvent::Change, "ab日本".into(), Some(committed_caret)),
        ],
        "exactly one Change carrying the selection; no trailing ungated SelectionChange"
    );
    assert_eq!(h.user_selects(committed_caret), None);

    // The controlled app echoes the committed value with the same gen: nothing re-applies.
    h.request("ab日本", TextSelection::new(0, 2), 9);
    assert_eq!(h.sys.lock_sync_tracker().last_selection(h.inp), Some(committed_caret));
    // Without a live DOM selection the Change carries no selection payload.
    let guard = ImeCompositionGuard::new();
    let mut t = InputSyncTracker::new();
    let mut out = EventBatchBuf::new();
    assert_eq!(
        web_composition_end(&guard, &mut t, SurfaceId::ROOT, NODE, TimestampUs(3), "x", "x", None, &mut out),
        CompositionEndReplay::default()
    );
    assert_eq!(
        events_of(&out),
        vec![
            (TextInputEvent::CompositionEnd, "x".into(), None),
            (TextInputEvent::Change, "x".into(), None),
        ]
    );
}

#[test]
fn focusout_cancel_replays_deferred_request_and_idle_blur_is_inert() {
    let mut h = Harness::new("hello");
    let mut out = EventBatchBuf::new();
    assert!(!h.sys.on_focusout_cancel(h.inp, SurfaceId::ROOT, TimestampUs(1), &mut out));
    assert!(out.as_validated().is_empty());

    web_composition_start(h.sys.ime_guard(), SurfaceId::ROOT, h.inp, TimestampUs(2), &mut out);
    h.request("hello", TextSelection::new(5, 0), 3);
    assert_eq!(h.applied_gen(), 0);

    let mut out = EventBatchBuf::new();
    assert!(h.sys.on_focusout_cancel(h.inp, SurfaceId::ROOT, TimestampUs(3), &mut out));
    assert!(!h.sys.ime_guard().is_composing());
    assert_eq!(h.applied_gen(), 3);
    assert_eq!(h.sys.lock_sync_tracker().last_selection(h.inp), Some(TextSelection::new(5, 0)));
    assert_eq!(
        events_of(&out),
        vec![(TextInputEvent::CompositionEnd, String::new(), None)]
    );
    // Not composing any more: a fresh request applies immediately.
    h.request("hello", TextSelection::collapsed(2), 4);
    assert_eq!(h.applied_gen(), 4);
    assert_eq!(h.sys.lock_sync_tracker().last_selection(h.inp), Some(TextSelection::collapsed(2)));
}

#[test]
fn settle_pending_selection_without_request_is_a_no_op() {
    let mut t = InputSyncTracker::new();
    assert_eq!(t.settle_pending_selection(NODE, false), None);
    assert_eq!(t.settle_pending_selection(NODE, true), None);
    assert_eq!(t.applied_selection_gen(NODE), 0);
    assert!(t.value_differs(NODE, ""), "unknown node has no baseline");
    t.on_backend_value_sync(NODE, "v");
    assert!(!t.value_differs(NODE, "v"));
    assert!(t.value_differs(NODE, "w"));
    t.clear();
    assert!(t.value_differs(NODE, "v"));
}

/// Somebody else's text arrives while the user composes in the same field: both stay, and the
/// caret stays behind what the user wrote.
#[test]
fn text_that_arrives_during_a_composition_is_merged_with_it() {
    for (value_gen, merged) in [(0, Some("NEW helloに")), (1, None)] {
        let h = Harness::new("hello");
        let mut out = EventBatchBuf::new();
        web_composition_start(h.sys.ime_guard(), SurfaceId::ROOT, h.inp, TimestampUs(1), &mut out);
        let replay = {
            let mut t = h.sys.lock_sync_tracker();
            let shown = Some("helloに");
            assert!(!t.on_backend_value_commit(h.inp, "NEW hello", value_gen, shown, false, true, false));
            web_composition_end(
                h.sys.ime_guard(),
                &mut t,
                SurfaceId::ROOT,
                h.inp,
                TimestampUs(2),
                "に",
                "helloに",
                Some(TextSelection::collapsed(8)),
                &mut out,
            )
        };
        // A new `value_gen` asks for exactly that text; what the user commits still comes first.
        let text = merged.unwrap_or("helloに");
        let caret = TextSelection::collapsed(text.len() as u32);
        assert_eq!(replay.value.as_deref(), merged);
        assert_eq!(replay.selection, merged.map(|_| caret));
        let change = events_of(&out).pop().expect("change");
        assert_eq!(change, (TextInputEvent::Change, text.into(), Some(caret)));
    }
}

#[test]
fn rect_query_generation_and_selection_rect_dedupe_track_cleanly() {
    use nativeview_text_input::TextSelectionRect;

    let h = Harness::new("hello @alice");
    let mut t = h.sys.lock_sync_tracker();
    assert!(!t.on_backend_rect_query_commit(h.inp, 0));
    assert!(t.on_backend_rect_query_commit(h.inp, 1));
    assert!(!t.on_backend_rect_query_commit(h.inp, 1));
    assert!(t.on_backend_rect_query_commit(h.inp, 2));
    assert!(!t.on_backend_rect_query_commit(h.inp, 0));
    assert!(t.on_backend_rect_query_commit(h.inp, 1));

    let live = TextSelectionRect::new(12.0, 24.0, 2.0, 18.0);
    assert!(t.should_emit_selection_rect(h.inp, live));
    assert!(!t.should_emit_selection_rect(h.inp, live));
    let queried = TextSelectionRect {
        query_gen: 2,
        ..live
    };
    assert!(t.should_emit_selection_rect(h.inp, queried));
    assert!(t.should_emit_selection_rect(h.inp, queried));
}

#[test]
fn initial_mount_explicit_rect_query_is_queued_without_follow_up_commit() {
    use nativeview_text_input::TextRectQuery;

    let (mut web, sys) = new_web();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let node = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<TextInput>(n)
            .value("hello @bob")
            .rect_query_start(6)
            .rect_query_end(10)
            .rect_query_gen(1)
            .listen(TextInputEvent::SelectionRect);
        tx.commit_into(&mut changes);
        n
    };
    web.commit(&store, &changes).expect("initial commit");

    let mut queued = Vec::new();
    sys.lock_sync_tracker().take_pending_rect_queries(&mut queued);
    assert_eq!(
        queued,
        vec![(node, TextRectQuery::Range { start: 6, end: 10 }, 1)],
        "initial mount commit must enqueue explicit rect_query_gen without needing a second commit"
    );

    // Native steady-state reporting (unchanged `WebBackend::commit` + `InputSyncTracker`
    // query drain/dedup + `EventBatchBuf::push_selection_rect`) allocates 0 times once warmed up
    // (`CountingAlloc`). On `wasm32`, `flush_after_live_commit` also caches focused target identity
    // and layout/span snapshots to skip `collect_ancestors_into` and `live_value` reads when idle.
    let mut scratch = Vec::with_capacity(4);
    let mut batch = EventBatchBuf::with_capacity(8, 64);
    let sample = nativeview_text_input::TextSelectionRect::new(10.0, 20.0, 2.0, 18.0);
    let empty_changes = ChangeSet::default();
    web.commit(&store, &empty_changes).expect("warm commit");
    {
        let mut t = sys.lock_sync_tracker();
        assert!(t.should_emit_selection_rect(node, sample));
        t.take_pending_rect_queries(&mut scratch);
    }
    let (_, allocs) = count_allocs(|| {
        for i in 1..=32u32 {
            web.commit(&store, &empty_changes).expect("steady commit");
            let mut t = sys.lock_sync_tracker();
            assert!(!t.on_backend_rect_query_commit_with_bounds(
                node,
                TextRectQuery::Range { start: 6, end: 10 },
                1,
            ));
            t.take_pending_rect_queries(&mut scratch);
            assert!(scratch.is_empty());
            let moved = nativeview_text_input::TextSelectionRect {
                x: 10.0 + i as f32,
                ..sample
            };
            assert!(t.should_emit_selection_rect(node, moved));
            assert!(!t.should_emit_selection_rect(node, moved));
            batch.clear();
            batch.push_selection_rect(SurfaceId::ROOT, node, TimestampUs(i as u64), moved);
        }
    });
    assert_eq!(
        allocs, 0,
        "steady-state native Web commit + InputSyncTracker dedup + event push must allocate 0 times"
    );
}

#[test]
fn selection_rect_unsubscribe_clears_dedup_cache_for_reattach() {
    let (mut web, sys) = new_web();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let node = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<TextInput>(n)
            .value("hello")
            .rect_query_start(2)
            .rect_query_end(2)
            .rect_query_gen(1)
            .listen(TextInputEvent::SelectionRect);
        tx.commit_into(&mut changes);
        n
    };
    web.commit(&store, &changes).expect("mount with SelectionRect listener");
    let caret = nativeview_text_input::TextSelectionRect::new(14.0, 22.0, 2.0, 18.0);
    assert!(sys.lock_sync_tracker().should_emit_selection_rect(node, caret));
    assert!(!sys.lock_sync_tracker().should_emit_selection_rect(node, caret));

    // Detach `SelectionRect` listener (as `TextEditorState` does after an explicit query settles).
    {
        let mut tx = store.tx();
        tx.edit::<TextInput>(node)
            .unlisten(TextInputEvent::SelectionRect)
            .rect_query_gen(0);
        tx.commit_into(&mut changes);
    }
    web.commit(&store, &changes).expect("detach SelectionRect listener");

    // Re-enabling live tracking at the exact same caret must emit a fresh initial rect.
    {
        let mut tx = store.tx();
        tx.edit::<TextInput>(node).listen(TextInputEvent::SelectionRect);
        tx.commit_into(&mut changes);
    }
    web.commit(&store, &changes).expect("re-attach SelectionRect listener");
    assert!(
        sys.lock_sync_tracker().should_emit_selection_rect(node, caret),
        "re-subscribing to SelectionRect after detach must emit initial rect at unchanged caret"
    );
}
