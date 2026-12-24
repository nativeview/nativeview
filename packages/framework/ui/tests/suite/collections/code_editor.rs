//! Comprehensive 100,000-line `PieceTable`, UTF-8 safety, `CodeEditorState` keyboard/indent/undo,
//! O(viewport) virtualized `CodeEditor` DOM node count, syntax token spans, Web SSR parity,
//! and `CountingAlloc == 0` tests.

use std::borrow::Cow;
use std::cell::RefCell;
use std::hint::black_box;
use std::rc::Rc;
use std::sync::Mutex;

use nativeview_abi::{
    EventBatchBuf, EventFlags, FrameId, InteractionEvent, SurfaceId, TimestampUs,
};
use nativeview_backend_web::WebBackend;
use nativeview_store::NodeStore;
use nativeview_tables::tables::{
    Accessibility, AriaRole, DebugId, Scroll, TextContent, Typography,
};
use nativeview_tables::TestIdExt;
use nativeview_test_support::count_allocs;
use nativeview_ui::prelude::*;
use nativeview_view::{view, ReactiveSurface};

static CODE_EDITOR_ALLOC_LOCK: Mutex<()> = Mutex::new(());

fn count_test_id_prefix(store: &NodeStore, prefix: &str) -> usize {
    store
        .live_nodes()
        .filter(|&id| {
            store
                .try_row::<DebugId>(id)
                .is_some_and(|d| d.test_id().starts_with(prefix))
        })
        .count()
}

fn build_100k_line_doc() -> String {
    let mut s = String::with_capacity(100_000 * 24);
    for i in 0..100_000usize {
        if i > 0 {
            s.push('\n');
        }
        s.push_str("let line_");
        let mut buf = [0u8; 20];
        let mut n = i;
        let mut len = 0usize;
        if n == 0 {
            buf[0] = b'0';
            len = 1;
        } else {
            while n > 0 {
                buf[len] = b'0' + (n % 10) as u8;
                n /= 10;
                len += 1;
            }
            buf[..len].reverse();
        }
        s.push_str(std::str::from_utf8(&buf[..len]).expect("ascii digits"));
        s.push_str(" = 42;");
    }
    s
}

