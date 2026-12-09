use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{EventBatchBuf, EventFlags, FrameId, NodeId, SurfaceId, TimestampUs};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_store::{FlatResource, NodeStore, ResourceId};
use nativeview_tables::tables::TextContent;
use nativeview_tables::TestIdExt;
use nativeview_text_input::{
    TextInput as TextInputTable, TextInputEventBufExt, TextInputSpans, TextInputSpansView,
};
use nativeview_ui::{AppBrand, Appearance, Theme, ThemeConfig, ThemeProvider};
use nativeview_view::ReactiveSurface;

use super::{
    active_mention_query, apply_markdown_format, apply_mention_completion, highlight_markdown_spans,
    MarkdownEditorHistory, MarkdownFormatAction, MarkdownInput, MarkdownInputMode,
    MarkdownSelection,
};

fn collect_text(store: &NodeStore) -> String {
    let mut out = String::new();
    let mut stack = vec![NodeId::ROOT];
    while let Some(id) = stack.pop() {
        if let Some(t) = store.try_row::<TextContent>(id) {
            out.push_str(t.text());
            out.push('\n');
        }
        for &child in store.children(id).iter().rev() {
            stack.push(child);
        }
    }
    out
}

fn press_id(surface: &mut ReactiveSurface, test_id: &str) {
    let id = surface
        .store()
        .get_by_test_id(test_id)
        .unwrap_or_else(|_| panic!("missing test_id `{test_id}`"));
    let mut batch = EventBatchBuf::with_capacity(1, 0);
    batch.push_press(SurfaceId::ROOT, id, TimestampUs::ZERO, 2.0, 2.0);
    surface.dispatch_events(batch.as_validated());
}

#[test]
fn markdown_format_handles_inline_toggle_utf8_boundaries_blocks_and_links() {
    // 1. Inline wrap & toggle-unwrap (both outer and inner markers).
    let (s1, sel1) = apply_markdown_format(
        "Hello world",
        MarkdownSelection::new(6, 11),
        MarkdownFormatAction::Bold,
    );
    assert_eq!(s1, "Hello **world**");
    assert_eq!(sel1, MarkdownSelection::new(8, 13));

    let (s2, sel2) = apply_markdown_format(&s1, sel1, MarkdownFormatAction::Bold);
    assert_eq!(s2, "Hello world");
    assert_eq!(sel2, MarkdownSelection::new(6, 11));

    // Inner-marker selection unwrap (`**world**` selected verbatim).
    let (s3, _) = apply_markdown_format(
        "Hello **world**",
        MarkdownSelection::new(6, 15),
        MarkdownFormatAction::Bold,
    );
    assert_eq!(s3, "Hello world");

    // 2. UTF-8 multi-byte emoji / Arabic mid-char offsets never panic.
    let emoji = "🚀 مرحبا";
    let (se, _) = apply_markdown_format(
        emoji,
        MarkdownSelection::new(1, 3), // inside 4-byte 🚀
        MarkdownFormatAction::InlineCode,
    );
    assert!(se.contains('`'));

    // 3. Heading switching replaces `#` cleanly and toggles off when repeated.
    let (h1, hs1) = apply_markdown_format(
        "# Title",
        MarkdownSelection::collapsed(3),
        MarkdownFormatAction::Heading(2),
    );
    assert_eq!(h1, "## Title");
    let (h2, _) = apply_markdown_format(&h1, hs1, MarkdownFormatAction::Heading(2));
    assert_eq!(h2, "Title");

    // 4. Multiline ordered list + toggle off.
    let (ol, ol_sel) = apply_markdown_format(
        "Alpha\nBeta",
        MarkdownSelection::new(0, 10),
        MarkdownFormatAction::OrderedList,
    );
    assert_eq!(ol, "1. Alpha\n2. Beta");
    let (plain, _) = apply_markdown_format(&ol, ol_sel, MarkdownFormatAction::OrderedList);
    assert_eq!(plain, "Alpha\nBeta");

    // 5. Link detects URL selection vs label selection.
    let (lnk_url, lnk_sel) = apply_markdown_format(
        "https://nativeview.org",
        MarkdownSelection::new(0, 22),
        MarkdownFormatAction::Link,
    );
    assert_eq!(lnk_url, "[link](https://nativeview.org)");
    assert_eq!(&lnk_url[lnk_sel.start..lnk_sel.end], "link");

    let (lnk_txt, lnk_sel2) = apply_markdown_format(
        "Docs",
        MarkdownSelection::new(0, 4),
        MarkdownFormatAction::Link,
    );
    assert_eq!(lnk_txt, "[Docs](https://)");
    assert_eq!(&lnk_txt[lnk_sel2.start..lnk_sel2.end], "https://");
}

