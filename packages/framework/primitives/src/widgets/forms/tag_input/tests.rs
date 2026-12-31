//! Headless integration tests for [`super`] (`tag_input`).

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{EventBatchBuf, FrameId, KeyEventInput, SurfaceId, TimestampUs};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_tables::TestIdExt;
use nativeview_text_input::{TextInput as TextInputTable, TextInputEventBufExt};
use nativeview_view::{AnyView, For, ReactiveSurface, Text};

use super::*;

#[test]
fn tag_input_dedups_and_enforces_max_tags() {
    let mut s = TagInputState::new(vec!["rust".into()], false, Some(2));
    assert!(!s.add("RUST"));
    assert!(s.add("  nativeview  "));
    assert!(!s.add("third"));
    assert_eq!(s.tags(), &["rust", "nativeview"]);
    assert!(s.remove_value("rust"));
    assert_eq!(s.tags(), &["nativeview"]);
    assert!(s.pop());
    assert!(s.tags().is_empty());
}

#[test]
fn tag_input_headless_enter_comma_backspace_and_keyed_value_remove() {
    let history: Rc<RefCell<Vec<Vec<String>>>> = Rc::new(RefCell::new(Vec::new()));
    let hist_cb = Rc::clone(&history);
    let ctx_slot: Rc<RefCell<Option<TagInputContext>>> = Rc::new(RefCell::new(None));
    let ctx_cap = Rc::clone(&ctx_slot);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let h = Rc::clone(&hist_cb);
        let cap = Rc::clone(&ctx_cap);
        Root::builder()
            .test_id("ti")
            .default_value(vec!["rust".to_owned(), "skia".to_owned(), "web".to_owned()])
            .on_value_change(move |tags| h.borrow_mut().push(tags))
            .children(AnyView::new(nativeview_view::LazyChildren(move || {
                let ctx = use_tag_input().expect("use_tag_input context");
                *cap.borrow_mut() = Some(ctx);
                (
                    TagList::builder()
                        .test_id("ti-list")
                        .children(AnyView::new(For::new(
                            move || ctx.tags(),
                            |tag| tag.clone(),
                            move |tag_sig| {
                                let label = tag_sig.peek();
                                let tid = format!("ti-tag-{label}");
                                let rm_tid = format!("ti-rm-{label}");
                                Tag::builder()
                                    .value(label.clone())
                                    .test_id(tid)
                                    .children(AnyView::new((
                                        Text(label),
                                        TagRemove::builder()
                                            .test_id(rm_tid)
                                            .children(AnyView::new(Text("x")))
                                            .build(),
                                    )))
                                    .build()
                            },
                        )))
                        .build(),
                    Input::builder().test_id("ti-in").build(),
                )
            })))
            .build()
    });

    let mut headless = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut headless).unwrap();

    let input_node = surface.store().get_by_test_id("ti-in").unwrap();
    let ctx = ctx_slot.borrow().expect("use_tag_input context");
    assert_eq!(
        surface.run_in_runtime(|| ctx.tags()),
        vec!["rust", "skia", "web"]
    );

    // 1. Keyed For removal by value stays accurate after earlier items are removed.
    let rm_rust = surface.store().get_by_test_id("ti-rm-rust").unwrap();
    assert!(surface.store().row::<Interaction>(rm_rust).keep_focus_on_press(), "people go on typing tags");
    let mut batch = EventBatchBuf::new();
    batch.push_press(SurfaceId::ROOT, rm_rust, TimestampUs(1), 0.0, 0.0);
    surface.dispatch_events(batch.as_validated());
    surface.commit_to(FrameId(2), &mut headless).unwrap();
    assert_eq!(surface.run_in_runtime(|| ctx.tags()), vec!["skia", "web"]);

    // Removing "skia" (which shifted from index 1 -> 0) still removes "skia", NOT "web".
    let rm_skia = surface.store().get_by_test_id("ti-rm-skia").unwrap();
    batch.clear();
    batch.push_press(SurfaceId::ROOT, rm_skia, TimestampUs(2), 0.0, 0.0);
    surface.dispatch_events(batch.as_validated());
    surface.commit_to(FrameId(3), &mut headless).unwrap();
    assert_eq!(surface.run_in_runtime(|| ctx.tags()), vec!["web"]);

    // 2. Typing + Submit commits tag and clears input draft.
    batch.clear();
    batch.push_text_change(SurfaceId::ROOT, input_node, TimestampUs(3), "ios");
    batch.push_submit(SurfaceId::ROOT, input_node, TimestampUs(4), "ios");
    surface.dispatch_events(batch.as_validated());
    surface.commit_to(FrameId(4), &mut headless).unwrap();
    assert_eq!(surface.run_in_runtime(|| ctx.tags()), vec!["web", "ios"]);
    assert_eq!(
        surface.store().try_row::<TextInputTable>(input_node).unwrap().value(),
        ""
    );

    // 3. Comma-delimited paste/typing commits segments before comma and keeps remainder.
    batch.clear();
    batch.push_text_change(SurfaceId::ROOT, input_node, TimestampUs(5), "mac, linux, win");
    surface.dispatch_events(batch.as_validated());
    surface.commit_to(FrameId(5), &mut headless).unwrap();
    assert_eq!(
        surface.run_in_runtime(|| ctx.tags()),
        vec!["web", "ios", "mac", "linux"]
    );
    assert_eq!(
        surface.store().try_row::<TextInputTable>(input_node).unwrap().value(),
        " win"
    );

    // 4. Backspace while draft is non-empty does NOT pop; empty draft + Backspace pops.
    batch.clear();
    batch.push_key_down(KeyEventInput::new(SurfaceId::ROOT, input_node, TimestampUs(6), "Backspace"));
    surface.dispatch_events(batch.as_validated());
    assert_eq!(
        surface.run_in_runtime(|| ctx.tags()),
        vec!["web", "ios", "mac", "linux"]
    );

    batch.clear();
    batch.push_text_change(SurfaceId::ROOT, input_node, TimestampUs(7), "");
    batch.push_key_down(KeyEventInput::new(SurfaceId::ROOT, input_node, TimestampUs(8), "Backspace"));
    surface.dispatch_events(batch.as_validated());
    assert_eq!(
        surface.run_in_runtime(|| ctx.tags()),
        vec!["web", "ios", "mac"]
    );
}