#[test]
fn piece_table_100k_lines_edits_coalescing_utf8_undo_redo_and_zero_alloc_lookups() {
    let _guard = CODE_EDITOR_ALLOC_LOCK.lock().unwrap_or_else(|e| e.into_inner());

    // Positive control: prove CountingAlloc genuinely counts allocations on this thread.
    let (_, probe) = count_allocs(|| {
        let boxed = black_box(Box::new(42_u64));
        black_box(*boxed)
    });
    assert!(probe >= 1, "CountingAlloc positive control must observe >= 1 alloc");

    let big = build_100k_line_doc();
    let mut pt = PieceTable::new(big);
    assert_eq!(pt.line_count(), 100_000);
    assert_eq!(pt.piece_count(), 1);

    // Zero-allocation line lookups & byte/line-col roundtrips across 100,000 lines!
    let (acc, lookup_allocs) = count_allocs(|| {
        let mut total = 0usize;
        for &line in &[0usize, 1, 500, 49_999, 50_000, 75_123, 99_999] {
            let s = pt.line_str(line).expect("line exists");
            assert!(matches!(s, Cow::Borrowed(_)), "unsplit line must borrow without allocating");
            total += s.len();
            let b = pt.line_col_to_byte(line, 4);
            let (rl, rc) = pt.byte_to_line_col(b);
            assert_eq!((rl, rc), (line, 4));
        }
        total
    });
    assert!(acc > 0);
    assert_eq!(
        lookup_allocs, 0,
        "100k-line PieceTable lookups & coordinate conversions allocated {lookup_allocs} times"
    );

    // Single edit at line 50,000 splits 1 original piece into 3 pieces (zero O(file_len) copy!).
    let mid_byte = pt.line_col_to_byte(50_000, 0);
    pt.insert(mid_byte, "/");
    assert_eq!(pt.piece_count(), 3);
    // Typing 19 more characters at the exact end of the Add piece coalesces in place -> piece count stays 3!
    let mut cur = mid_byte + 1;
    for ch in "/ edited_in_place! ".chars() {
        let mut tmp = [0u8; 4];
        let s = ch.encode_utf8(&mut tmp);
        pt.insert(cur, s);
        cur += s.len();
    }
    assert_eq!(
        pt.piece_count(),
        3,
        "adjacent append-buffer insertions must coalesce without creating new pieces"
    );
    assert_eq!(
        pt.line_str(50_000).as_deref(),
        Some("// edited_in_place! let line_50000 = 42;")
    );
    assert_eq!(pt.line_str(50_001).as_deref(), Some("let line_50001 = 42;"));
    assert_eq!(pt.line_count(), 100_000);

    // Undo / Redo roundtrip on 100k-line buffer.
    assert!(pt.can_undo());
    for _ in 0..20 {
        assert!(pt.undo());
    }
    assert!(!pt.can_undo());
    assert_eq!(pt.piece_count(), 1);
    assert_eq!(pt.line_str(50_000).as_deref(), Some("let line_50000 = 42;"));
    assert!(pt.can_redo());
    for _ in 0..20 {
        assert!(pt.redo());
    }
    assert_eq!(
        pt.line_str(50_000).as_deref(),
        Some("// edited_in_place! let line_50000 = 42;")
    );

    // UTF-8 multi-byte safety (accented Latin, 4-byte emoji, 3-byte CJK) & mid-char snapping.
    let mut u = PieceTable::new("héllo 🚀 日本語\nsecond");
    assert_eq!(u.line_count(), 2);
    // Byte 2 is inside 'é' (bytes 1..3) -> insert snaps safely to byte 1 before 'é'.
    let snapped = u.insert(2, "X");
    assert_eq!(snapped, 1);
    assert_eq!(u.text(), "hXéllo 🚀 日本語\nsecond");
    // Deleting across a mid-emoji byte snaps cleanly to full UTF-8 boundaries.
    let rocket_start = u.text().find('🚀').expect("rocket");
    assert!(u.delete(rocket_start + 1..rocket_start + 2));
    assert_eq!(u.text(), "hXéllo  日本語\nsecond");
    assert!(u.undo());
    assert_eq!(u.text(), "hXéllo 🚀 日本語\nsecond");

    // CRLF line extraction strips trailing '\r' cleanly.
    let crlf = PieceTable::new("alpha\r\nbeta\r\ngamma");
    assert_eq!(crlf.line_count(), 3);
    assert_eq!(crlf.line_str(0).as_deref(), Some("alpha"));
    assert_eq!(crlf.line_str(1).as_deref(), Some("beta"));
    assert_eq!(crlf.line_str(2).as_deref(), Some("gamma"));
}