#[test]
fn mention_query_completion_and_bounded_history_undo_redo() {
    assert_eq!(active_mention_query("Hi @ali", 7), Some((3, "ali")));
    assert_eq!(active_mention_query("email@domain.com", 16), None);
    assert_eq!(active_mention_query("@", 1), Some((0, "")));

    let (completed, sel) = apply_mention_completion("Hi @ali", 3, 7, "alice");
    assert_eq!(completed, "Hi @alice ");
    assert_eq!(sel, MarkdownSelection::collapsed(10));

    let mut hist = MarkdownEditorHistory::with_limit("v0".to_owned(), 3);
    assert!(!hist.can_undo());
    hist.push("v1".to_owned(), MarkdownSelection::collapsed(2));
    hist.push("v2".to_owned(), MarkdownSelection::collapsed(2));
    hist.push("v3".to_owned(), MarkdownSelection::collapsed(2)); // evicts v0 (limit=3)
    assert_eq!(hist.current().text, "v3");
    assert_eq!(hist.undo().unwrap().text, "v2");
    assert_eq!(hist.undo().unwrap().text, "v1");
    assert!(hist.undo().is_none());
    assert_eq!(hist.redo().unwrap().text, "v2");
    // Pushing after undo clears redo branch (`v3`).
    hist.push("v2b".to_owned(), MarkdownSelection::collapsed(3));
    assert!(!hist.can_redo());
    assert_eq!(hist.current().text, "v2b");
}

#[test]
fn markdown_input_drives_toolbar_shortcuts_mentions_undo_and_live_preview() {
    let changes: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let changes_cb = Rc::clone(&changes);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let theme = ThemeConfig::new(AppBrand::Default).resolve(Appearance::DARK);
        let log = Rc::clone(&changes_cb);
        ThemeProvider::new().theme(theme).children(
            MarkdownInput::new()
                .initial_value("Hello".to_owned())
                .initial_mode(MarkdownInputMode::Write)
                .id_prefix("ed".to_owned())
                .mention_provider(Some(Rc::new(|q: &str| {
                    ["alice", "bob"]
                        .into_iter()
                        .filter(|name| name.starts_with(q))
                        .map(str::to_owned)
                        .collect()
                })))
                .on_change(move |val: String| log.borrow_mut().push(val)),
        )
    });

    let mut backend = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut backend).expect("frame 1");

    let ta_id = surface
        .store()
        .get_by_test_id("ed-textarea")
        .expect("textarea");
    assert_eq!(
        surface
            .store()
            .try_row::<TextInputTable>(ta_id)
            .expect("text input row")
            .value(),
        "Hello"
    );

    // 1. Heading toolbar button transforms current line -> `## Hello`.
    press_id(&mut surface, "ed-fmt-h2");
    surface.commit_to(FrameId(2), &mut backend).expect("frame 2");
    assert_eq!(changes.borrow().last().map(String::as_str), Some("## Hello"));

    // 2. Undo restores `Hello`, Redo restores `## Hello`.
    press_id(&mut surface, "ed-undo");
    surface.commit_to(FrameId(3), &mut backend).expect("frame 3");
    assert_eq!(changes.borrow().last().map(String::as_str), Some("Hello"));
    press_id(&mut surface, "ed-redo");
    surface.commit_to(FrameId(4), &mut backend).expect("frame 4");
    assert_eq!(changes.borrow().last().map(String::as_str), Some("## Hello"));

    // 3. Typing `@al` via TextInputEvent::Change surfaces `@alice` mention pill; clicking completes it.
    let mut change_ev = EventBatchBuf::with_capacity(1, 32);
    change_ev.push_text_change(SurfaceId::ROOT, ta_id, TimestampUs(10), "## Hello\n\nHi @al");
    surface.dispatch_events(change_ev.as_validated());
    surface.commit_to(FrameId(5), &mut backend).expect("frame 5");
    assert!(surface.store().get_by_test_id("ed-mention-alice").is_ok());

    press_id(&mut surface, "ed-mention-alice");
    surface.commit_to(FrameId(6), &mut backend).expect("frame 6");
    assert_eq!(
        changes.borrow().last().map(String::as_str),
        Some("## Hello\n\nHi @alice ")
    );

    // 4. Cmd+B keyboard shortcut inserts `**bold text**`.
    let mut kb = EventBatchBuf::with_capacity(1, 8);
    kb.push_key_down(nativeview_abi::KeyEventInput { surface: SurfaceId::ROOT, node: ta_id, timestamp: TimestampUs(20), key: "b", code: "KeyB", flags: EventFlags::MOD_META, key_code: 0 });
    surface.dispatch_events(kb.as_validated());
    surface.commit_to(FrameId(7), &mut backend).expect("frame 7");
    assert_eq!(
        changes.borrow().last().map(String::as_str),
        Some("## Hello\n\nHi @alice **bold text**")
    );

    // 5. Switch to Split mode -> mounts live `<MarkdownView>` alongside `<TextInput>`.
    press_id(&mut surface, "ed-mode-split");
    surface.commit_to(FrameId(8), &mut backend).expect("frame 8");
    assert!(surface.store().get_by_test_id("ed-textarea").is_ok());
    assert!(surface.store().get_by_test_id("ed-preview").is_ok());
    let rendered = collect_text(surface.store());
    assert!(rendered.contains("Hello"));
    assert!(rendered.contains("Hi @alice "));
    assert!(rendered.contains("bold text"));

    // 6. Switch to Preview mode -> hides textarea, keeps live `<MarkdownView>`.
    press_id(&mut surface, "ed-mode-preview");
    surface.commit_to(FrameId(9), &mut backend).expect("frame 9");
    assert!(surface.store().get_by_test_id("ed-textarea").is_err());
    assert!(surface.store().get_by_test_id("ed-preview").is_ok());
}

