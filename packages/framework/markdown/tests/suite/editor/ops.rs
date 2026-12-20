//! Pure editing operations: inline / block toggles, active-format detection, indentation, task
//! checkbox toggling, mention completion, insertion detection, and history coalescing.

use nativeview_markdown::{
    ActiveMarkdownFormats, MarkdownEdit, MarkdownEditKind, MarkdownEditorHistory,
    MarkdownFormatAction as A, TextSelection, active_markdown_formats, active_mention_query,
    apply_indent, apply_markdown_format, apply_mention_completion, locate_insertion,
    toggle_task_checkbox,
};

pub(super) fn sel(a: usize, b: usize) -> TextSelection {
    TextSelection::new(a as u32, b as u32)
}

pub(super) fn caret(a: usize) -> TextSelection {
    TextSelection::collapsed(a as u32)
}

/// Selection covering the first occurrence of `needle` in `text`.
pub(super) fn select(text: &str, needle: &str) -> TextSelection {
    let s = text.find(needle).expect("needle present");
    sel(s, s + needle.len())
}

fn selected(edit: &MarkdownEdit) -> &str {
    let (a, b) = edit.selection.ordered();
    &edit.text[a as usize..b as usize]
}

#[test]
fn inline_toggles_wrap_and_unwrap_mid_document_with_exact_selection_across_utf8() {
    let doc = "Intro 🚀 line\nHi 🚀 world and 你好 there\nTail";
    let cases = [
        (A::Bold, "**"),
        (A::Italic, "*"),
        (A::Strikethrough, "~~"),
        (A::InlineCode, "`"),
    ];
    for (action, m) in cases {
        for needle in ["world", "你好", "🚀 world"] {
            let start = doc.find(needle).unwrap();
            let on = apply_markdown_format(doc, select(doc, needle), action);
            assert_eq!(
                on.text,
                format!(
                    "{}{m}{needle}{m}{}",
                    &doc[..start],
                    &doc[start + needle.len()..]
                )
            );
            assert_eq!(
                selected(&on),
                needle,
                "{action:?} keeps the selection on the text"
            );
            // Selected inner text → unwrap.
            let off = apply_markdown_format(&on.text, on.selection, action);
            assert_eq!(off.text, doc);
            assert_eq!(off.selection, select(doc, needle));
            // Collapsed caret inside the span → unwrap, caret stays on the same character.
            let inside = start + m.len() + needle.len();
            let off_caret = apply_markdown_format(&on.text, caret(inside), action);
            assert_eq!(off_caret.text, doc);
            assert_eq!(off_caret.selection, caret(start + needle.len()));
            // Selection covering the delimiters → unwrap to the inner text.
            let whole = format!("{m}{needle}{m}");
            let off_whole = apply_markdown_format(&on.text, select(&on.text, &whole), action);
            assert_eq!(off_whole.text, doc);
            assert_eq!(selected(&off_whole), needle);
        }
    }
}

#[test]
fn inline_toggles_respect_nesting_whitespace_and_placeholders() {
    // Italic on bold text nests, and toggling italic off leaves the bold intact.
    let on = apply_markdown_format("a **word** b", select("a **word** b", "word"), A::Italic);
    assert_eq!(on.text, "a ***word*** b");
    let f = active_markdown_formats(&on.text, on.selection);
    assert!(f.bold && f.italic);
    let off = apply_markdown_format(&on.text, on.selection, A::Italic);
    assert_eq!(off.text, "a **word** b");
    assert_eq!(selected(&off), "word");
    let off_bold = apply_markdown_format(&on.text, on.selection, A::Bold);
    assert_eq!(off_bold.text, "a *word* b");

    // Surrounding whitespace in the selection stays outside the delimiters.
    let ws = apply_markdown_format(
        "say hello world",
        select("say hello world", " hello "),
        A::Bold,
    );
    assert_eq!(ws.text, "say **hello** world");
    assert_eq!(selected(&ws), "hello");

    // Collapsed caret outside any span inserts a selected placeholder.
    let ph = apply_markdown_format("ab", caret(1), A::Bold);
    assert_eq!(ph.text, "a**bold text**b");
    assert_eq!(selected(&ph), "bold text");

    // Caret just after a closed span is not inside it: a new span is inserted.
    let after = apply_markdown_format("**b** x", caret(5), A::Bold);
    assert_eq!(after.text, "**b****bold text** x");
}