#[test]
fn code_editor_state_navigation_smart_newline_indent_outdent_and_shortcuts() {
    let mut ed = CodeEditorState::new("fn main() {\n    let x = 1;\n    let y = 2;\n}");

    // Move to end of line 1 ("    let x = 1;") and press Enter -> preserves 4-space indent!
    assert!(ed.set_cursor_line_col(1, 14, false));
    assert_eq!(ed.handle_key("Enter", false, false, false, false), CodeEditorAction::ContentChanged);
    assert_eq!(ed.cursor_line_col(), (2, 4));
    assert_eq!(ed.line_str(2).as_deref(), Some("    "));

    // Type "z" and undo -> back to before "z", undo again -> removes auto-indented newline.
    assert_eq!(ed.handle_key("z", false, false, false, false), CodeEditorAction::ContentChanged);
    assert_eq!(ed.line_str(2).as_deref(), Some("    z"));
    assert_eq!(ed.handle_key("z", false, true, false, false), CodeEditorAction::ContentChanged);
    assert_eq!(ed.line_str(2).as_deref(), Some("    "));
    assert_eq!(ed.handle_key("z", true, true, false, false), CodeEditorAction::ContentChanged);
    assert_eq!(ed.line_str(2).as_deref(), Some("    z"));
    assert!(ed.undo());
    assert!(ed.undo());
    assert_eq!(ed.line_count(), 4);

    // Multi-line selection + Tab indents both lines in 1 atomic undo step; Shift+Tab outdents them.
    ed.set_cursor_line_col(1, 0, false);
    ed.set_cursor_line_col(2, 10, true);
    assert_eq!(ed.handle_key("Tab", false, false, false, false), CodeEditorAction::ContentChanged);
    assert_eq!(ed.line_str(1).as_deref(), Some("        let x = 1;"));
    assert_eq!(ed.line_str(2).as_deref(), Some("        let y = 2;"));
    assert_eq!(ed.handle_key("Tab", true, false, false, false), CodeEditorAction::ContentChanged);
    assert_eq!(ed.line_str(1).as_deref(), Some("    let x = 1;"));
    assert_eq!(ed.line_str(2).as_deref(), Some("    let y = 2;"));

    // Word jump (Alt+ArrowRight) & Home/End & Ctrl+A.
    ed.set_cursor_line_col(0, 0, false);
    assert_eq!(ed.handle_key("ArrowRight", false, false, true, false), CodeEditorAction::CursorMoved);
    assert_eq!(ed.cursor_line_col(), (0, 2)); // end of "fn"
    assert_eq!(ed.handle_key("ArrowRight", false, false, true, false), CodeEditorAction::CursorMoved);
    assert_eq!(ed.cursor_line_col(), (0, 7)); // end of "main"
    assert_eq!(ed.handle_key("End", false, false, false, false), CodeEditorAction::CursorMoved);
    assert_eq!(ed.cursor_line_col(), (0, 11));
    assert_eq!(ed.handle_key("Home", false, false, false, false), CodeEditorAction::CursorMoved);
    assert_eq!(ed.cursor_line_col(), (0, 0));
    assert_eq!(ed.handle_key("a", false, true, false, false), CodeEditorAction::SelectionChanged);
    assert_eq!(ed.selected_text().len(), ed.len_bytes());

    // Read-only mode blocks edits while permitting cursor movement.
    ed.set_read_only(true);
    assert_eq!(ed.handle_key("x", false, false, false, false), CodeEditorAction::None);
    assert_eq!(ed.handle_key("ArrowDown", false, false, false, false), CodeEditorAction::CursorMoved);

    // Malformed / overlapping / mid-UTF-8 spans normalize safely without panicking.
    let mut resolved = Vec::new();
    resolve_line_spans(
        "fn é() {}",
        &[
            CodeSpan::new(4, 20, CodeTokenKind::Function),
            CodeSpan::new(0, 2, CodeTokenKind::Keyword),
            CodeSpan::new(1, 5, CodeTokenKind::Comment),
        ],
        &mut resolved,
    );
    assert_eq!(resolved[0], CodeSpan::new(0, 2, CodeTokenKind::Keyword));
    assert_eq!(resolved.last().expect("non-empty").end_byte, "fn é() {}".len());
}

