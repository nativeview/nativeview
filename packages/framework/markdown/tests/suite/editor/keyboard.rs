//! `MarkdownInput` key handling and reconciliation: `Tab` / `Enter` on `KeyDown` (with the
//! host-insertion echo guard), `@mention` dismissal by query and `Shift+Arrow` selection,
//! controlled rejection / normalization history, host selection reports, and preview task
//! checkboxes on every GFM marker form.

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{EventFlags, SurfaceId};
use nativeview_markdown::{MarkdownCallbacks, MarkdownInput, MarkdownInputMode};
use nativeview_reactive::LocalSignal;
use nativeview_tables::TestIdExt;
use nativeview_tables::tables::AriaTriState;
use nativeview_text_input::TextInputEventBufExt;

use super::harness::{Harness, Log, editor, last, mention_editor, primary};
use super::ops::{caret, sel};

const PLAIN: EventFlags = EventFlags::EMPTY;

fn open(h: &Harness) -> bool {
    h.store().get_by_test_id("ed-mentions").is_ok()
}

#[test]
fn tab_key_indents_and_a_host_that_still_inserts_the_tab_is_not_applied_twice() {
    let log = Log::default();
    let l = Rc::clone(&log);
    let mut h = Harness::new(move || editor("- a\n- b", &l));
    h.select(sel(0, 7));
    h.key("Tab", PLAIN);
    assert_eq!(last(&log), "  - a\n  - b");
    assert_eq!(h.row().1, sel(2, 11));
    // A host that ignored `prevent_default` inserts `\t` into its stale text: reverted.
    let pushes = h.row().2;
    h.type_text("\t- a\n- b", caret(1));
    assert_eq!(last(&log), "  - a\n  - b");
    assert_eq!(h.row().0, "  - a\n  - b");
    assert!(h.row().2 > pushes, "our text is pushed back to the host");
    // The echo guard is one-shot: a later native tab (soft keyboard) still indents.
    h.select(caret(11));
    h.type_text("  - a\n  - b\t", caret(12));
    assert_eq!(last(&log), "  - a\n    - b");
    h.key("Tab", EventFlags::MOD_SHIFT);
    assert_eq!(last(&log), "  - a\n  - b");
    // A caret on an empty document indents too.
    let log2 = Log::default();
    let l2 = Rc::clone(&log2);
    let mut h = Harness::new(move || editor("", &l2));
    h.key("Tab", PLAIN);
    assert_eq!((last(&log2).as_str(), h.row().1), ("  ", caret(2)));
}

#[test]
fn enter_and_tab_keys_complete_an_open_mention_and_plain_enter_stays_native() {
    let log = Log::default();
    let l = Rc::clone(&log);
    let mut h = Harness::new(move || mention_editor(&l));
    h.type_text("Hi @b", caret(5));
    assert!(open(&h));
    h.key("Enter", PLAIN);
    assert_eq!(last(&log), "Hi @bob ");
    assert_eq!(h.row().1, caret(8));
    assert!(!open(&h));
    // The host inserting the consumed Enter anyway is reverted.
    h.type_text("Hi @b\n", caret(6));
    assert_eq!(h.row().0, "Hi @bob ");

    h.type_text("Hi @bob @c", caret(10));
    h.key("Tab", PLAIN);
    assert_eq!(last(&log), "Hi @bob @carol ");

    // With the list closed, Enter is not consumed: the host inserts the newline natively.
    let count = log.borrow().len();
    h.key("Enter", PLAIN);
    assert_eq!(log.borrow().len(), count);
    h.type_text("Hi @bob @carol \n", caret(16));
    assert_eq!(last(&log), "Hi @bob @carol \n");
}

#[test]
fn escape_dismisses_only_the_current_query() {
    let log = Log::default();
    let l = Rc::clone(&log);
    let mut h = Harness::new(move || mention_editor(&l));
    h.type_text("@a", caret(2));
    h.key("Escape", PLAIN);
    assert!(!open(&h));
    // Replacing the query at the same `@` opens the list again.
    h.type_text("@b", caret(2));
    assert!(open(&h));
    assert!(h.store().get_by_test_id("ed-mention-bob").is_ok());

    h.type_text("", caret(0));
    h.type_text("@", caret(1));
    h.key("Escape", PLAIN);
    assert!(!open(&h));
    h.type_text("@a", caret(2));
    assert!(open(&h));
    // Backspacing to the dismissed `@` query does not resurrect the old dismissal.
    h.type_text("@", caret(1));
    assert!(open(&h));
    // Navigation resets per query: ArrowDown on `@`, then `@c` starts at its first item.
    h.key("ArrowDown", PLAIN);
    h.type_text("@c", caret(2));
    h.key("Enter", PLAIN);
    assert_eq!(last(&log), "@carol ");
}

