//! Fields with formatted text in a real browser: the caret stands where the letters are, the model
//! decides what the field shows, and nothing anybody writes is lost.
//!
//! `CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node scripts/wasm-browser-test-runner.mjs" cargo test -p nativeview-text-input-web --target wasm32-unknown-unknown --test wasm_rich`

#![cfg(target_arch = "wasm32")]

mod rich_page;

use nativeview_text_input::{TextInputEvent, TextInputSpan, TextInputSpans};
use rich_page::{Page, bold, document, selection, tick};
use wasm_bindgen::JsCast;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};
use web_sys::{Element, HtmlElement, InputEvent, InputEventInit, Node};

wasm_bindgen_test_configure!(run_in_browser);

const LONG: &str =
    "The full price is due within fourteen days of the invoice being received by them.";

/// Every character is where the browser says the caret before it is, whatever the letters look
/// like and wherever the lines break.
#[wasm_bindgen_test]
fn the_caret_stands_where_the_letters_are() {
    let span = || TextInputSpan::new(9, 60);
    for (name, span) in [
        ("plain", TextInputSpan::new(0, 1)),
        ("bold", span().with_font_weight(700)),
        ("monospace", span().monospace()),
        ("italic", span().italic()),
    ] {
        let page = Page::new(LONG, &TextInputSpans::from_spans([span]));
        let field = page.field();
        assert_eq!(field.child_element_count(), field.children().length());
        let mut lines = Vec::new();
        for at in 0..LONG.len() as u32 {
            let range = document().create_range().expect("range");
            let (node, start) = page.place(at + 1);
            range.set_start(&node, start - 1).expect("start");
            range.set_end(&node, start).expect("end");
            let letter = range.get_bounding_client_rect();
            if letter.width() == 0.0 {
                continue; // The space at which a line breaks.
            }
            if lines.last() != Some(&letter.y()) {
                lines.push(letter.y());
            }
            // The left quarter of a letter belongs to the place before it.
            let (x, y) = (
                letter.x() + letter.width() * 0.25,
                letter.y() + letter.height() * 0.5,
            );
            let hit = document()
                .caret_position_from_point(x as f32, y as f32)
                .expect("hit");
            let before = document().create_range().expect("range");
            before.set_start(&field, 0).expect("start");
            before
                .set_end(&hit.offset_node().expect("node"), hit.offset())
                .expect("end");
            assert_eq!(String::from(before.to_string()).len() as u32, at, "{name}");
            page.select(at, at);
            let caret = selection()
                .get_range_at(0)
                .expect("range")
                .get_bounding_client_rect();
            // Where a line breaks, the browser measures the caret at the end of the line before.
            if caret.y() == letter.y() && caret.height() > 0.0 {
                let (caret, letter) = (caret.x(), letter.x());
                assert!(
                    (caret - letter).abs() < 1.0,
                    "{name} {at}: {caret} {letter}"
                );
            }
        }
        assert!(lines.len() >= 2, "{name} wraps");
    }
}

#[wasm_bindgen_test]
fn typing_is_canceled_and_written_by_the_field() {
    let mut page = Page::new("ab cd ef", &bold(3, 5));
    page.select(5, 5);
    page.reports();
    assert!(page.input("insertText", Some("ü"), None));
    assert_eq!(page.text(), "ab cdü ef");
    assert_eq!(page.bold(), "cdü");
    assert_eq!(page.changes(), [("ab cdü ef".to_owned(), Some((7, 7)))]);
    // A word deletion and a correction name the range they are about.
    assert!(page.input("deleteWordBackward", None, Some((3, 6))));
    assert_eq!(page.text(), "ab  ef");
    assert!(page.input("insertReplacementText", Some("AB"), Some((0, 2))));
    assert!(page.input("insertParagraph", None, Some((2, 2))));
    assert_eq!(page.text(), "AB\n  ef");
    // Formatting is the app's.
    assert!(page.input("formatBold", None, None));
    assert_eq!(page.text(), "AB\n  ef");
    assert_eq!(page.bold(), "");
}