#[test]
fn code_editor_component_virtualizes_100k_lines_renders_syntax_aria_and_web_ssr() {
    let big = build_100k_line_doc();
    let handle_slot: Rc<RefCell<Option<CodeEditorHandle>>> = Rc::new(RefCell::new(None));
    let slot_clone = Rc::clone(&handle_slot);

    let tokenizer = LineTokenizer::new(|_line_idx, line| {
        if line.starts_with("let ") {
            vec![CodeSpan::new(0, 3, CodeTokenKind::Keyword)]
        } else {
            Vec::new()
        }
    });

    let mut surface = ReactiveSurface::new(SurfaceId::new(1, 0), move || {
        let ctrl = use_code_editor(big);
        *slot_clone.borrow_mut() = Some(ctrl);
        view! {
            ThemeProvider(theme: Theme::DARK) {
                CodeEditor(
                    test_id: "editor",
                    controller: ctrl,
                    viewport_height: 220.0,
                    line_height: 22,
                    overscan: 2,
                    show_line_numbers: true,
                    tokenizer: tokenizer,
                    accessibility_label: "Main source editor",
                )
            }
        }
    });

    let _ = surface.reconcile(FrameId(1));

    // Strictly O(viewport) rendered line rows out of 100,000 lines!
    let mounted_lines = count_test_id_prefix(surface.store(), "editor-line-");
    assert!(
        mounted_lines > 0 && mounted_lines <= 20,
        "100,000-line CodeEditor must mount O(viewport) lines, got {mounted_lines}"
    );
    assert!(surface.store().find_by_test_id("editor-line-0").is_some());
    assert!(surface.store().find_by_test_id("editor-gutter-0").is_some());
    assert!(surface.store().find_by_test_id("editor-line-99999").is_none());

    // Verify AriaRole::TextBox + aria-multiline + gutter aria-hidden + no invalid aria-activedescendant.
    let editor_node = surface.store().find_by_test_id("editor").expect("editor root");
    let a11y = surface
        .store()
        .try_row::<Accessibility>(editor_node)
        .expect("editor accessibility");
    assert_eq!(a11y.role(), Some(AriaRole::TextBox));
    assert!(a11y.multiline(), "CodeEditor must set Accessibility::multiline");
    assert!(!a11y.read_only());
    assert_eq!(a11y.label(), "Main source editor");
    assert!(a11y.relations().is_none(), "role=textbox must not emit aria-activedescendant");
    let gutter0 = surface.store().find_by_test_id("editor-gutter-0").expect("gutter 0");
    assert!(
        surface.store().try_row::<Accessibility>(gutter0).is_some_and(|a| a.hidden()),
        "line-number gutter must be aria-hidden"
    );
    assert!(surface.store().find_by_test_id("editor-caret-0").is_some(), "active line must render caret");
    let typo = surface
        .store()
        .try_row::<Typography>(editor_node)
        .expect("editor typography");
    assert!(
        surface.store().text_res(typo.font_family()).contains("monospace"),
        "expected monospace font family, got {:?}",
        surface.store().text_res(typo.font_family())
    );

    // Assert actual syntax token ColorRgba on "let" (keyword) vs " line_0 = 42;" (plain).
    let mut saw_keyword_color = false;
    let mut saw_plain_color = false;
    for id in surface.store().live_nodes() {
        if let Some(t) = surface.store().try_row::<TextContent>(id) {
            if t.text() == "let" {
                let col = surface.store().try_row::<Typography>(id).expect("let typo").color();
                if col == Theme::DARK.syntax.keyword.into() {
                    saw_keyword_color = true;
                }
            } else if t.text() == " line_0 = 42;" {
                let col = surface.store().try_row::<Typography>(id).expect("plain typo").color();
                if col == Theme::DARK.syntax.plain.into() {
                    saw_plain_color = true;
                }
            }
        }
    }
    assert!(saw_keyword_color, "expected Theme::DARK.syntax.keyword on 'let' token");
    assert!(saw_plain_color, "expected Theme::DARK.syntax.plain on ' line_0 = 42;' token");

    let web = WebBackend::new();
    let ssr = web.render_html(surface.store());
    assert!(ssr.contains("role=\"textbox\""), "missing role=textbox in SSR");
    assert!(ssr.contains("aria-multiline=\"true\""), "missing aria-multiline in SSR");
    assert!(!ssr.contains("aria-activedescendant"), "invalid aria-activedescendant on textbox");
    assert!(ssr.contains("aria-hidden=\"true\""), "missing aria-hidden on gutter");
    assert!(ssr.contains("line_0"), "missing visible line 0 in SSR");
    assert!(!ssr.contains("line_99999"), "offscreen line 99999 must not appear in SSR");

    // Keyboard input: press ArrowDown, type "!" -> modifies line 1 in PieceTable & DOM!
    let mut key_ev = EventBatchBuf::new();
    key_ev.push_key(InteractionEvent::KeyDown, nativeview_abi::KeyEventInput { surface: SurfaceId::new(1, 0), node: editor_node, timestamp: TimestampUs(100_000), key: "ArrowDown", code: "ArrowDown", flags: EventFlags::EMPTY, key_code: 0 });
    key_ev.push_key(InteractionEvent::KeyDown, nativeview_abi::KeyEventInput { surface: SurfaceId::new(1, 0), node: editor_node, timestamp: TimestampUs(200_000), key: "!", code: "Digit1", flags: EventFlags::EMPTY, key_code: 0 });
    surface.dispatch_events(key_ev.as_validated());
    let _ = surface.reconcile(FrameId(2));

    let ctrl = handle_slot.borrow().expect("code editor handle");
    let line1 = surface.runtime().run(|| ctrl.line_str(1));
    assert_eq!(line1.as_deref(), Some("!let line_1 = 42;"));

    // Verify rendered text nodes reflect "!let line_1 = 42;" and remain O(viewport).
    let mut found_edited = false;
    for id in surface.store().live_nodes() {
        if let Some(t) = surface.store().try_row::<TextContent>(id)
            && t.text().contains("!let line_1 = 42;")
        {
            found_edited = true;
            break;
        }
    }
    assert!(found_edited, "expected edited line 1 text to appear in rendered store");
    assert!(count_test_id_prefix(surface.store(), "editor-line-") <= 20);

    // on_scroll virtualization: scroll down to line ~5000 -> mounts line 5000, unmounts line 0!
    let mut scroll_ev = EventBatchBuf::new();
    scroll_ev.push_scroll(nativeview_abi::ScrollEventInput { surface: SurfaceId::new(1, 0), node: editor_node, timestamp: TimestampUs(300_000), x: 0.0, y: 5_000.0 * 22.0, content_width: 800.0, content_height: 100_000.0 * 22.0 });
    surface.dispatch_events(scroll_ev.as_validated());
    let _ = surface.reconcile(FrameId(3));
    assert!(surface.store().find_by_test_id("editor-line-0").is_none());
    assert!(surface.store().find_by_test_id("editor-line-5000").is_some());
    assert!(count_test_id_prefix(surface.store(), "editor-line-") <= 20);

    // PageDown scrolls & moves cursor cleanly without overflow.
    let mut pg_ev = EventBatchBuf::new();
    pg_ev.push_key(InteractionEvent::KeyDown, nativeview_abi::KeyEventInput { surface: SurfaceId::new(1, 0), node: editor_node, timestamp: TimestampUs(400_000), key: "PageDown", code: "PageDown", flags: EventFlags::EMPTY, key_code: 0 });
    surface.dispatch_events(pg_ev.as_validated());
    let _ = surface.reconcile(FrameId(4));
    let (pg_line, _) = surface.runtime().run(|| ctrl.cursor_line_col());
    assert!(pg_line >= 10, "PageDown must advance active line, got {pg_line}");
}