#[test]
fn shift_arrows_extend_the_selection_and_text_changes_drop_the_arrow_pin() {
    let log = Log::default();
    let l = Rc::clone(&log);
    let mut h = Harness::new(move || mention_editor(&l));
    h.type_text("x\nHi @", caret(6));
    assert!(open(&h));
    // Shift+ArrowUp is not list navigation: the host's selection extension is kept (not
    // reverted with a selection push) and formatting applies to it.
    let sel_gen = h.row().3;
    h.key("ArrowUp", EventFlags::MOD_SHIFT);
    h.select(sel(6, 1));
    assert_eq!(h.row().3, sel_gen);
    h.key("b", super::harness::primary());
    assert_eq!(last(&log), "x\n**Hi @**");

    h.type_text("x\nHi @", caret(6));
    assert!(open(&h));
    h.key("ArrowDown", PLAIN);
    // A text change after the arrow key drops the pin: the next selection report is honored.
    h.type_text("x\nHi @b", caret(7));
    let sel_gen = h.row().3;
    h.select(caret(0));
    assert_eq!(h.row().3, sel_gen, "not reverted");
    h.key("e", super::harness::primary());
    assert_eq!(last(&log), "`code`x\nHi @b");
}

#[test]
fn a_change_without_a_selection_ignores_an_earlier_standalone_selection_report() {
    let log = Log::default();
    let l = Rc::clone(&log);
    let mut h = Harness::new(move || editor("hello", &l));
    h.select(caret(0));
    h.dispatch(|b, n, ts| b.push_text_change(SurfaceId::ROOT, n, ts, "hello world"));
    assert_eq!(last(&log), "hello world");
    // The caret follows the inserted text, not the stale click at 0.
    h.key("b", super::harness::primary());
    assert_eq!(last(&log), "hello world**bold text**");
    // An out-of-range selection reported with a change is clamped.
    h.type_text("hi", sel(1, 99));
    h.key("i", super::harness::primary());
    assert_eq!(last(&log), "h*i*");
}

/// A controlled editor whose parent applies `policy(next)` (`None` rejects).
fn controlled(
    policy: fn(&str) -> Option<String>,
    value: &Rc<RefCell<Option<LocalSignal<String>>>>,
) -> Harness {
    let v = Rc::clone(value);
    Harness::new(move || {
        let sig = LocalSignal::new("doc".to_owned());
        *v.borrow_mut() = Some(sig);
        MarkdownInput::new()
            .value(move || Some(sig.get()))
            .id_prefix("ed".to_owned())
            .on_change(move |next: String| {
                if let Some(accepted) = policy(&next) {
                    sig.set(accepted);
                }
            })
    })
}

#[test]
fn controlled_rejections_leave_no_history_and_normalizations_record_one_step() {
    let value = Rc::new(RefCell::new(None));
    let mut h = controlled(
        |next| (!next.contains('!')).then(|| next.to_owned()),
        &value,
    );
    h.type_text("doc one", caret(7));
    h.type_text("doc one!", caret(8));
    assert_eq!(h.row().0, "doc one");
    h.select(sel(4, 7));
    h.key("b", super::harness::primary());
    assert_eq!(h.row().0, "doc **one**");
    // Undo steps over the rejected edit straight to the typing before the command.
    h.press("ed-undo");
    assert_eq!(h.row().0, "doc one");
    h.press("ed-undo");
    assert_eq!(h.row().0, "doc");
    h.press("ed-undo");
    assert_eq!(h.row().0, "doc");

    let value = Rc::new(RefCell::new(None));
    let mut h = controlled(|next| Some(next.replace("teh", "the")), &value);
    h.type_text("doc teh", caret(7));
    assert_eq!(h.row().0, "doc the");
    h.select(sel(4, 7));
    h.key("i", super::harness::primary());
    assert_eq!(h.row().0, "doc *the*");
    assert_eq!(h.row().1, sel(5, 8));
    h.press("ed-undo");
    assert_eq!(h.row().0, "doc the");
    h.press("ed-undo");
    assert_eq!(h.row().0, "doc", "only the normalized value was recorded");
    h.press("ed-redo");
    assert_eq!(h.row().0, "doc the");

    // A parent rejecting Undo keeps the history position.
    let value = Rc::new(RefCell::new(None));
    let mut h = controlled(|next| (next != "doc").then(|| next.to_owned()), &value);
    h.type_text("doc 2", caret(5));
    h.press("ed-undo");
    assert_eq!(h.row().0, "doc 2");
    h.press("ed-redo");
    assert_eq!(h.row().0, "doc 2");
}

