//! Smart `Enter` list / task / quote continuation and exits.

use nativeview_markdown::apply_smart_enter;

use super::ops::{caret, sel};

fn enter(text: &str, at: usize) -> Option<(String, u32)> {
    apply_smart_enter(text, caret(at)).map(|e| {
        assert!(e.selection.is_collapsed());
        (e.text, e.selection.focus)
    })
}

fn enter_end(text: &str) -> Option<(String, u32)> {
    enter(text, text.len())
}

fn some(text: &str) -> Option<(String, u32)> {
    Some((text.to_owned(), text.len() as u32))
}

#[test]
fn smart_enter_continues_bullets_ordered_tasks_and_quotes() {
    assert_eq!(enter_end("- foo"), some("- foo\n- "));
    assert_eq!(enter_end("  * foo"), some("  * foo\n  * "));
    assert_eq!(enter_end("+ 🚀"), some("+ 🚀\n+ "));
    assert_eq!(enter_end("1. one"), some("1. one\n2. "));
    assert_eq!(enter_end("  9) nine"), some("  9) nine\n  10) "));
    assert_eq!(enter_end("- [x] done"), some("- [x] done\n- [ ] "));
    assert_eq!(enter_end("  * [ ] 你好"), some("  * [ ] 你好\n  * [ ] "));
    assert_eq!(enter_end("> quote"), some("> quote\n> "));
    assert_eq!(enter_end("> > deep"), some("> > deep\n> > "));
    assert_eq!(enter_end("> - item"), some("> - item\n> - "));
    // Mid-document: the following lines are kept after the inserted prefix.
    assert_eq!(
        enter("- a\n- b\ntail", 3),
        Some(("- a\n- \n- b\ntail".to_owned(), 6))
    );
    // Caret mid-item splits the item.
    assert_eq!(enter("- foo bar", 6), Some(("- foo \n- bar".to_owned(), 9)));
    // A selection is replaced.
    let replaced = apply_smart_enter("- foo bar", sel(6, 9)).unwrap();
    assert_eq!(
        (replaced.text.as_str(), replaced.selection.focus),
        ("- foo \n- ", 9)
    );
}

#[test]
fn smart_enter_exits_empty_items_and_keeps_line_endings() {
    assert_eq!(enter_end("- foo\n- "), Some(("- foo\n".to_owned(), 6)));
    assert_eq!(enter_end("  3. "), Some((String::new(), 0)));
    assert_eq!(enter_end("- [ ] "), Some((String::new(), 0)));
    assert_eq!(enter_end("- [ ]"), Some((String::new(), 0)));
    assert_eq!(enter_end("> "), Some((String::new(), 0)));
    assert_eq!(enter_end("> - "), Some(("> ".to_owned(), 2)));
    assert_eq!(enter("- \nnext", 2), Some(("\nnext".to_owned(), 0)));
    // CRLF documents continue with CRLF.
    assert_eq!(
        enter("- a\r\n- b", 3),
        Some(("- a\r\n- \r\n- b".to_owned(), 7))
    );
}

#[test]
fn smart_enter_defers_to_plain_newlines_and_handles_fenced_code() {
    assert_eq!(enter_end("plain paragraph"), None);
    assert_eq!(enter_end("# Heading"), None);
    assert_eq!(enter("- foo", 1), None, "caret inside the marker");
    assert_eq!(
        enter_end("```\n- not a list"),
        None,
        "lists are not continued in code"
    );
    assert_eq!(enter_end("```\ncode"), None);
    assert_eq!(
        enter_end("```rust\n    let x = 1;"),
        some("```rust\n    let x = 1;\n    ")
    );
    assert_eq!(
        enter("```\n\tfn x()", 6),
        Some(("```\n\tf\n\tn x()".to_owned(), 8))
    );
    // After the closing fence, lists continue again.
    assert_eq!(enter_end("```\n```\n- a"), some("```\n```\n- a\n- "));
    // A multi-line selection is left to the host.
    assert_eq!(apply_smart_enter("- a\n- b", sel(1, 6)), None);
}