#[test]
fn code_editor_crlf_fidelity_coalescing_transactions_caret_undo_and_edge_cases() {
    let _guard = CODE_EDITOR_ALLOC_LOCK.lock().unwrap_or_else(|e| e.into_inner());

    // 1. CRLF roundtrip, End, ArrowLeft, Backspace, Delete, word_right_byte, line_selection_bytes.
    let mut ed = CodeEditorState::new("alpha\r\nbeta\r\ngamma");
    assert_eq!(ed.buffer().line_content_end_byte(0), Some(5));
    assert_eq!(ed.buffer().line_content_end_byte(1), Some(11));
    assert_eq!(ed.buffer().line_content_end_byte(2), Some(18));
    // Roundtrip on valid CRLF positions + clamping mid-CRLF byte 6 to (0, 5).
    for (line, col, expected_byte) in [(0, 0, 0), (0, 5, 5), (1, 0, 7), (1, 4, 11), (2, 5, 18)] {
        assert_eq!(ed.buffer().line_col_to_byte(line, col), expected_byte);
        assert_eq!(ed.buffer().byte_to_line_col(expected_byte), (line, col));
    }
    assert_eq!(ed.buffer().byte_to_line_col(6), (0, 5));

    // End lands at byte 5 (before \r\n), ArrowLeft from line 1 col 0 lands at byte 5.
    assert_eq!(ed.handle_key("End", false, false, false, false), CodeEditorAction::CursorMoved);
    assert_eq!(ed.focus_byte(), 5);
    assert!(ed.set_cursor_line_col(1, 0, false));
    assert_eq!(ed.focus_byte(), 7);
    assert_eq!(ed.handle_key("ArrowLeft", false, false, false, false), CodeEditorAction::CursorMoved);
    assert_eq!(ed.focus_byte(), 5);

    // word_right_byte at end of line 0 crosses \r\n cleanly to start of line 1.
    assert_eq!(ed.handle_key("ArrowRight", false, false, true, false), CodeEditorAction::CursorMoved);
    assert_eq!(ed.cursor_line_col(), (1, 0));

    // Selection across CRLF excludes '\r' from line_selection_bytes.
    assert!(ed.select_all());
    assert_eq!(ed.line_selection_bytes(0), Some((0, 5)));
    assert_eq!(ed.line_selection_bytes(1), Some((0, 4)));

    // Backspace at line 1 col 0 deletes full \r\n; Delete at line end deletes full \r\n.
    assert!(ed.set_cursor_line_col(1, 0, false));
    assert_eq!(ed.handle_key("Backspace", false, false, false, false), CodeEditorAction::ContentChanged);
    assert_eq!(ed.text(), "alphabeta\r\ngamma");
    assert_eq!(ed.cursor_line_col(), (0, 5));
    assert_eq!(ed.handle_key("End", false, false, false, false), CodeEditorAction::CursorMoved);
    assert_eq!(ed.handle_key("Delete", false, false, false, false), CodeEditorAction::ContentChanged);
    assert_eq!(ed.text(), "alphabetagamma");

    // 2. Typing burst coalescing + exact caret/selection undo/redo restoration.
    let mut e2 = CodeEditorState::new("hello world");
    assert!(e2.set_cursor_line_col(0, 5, false));
    assert_eq!(e2.handle_key_at("!", false, false, false, false, 100), CodeEditorAction::ContentChanged);
    assert_eq!(e2.handle_key_at("?", false, false, false, false, 200), CodeEditorAction::ContentChanged);
    assert_eq!(e2.text(), "hello!? world");
    assert_eq!(e2.cursor_line_col(), (0, 7));
    // Single undo removes entire burst AND restores caret to (0, 5); redo restores (0, 7)!
    assert!(e2.undo());
    assert_eq!(e2.text(), "hello world");
    assert_eq!(e2.cursor_line_col(), (0, 5));
    assert!(e2.redo());
    assert_eq!(e2.text(), "hello!? world");
    assert_eq!(e2.cursor_line_col(), (0, 7));

    // Replacing a selection restores exact selection on undo.
    assert!(e2.set_cursor_byte(8, false));
    assert!(e2.set_cursor_byte(13, true));
    assert_eq!(e2.selected_text(), "world");
    assert!(e2.insert_text("rust"));
    assert_eq!(e2.text(), "hello!? rust");
    assert!(e2.undo());
    assert_eq!(e2.text(), "hello!? world");
    assert_eq!(e2.selection(), CodeSelection { anchor_byte: 8, focus_byte: 13 });

    // 3. PieceTable: insert_coalesced, abort_transaction, multi-piece delete, empty delete, trailing \n.
    let mut pt = PieceTable::new("abcdef");
    assert!(!PieceTable::new("").delete(0..5));
    pt.insert(3, "123"); // 3 pieces: "abc" | "123" | "def"
    assert_eq!(pt.piece_count(), 3);
    assert!(pt.delete(1..8)); // spans all 3 pieces -> leaves "af"
    assert_eq!(pt.text(), "af");
    pt.begin_transaction();
    pt.insert(1, "XYZ");
    assert_eq!(pt.text(), "aXYZf");
    assert!(pt.abort_transaction());
    assert_eq!(pt.text(), "af");
    pt.insert_coalesced(2, "\n", 7, 100);
    pt.insert_coalesced(3, "z", 7, 200);
    assert_eq!(pt.line_count(), 2);
    assert!(pt.undo()); // both coalesced into 1 step
    assert_eq!(pt.text(), "af");
    assert_eq!(pt.line_count(), 1);

    // 4. PageUp / PageDown with usize::MAX must never overflow.
    e2.set_page_lines(usize::MAX);
    assert!(!e2.move_page_down(false) || e2.cursor_line_col().0 == 0);
    let mut multi = CodeEditorState::new("a\nb\nc");
    multi.set_page_lines(usize::MAX);
    assert!(multi.move_page_down(false));
    assert_eq!(multi.cursor_line_col().0, 2);
    assert!(multi.move_page_up(false));
    assert_eq!(multi.cursor_line_col().0, 0);

    // 5. WCAG 2.1.2 Tab focus escape, Ctrl/Alt guards, and Alt-composed / multi-scalar input.
    let mut kb = CodeEditorState::new("abc");
    assert_eq!(kb.handle_key("Tab", false, true, false, false), CodeEditorAction::None);
    assert_eq!(kb.handle_key("Tab", false, false, true, false), CodeEditorAction::None);
    assert_eq!(kb.handle_key("Enter", false, true, false, false), CodeEditorAction::None);
    // `Escape` is never the editor's: it bubbles to the runtime close request.
    assert_eq!(kb.handle_key("Escape", false, false, false, false), CodeEditorAction::None);
    assert!(!kb.tab_moves_focus());
    assert_eq!(kb.handle_key("m", false, true, false, false), CodeEditorAction::TabFocusModeToggled);
    assert!(kb.tab_moves_focus());
    assert_eq!(kb.handle_key("Tab", false, false, false, false), CodeEditorAction::None);
    assert_eq!(kb.handle_key("m", false, true, false, false), CodeEditorAction::TabFocusModeToggled);
    assert!(!kb.tab_moves_focus());
    assert_eq!(kb.handle_key("{", false, false, true, false), CodeEditorAction::ContentChanged); // macOS Option+{
    assert_eq!(kb.handle_key("e\u{0301}", false, false, false, false), CodeEditorAction::ContentChanged);
    assert!(kb.text().starts_with("{e\u{0301}"));

    // 6. resolve_line_spans rejects empty/inverted mid-UTF-8 spans + 0-alloc fast path & word jumps.
    let emoji_line = "🚀 ok";
    let mut spans = Vec::with_capacity(8);
    resolve_line_spans(
        emoji_line,
        &[CodeSpan::new(2, 2, CodeTokenKind::Keyword), CodeSpan::new(3, 1, CodeTokenKind::Comment)],
        &mut spans,
    );
    assert_eq!(spans, vec![CodeSpan::new(0, emoji_line.len(), CodeTokenKind::Plain)]);

    let valid_spans = [CodeSpan::new(0, 4, CodeTokenKind::Keyword), CodeSpan::new(5, 7, CodeTokenKind::Plain)];
    let (_, span_allocs) = count_allocs(|| {
        for _ in 0..100 {
            resolve_line_spans(emoji_line, &valid_spans, &mut spans);
        }
    });
    assert_eq!(span_allocs, 0, "sorted valid resolve_line_spans must allocate 0 times");

    let mut wnav = CodeEditorState::new("fn alpha_beta(x: usize) -> bool");
    let (_, word_allocs) = count_allocs(|| {
        for _ in 0..50 {
            wnav.move_right(false, true);
            wnav.move_left(false, true);
        }
    });
    assert_eq!(word_allocs, 0, "word_left/word_right must allocate 0 times");
}