#[test]
fn modified_enter_and_shift_tab_never_arm_the_echo_guard_across_controlled_clears() {
    for (key, flags) in [
        ("Enter", super::harness::primary()),
        ("Tab", EventFlags::MOD_SHIFT),
    ] {
        let sig: Rc<RefCell<Option<LocalSignal<String>>>> = Rc::default();
        let s = Rc::clone(&sig);
        let mut h = Harness::new(move || {
            let value = LocalSignal::new("draft".to_owned());
            *s.borrow_mut() = Some(value);
            MarkdownInput::new()
                .value(move || Some(value.get()))
                .id_prefix("ed".to_owned())
                .on_change(move |next: String| value.set(next))
                .on_submit(move |_: String| value.set(String::new()))
        });
        h.select(caret(5));
        h.key(key, flags);
        // The parent clears the controlled value (as `on_submit` does for Enter).
        let value = sig.borrow().expect("value signal");
        h.run(|| value.set(String::new()));
        h.commit();
        assert_eq!(h.row().0, "");
        // A soft keyboard then inserts a newline / tab natively without a key event.
        h.type_text("\n", caret(1));
        assert_eq!(h.row().0, "\n", "`{key}` with {flags:?} left no stale echo");
        h.type_text("\n\t", caret(2));
        assert_eq!(h.row().0, "\n  ", "a native tab indents");
    }
}

#[test]
fn read_only_controlled_editors_roll_every_edit_back() {
    let mut h = Harness::new(|| {
        MarkdownInput::new()
            .value(|| Some("fixed".to_owned()))
            .id_prefix("ed".to_owned())
    });
    h.select(sel(0, 5));
    h.key("b", super::harness::primary());
    assert_eq!(h.row().0, "fixed");
    h.type_text("fixed!", caret(6));
    assert_eq!(h.row().0, "fixed");
    h.press("ed-undo");
    assert_eq!(h.row().0, "fixed");
}

#[test]
fn aria_controls_points_at_the_listbox_only_while_it_is_open() {
    use nativeview_tables::tables::{AriaRole, AriaTriState};
    let log = Log::default();
    let l = Rc::clone(&log);
    let mut h = Harness::new(move || mention_editor(&l));
    let ta = h.a11y("ed-textarea");
    assert_eq!(ta.role(), Some(AriaRole::ComboBox));
    assert_eq!(ta.expanded(), Some(AriaTriState::False));
    assert_eq!(h.controls("ed-textarea"), None);
    h.type_text("@a", caret(2));
    assert_eq!(h.controls("ed-textarea").as_deref(), Some("ed-mentions"));
    h.key("Escape", PLAIN);
    assert_eq!(h.controls("ed-textarea"), None);
    assert_eq!(h.a11y("ed-textarea").role(), Some(AriaRole::ComboBox));
}

