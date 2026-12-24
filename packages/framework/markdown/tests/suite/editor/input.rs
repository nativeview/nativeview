//! Headless `MarkdownInput` integration: host selection sync, toolbar `aria-pressed`, controlled
//! and uncontrolled values, native-insertion input rules, shortcuts, mention navigation, and
//! Undo/Redo selection restoration.

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{
    EventFlags, InteractionEvent, NV_POINTER_TYPE_MOUSE, NV_POINTER_TYPE_TOUCH, SurfaceId,
};
use nativeview_markdown::{MarkdownInput, MarkdownInputMode};
use nativeview_reactive::LocalSignal;
use nativeview_tables::TestIdExt;
use nativeview_tables::tables::{AriaRole, AriaTriState};
use nativeview_text_input::{TextInputEvent, TextInputEventBufExt};

use super::harness::{Harness, Log, editor, last, mention_editor, primary};
use super::ops::{caret, sel};

#[test]
fn toolbar_formats_the_host_selection_mid_document_and_restores_it() {
    let log = Log::default();
    let l = Rc::clone(&log);
    let mut h = Harness::new(move || editor("Intro 🚀\nHello world 你好\nEnd", &l));
    let doc = "Intro 🚀\nHello world 你好\nEnd";
    let s = doc.find("world").unwrap();
    h.select(sel(s, s + 5));
    assert_eq!(h.a11y("ed-fmt-bold").pressed(), Some(AriaTriState::False));

    h.press("ed-fmt-bold");
    let bolded = "Intro 🚀\nHello **world** 你好\nEnd";
    let (value, selection, value_gen, sel_gen) = h.row();
    assert_eq!((value.as_str(), last(&log).as_str()), (bolded, bolded));
    assert_eq!(selection, sel(s + 2, s + 7));
    assert!(value_gen > 0 && sel_gen > 0);
    assert_eq!(h.a11y("ed-fmt-bold").pressed(), Some(AriaTriState::True));
    assert_eq!(h.a11y("ed-fmt-italic").pressed(), Some(AriaTriState::False));

    // Host moves the caret into the CJK text; bold is no longer active.
    let cjk = bolded.find("你好").unwrap() + 3;
    h.select(caret(cjk));
    assert_eq!(h.a11y("ed-fmt-bold").pressed(), Some(AriaTriState::False));
    h.press("ed-fmt-code");
    assert_eq!(last(&log), "Intro 🚀\nHello **world** 你`code`好\nEnd");

    // Undo restores text and the pre-command selection; Redo re-applies it.
    h.press("ed-undo");
    let (v, sel_after_undo, _, gen_undo) = h.row();
    assert_eq!(v, bolded);
    assert_eq!(sel_after_undo, sel(s + 2, s + 7));
    h.press("ed-redo");
    let (v, sel_after_redo, _, gen_redo) = h.row();
    assert_eq!(v, "Intro 🚀\nHello **world** 你`code`好\nEnd");
    assert_eq!(sel_after_redo, sel(cjk + 1, cjk + 5));
    assert!(gen_redo > gen_undo);

    // Caret inside the bold word toggles it off.
    h.select(caret(s + 4));
    h.press("ed-fmt-bold");
    assert_eq!(last(&log), "Intro 🚀\nHello world 你`code`好\nEnd");
    assert_eq!(h.row().1, caret(s + 2));
}

#[test]
fn line_toolbar_state_reflects_caret_line() {
    let log = Log::default();
    let l = Rc::clone(&log);
    let mut h = Harness::new(move || editor("## Title\n- [ ] task\n1. one", &l));
    h.select(caret(4));
    assert_eq!(h.a11y("ed-fmt-heading").pressed(), Some(AriaTriState::True));
    assert_eq!(h.a11y("ed-fmt-task").pressed(), Some(AriaTriState::False));
    h.select(caret(14));
    assert_eq!(h.a11y("ed-fmt-task").pressed(), Some(AriaTriState::True));
    assert_eq!(h.a11y("ed-fmt-list").pressed(), Some(AriaTriState::False));
    h.select(caret(23));
    assert_eq!(h.a11y("ed-fmt-ordered").pressed(), Some(AriaTriState::True));
    h.press("ed-fmt-ordered");
    assert_eq!(last(&log), "## Title\n- [ ] task\none");
    h.press("ed-fmt-heading");
    assert_eq!(last(&log), "## Title\n- [ ] task\n# one");
}