#[test]
fn code_editor_reentrant_tokenizer_split_memos_readonly_controller_click_col_and_shrink_sync() {
    let handle_slot: Rc<RefCell<Option<CodeEditorHandle>>> = Rc::new(RefCell::new(None));
    let slot_for_view = Rc::clone(&handle_slot);
    let slot_for_tok = Rc::clone(&handle_slot);
    let tok_calls: Rc<RefCell<usize>> = Rc::new(RefCell::new(0));
    let tok_calls_cb = Rc::clone(&tok_calls);

    let tokenizer = LineTokenizer::new(move |_idx, line| {
        *tok_calls_cb.borrow_mut() += 1;
        // Re-entrant handle read inside LineTokenizer must NEVER panic on RefCell!
        if let Some(h) = *slot_for_tok.borrow() {
            let _ = h.text_untracked();
        }
        if line.starts_with("let") {
            vec![CodeSpan::new(0, 3, CodeTokenKind::Keyword)]
        } else {
            Vec::new()
        }
    });

    let mut init = String::new();
    for i in 0..100 {
        if i > 0 { init.push('\n'); }
        init.push_str("let value_here = 123;");
    }

    let mut surface = ReactiveSurface::new(SurfaceId::new(1, 0), move || {
        let ctrl = use_code_editor_with(
            init,
            CodeEditorConfig { read_only: true, ..CodeEditorConfig::default() },
        );
        *slot_for_view.borrow_mut() = Some(ctrl);
        view! {
            ThemeProvider(theme: Theme::DARK) {
                // Omitting `read_only` prop preserves controller's `read_only: true`!
                CodeEditor(
                    test_id: "ed2",
                    controller: ctrl,
                    viewport_height: 110.0,
                    line_height: 22,
                    overscan: 1,
                    tokenizer: tokenizer,
                )
            }
        }
    });

    let _ = surface.reconcile(FrameId(1));
    let ctrl = handle_slot.borrow().expect("handle");
    assert!(surface.runtime().run(|| ctrl.is_read_only()));
    let ssr = WebBackend::new().render_html(surface.store());
    assert!(ssr.contains("aria-readonly=\"true\""), "missing aria-readonly in SSR: {ssr}");

    // Moving collapsed cursor must NOT re-invoke LineTokenizer!
    let calls_before_move = *tok_calls.borrow();
    surface.runtime().run(|| {
        ctrl.set_cursor_line_col(0, 5, false);
        ctrl.set_cursor_line_col(1, 3, false);
    });
    let _ = surface.reconcile(FrameId(2));
    assert_eq!(
        *tok_calls.borrow(),
        calls_before_move,
        "moving collapsed cursor must not re-tokenize mounted lines"
    );

    // Clicking a row at X > gutter places caret at non-zero column.
    let line0 = surface.store().find_by_test_id("ed2-line-0").expect("line 0");
    let mut press_ev = EventBatchBuf::new();
    press_ev.push_press(SurfaceId::new(1, 0), line0, TimestampUs(10_000), 140.0, 10.0);
    surface.dispatch_events(press_ev.as_validated());
    let _ = surface.reconcile(FrameId(3));
    let (cl, cc) = surface.runtime().run(|| ctrl.cursor_line_col());
    assert_eq!(cl, 0);
    assert!(cc >= 4, "clicking right of gutter should place caret at col >= 4, got {cc}");

    // Programmatic cursor jump to line 80 scrolls viewport reactively AND shrinking doc syncs requested_scroll.
    surface.runtime().run(|| {
        ctrl.set_cursor_line_col(80, 0, false);
    });
    let _ = surface.reconcile(FrameId(4));
    assert!(surface.store().find_by_test_id("ed2-line-80").is_some(), "programmatic cursor jump must scroll line 80 into view");
    let ed_node = surface.store().find_by_test_id("ed2").expect("ed2");
    let seq_before = surface.store().try_row::<Scroll>(ed_node).expect("scroll").requested_scroll_seq();

    // Shrink document to 2 lines -> scroll_offset clamps to 0.0 AND requested_scroll updates!
    surface.runtime().run(|| {
        ctrl.set_text("short\ndoc");
    });
    let _ = surface.reconcile(FrameId(5));
    let scroll_row = surface.store().try_row::<Scroll>(ed_node).expect("scroll");
    assert_eq!(scroll_row.requested_scroll_y(), Some(0.0));
    assert_ne!(scroll_row.requested_scroll_seq(), seq_before);
}