#[test]
fn preview_checkboxes_toggle_their_own_source_line_on_every_gfm_form() {
    let doc = "1. [ ] t0\n2. [ ] t1\n\npara\n\n    - [ ] code\n\n-  [ ] t2\n-\t[x] t3\n\n> ```\n> - [ ] fake\n> ```\n> - [ ] t4\n\n- [x] t5\n  - [ ] t6";
    let toggles = Rc::new(RefCell::new(Vec::new()));
    let log = Log::default();
    let (l, t) = (Rc::clone(&log), Rc::clone(&toggles));
    let mut h = Harness::new(move || {
        let t = Rc::clone(&t);
        editor(doc, &l)
            .initial_mode(MarkdownInputMode::Split)
            .callbacks(Some(
                MarkdownCallbacks::new()
                    .with_on_toggle_task(move |i, c| t.borrow_mut().push((i, c))),
            ))
    });
    let mut expected = doc.to_owned();
    for i in 0..7 {
        let label = format!("t{i}");
        let state = expected.find(&format!("] {label}")).unwrap() - 1;
        let was = &expected[state..=state] != " ";
        h.press(&format!("md-task-checkbox-{i}"));
        expected.replace_range(state..=state, if was { " " } else { "x" });
        assert_eq!(last(&log), expected, "checkbox {i} edits `{label}`");
        assert_eq!(toggles.borrow().last(), Some(&(i, !was)));
    }
    assert!(h.store().get_by_test_id("md-task-checkbox-7").is_err());
    assert_eq!(h.row().0, expected);
    assert!(expected.contains("    - [ ] code") && expected.contains("> - [ ] fake"));
}

#[test]
fn hovering_a_mention_option_makes_it_the_single_active_option() {
    let log = Log::default();
    let l = Rc::clone(&log);
    let mut h = Harness::new(move || mention_editor(&l));
    h.type_text("@", caret(1));
    let selected = |h: &Harness, handle: &str| h.a11y(&format!("ed-mention-{handle}")).selected();
    assert_eq!(selected(&h, "alice"), Some(AriaTriState::True));
    // The pointer moves the one highlight (no separate hover fill next to the keyboard one).
    h.pointer_enter("ed-mention-carol");
    assert_eq!(selected(&h, "alice"), Some(AriaTriState::False));
    assert_eq!(selected(&h, "carol"), Some(AriaTriState::True));
    // Keyboard navigation continues from the hovered option, and Enter completes it.
    h.key("ArrowUp", PLAIN);
    assert_eq!(selected(&h, "bob"), Some(AriaTriState::True));
    h.key("Enter", PLAIN);
    assert_eq!(last(&log), "@bob ");
}

/// Types `text` one character at a time at the end, as a host reports it.
fn type_at_end(h: &mut Harness, before: &str, text: &str) -> String {
    let mut now = before.to_owned();
    for c in text.chars() {
        now.push(c);
        h.type_text(&now, caret(now.len()));
    }
    now
}

#[test]
fn typing_undoes_word_by_word_and_a_command_or_undo_ends_the_run() {
    let log = Log::default();
    let l = Rc::clone(&log);
    let mut h = Harness::new(move || editor("", &l));
    let typed = type_at_end(&mut h, "", "ein 🚀e\u{301} עוד");
    for expected in ["ein 🚀e\u{301} ", "ein ", ""] {
        h.key("z", primary());
        assert_eq!(last(&log), expected);
        assert_eq!(h.row().1, caret(expected.len()));
    }
    let count = log.borrow().len();
    h.key("z", primary());
    assert_eq!(log.borrow().len(), count, "nothing left to undo");
    for _ in 0..3 {
        h.key("y", primary());
    }
    assert_eq!(last(&log), typed);

    // After an undo, typing starts a new step and drops the redo branch.
    h.key("z", primary());
    let base = last(&log);
    type_at_end(&mut h, &base, "ab");
    h.key("y", primary());
    assert_eq!(last(&log), format!("{base}ab"));
    h.key("z", primary());
    assert_eq!(last(&log), base);

    // A command between two letters keeps them in separate steps.
    let one = type_at_end(&mut h, &base, "c");
    h.key("Tab", PLAIN);
    let indented = last(&log);
    type_at_end(&mut h, &indented, "d");
    for expected in [indented.as_str(), one.as_str(), base.as_str()] {
        h.key("z", primary());
        assert_eq!(last(&log), expected);
    }
}

#[test]
fn the_history_keeps_127_steps() {
    let log = Log::default();
    let l = Rc::clone(&log);
    let mut h = Harness::new(move || editor("", &l));
    for _ in 0..200 {
        h.key("Tab", PLAIN);
    }
    let full = last(&log).len();
    for _ in 0..200 {
        h.key("z", primary());
    }
    assert_eq!((full, last(&log).len()), (400, 400 - 2 * 127));
}
