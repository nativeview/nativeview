//! CommonMark emphasis nesting, link / image scoping, fenced-code and CRLF handling, selection
//! direction, blank-line block toggles, and `toggle_task_checkbox` parity with the GFM parser.

use nativeview_markdown::{
    ActiveMarkdownFormats, MarkdownFormatAction as A, TextSelection, active_markdown_formats,
    apply_markdown_format, apply_smart_enter, toggle_task_checkbox,
};

use super::ops::{caret, sel, select};

/// Active formats with the caret just after the first occurrence of `needle`'s first char.
fn at(text: &str, needle: &str) -> ActiveMarkdownFormats {
    let i = text.find(needle).expect("needle present");
    active_markdown_formats(text, caret(i + 1))
}

#[test]
fn nested_emphasis_follows_commonmark_delimiter_runs() {
    let t = "**a *b* c**";
    for (needle, bold, italic) in [("a", true, false), ("b", true, true), ("c", true, false)] {
        let f = at(t, needle);
        assert_eq!((f.bold, f.italic), (bold, italic), "{t} at {needle}");
    }
    let t = "***bold** and italic*";
    assert_eq!((at(t, "bold").bold, at(t, "bold").italic), (true, true));
    assert_eq!((at(t, "and").bold, at(t, "and").italic), (false, true));
    let t = "**bold *and italic***";
    assert_eq!((at(t, "bold").bold, at(t, "bold").italic), (true, false));
    assert_eq!((at(t, "and").bold, at(t, "and").italic), (true, true));
    // `_b** c_` cannot cross the `**` pair: `_` stays literal.
    let t = "**a _b** c_ **d**";
    assert_eq!((at(t, "b").bold, at(t, "b").italic), (true, false));
    assert_eq!((at(t, "c").bold, at(t, "c").italic), (false, false));
    assert!(at(t, "d").bold);
    // `***x***` is both; intraword `_` is literal, intraword `*` is emphasis.
    assert_eq!(
        (at("***x***", "x").bold, at("***x***", "x").italic),
        (true, true)
    );
    assert!(!at("snake_case_name", "case").italic);
    assert!(at("a*b*c", "b").italic);
    // Rule of 3: `*foo**bar*` is one emphasis around `foo**bar`.
    let t = "*foo**bar*";
    assert_eq!((at(t, "bar").italic, at(t, "bar").bold), (true, false));
    // GFM strikethrough pairs equal runs of one or two tildes only.
    assert!(at("~~gone~~", "gone").strikethrough);
    assert!(at("~gone~", "gone").strikethrough);
    assert!(!at("~~gone~", "gone").strikethrough);
    assert!(!at("~~~gone~~~", "gone").strikethrough);
    // Code spans bind tighter than emphasis.
    let t = "*a `*` b*";
    assert!(at(t, "b").italic);
    assert!(at(t, "`*`").inline_code);
}

#[test]
fn toggles_unwrap_the_innermost_matching_span() {
    let t = "**a *b* c**";
    let off = apply_markdown_format(t, caret(t.find('b').unwrap()), A::Italic);
    assert_eq!(off.text, "**a b c**");
    let off = apply_markdown_format(t, caret(t.find('b').unwrap()), A::Bold);
    assert_eq!(off.text, "a *b* c");
}

#[test]
fn link_labels_are_their_own_scope_and_images_are_not_links() {
    let t = "[a *b](https://x.com/a_b_) *c*";
    let f = at(t, "b](");
    assert!(f.link && !f.italic, "{f:?}");
    assert!(!at(t, "a_b_").italic, "destinations are never scanned");
    assert!(at(t, "c*").italic && !at(t, "c*").link);
    assert!(at("[x **y**](u)", "y").bold);

    let img = "See ![alt *text*](https://x.com/i.png) here";
    let f = at(img, "alt");
    assert!(!f.link, "an image is not a link: {f:?}");
    assert!(at(img, "text").italic);
    // Cmd/Ctrl+K inside an image inserts a link instead of stripping the image's brackets.
    let caret_in = caret(img.find("alt").unwrap() + 1);
    let edit = apply_markdown_format(img, caret_in, A::Link);
    assert!(
        edit.text
            .contains("![a[link](https://)lt *text*](https://x.com/i.png)")
    );
    // A real link next to an image still unwraps.
    let both = "![i](u) [l](v)";
    let off = apply_markdown_format(both, caret(both.find('l').unwrap()), A::Link);
    assert_eq!(off.text, "![i](u) l");
}