#[test]
fn code_editor_typing_runs_end_at_caret_moves_deletes_pauses_and_history_steps() {
    let key = |ed: &mut CodeEditorState, key: &str, now: u64| {
        ed.handle_key_at(key, false, false, false, false, now)
    };
    let mut ed = CodeEditorState::new("");
    // A space does not end a run here: only time does.
    for (i, k) in ["a", " ", "b"].into_iter().enumerate() {
        key(&mut ed, k, i as u64 * 500);
    }
    key(&mut ed, "c", 1_501);
    assert_eq!(ed.text(), "a bc");
    // Moving away and back ends the run even within the time window.
    key(&mut ed, "ArrowLeft", 1_502);
    key(&mut ed, "ArrowRight", 1_503);
    key(&mut ed, "d", 1_504);
    key(&mut ed, "e", 1_505);
    key(&mut ed, "Backspace", 1_506);
    key(&mut ed, "f", 1_507);
    for expected in ["a bcd", "a bcde", "a bc", "a b", ""] {
        assert!(ed.undo());
        assert_eq!(ed.text(), expected);
    }
    assert!(!ed.undo());
    assert!(ed.redo());
    // Typing after a redo is a step of its own, whatever the clock says.
    key(&mut ed, "x", 1_508);
    assert!(ed.undo());
    assert_eq!(ed.text(), "a b");
    // A selection that does not change keeps the run open.
    ed.set_text("");
    key(&mut ed, "a", 1);
    ed.set_cursor_byte(1, false);
    key(&mut ed, "b", 2);
    assert!(ed.undo());
    assert_eq!(ed.text(), "");
}