#[test]
fn highlight_markdown_spans_covers_blocks_inline_utf8_and_wire_decode_parity() {
    let doc = concat!(
        "# 🚀 Heading مرحبا\n",
        "> Quote with **bold**, *italic*, ~~strike~~, `code`, [docs](https://nv.org), and @alice!\n",
        "- [x] Done with email@example.com and @bob_2\n",
        "1. Ordered *item* **here**\n",
        "```rust\n",
        "let x = \"你好\";\n",
        "```\n",
    );

    let spans = highlight_markdown_spans(doc, &Theme::DARK);
    assert!(!spans.is_empty());

    // Every span must have valid UTF-8 char boundaries and strictly non-overlapping ascending order.
    let mut prev_end = 0u32;
    let mut slices: Vec<&str> = Vec::new();
    for (idx, sp) in spans.as_slice().iter().enumerate() {
        assert!(sp.start_byte < sp.end_byte, "empty span at {idx}");
        assert!(
            idx == 0 || sp.start_byte >= prev_end,
            "overlapping/unsorted span at {idx}: prev_end={prev_end}, start={}",
            sp.start_byte
        );
        let s = sp.start_byte as usize;
        let e = sp.end_byte as usize;
        assert!(doc.is_char_boundary(s), "start {s} not UTF-8 boundary");
        assert!(doc.is_char_boundary(e), "end {e} not UTF-8 boundary");
        slices.push(&doc[s..e]);
        prev_end = sp.end_byte;
    }

    assert!(slices.contains(&"#"), "{slices:?}");
    assert!(slices.contains(&"🚀 Heading مرحبا"), "{slices:?}");
    assert!(slices.contains(&">"), "{slices:?}");
    assert!(slices.contains(&"**bold**"), "{slices:?}");
    assert!(slices.contains(&"*italic*"), "{slices:?}");
    assert!(slices.contains(&"~~strike~~"), "{slices:?}");
    assert!(slices.contains(&"`code`"), "{slices:?}");
    assert!(slices.contains(&"[docs]"), "{slices:?}");
    assert!(slices.contains(&"(https://nv.org)"), "{slices:?}");
    assert!(slices.contains(&"@alice"), "{slices:?}");
    assert!(slices.contains(&"[x]"), "{slices:?}");
    assert!(slices.contains(&"@bob_2"), "{slices:?}");
    assert!(slices.contains(&"1."), "{slices:?}");
    assert!(slices.contains(&"```rust"), "{slices:?}");
    assert!(slices.contains(&"let x = \"你好\";"), "{slices:?}");
    assert!(slices.contains(&"```"), "{slices:?}");
    // Email address must NOT be misidentified as a `@mention`.
    assert!(
        !slices.iter().any(|s| s.contains("@example")),
        "email address must not produce @mention span: {slices:?}"
    );

    // Wire encode -> validate -> zero-alloc TextInputSpansView::decode parity.
    let mut words = Vec::new();
    assert!(spans.write_words(&mut words));
    let view = TextInputSpansView::decode(&words).expect("valid wire decode");
    assert_eq!(view.len(), spans.len());
    let decoded: Vec<_> = view.iter().collect();
    assert_eq!(decoded.as_slice(), spans.as_slice());
}