#[test]
fn link_labels_hold_images_and_code_and_destinations_balance_parentheses() {
    let badge = "x [![badge](https://x.com/b.svg)](https://example.com) y";
    let f = at(badge, "badge");
    assert!(f.link, "{f:?}");
    assert!(at(badge, "example").link, "caret in the destination");
    let off = apply_markdown_format(badge, caret(badge.find("badge").unwrap() + 1), A::Link);
    assert_eq!(off.text, "x ![badge](https://x.com/b.svg) y");

    let code = "[`arr[0]`](https://example.com)";
    let f = at(code, "arr");
    assert!(f.link && f.inline_code, "{f:?}");
    let off = apply_markdown_format(code, caret(3), A::Link);
    assert_eq!(off.text, "`arr[0]`");
    // A code span that crosses `]` hides it: no link.
    assert!(!at("[a`b](u) `c", "a").link);

    let rust = "see [Rust](https://en.wikipedia.org/wiki/Rust_(programming_language)) now";
    assert!(at(rust, "Rust").link);
    assert!(
        at(rust, "language").link,
        "caret inside the inner parentheses"
    );
    assert!(!at(rust, "now").link, "the link ends at the outer `)`");
    let off = apply_markdown_format(rust, caret(rust.find("Rust").unwrap() + 1), A::Link);
    assert_eq!(off.text, "see Rust now");
    // Escaped parentheses do not count; whitespace ends the destination (titles).
    let esc = "[e](a\\(b) c";
    let off = apply_markdown_format(esc, caret(1), A::Link);
    assert_eq!(off.text, "e c");
    let titled = "[t](https://u.rs \"The (U) title\") z";
    assert!(at(titled, "t]").link && !at(titled, "z").link);
    let angle = "[a](<my url>) z";
    assert_eq!(apply_markdown_format(angle, caret(1), A::Link).text, "a z");
    // Unbalanced or over-nested destinations are not links.
    assert!(!at("[u](a(b c", "u").link);
    let deep = format!("[d]({}x{})", "(".repeat(33), ")".repeat(34));
    assert!(!at(&deep, "d").link);
    let ok = format!("[d]({}x{})", "(".repeat(32), ")".repeat(33));
    assert!(at(&ok, "d").link);
    // A nested image may not itself hold brackets.
    assert!(!at("[![a[b]](i)](u)", "a").link);
}

#[test]
fn emphasis_openers_beyond_the_stack_evict_the_oldest_and_long_backtick_runs_pair_exactly() {
    for n in [32, 40, 200] {
        let t = format!("{}**bold**", "*a ".repeat(n));
        assert!(
            at(&t, "bold").bold,
            "{n} unclosed openers before `**bold**`"
        );
    }
    let t = format!("{}*it*", "_x ".repeat(100));
    assert!(at(&t, "it*").italic);

    for n in [63, 64, 65, 300, 1000] {
        let fence = "`".repeat(n);
        let t = format!("{fence} x {fence} y");
        assert!(at(&t, "x").inline_code, "run of {n}");
        assert!(!at(&t, "y").inline_code, "run of {n}");
        // A longer run with the same 64+ length class does not close it.
        let t = format!("{fence} x {fence}` y");
        assert!(!at(&t, "x").inline_code, "run of {n} vs {}", n + 1);
    }
    // Runs longer than `cmark`'s 1000-backtick limit stay literal.
    let fence = "`".repeat(1001);
    assert!(!at(&format!("{fence} x {fence}"), "x").inline_code);
    // Many distinct unclosed long runs stay correct (and linear).
    let mut t = String::new();
    for n in 64..400 {
        t.push_str(&"`".repeat(n));
        t.push_str(" *a* ");
    }
    assert!(at(&t, "a*").italic);
}

