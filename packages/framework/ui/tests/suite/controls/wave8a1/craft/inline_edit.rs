//! `InlineEdit`: no shift between reading and editing, validation, focus, clicks and an IME.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::{EventBatchBuf, EventFlags, SurfaceId, TimestampUs};
use nativeview_tables::tables::{
    Accessibility, AriaRole, FocusRequestToken, Interaction, Layout, Visual,
};
use nativeview_text_input::{TextInput as TextInputTable, TextInputEvent, TextInputEventBufExt};
use nativeview_ui::prelude::*;
use nativeview_view::AnyView;

use super::super::send;
use crate::common::{TextScope, UiHarness, subtree_text};

#[test]
fn inline_edit_ui_zero_shift_focus_handoff_escape_enter_validation_and_ime() {
    let commits: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let cancels: Rc<Cell<u32>> = Rc::new(Cell::new(0));
    let commits_cb = Rc::clone(&commits);
    let cancels_cb = Rc::clone(&cancels);

    let mut h = UiHarness::new(move || {
        let ccb = Rc::clone(&commits_cb);
        let xcb = Rc::clone(&cancels_cb);
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new(
                InlineEdit::builder()
                    .test_id("ie")
                    .value("Initial Name")
                    .on_validate(|draft: String| {
                        if draft.trim().is_empty() {
                            Err("Cannot be empty".into())
                        } else {
                            Ok(())
                        }
                    })
                    .on_commit(move |v: String| ccb.borrow_mut().push(v))
                    .on_cancel(move |()| xcb.set(xcb.get() + 1))
                    .build(),
            ))
            .build()
    });

    // Read state renders accessible button trigger and captures baseline zero-shift metrics.
    let read_id = h.find("ie-read");
    assert_eq!(
        h.surface
            .store()
            .try_row::<Accessibility>(read_id)
            .and_then(|a| a.role()),
        Some(AriaRole::Button)
    );
    assert!(
        h.raw_str(read_id, "accessibilityLabel")
            .is_some_and(|s| s.contains("Initial Name"))
    );
    let read_lay = h
        .surface
        .store()
        .try_row::<Layout>(read_id)
        .expect("read layout");
    let read_vis = h
        .surface
        .store()
        .try_row::<Visual>(read_id)
        .expect("read visual");
    let read_pad_top = read_lay.padding_top();
    let read_pad_left = read_lay.padding_left();
    let read_min_h = read_lay.min_height();
    let read_bw = read_vis.border_width();

    // Press read trigger -> enters edit mode with identical padding/min-height/border-width!
    h.press("ie-read");
    let input_id = h.find("ie-input");
    let edit_lay = h
        .surface
        .store()
        .try_row::<Layout>(input_id)
        .expect("edit layout");
    let edit_vis = h
        .surface
        .store()
        .try_row::<Visual>(input_id)
        .expect("edit visual");
    assert_eq!(edit_lay.padding_top(), read_pad_top);
    assert_eq!(edit_lay.padding_left(), read_pad_left);
    assert_eq!(edit_lay.min_height(), read_min_h);
    assert_eq!(edit_vis.border_width(), read_bw);

    // Escape during IME composition is ignored; plain Escape cancels and restores focus to trigger.
    let _ = h.keydown_with("ie-input", "Escape", EventFlags::COMPOSING);
    assert!(h.maybe_find("ie-input").is_some());
    h.keydown("ie-input", "Escape", false);
    assert!(h.maybe_find("ie-read").is_some());
    assert_eq!(cancels.get(), 1);

    // Enter via keyboard opens edit mode; empty submit triggers validation error alert.
    h.keydown("ie-read", "Enter", false);
    h.change_text("ie-input", "   ");
    h.submit("ie-input", "   ");
    let err_id = h.find("ie-error");
    assert!(subtree_text(h.surface.store(), err_id, TextScope::All).contains("Cannot be empty"));
    assert!(h.maybe_find("ie-input").is_some());

    // Valid edit commits via Enter, removes error, and updates read trigger text.
    let input_id2 = h.find("ie-input");
    let ts = TimestampUs(h.next_ts());
    let mut b = EventBatchBuf::new();
    b.push_text_change(SurfaceId::ROOT, input_id2, ts, "Renamed");
    let _ = h.dispatch_events(b.as_validated());
    h.render();
    h.submit("ie-input", "Renamed");
    assert!(h.maybe_find("ie-error").is_none());
    let read_after = h.find("ie-read");
    assert!(subtree_text(h.surface.store(), read_after, TextScope::All).contains("Renamed"));
    assert_eq!(*commits.borrow(), vec!["Renamed"]);
}