#[test]
fn markdown_input_wires_live_reactive_spans_into_text_input_node() {
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
        let theme = ThemeConfig::new(AppBrand::Default).resolve(Appearance::LIGHT);
        ThemeProvider::new().theme(theme).children(
            MarkdownInput::new()
                .initial_value("# Title\n\nHello **world** and `code`".to_owned())
                .initial_mode(MarkdownInputMode::Write)
                .id_prefix("live".to_owned()),
        )
    });

    let mut backend = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut backend).expect("frame 1");

    let ta_id = surface
        .store()
        .get_by_test_id("live-textarea")
        .expect("textarea");
    let row = surface
        .store()
        .try_row::<TextInputTable>(ta_id)
        .expect("text input row");
    assert_ne!(row.spans(), ResourceId::NONE, "MarkdownInput must attach live spans");
    let view1 = surface
        .store()
        .resource::<TextInputSpans>(row.spans())
        .expect("spans resource");
    assert!(view1.len() >= 4, "expected heading + bold + inline code spans, got {}", view1.len());
    let hash1 = view1.content_hash();

    // Editing text reactively recomputes spans in Write & Split modes.
    let mut change_ev = EventBatchBuf::with_capacity(1, 32);
    change_ev.push_text_change(SurfaceId::ROOT, ta_id, TimestampUs(10), "Plain unstyled text");
    surface.dispatch_events(change_ev.as_validated());
    surface.commit_to(FrameId(2), &mut backend).expect("frame 2");
    let row2 = surface
        .store()
        .try_row::<TextInputTable>(ta_id)
        .expect("row2");
    assert_eq!(
        row2.spans(),
        ResourceId::NONE,
        "plain Markdown with zero formatting should clear spans resource"
    );

    let mut change_ev2 = EventBatchBuf::with_capacity(1, 64);
    change_ev2.push_text_change(SurfaceId::ROOT, ta_id, TimestampUs(20), "Hi @alice ~~old~~");
    surface.dispatch_events(change_ev2.as_validated());
    surface.commit_to(FrameId(3), &mut backend).expect("frame 3");
    let row3 = surface
        .store()
        .try_row::<TextInputTable>(ta_id)
        .expect("row3");
    let view3 = surface
        .store()
        .resource::<TextInputSpans>(row3.spans())
        .expect("updated spans");
    assert_eq!(view3.len(), 2);
    assert_ne!(view3.content_hash(), hash1);
}

#[test]
fn highlight_markdown_spans_is_linear_on_pathological_unclosed_delimiters() {
    use std::time::Instant;

    let mut pathological = String::new();
    for _ in 0..15_000 {
        pathological.push_str("*a ");
    }
    pathological.push('\n');
    for _ in 0..10_000 {
        pathological.push_str("**a ");
    }
    pathological.push('\n');
    for _ in 0..10_000 {
        pathological.push_str("~~a ");
    }
    pathological.push('\n');
    for k in 1..=220 {
        for _ in 0..k {
            pathological.push('`');
        }
        pathological.push('x');
    }

    let start = Instant::now();
    let spans = highlight_markdown_spans(&pathological, &Theme::DARK);
    let elapsed = start.elapsed();
    assert!(spans.is_empty(), "all delimiters are unclosed");
    assert!(
        elapsed.as_secs_f64() < 1.0,
        "pathological unclosed delimiters must run in linear time, took {elapsed:?}"
    );

    // Ensure a leading whitespace-followed `** ` does NOT suppress a valid later `**bold**` on the same line.
    let mixed = "** not-open **real** and ~~ not-open ~~gone~~ and `a` ``b``";
    let mixed_spans = highlight_markdown_spans(mixed, &Theme::DARK);
    let slices: Vec<&str> = mixed_spans
        .as_slice()
        .iter()
        .map(|s| &mixed[s.start_byte as usize..s.end_byte as usize])
        .collect();
    assert_eq!(slices, vec!["**real**", "~~gone~~", "`a`", "``b``"]);
}