#[test]
fn native_enter_tab_and_shift_tab_become_smart_edits() {
    let log = Log::default();
    let l = Rc::clone(&log);
    let mut h = Harness::new(move || editor("- foo", &l));
    h.select(caret(5));
    // Host inserted "\n" and reported the caret after it.
    h.type_text("- foo\n", caret(6));
    assert_eq!(last(&log), "- foo\n- ");
    assert_eq!(h.row().0, "- foo\n- ");
    assert_eq!(h.row().1, caret(8));
    // Enter on the empty item exits the list.
    h.type_text("- foo\n- \n", caret(9));
    assert_eq!(last(&log), "- foo\n");
    assert_eq!(h.row().1, caret(6));
    // Typing is accepted as-is.
    h.type_text("- foo\nbar", caret(9));
    assert_eq!(last(&log), "- foo\nbar");
    // Host inserted a tab: the line is indented instead.
    h.type_text("- foo\nb\tar", caret(8));
    assert_eq!(last(&log), "- foo\n  bar");
    assert_eq!(h.row().1, caret(9));
    // Shift+Tab outdents.
    h.key("Tab", EventFlags::MOD_SHIFT);
    assert_eq!(last(&log), "- foo\nbar");
    assert_eq!(h.row().1, caret(7));
    // A plain newline in a paragraph stays a plain newline.
    h.type_text("- foo\nbar\n", caret(10));
    assert_eq!(last(&log), "- foo\nbar\n");
}

#[test]
fn composition_and_hosts_without_selection_reports_are_handled() {
    let log = Log::default();
    let l = Rc::clone(&log);
    let mut h = Harness::new(move || editor("- a", &l));
    // No selection report: the caret is inferred from the diff.
    h.dispatch(|b, n, ts| b.push_text_change(SurfaceId::ROOT, n, ts, "- a\n"));
    assert_eq!(last(&log), "- a\n- ");
    // During IME composition, inserted newlines are left alone.
    h.dispatch(|b, n, ts| {
        b.push_composition(SurfaceId::ROOT, n, ts, TextInputEvent::CompositionStart, "")
    });
    h.type_text("- a\n- b\n", caret(8));
    assert_eq!(last(&log), "- a\n- b\n");
    h.dispatch(|b, n, ts| {
        b.push_composition(SurfaceId::ROOT, n, ts, TextInputEvent::CompositionEnd, "b")
    });
    // Shortcuts are ignored while composing.
    h.key("b", primary().union(EventFlags::COMPOSING));
    assert_eq!(last(&log), "- a\n- b\n");
}

#[test]
fn shortcuts_cover_formats_history_and_submit_without_breaking_typing() {
    let primary = primary();
    let log = Log::default();
    let submitted = Log::default();
    let (l, sub) = (Rc::clone(&log), Rc::clone(&submitted));
    let mut h = Harness::new(move || {
        let sub = Rc::clone(&sub);
        editor("word", &l).on_submit(move |v: String| sub.borrow_mut().push(v))
    });
    let all = sel(0, 4);
    h.select(all);
    for (key, flags, expected) in [
        ("b", primary, "**word**"),
        ("i", primary, "***word***"),
        ("z", primary, "**word**"),
        ("Z", primary.union(EventFlags::MOD_SHIFT), "***word***"),
        ("z", primary, "**word**"),
        ("y", primary, "***word***"),
    ] {
        h.key(key, flags);
        assert_eq!(last(&log), expected, "{key} {flags:?}");
    }
    h.type_text("word", all);
    h.select(all);
    h.key("X", primary.union(EventFlags::MOD_SHIFT));
    assert_eq!(last(&log), "~~word~~");
    h.key("e", primary);
    assert_eq!(last(&log), "~~`word`~~");
    h.key("k", primary);
    assert_eq!(last(&log), "~~`[word](https://)`~~");
    h.type_text("word", all);
    h.select(all);
    h.key("C", primary.union(EventFlags::MOD_SHIFT));
    assert_eq!(last(&log), "```\nword\n```");
    let count = log.borrow().len();
    // Plain letters, Cmd+C (copy) and AltGr chords are not shortcuts.
    h.key("b", EventFlags::EMPTY);
    h.key("c", primary);
    h.key("b", primary.union(EventFlags::MOD_ALT));
    // Only the platform's primary modifier: `Ctrl+B` stays a Cocoa text binding on macOS.
    for other in [EventFlags::MOD_META, EventFlags::MOD_CTRL] {
        if !primary.intersects(other) {
            h.key("b", other);
        }
    }
    assert_eq!(log.borrow().len(), count);
    h.key("Enter", primary);
    assert_eq!(submitted.borrow().as_slice(), ["```\nword\n```"]);
}