#[test]
fn links_wrap_urls_text_and_unwrap_from_label_or_destination() {
    let url = apply_markdown_format("https://nativeview.org", sel(0, 22), A::Link);
    assert_eq!(url.text, "[link](https://nativeview.org)");
    assert_eq!(selected(&url), "link");

    let doc = "see docs now";
    let on = apply_markdown_format(doc, select(doc, "docs"), A::Link);
    assert_eq!(on.text, "see [docs](https://) now");
    assert_eq!(selected(&on), "https://");
    assert!(active_markdown_formats(&on.text, on.selection).link);
    // Caret in the destination unwraps back to the label.
    let off = apply_markdown_format(&on.text, on.selection, A::Link);
    assert_eq!(off.text, doc);
    assert_eq!(off.selection, caret(8));
    // Caret in the label unwraps too.
    let off_label = apply_markdown_format(&on.text, caret(6), A::Link);
    assert_eq!(off_label.text, doc);
    assert_eq!(off_label.selection, caret(5));
}

#[test]
fn block_toggles_preserve_caret_and_handle_mixed_lines() {
    let h = apply_markdown_format("# Title", caret(3), A::Heading(2));
    assert_eq!((h.text.as_str(), h.selection), ("## Title", caret(4)));
    assert_eq!(
        apply_markdown_format(&h.text, h.selection, A::Heading(2)).text,
        "Title"
    );

    let mut text = "Title".to_owned();
    let mut sel_now = caret(2);
    for expected in ["# Title", "## Title", "### Title", "Title"] {
        let next = apply_markdown_format(&text, sel_now, A::HeadingCycle);
        assert_eq!(next.text, expected);
        assert_eq!(&next.text[next.selection.focus as usize..], "tle");
        (text, sel_now) = (next.text, next.selection);
    }

    let ol = apply_markdown_format("Alpha\nBeta", sel(0, 10), A::OrderedList);
    assert_eq!(ol.text, "1. Alpha\n2. Beta");
    assert_eq!(selected(&ol), "Alpha\n2. Beta");
    assert_eq!(
        apply_markdown_format(&ol.text, ol.selection, A::OrderedList).text,
        "Alpha\nBeta"
    );

    // Mixed markers convert; indentation and blank lines are kept.
    let mixed = "  - a\n\n1. b\nc";
    let tasks = apply_markdown_format(mixed, sel(0, mixed.len()), A::TaskList);
    assert_eq!(tasks.text, "  - [ ] a\n\n- [ ] b\n- [ ] c");
    let plain = apply_markdown_format(&tasks.text, sel(0, tasks.text.len()), A::TaskList);
    assert_eq!(plain.text, "  a\n\nb\nc");

    let q = apply_markdown_format("one\ntwo", sel(0, 7), A::Blockquote);
    assert_eq!(q.text, "> one\n> two");
    assert_eq!(
        apply_markdown_format(&q.text, q.selection, A::Blockquote).text,
        "one\ntwo"
    );

    // A selection ending at the start of the next line does not touch that line.
    let b = apply_markdown_format("x\ny", sel(0, 2), A::BulletList);
    assert_eq!(b.text, "- x\ny");
}

#[test]
fn code_block_wraps_selection_and_unwraps_from_inside() {
    let on = apply_markdown_format(
        "a\nlet x;\nb",
        select("a\nlet x;\nb", "let x;"),
        A::CodeBlock,
    );
    assert_eq!(on.text, "a\n```\nlet x;\n```\nb");
    assert_eq!(selected(&on), "let x;");
    assert!(active_markdown_formats(&on.text, on.selection).code_fence);
    let off = apply_markdown_format(&on.text, on.selection, A::CodeBlock);
    assert_eq!(off.text, "a\nlet x;\nb");
    assert_eq!(selected(&off), "let x;");
}