#[wasm_bindgen_test]
fn the_first_bold_word_keeps_element_focus_and_selection() {
    let mut page = Page::new("one two three", &TextInputSpans::new());
    let before = page.field();
    page.select(4, 7);
    page.reports();
    page.edit(|e| {
        e.spans(Some(&bold(4, 7)));
    });
    assert_eq!(page.bold(), "two");
    assert_eq!(page.field(), before);
    assert_eq!(document().active_element().as_ref(), Some(before.as_ref()));
    assert_eq!(String::from(selection().to_string()), "two");
    page.edit(|e| {
        e.spans(None);
    });
    assert_eq!(page.field(), before);
    assert_eq!(String::from(selection().to_string()), "two");
}

#[wasm_bindgen_test]
fn a_change_by_others_moves_the_caret_along() {
    let mut page = Page::new("one two", &bold(4, 7));
    page.select(5, 5);
    page.edit(|e| {
        e.value("zero one two").spans(Some(&bold(9, 12)));
    });
    assert_eq!(page.text(), "zero one two");
    page.reports();
    assert!(page.input("insertText", Some("X"), None));
    assert_eq!(
        page.changes(),
        [("zero one tXwo".to_owned(), Some((11, 11)))]
    );
}

/// Chrome on Android calls a deletion next to the caret cancelable and makes it anyway.
#[wasm_bindgen_test]
async fn a_canceled_deletion_the_browser_makes_anyway_is_taken_back() {
    let mut page = Page::new("ab cd ef", &bold(3, 5));
    page.select(5, 5);
    page.reports();
    let run = page.place(5).0.parent_node().expect("run");
    assert!(page.input("deleteContentBackward", None, Some((4, 5))));
    // In a text, and with elements.
    let text: web_sys::Text = page.place(4).0.unchecked_into();
    text.delete_data(0, 1).expect("delete");
    page.field().remove_child(&run).expect("remove");
    let init = InputEventInit::new();
    init.set_bubbles(true);
    init.set_input_type("deleteContentBackward");
    page.fire(&InputEvent::new_with_event_init_dict("input", &init).expect("event"));
    // At last it puts the caret where its own deletion would have left it.
    page.select(2, 2);
    tick().await;
    assert_eq!((page.text(), page.bold()), ("ab c ef".into(), "c".into()));
    assert_eq!(page.changes(), [("ab c ef".to_owned(), Some((4, 4)))]);
    // What somebody writes later stays.
    let later = js_sys::Promise::new(&mut |done, _| {
        let window = web_sys::window().expect("window");
        let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(&done, 30);
    });
    let _ = wasm_bindgen_futures::JsFuture::from(later).await;
    let text: web_sys::Text = page.place(4).0.unchecked_into();
    text.append_data("x").expect("append");
    tick().await;
    assert_eq!(page.changes(), [("ab cx ef".to_owned(), Some((4, 4)))]);
}

#[wasm_bindgen_test]
fn enter_writes_nothing_into_a_field_of_one_line() {
    let mut page = Page::with("ab", &bold(0, 1), |_| {});
    page.select(2, 2);
    page.reports();
    assert!(page.input("insertParagraph", None, None));
    assert_eq!(page.text(), "ab");
    assert_eq!(page.changes(), []);
}

/// The browser writes composed text itself; the field reads it when the composition ends.
#[wasm_bindgen_test]
fn composed_text_belongs_to_the_browser_until_it_is_done() {
    let mut page = Page::new("ab cd ef", &bold(3, 5));
    page.select(4, 4);
    page.reports();
    page.compose("compositionstart", "");
    assert!(
        !page.input("insertCompositionText", Some("に"), None),
        "left to the browser"
    );
    let (node, at) = page.place(4);
    let text: web_sys::Text = node.unchecked_into();
    text.insert_data(at, "に").expect("insert");
    page.compose("compositionupdate", "に");
    // The app formats something else meanwhile: the text being composed stays as it is.
    page.edit(|e| {
        e.spans(Some(&bold(0, 2)));
    });
    assert_eq!(page.text(), "ab cにd ef");
    text.replace_data(at, 1, "日本").expect("replace");
    page.compose("compositionend", "日本");
    assert_eq!(page.text(), "ab c日本d ef");
    assert_eq!(page.bold(), "c日本d");
    let reports = page.reports();
    let text = reports
        .iter()
        .find(|r| r.0 == TextInputEvent::Change)
        .expect("change");
    assert_eq!(text.1, "ab c日本d ef");
}