#[test]
fn mention_list_is_keyboard_navigable_with_aria_state() {
    let log = Log::default();
    let l = Rc::clone(&log);
    let mut h = Harness::new(move || mention_editor(&l));
    assert_eq!(h.a11y("ed-textarea").expanded(), Some(AriaTriState::False));
    h.type_text("Hi @", caret(4));
    assert!(h.store().get_by_test_id("ed-mentions").is_ok());
    assert_eq!(h.a11y("ed-textarea").expanded(), Some(AriaTriState::True));
    assert_eq!(h.a11y("ed-textarea").role(), Some(AriaRole::ComboBox));
    assert_eq!(h.a11y("ed-mentions").role(), Some(AriaRole::ListBox));
    let selected = |h: &Harness| {
        ["alice", "bob", "carol"]
            .into_iter()
            .filter(|n| h.a11y(&format!("ed-mention-{n}")).selected() == Some(AriaTriState::True))
            .collect::<Vec<_>>()
    };
    assert_eq!(selected(&h), ["alice"]);
    h.key("ArrowDown", EventFlags::EMPTY);
    assert_eq!(selected(&h), ["bob"]);
    // A host that also moved the native caret on ArrowDown gets the caret restored.
    let sel_gen = h.row().3;
    h.select(caret(0));
    assert_eq!(h.row().1, caret(4));
    assert!(h.row().3 > sel_gen);
    assert_eq!(selected(&h), ["bob"]);
    h.key("ArrowUp", EventFlags::EMPTY);
    h.key("ArrowUp", EventFlags::EMPTY);
    assert_eq!(selected(&h), ["carol"], "ArrowUp wraps");
    // Enter (host-inserted newline) completes the active item at the real query range.
    h.type_text("Hi @\n", caret(5));
    assert_eq!(last(&log), "Hi @carol ");
    assert_eq!(h.row().1, caret(10));
    assert!(h.store().get_by_test_id("ed-mentions").is_err());
    // Escape dismisses until the query changes; Tab completes.
    h.type_text("Hi @carol @b", caret(12));
    assert!(h.store().get_by_test_id("ed-mention-bob").is_ok());
    h.key("Escape", EventFlags::EMPTY);
    assert!(h.store().get_by_test_id("ed-mentions").is_err());
    h.type_text("Hi @carol @", caret(11));
    assert!(h.store().get_by_test_id("ed-mentions").is_ok());
    h.type_text("Hi @carol @\t", caret(12));
    assert_eq!(last(&log), "Hi @carol @alice ");
    // Pointer selection of an option still works.
    h.type_text("Hi @carol @alice @c", caret(19));
    h.press("ed-mention-carol");
    assert_eq!(last(&log), "Hi @carol @alice @carol ");
}

#[test]
fn mention_options_keep_their_nodes_and_complete_on_the_first_tap() {
    let log = Log::default();
    let l = Rc::clone(&log);
    let mut h = Harness::new(move || mention_editor(&l));
    let handles = ["alice", "bob", "carol"];
    let nodes = |h: &Harness| handles.map(|n| h.id(&format!("ed-mention-{n}")));
    let selected = |h: &Harness, n: &str| h.a11y(&format!("ed-mention-{n}")).selected();
    h.type_text("@", caret(1));
    let mounted = nodes(&h);
    // Hover and arrow keys move the highlight without remounting a single option.
    h.pointer_enter("ed-mention-carol");
    assert_eq!(selected(&h, "carol"), Some(AriaTriState::True));
    assert_eq!(nodes(&h), mounted, "hover keeps the option nodes");
    h.key("ArrowDown", EventFlags::EMPTY);
    assert_eq!(selected(&h, "alice"), Some(AriaTriState::True));
    assert_eq!(selected(&h, "carol"), Some(AriaTriState::False));
    assert_eq!(nodes(&h), mounted, "arrow keys keep the option nodes");
    // A mouse click on a non-active option: the enter that makes it active must not tear down
    // the node the following down / up / press target.
    h.tap("ed-mention-bob", NV_POINTER_TYPE_MOUSE);
    assert_eq!(last(&log), "@bob ");
    assert!(h.store().get_by_test_id("ed-mentions").is_err());

    // A touch enter is not a hover: the highlight stays, and the tap completes its own option.
    h.type_text("@bob @", caret(6));
    let mounted = nodes(&h);
    let before = handles.map(|n| selected(&h, n));
    h.pointer(
        "ed-mention-carol",
        NV_POINTER_TYPE_TOUCH,
        &[InteractionEvent::PointerEnter],
        false,
    );
    assert_eq!(
        handles.map(|n| selected(&h, n)),
        before,
        "touch enter moves no highlight"
    );
    assert_eq!(nodes(&h), mounted);
    h.tap("ed-mention-carol", NV_POINTER_TYPE_TOUCH);
    assert_eq!(last(&log), "@bob @carol ");
    assert_eq!(h.row().1, caret(12));
}

