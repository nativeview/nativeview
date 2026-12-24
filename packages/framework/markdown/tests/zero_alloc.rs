//! Allocation guards for the editor hot paths: [`active_markdown_formats`] runs on every caret
//! move and must not allocate (also on adversarial unclosed-delimiter lines);
//! [`highlight_markdown_spans`] runs on every keystroke and its allocation count must not grow
//! with document size.

use std::hint::black_box;

use nativeview_markdown::{
    TextSelection, active_markdown_formats, apply_smart_enter, highlight_markdown_spans,
};
use nativeview_test_support::count_allocs;
use nativeview_ui::Theme;
use nativeview_ui::text_editing::locate_insertion;

nativeview_test_support::install_counting_allocator!();

const SECTION: &str = concat!(
    "## Section with **bold**, *italic*, ~~strike~~, `code`, and [a link](https://nv.org) 🚀\n\n",
    "> Quote with @alice and _emphasis_ 你好\n",
    "- [x] Done task with **nested *italic* text**\n",
    "- [ ] Open task\n",
    "1. Ordered step\n",
    "```rust\n",
    "let x = \"**not bold**\";\n",
    "```\n\n",
);

/// A Markdown document of roughly `bytes` bytes.
fn doc(bytes: usize) -> String {
    let mut out = String::with_capacity(bytes + SECTION.len());
    while out.len() < bytes {
        out.push_str(SECTION);
    }
    out
}

#[test]
fn active_markdown_formats_does_not_allocate_on_caret_moves() {
    for text in [doc(1_024), doc(10 * 1_024)] {
        let carets: Vec<TextSelection> = (0..text.len())
            .step_by(7)
            .filter(|&i| text.is_char_boundary(i))
            .map(|i| TextSelection::collapsed(i as u32))
            .chain([TextSelection::new(3, 40), TextSelection::new(200, 10)])
            .collect();
        let (hits, allocs) = count_allocs(|| {
            carets
                .iter()
                .filter(|&&sel| black_box(active_markdown_formats(black_box(&text), sel)).bold)
                .count()
        });
        assert!(hits > 0);
        assert_eq!(
            allocs, 0,
            "active_markdown_formats allocated {allocs} times"
        );
    }
}

#[test]
fn nested_emphasis_is_detected_without_allocating() {
    let text = doc(2 * 1_024);
    let base = text.find("**nested").unwrap();
    let probes = [
        ("nested", true, false),
        ("italic", true, true),
        ("text**", true, false),
        ("Open task", false, false),
    ];
    let (results, allocs) = count_allocs(|| {
        probes.map(|(needle, ..)| {
            let at = base + text[base..].find(needle).unwrap() + 1;
            let f = black_box(active_markdown_formats(
                &text,
                TextSelection::collapsed(at as u32),
            ));
            (f.bold, f.italic)
        })
    });
    assert_eq!(allocs, 0);
    for ((needle, bold, italic), got) in probes.iter().zip(results) {
        assert_eq!(got, (*bold, *italic), "at `{needle}`");
    }
}

#[test]
fn adversarial_unclosed_delimiter_lines_do_not_allocate() {
    let lines = [
        "[a](".repeat(2_000),
        format!("* {}", "` ".repeat(2_000)),
        format!("**{}", "*a _b ~c [d `".repeat(500)),
        "![x](".repeat(2_000),
        "[![x](".repeat(2_000),
        "[`a` ![b](c) ".repeat(1_000),
        format!("[a]({}", "b(".repeat(2_000)),
        "[a](b(c)d ".repeat(1_000),
        format!("{}x", "`".repeat(5_000)),
        (64..300).map(|n| "`".repeat(n) + " ").collect(),
    ];
    for line in &lines {
        let carets = [0, line.len() / 2, line.len()]
            .map(|i| TextSelection::collapsed(line.floor_char_boundary(i) as u32));
        let (_, allocs) = count_allocs(|| {
            for sel in carets {
                black_box(active_markdown_formats(black_box(line), sel));
            }
        });
        assert_eq!(allocs, 0, "{}...", &line[..16]);
    }
}

#[test]
fn badge_links_balanced_destinations_and_deep_opener_stacks_do_not_allocate() {
    let text = format!(
        "{}\n[![badge](https://x.com/b.svg)](https://example.com) [`arr[0]`](https://e.com) \
         [Rust](https://en.wikipedia.org/wiki/Rust_(programming_language)) {}**bold**\n",
        doc(1_024),
        "*a ".repeat(40),
    );
    let probe = |needle: &str| {
        let at = text.rfind(needle).unwrap() + 1;
        TextSelection::collapsed(at as u32)
    };
    let sels = [
        probe("badge"),
        probe("arr"),
        probe("Rust"),
        probe("language"),
        probe("bold"),
    ];
    let (got, allocs) = count_allocs(|| {
        sels.map(|sel| {
            let f = black_box(active_markdown_formats(black_box(&text), sel));
            (f.link, f.bold)
        })
    });
    assert_eq!(
        allocs, 0,
        "active_markdown_formats allocated {allocs} times"
    );
    assert_eq!(
        got,
        [
            (true, false),
            (true, false),
            (true, false),
            (true, false),
            (false, true)
        ]
    );
}

#[test]
fn input_rule_detection_does_not_allocate() {
    let prev = doc(4 * 1_024);
    let at = prev.find("Open task").unwrap() + 9;
    let mut next = prev.clone();
    next.insert(at, '\n');
    let (found, allocs) =
        count_allocs(|| black_box(locate_insertion(&prev, &next, "\n", [at + 1, 0])));
    assert_eq!(found, Some((at, at)));
    assert_eq!(allocs, 0);
    // The smart edit itself allocates only its output (text + prefix).
    let (edit, allocs) =
        count_allocs(|| apply_smart_enter(&prev, TextSelection::collapsed(at as u32)));
    assert!(edit.is_some());
    assert!(allocs <= 2, "apply_smart_enter allocated {allocs} times");
}

#[test]
fn highlight_markdown_spans_allocations_do_not_scale_with_document_size() {
    let small = doc(1_024);
    let large = doc(10 * 1_024);
    let _ = highlight_markdown_spans(&small, &Theme::DARK);
    let (s, small_allocs) = count_allocs(|| highlight_markdown_spans(&small, &Theme::DARK));
    let (l, large_allocs) = count_allocs(|| highlight_markdown_spans(&large, &Theme::DARK));
    assert!(l.len() > 8 * s.len());
    eprintln!("highlight allocs: 1KB={small_allocs} 10KB={large_allocs}");
    assert!(
        large_allocs <= 16,
        "10 KB highlight allocated {large_allocs} times"
    );
}