#[test]
fn tag_input_no_double_commit_or_stuck_draft_on_enter_and_comma_for_both_dup_modes() {
    for allow_duplicates in [false, true] {
        let ctx_slot: Rc<RefCell<Option<TagInputContext>>> = Rc::new(RefCell::new(None));
        let ctx_cap = Rc::clone(&ctx_slot);

        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            let cap = Rc::clone(&ctx_cap);
            Root::builder()
                .default_value(vec!["rust".to_owned()])
                .allow_duplicates(allow_duplicates)
                .children(AnyView::new(nativeview_view::LazyChildren(move || {
                    *cap.borrow_mut() = use_tag_input();
                    Input::builder().test_id("ti-in").build()
                })))
                .build()
        });

        let mut headless = HeadlessBackend::new();
        surface.commit_to(FrameId(1), &mut headless).unwrap();
        let input_node = surface.store().get_by_test_id("ti-in").unwrap();
        let ctx = ctx_slot.borrow().expect("ctx");

        // Native hosts emit KeyDown("Enter") followed by TextInputEvent::Submit("skia").
        let mut batch = EventBatchBuf::new();
        batch.push_text_change(SurfaceId::ROOT, input_node, TimestampUs(1), "skia");
        batch.push_key_down(KeyEventInput::new(SurfaceId::ROOT, input_node, TimestampUs(2), "Enter"));
        batch.push_submit(SurfaceId::ROOT, input_node, TimestampUs(3), "skia");
        surface.dispatch_events(batch.as_validated());
        surface.commit_to(FrameId(2), &mut headless).unwrap();

        assert_eq!(
            surface.run_in_runtime(|| ctx.tags()),
            vec!["rust", "skia"],
            "Enter must commit exactly once (allow_duplicates={allow_duplicates})"
        );
        assert_eq!(
            surface.store().try_row::<TextInputTable>(input_node).unwrap().value(),
            "",
            "draft must clear after Enter commit"
        );

        // Native hosts emit KeyDown(",") followed by TextInputEvent::Change("foo,").
        batch.clear();
        batch.push_text_change(SurfaceId::ROOT, input_node, TimestampUs(4), "foo");
        batch.push_key_down(KeyEventInput::new(SurfaceId::ROOT, input_node, TimestampUs(5), ","));
        batch.push_text_change(SurfaceId::ROOT, input_node, TimestampUs(6), "foo,");
        surface.dispatch_events(batch.as_validated());
        surface.commit_to(FrameId(3), &mut headless).unwrap();

        assert_eq!(
            surface.run_in_runtime(|| ctx.tags()),
            vec!["rust", "skia", "foo"],
            "comma must commit exactly once (allow_duplicates={allow_duplicates})"
        );
        assert_eq!(
            surface.store().try_row::<TextInputTable>(input_node).unwrap().value(),
            "",
            "draft must clear after comma commit"
        );

        // Submitting an existing tag ("rust") clears draft cleanly when allow_duplicates=false,
        // and commits once (not twice) when allow_duplicates=true.
        batch.clear();
        batch.push_text_change(SurfaceId::ROOT, input_node, TimestampUs(7), "rust");
        batch.push_key_down(KeyEventInput::new(SurfaceId::ROOT, input_node, TimestampUs(8), "Enter"));
        batch.push_submit(SurfaceId::ROOT, input_node, TimestampUs(9), "rust");
        surface.dispatch_events(batch.as_validated());
        surface.commit_to(FrameId(4), &mut headless).unwrap();

        let expected = if allow_duplicates {
            vec!["rust", "skia", "foo", "rust"]
        } else {
            vec!["rust", "skia", "foo"]
        };
        assert_eq!(surface.run_in_runtime(|| ctx.tags()), expected);
        assert_eq!(
            surface.store().try_row::<TextInputTable>(input_node).unwrap().value(),
            "",
            "duplicate submit must not leave draft stuck"
        );
    }
}