#[test]
fn italic_toggle_inside_fenced_code_never_unwraps() {
    let t = "```\nlet x = *a*;\n```";
    let i = t.find("a*").unwrap();
    assert_eq!(
        active_markdown_formats(t, caret(i)),
        ActiveMarkdownFormats {
            code_fence: true,
            ..ActiveMarkdownFormats::default()
        }
    );
    let edit = apply_markdown_format(t, caret(i), A::Italic);
    assert!(edit.text.contains("*a*"), "{}", edit.text);
    assert_ne!(edit.text, "```\nlet x = a;\n```");
}

#[test]
fn adversarial_unclosed_delimiters_stay_correct() {
    let links = "[a](".repeat(2000);
    assert_eq!(
        active_markdown_formats(&links, caret(links.len())),
        ActiveMarkdownFormats::default()
    );
    let ticks = format!("* {}", "` ".repeat(2000));
    let f = active_markdown_formats(&ticks, caret(3));
    assert!(f.bullet_list && f.inline_code && !f.italic);
    let stars = format!("{}x", "*a ".repeat(3000));
    assert!(!active_markdown_formats(&stars, caret(1)).italic);
    let mixed = format!("**{}x**", "_[`".repeat(1000));
    assert!(active_markdown_formats(&mixed, caret(mixed.len() - 3)).bold);
    // Linear-time floods (a quadratic scan would take minutes at these sizes).
    for line in [
        format!("[a]({}", "b(".repeat(100_000)),
        "[a](b(c)d ".repeat(30_000),
        "[![x](".repeat(50_000),
        "[`a` ![b](c) ".repeat(20_000),
        (64..1000).map(|n| "`".repeat(n) + " *a* ").collect(),
        format!("{}**b**", "*a ".repeat(100_000)),
    ] {
        let end = caret(line.len());
        let f = active_markdown_formats(&line, end);
        assert!(!f.link && !f.inline_code, "{}...", &line[..12]);
    }
}

#[test]
fn crlf_fences_unwrap_without_orphaned_carriage_returns() {
    let t = "a\r\n```\r\ncode\r\n```\r\nb";
    let edit = apply_markdown_format(t, caret(t.find("code").unwrap() + 2), A::CodeBlock);
    assert_eq!(edit.text, "a\r\ncode\r\nb");
    assert_eq!(edit.selection, caret(5));
    let t = "```\r\nx\r\n```";
    assert_eq!(apply_markdown_format(t, caret(5), A::CodeBlock).text, "x");
}

#[test]
fn backward_selections_stay_backward() {
    let t = "say hello now";
    let fwd = select(t, "hello");
    let back = TextSelection::new(fwd.focus, fwd.anchor);
    for action in [
        A::Bold,
        A::Italic,
        A::Strikethrough,
        A::InlineCode,
        A::CodeBlock,
    ] {
        let on = apply_markdown_format(t, back, action);
        assert!(
            on.selection.anchor > on.selection.focus,
            "{action:?} wrap: {on:?}"
        );
        let off = apply_markdown_format(&on.text, on.selection, action);
        assert!(
            off.selection.anchor > off.selection.focus,
            "{action:?} unwrap: {off:?}"
        );
        if action != A::CodeBlock {
            assert_eq!(
                (off.text.as_str(), off.selection),
                (t, back),
                "{action:?} unwrap"
            );
        }
    }
    let linked = "say [hello](u) now";
    let back = TextSelection::new(10, 5);
    let off = apply_markdown_format(linked, back, A::Link);
    assert_eq!(
        (off.text.as_str(), off.selection),
        ("say hello now", sel(9, 4))
    );
    // The URL placeholder selected after wrapping a link is not the user's text: forward.
    let on = apply_markdown_format(t, TextSelection::new(9, 4), A::Link);
    assert!(on.selection.anchor < on.selection.focus);
}

