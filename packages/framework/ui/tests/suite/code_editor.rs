//! Comprehensive 100,000-line `PieceTable`, UTF-8 safety, `CodeEditorState` keyboard/indent/undo,
//! O(viewport) virtualized `CodeEditor` DOM node count, syntax token spans, Web SSR parity,
//! and `CountingAlloc == 0` tests.

use std::borrow::Cow;
use std::cell::RefCell;
use std::hint::black_box;
use std::rc::Rc;
use std::sync::Mutex;

use nativeview_abi::{EventBatchBuf, EventFlags, FrameId, InteractionEvent, SurfaceId, TimestampUs};
use nativeview_backend_web::WebBackend;
use nativeview_store::NodeStore;
use nativeview_tables::tables::{Accessibility, AriaRole, DebugId, TextContent, Typography};
use nativeview_tables::TestIdExt;
use nativeview_test_support::count_allocs;
use nativeview_ui::prelude::*;
use nativeview_view::{view, ReactiveSurface};
use nativeview_web_html_web::register_web_html_systems;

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

    // Verify AriaRole::TextBox + monospace font + Web SSR data-multiline="true" & visible code.
    let editor_node = surface.store().find_by_test_id("editor").expect("editor root");
    let a11y = surface
        .store()
        .try_row::<Accessibility>(editor_node)
        .expect("editor accessibility");
    assert_eq!(a11y.role(), Some(AriaRole::TextBox));
    assert_eq!(a11y.label(), "Main source editor");
    let typo = surface
        .store()
        .try_row::<Typography>(editor_node)
        .expect("editor typography");
    assert!(
        typo.font_family().contains("monospace"),
        "expected monospace font family, got {:?}",
        typo.font_family()
    );

    let mut web = WebBackend::new();
    register_web_html_systems(web.table_registry_mut());
    let ssr = web.render_html(surface.store());
    assert!(ssr.contains("role=\"textbox\""), "missing role=textbox in SSR");
    assert!(ssr.contains("data-multiline=\"true\""), "missing data-multiline in SSR");
    assert!(ssr.contains("line_0"), "missing visible line 0 in SSR");
    assert!(!ssr.contains("line_99999"), "offscreen line 99999 must not appear in SSR");

    // Keyboard input: press ArrowDown, type "!" -> modifies line 1 in PieceTable & DOM!
    let mut key_ev = EventBatchBuf::new();
    key_ev.push_key(
        SurfaceId::new(1, 0),
        editor_node,
        TimestampUs(100),
        InteractionEvent::KeyDown,
        "ArrowDown",
        "ArrowDown",
        EventFlags::EMPTY,
        0,
    );
    key_ev.push_key(
        SurfaceId::new(1, 0),
        editor_node,
        TimestampUs(200),
        InteractionEvent::KeyDown,
        "!",
        "Digit1",
        EventFlags::EMPTY,
        0,
    );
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
}