/// Keyboards on Android compose the word the caret is put into, before anything is typed.
#[wasm_bindgen_test]
fn changes_by_others_do_not_wait_for_a_caret_resting_in_a_word() {
    let mut page = Page::new("one two", &TextInputSpans::new());
    page.select(5, 5);
    page.compose("compositionstart", "");
    page.edit(|e| {
        e.value("zero one two").spans(Some(&bold(0, 4)));
    });
    assert_eq!(
        (page.text(), page.bold()),
        ("zero one two".into(), "zero".into())
    );
    page.compose("compositionend", "two");
    assert_eq!(page.text(), "zero one two");
    assert_eq!(page.changes(), []);
}

#[wasm_bindgen_test]
fn a_canceled_composition_shows_what_arrived_meanwhile() {
    let mut page = Page::new("ab cd", &TextInputSpans::new());
    page.select(2, 2);
    page.compose("compositionstart", "");
    let (node, at) = page.place(2);
    let text: web_sys::Text = node.unchecked_into();
    text.insert_data(at, "x").expect("insert");
    page.edit(|e| {
        e.spans(Some(&bold(3, 5)));
    });
    assert_eq!(page.bold(), "", "waits for the text being composed");
    text.delete_data(at, 1).expect("delete");
    page.compose("compositionend", "");
    assert_eq!((page.text(), page.bold()), ("ab cd".into(), "cd".into()));
    assert_eq!(page.changes(), []);
}

/// Spell checkers, translators, and dictation write into the page without asking. Their text is
/// taken over, whatever else they leave behind is put right, and the app hears of every text.
#[wasm_bindgen_test]
async fn what_others_write_reaches_the_model_and_nothing_else_stays() {
    let mut page = Page::new("one two three four", &bold(4, 7));
    let mut seed = 7_u32;
    let mut random = move |below: u32| {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        (seed >> 16) % below
    };
    let mut known = page.text();
    for round in 0..150 {
        let field = page.field();
        let runs = field.child_nodes();
        let run = runs.item(random(runs.length().max(1)));
        let text = run.as_ref().and_then(Node::first_child);
        let kind = random(6);
        let mut replaced = false;
        match (kind, run, text) {
            (0, _, Some(text)) => text.set_node_value(Some("changed")),
            (1, Some(run), _) => drop(field.remove_child(&run)),
            (2, _, _) => {
                let node = document().create_text_node(" loose ");
                field.append_child(&node).expect("append");
            }
            (3, Some(run), _) => {
                let font = document().create_element("font").expect("font");
                field.replace_child(&font, &run).expect("replace");
                font.append_child(&run).expect("wrap");
            }
            (4, Some(run), _) => {
                let el: Element = run.unchecked_into();
                el.set_attribute("style", "color:red").expect("style");
                el.append_child(&document().create_element("b").expect("b"))
                    .expect("append");
            }
            _ => {
                field.set_inner_html("<div>new <i>text</i></div><div>here</div>");
                replaced = true;
            }
        }
        let written = page.text();
        tick().await;
        let shown = page.text();
        for change in page.changes() {
            known = change.0;
        }
        assert_eq!(
            shown, known,
            "round {round}, kind {kind}: shown and known differ"
        );
        // Blocks somebody puts in are lines.
        let written = if replaced {
            "new text\nhere".to_owned()
        } else {
            written
        };
        assert_eq!(shown, written, "round {round}, kind {kind}: text was lost");
        let html = page.field().inner_html();
        assert!(
            !html.contains("<font") && !html.contains("<b>") && !html.contains("<div"),
            "{html}"
        );
        assert!(!html.contains("color:red"), "{html}");
        if random(8) == 0 {
            // The app goes on from what it knows.
            page.edit(|e| {
                e.value("one two three four").spans(Some(&bold(4, 7)));
            });
            known = page.text();
        }
    }
}

#[wasm_bindgen_test]
fn undo_and_redo_go_through_the_model() {
    let mut page = Page::new("ab", &TextInputSpans::new());
    page.select(2, 2);
    for letter in ["c", "d"] {
        page.input("insertText", Some(letter), None);
    }
    page.input("deleteContentBackward", None, Some((0, 1)));
    assert_eq!(page.text(), "bcd");
    page.reports();
    assert!(page.key("z", true, false));
    assert_eq!(page.text(), "abcd");
    // Safari sends several of these for one click.
    for _ in 0..4 {
        assert!(page.input("historyUndo", None, None), "from a menu");
    }
    assert_eq!(page.text(), "ab", "typing is one step");
    assert!(page.key("z", true, true));
    assert_eq!(page.text(), "abcd");
    let changes: Vec<_> = page.changes().into_iter().map(|c| c.0).collect();
    assert_eq!(changes, ["abcd", "ab", "abcd"]);
    // What somebody else wrote is not the user's to undo.
    page.edit(|e| {
        e.value("other");
    });
    page.key("z", true, false);
    assert_eq!(page.text(), "other");
}