#[test]
fn whitespace_only_selections_insert_a_placeholder() {
    let t = "a   b";
    let edit = apply_markdown_format(t, sel(1, 4), A::Bold);
    assert_eq!(edit.text, "a**bold text**   b");
    assert_eq!(edit.selection, sel(3, 12));
    let edit = apply_markdown_format(t, sel(4, 1), A::InlineCode);
    assert_eq!(edit.text, "a`code`   b");
}

#[test]
fn block_toggles_insert_prefixes_on_empty_documents_and_blank_lines() {
    for (action, out) in [
        (A::Heading(2), "## "),
        (A::HeadingCycle, "# "),
        (A::Blockquote, "> "),
        (A::BulletList, "- "),
        (A::OrderedList, "1. "),
        (A::TaskList, "- [ ] "),
    ] {
        let edit = apply_markdown_format("", caret(0), action);
        assert_eq!(edit.text, out, "{action:?} on an empty document");
        assert_eq!(edit.selection, caret(out.len()));
        let t = "a\n\nb";
        let edit = apply_markdown_format(t, caret(2), action);
        assert_eq!(
            edit.text,
            format!("a\n{out}\nb"),
            "{action:?} on a blank line"
        );
        assert_eq!(edit.selection, caret(2 + out.len()));
        // A blank line inside a multi-line selection is still skipped.
        let edit = apply_markdown_format(t, sel(0, 4), action);
        assert!(edit.text.contains("\n\n"), "{action:?}: {:?}", edit.text);
    }
}

#[test]
fn smart_enter_on_the_last_crlf_line_continues_with_crlf() {
    let t = "- a\r\n- b";
    let edit = apply_smart_enter(t, caret(t.len())).expect("continues the list");
    assert_eq!(edit.text, "- a\r\n- b\r\n- ");
    let edit = apply_smart_enter("- b", caret(3)).expect("continues the list");
    assert_eq!(edit.text, "- b\n- ");
}

#[test]
fn task_toggling_matches_the_gfm_parser_on_every_marker_form() {
    let doc = "1. [ ] t0\n2) [ ] t1\n\npara\n\n    - [ ] code\n\n-  [ ] t2\n-\t[X] t3\n\n> ```\n> - [ ] fake\n> ```\n> - [ ] t4\n\n- [x] t5\n  - [ ] t6\r\n";
    let checked = |text: &str, label: &str| {
        let line = text
            .lines()
            .find(|l| l.ends_with(label))
            .expect("label line");
        line.contains("[x]") || line.contains("[X]")
    };
    let initial = [false, false, false, true, false, true, false];
    for (i, was) in initial.into_iter().enumerate() {
        let label = format!("t{i}");
        let out = toggle_task_checkbox(doc, i, !was);
        assert!(out.is_some(), "task {i} exists");
        let out = out.expect("checked above");
        assert_eq!(out.len(), doc.len());
        assert_eq!(
            checked(&out, &label),
            !was,
            "task {i} toggles `{label}`\n{out}"
        );
        for (j, other) in initial.into_iter().enumerate().filter(|&(j, _)| j != i) {
            assert_eq!(
                checked(&out, &format!("t{j}")),
                other,
                "task {i} leaves t{j}"
            );
        }
        assert!(out.contains("    - [ ] code") && out.contains("> - [ ] fake"));
        assert_eq!(
            toggle_task_checkbox(doc, i, was),
            None,
            "already in that state"
        );
    }
    assert_eq!(toggle_task_checkbox(doc, 7, true), None);
}