#[test]
fn active_formats_cover_every_kind_and_boundaries() {
    let at = |text: &str, needle: &str| {
        let i = text.find(needle).unwrap() + needle.len() / 2;
        active_markdown_formats(text, caret(i))
    };
    let f = at("# Title **bold**", "bold");
    assert_eq!((f.heading_level, f.bold), (1, true));
    assert!(at("a *it* b", "it").italic);
    assert!(at("a _it_ b", "it").italic);
    assert!(!at("snake_case_name", "case").italic);
    assert!(at("x ~~gone~~ y", "gone").strikethrough);
    assert!(at("x `co*de*` y", "co").inline_code);
    assert!(
        !at("x `co*de*` y", "de").italic,
        "no emphasis inside code spans"
    );
    assert!(at("[label](https://u.rs)", "u.rs").link);
    assert!(at("> quoted", "quoted").blockquote);
    assert!(at("- item", "item").bullet_list);
    assert!(at("  3. item", "item").ordered_list);
    let task = at("- [x] done", "done");
    assert!(task.task_list && !task.bullet_list);
    assert!(at("> - [ ] nested", "nested").task_list);
    let fenced = "text\n```rust\nlet **x** = 1;\n```\nafter **y**";
    let code = at(fenced, "let");
    assert!(code.code_fence && !code.bold);
    assert_eq!(
        at(fenced, "y"),
        ActiveMarkdownFormats {
            bold: true,
            ..Default::default()
        }
    );
    // UTF-8: caret right after an emoji inside bold.
    let emoji = "**🚀x**";
    assert!(active_markdown_formats(emoji, caret(6)).bold);
    // Boundaries: caret before the opener / after the closer is outside.
    assert!(!active_markdown_formats("**b** c", caret(0)).bold);
    assert!(!active_markdown_formats("**b** c", caret(5)).bold);
    assert!(active_markdown_formats("**b** c", caret(2)).bold);
    // A selection spanning lines reports line formats of the first line only.
    let multi = active_markdown_formats("# **a**\n**b**", sel(4, 12));
    assert_eq!((multi.heading_level, multi.bold), (1, false));
    assert!(
        ActiveMarkdownFormats {
            task_list: true,
            ..Default::default()
        }
        .is_active(A::TaskList)
    );
    assert!(
        ActiveMarkdownFormats {
            heading_level: 2,
            ..Default::default()
        }
        .is_active(A::HeadingCycle)
    );
}

#[test]
fn indent_and_outdent_map_selection_through_every_line() {
    let ind = apply_indent("a\nb\nc", sel(0, 5), false);
    assert_eq!(ind.text, "  a\n  b\n  c");
    assert_eq!(ind.selection, sel(2, 11));
    // Direction (anchor after focus) is preserved.
    let rev = apply_indent("a\nb\nc", sel(5, 0), false);
    assert_eq!(rev.selection, sel(11, 2));
    let out = apply_indent("  a\n\tb\n c\nd", sel(0, 12), true);
    assert_eq!(out.text, "a\nb\nc\nd");
    let one = apply_indent("  - item", caret(8), true);
    assert_eq!((one.text.as_str(), one.selection), ("- item", caret(6)));
    // Blank lines inside a multi-line selection stay empty; a blank caret line indents.
    assert_eq!(apply_indent("a\n\nb", sel(0, 4), false).text, "  a\n\n  b");
    assert_eq!(apply_indent("", caret(0), false).text, "  ");
    // Caret inside the removed indentation clamps to the line start.
    assert_eq!(apply_indent("  你好", caret(1), true).selection, caret(0));
    assert_eq!(apply_indent("  你好", caret(5), true).selection, caret(3));
}