#[test]
fn controlled_value_syncs_both_ways_and_reverts_rejected_edits() {
    let value = Rc::new(RefCell::new(None::<LocalSignal<String>>));
    let accept = Rc::new(RefCell::new(true));
    let (v, a) = (Rc::clone(&value), Rc::clone(&accept));
    let mut h = Harness::new(move || {
        let sig = LocalSignal::new("# Doc".to_owned());
        *v.borrow_mut() = Some(sig);
        let a = Rc::clone(&a);
        MarkdownInput::new()
            .initial_value("ignored".to_owned())
            .value(move || Some(sig.get()))
            .id_prefix("ed".to_owned())
            .initial_mode(MarkdownInputMode::Split)
            .show_stats(true)
            .on_change(move |next: String| {
                if *a.borrow() {
                    sig.set(next);
                }
            })
    });
    let sig = value.borrow().expect("signal");
    assert_eq!(h.row().0, "# Doc");
    assert!(h.text_of("ed-preview").contains("Doc"));
    assert_eq!(h.text_of("ed-stats"), "2 words|5 characters");

    h.type_text("# Doc and 🚀", caret(14));
    assert_eq!(h.run(|| sig.peek()), "# Doc and 🚀");
    let echo_gen = h.row().2;
    assert_eq!(
        echo_gen, 0,
        "accepted typing is not echoed back to the host"
    );
    assert_eq!(h.text_of("ed-stats"), "4 words|11 characters");

    // External change: pushed to the host with a new value_gen and a clamped selection.
    h.run(|| sig.set("Reset".to_owned()));
    h.commit();
    let (val, s, value_gen, _) = h.row();
    assert_eq!((val.as_str(), s), ("Reset", caret(5)));
    assert!(value_gen > echo_gen);
    // Nobody typed that here, so it is no step to undo, and neither is what it replaced.
    h.press("ed-undo");
    assert_eq!(h.run(|| sig.peek()), "Reset");
    h.type_text("Reset by app", caret(12));
    h.press("ed-undo");
    assert_eq!(h.run(|| sig.peek()), "Reset");
    h.type_text("# Doc and 🚀", caret(14));

    // A parent that rejects the edit keeps the editor on its value.
    *accept.borrow_mut() = false;
    let before = h.row().2;
    h.type_text("# Doc and 🚀!", caret(15));
    let (val, _, value_gen, _) = h.row();
    assert_eq!(val, "# Doc and 🚀");
    assert!(value_gen > before);
}

#[test]
fn preview_task_checkboxes_edit_the_source_as_undoable_commands() {
    let log = Log::default();
    let app_toggles = Rc::new(RefCell::new(Vec::<(usize, bool)>::new()));
    let (l, t) = (Rc::clone(&log), Rc::clone(&app_toggles));
    let mut h = Harness::new(move || {
        let t = Rc::clone(&t);
        let cbs = nativeview_markdown::MarkdownCallbacks::new()
            .with_on_toggle_task(move |i, c| t.borrow_mut().push((i, c)));
        editor("- [ ] a\n```\n- [ ] code\n```\n- [ ] 🚀 b", &l)
            .initial_mode(MarkdownInputMode::Split)
            .callbacks(Some(cbs))
    });
    h.select(caret(3));
    h.press("md-task-checkbox-1");
    assert_eq!(last(&log), "- [ ] a\n```\n- [ ] code\n```\n- [x] 🚀 b");
    assert_eq!(app_toggles.borrow().as_slice(), [(1, true)]);
    assert_eq!(h.row().1, caret(3), "the editor selection is kept");
    h.press("ed-undo");
    assert_eq!(last(&log), "- [ ] a\n```\n- [ ] code\n```\n- [ ] 🚀 b");
}

#[test]
fn split_textarea_fills_its_pane_when_the_preview_is_taller() {
    // A preview taller than the 140 pt textarea minimum stretches the split row; the textarea must
    // fill its pane instead of leaving the source clipped above blank space.
    let source = (0..24)
        .map(|i| format!("- [ ] item {i}\n"))
        .collect::<String>();
    let log: Log = Rc::new(RefCell::new(Vec::new()));
    let h = Harness::new(move || editor(&source, &log).initial_mode(MarkdownInputMode::Split));
    let (_, pane_h) = h.size("ed-textarea", true);
    let (_, area_h) = h.size("ed-textarea", false);
    assert!(
        pane_h > 300.0,
        "preview should stretch the split row, got {pane_h}"
    );
    assert!(
        (area_h - pane_h).abs() < 0.5,
        "textarea {area_h} must fill its pane {pane_h}"
    );

    // A short source keeps the textarea minimum in Write mode.
    let log: Log = Rc::new(RefCell::new(Vec::new()));
    let h = Harness::new(move || editor("short", &log).initial_mode(MarkdownInputMode::Write));
    let (_, area_h) = h.size("ed-textarea", false);
    assert!(
        (139.5..200.0).contains(&area_h),
        "write-mode textarea keeps its minimum, got {area_h}"
    );
}