#[wasm_bindgen_test]
fn copy_and_cut_give_the_text_of_the_field() {
    let mut page = Page::new("one two\nthree", &bold(4, 7));
    page.select(4, 10);
    let event = |name: &str| {
        let init = web_sys::ClipboardEventInit::new();
        init.set_bubbles(true);
        init.set_cancelable(true);
        init.set_clipboard_data(Some(&web_sys::DataTransfer::new().expect("data")));
        web_sys::ClipboardEvent::new_with_event_init_dict(name, &init).expect("event")
    };
    for (name, left) in [("copy", "one two\nthree"), ("cut", "one ree")] {
        let event = event(name);
        assert!(page.fire(&event), "{name}");
        let data = event.clipboard_data().expect("data");
        assert_eq!(data.get_data("text/plain").expect("text"), "two\nth");
        assert_eq!(data.get_data("text/html").expect("html"), "");
        assert_eq!(page.text(), left);
    }
    assert_eq!(page.changes().len(), 1);
}

#[wasm_bindgen_test]
fn a_read_only_field_can_be_selected_but_not_changed() {
    let mut page = Page::with("fixed", &TextInputSpans::new(), |e| {
        e.read_only(true);
    });
    page.select(1, 3);
    assert_eq!(String::from(selection().to_string()), "ix");
    assert!(page.input("insertText", Some("x"), None));
    assert!(page.input("deleteContentBackward", None, Some((0, 2))));
    page.compose("compositionstart", "");
    let (node, _) = page.place(0);
    node.set_node_value(Some("broken"));
    page.compose("compositionend", "x");
    assert_eq!(page.text(), "fixed");
    assert_eq!(page.changes(), []);
}

#[wasm_bindgen_test]
fn a_field_of_one_line_submits_on_enter_and_takes_no_breaks() {
    let mut page = Page::with("find", &TextInputSpans::new(), |e| {
        e.max_length(Some(8));
    });
    page.select(4, 4);
    page.reports();
    assert!(page.key("Enter", false, false));
    assert!(
        page.reports()
            .iter()
            .any(|r| r.0 == TextInputEvent::Submit && r.1 == "find")
    );
    page.input("insertFromPaste", Some(" a\r\nb🌍c"), None);
    assert_eq!(
        page.text(),
        "find a b",
        "a half emoji does not fit, so none goes in"
    );
}

#[wasm_bindgen_test]
fn a_selection_asked_for_early_waits_for_the_focus() {
    let mut page = Page::new("one two", &TextInputSpans::new());
    let other = document().create_element("input").expect("input");
    page.host.append_child(&other).expect("append");
    other.unchecked_ref::<HtmlElement>().focus().expect("focus");
    page.edit(|e| {
        e.selection_start(4).selection_end(7).selection_gen(1);
    });
    assert_eq!(
        document().active_element().as_ref(),
        Some(&other),
        "the focus stays"
    );
    page.field().focus().expect("focus");
    assert_eq!(String::from(selection().to_string()), "two");
}

#[wasm_bindgen_test]
fn the_empty_field_and_the_last_empty_line_can_be_typed_into() {
    let mut page = Page::new("", &TextInputSpans::new());
    assert!(page.field().has_attribute("data-nv-empty"));
    assert!(
        page.field().client_height() > 10,
        "an empty field is one line high"
    );
    page.field().focus().expect("focus");
    page.input("insertText", Some("a"), None);
    assert!(!page.field().has_attribute("data-nv-empty"));
    let one = page.field().client_height();
    page.input("insertParagraph", None, None);
    assert!(
        page.field().client_height() > one + 10,
        "the new line shows"
    );
    page.input("insertText", Some("b"), None);
    assert_eq!(page.text(), "a\nb");
    assert_eq!(page.changes().len(), 3);
    page.input("deleteSoftLineBackward", None, Some((0, 3)));
    assert_eq!(page.text(), "");
    assert!(page.field().has_attribute("data-nv-empty"));
}
