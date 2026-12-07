use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{EventBatchBuf, EventFlags, FrameId, NodeId, SurfaceId, TimestampUs};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_store::NodeStore;
use nativeview_tables::tables::TextContent;
use nativeview_tables::TestIdExt;
use nativeview_text_input::{TextInput as TextInputTable, TextInputEventBufExt};
use nativeview_ui::{AppBrand, Appearance, ThemeConfig, ThemeProvider};
use nativeview_view::ReactiveSurface;

use super::{
    active_mention_query, apply_markdown_format, apply_mention_completion, MarkdownEditorHistory,
    MarkdownFormatAction, MarkdownInput, MarkdownInputMode, MarkdownSelection,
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
    kb.push_key_down(
        SurfaceId::ROOT,
        ta_id,
        TimestampUs(20),
        "b",
        "KeyB",
        EventFlags::MOD_META,
        0,
    );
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