#[test]
fn inline_edit_focus_restore_single_enter_commit_ime_cancel_and_double_click_mode() {
    let validations: Rc<Cell<u32>> = Rc::new(Cell::new(0));
    let commits: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let val_cb = Rc::clone(&validations);
    let com_cb = Rc::clone(&commits);

    let mut h = UiHarness::new(move || {
        let vcb = Rc::clone(&val_cb);
        let ccb = Rc::clone(&com_cb);
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new(
                InlineEdit::builder()
                    .test_id("ie")
                    .value("Alpha")
                    .activate_on_double_click(true)
                    .on_validate(move |_: String| {
                        vcb.set(vcb.get() + 1);
                        Ok(())
                    })
                    .on_commit(move |v: String| ccb.borrow_mut().push(v))
                    .build(),
            ))
            .build()
    });

    // The host counts the clicks, at the speed people set there: two single ones open nothing.
    for (clicks, is_editing) in [(1, false), (1, false), (2, true)] {
        let read = h.find("ie-read");
        send(&mut h, |batch, [at]| {
            batch.push_press_with_detail(SurfaceId::ROOT, read, at, 4.0, 4.0, clicks);
        });
        assert_eq!(
            h.maybe_find("ie-input").is_some(),
            is_editing,
            "{clicks} clicks"
        );
    }

    // IME CompositionEnd("") cancel must preserve existing draft text ("Beta")!
    let input_id = h.find("ie-input");
    h.change_text("ie-input", "Beta");
    let ts1 = TimestampUs(h.next_ts());
    let ts2 = TimestampUs(h.next_ts());
    let mut b_ime = EventBatchBuf::new();
    b_ime.push_composition(
        SurfaceId::ROOT,
        input_id,
        ts1,
        TextInputEvent::CompositionStart,
        "あ",
    );
    b_ime.push_composition(
        SurfaceId::ROOT,
        input_id,
        ts2,
        TextInputEvent::CompositionEnd,
        "",
    );
    let _ = h.dispatch_events(b_ime.as_validated());
    h.render();
    assert_eq!(
        h.surface
            .store()
            .try_row::<TextInputTable>(input_id)
            .expect("input row")
            .value(),
        "Beta"
    );

    // KeyDown("Enter") followed immediately by host Submit must validate & commit EXACTLY ONCE
    // AND restore FocusRequestToken onto the newly remounted live `ie-read` trigger!
    h.keydown("ie-input", "Enter", false);
    assert!(h.maybe_find("ie-input").is_none());
    let read_after = h.find("ie-read");
    assert_ne!(
        h.surface
            .store()
            .try_row::<Interaction>(read_after)
            .map_or(FocusRequestToken::None, |i| i.focus_request()),
        FocusRequestToken::None,
        "Enter commit must restore focus onto remounted live ie-read trigger"
    );
    assert_eq!(validations.get(), 1, "Enter must validate exactly once");
    assert_eq!(*commits.borrow(), vec!["Beta"]);

    // Keyboard Enter on read trigger still opens immediately even in double-click mode, and
    // Escape restores focus onto remounted `ie-read`.
    h.keydown("ie-read", "Enter", false);
    assert!(h.maybe_find("ie-input").is_some());
    h.keydown("ie-input", "Escape", false);
    let read_esc = h.find("ie-read");
    assert_ne!(
        h.surface
            .store()
            .try_row::<Interaction>(read_esc)
            .map_or(FocusRequestToken::None, |i| i.focus_request()),
        FocusRequestToken::None,
        "Escape cancel must restore focus onto remounted live ie-read trigger"
    );
}