#[test]
fn toggle_task_checkbox_skips_fenced_code_and_counts_nested_items() {
    let src = "- [ ] one\n```\n- [ ] fake\n```\n- [x] two\n> - [ ] three\n  * [X] four";
    assert_eq!(
        toggle_task_checkbox(src, 0, true).as_deref(),
        Some("- [x] one\n```\n- [ ] fake\n```\n- [x] two\n> - [ ] three\n  * [X] four")
    );
    assert_eq!(
        toggle_task_checkbox(src, 1, false).as_deref(),
        Some("- [ ] one\n```\n- [ ] fake\n```\n- [ ] two\n> - [ ] three\n  * [X] four")
    );
    assert!(
        toggle_task_checkbox(src, 2, true)
            .unwrap()
            .contains("> - [x] three")
    );
    assert!(
        toggle_task_checkbox(src, 3, false)
            .unwrap()
            .ends_with("  * [ ] four")
    );
    assert_eq!(toggle_task_checkbox(src, 1, true), None, "already checked");
    assert_eq!(toggle_task_checkbox(src, 4, true), None, "out of range");
    assert_eq!(toggle_task_checkbox("~~~\n- [ ] x\n~~~", 0, true), None);
    // Indices match `MarkdownView`'s checkbox numbering across directives and MDX components.
    let rendered = "- [ ] a\n:::callout{kind=\"info\"}\n- [ ] b\n:::\n<Callout kind=\"tip\">\n- [x] c\n</Callout>";
    assert!(
        toggle_task_checkbox(rendered, 1, true)
            .unwrap()
            .contains("- [x] b")
    );
    assert!(
        toggle_task_checkbox(rendered, 2, false)
            .unwrap()
            .contains("- [ ] c")
    );
    assert_eq!(
        toggle_task_checkbox("- [ ] 🚀\r\n- [ ] b", 1, true).as_deref(),
        Some("- [ ] 🚀\r\n- [x] b")
    );
    // Same-line nested tasks toggle their own checkbox.
    let same = "- [ ] - [x] nested\n- [ ] after";
    assert_eq!(
        toggle_task_checkbox(same, 1, false).as_deref(),
        Some("- [ ] - [ ] nested\n- [ ] after")
    );
    assert_eq!(
        toggle_task_checkbox(same, 0, true).as_deref(),
        Some("- [x] - [x] nested\n- [ ] after")
    );
    assert_eq!(
        toggle_task_checkbox(same, 2, true).as_deref(),
        Some("- [ ] - [x] nested\n- [x] after")
    );
    assert_eq!(toggle_task_checkbox(same, 0, false), None, "already open");
    assert_eq!(
        toggle_task_checkbox("> 1. [ ] * [ ] + [X] deep", 2, false).as_deref(),
        Some("> 1. [ ] * [ ] + [ ] deep")
    );
}

#[test]
fn mention_query_completion_insertion_detection_and_history_coalescing() {
    assert_eq!(active_mention_query("Hi @ali", 7), Some((3, "ali")));
    assert_eq!(active_mention_query("email@domain.com", 16), None);
    assert_eq!(active_mention_query("@", 1), Some((0, "")));
    let done = apply_mention_completion("Hi @ali there", 3, 7, "alice");
    assert_eq!(
        (done.text.as_str(), done.selection),
        ("Hi @alice  there", caret(10))
    );

    // `Enter` after "- a": the caret hint disambiguates the repeated "\n".
    assert_eq!(
        locate_insertion("- a\n- b", "- a\n\n- b", "\n", [4, 0]),
        Some((3, 3))
    );
    assert_eq!(locate_insertion("ab", "a\tb", "\t", [99, 99]), Some((1, 1)));
    assert_eq!(
        locate_insertion("a big b", "a \n b", "\n", [3, 0]),
        Some((2, 5))
    );
    assert_eq!(locate_insertion("ab", "axb", "\n", [2, 2]), None);
    assert_eq!(locate_insertion("ab", "a\n\nb", "\n", [2, 2]), None);

    let mut h = MarkdownEditorHistory::with_limit(String::new(), 8);
    for (t, c) in [("h", 1), ("he", 2), ("hel", 3), ("hel ", 4), ("hel w", 5)] {
        h.push(
            MarkdownEdit::new(t.to_owned(), caret(c)),
            MarkdownEditKind::Typing,
        );
    }
    assert_eq!(h.undo().map(|e| e.text.as_str()), Some("hel "));
    assert_eq!(h.undo().map(|e| e.text.as_str()), Some(""));
    assert!(h.undo().is_none());
    assert_eq!(
        h.redo().map(|e| (e.text.as_str(), e.selection)),
        Some(("hel ", caret(4)))
    );
    h.push(
        MarkdownEdit::new("**hel **".to_owned(), sel(2, 6)),
        MarkdownEditKind::Command,
    );
    assert!(!h.can_redo());
    h.push(
        MarkdownEdit::new("**hel **x".to_owned(), caret(9)),
        MarkdownEditKind::Typing,
    );
    assert_eq!(
        h.undo().map(|e| e.selection),
        Some(sel(2, 6)),
        "commands are separate steps"
    );

    let mut bounded = MarkdownEditorHistory::with_limit("v0".to_owned(), 3);
    for v in ["v1", "v2", "v3"] {
        bounded.push(
            MarkdownEdit::new(v.to_owned(), caret(2)),
            MarkdownEditKind::Command,
        );
    }
    assert_eq!(bounded.undo().map(|e| e.text.as_str()), Some("v2"));
    assert_eq!(bounded.undo().map(|e| e.text.as_str()), Some("v1"));
    assert!(bounded.undo().is_none());
}
