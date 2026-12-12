//! Skia `DesktopSession` dogfooding of the Kitchen Sink "Markdown & Rich Text" section on real
//! pixels: inline links hit-test inside their `NvParagraphSpan` paragraph, `MarkdownView` task
//! checkboxes toggle their source on click, and the split `MarkdownInput` applies `Cmd/Ctrl+B` to a
//! mid-document selection, indents with `Tab` without moving focus, and continues task lists on
//! `Enter`. Set `NV_KS_QA_DIR=<dir>` to also write the section PNGs for visual review.

use nativeview_abi::{ColorRgba, NodeId, SurfaceId};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_engine::Viewport;
use nativeview_tables::tables::{Accessibility, AriaTriState, DebugId};
use nativeview_tables::TestIdExt;
use nativeview_text_input_skia::geometry::raw_text_input_value;
use winit::keyboard::{Key, ModifiersState, NamedKey};

use super::e2e::{click_test_id, ensure_visible_in_viewport};
use crate::window::{write_pixel_buffer_png, DesktopSession, DesktopSessionTestExt, RuntimeAppDesktopBridge};

type Session = DesktopSession<RuntimeAppDesktopBridge<ReactiveRuntimeApp>>;

const TEXTAREA: &str = "ks-md-input-textarea";

/// `MARKDOWN_SHORTCUT_MODIFIER` as a `winit` modifier on this host.
fn shortcut() -> ModifiersState {
    if cfg!(target_os = "macos") {
        ModifiersState::SUPER
    } else {
        ModifiersState::CONTROL
    }
}

fn session(width: f32, height: f32) -> Session {
    let app = nativeview_example_kitchen_sink_app::create_surface(SurfaceId::ROOT);
    let mut session = DesktopSession::new(
        RuntimeAppDesktopBridge::new(app),
        SurfaceId::ROOT,
        Viewport { width, height, scale_factor: 1.0 },
        ColorRgba::BLACK,
        false,
    );
    session.attach_shell_capabilities();
    session.render_and_rasterize().expect("initial rasterize");
    click_test_id(&mut session, "ks-nav-markdown");
    session
}

fn save_png(session: &mut Session, name: &str) {
    let Some(dir) = std::env::var_os("NV_KS_QA_DIR").filter(|d| !d.is_empty()) else {
        return;
    };
    // Let CSS-style transitions (nav highlight, theme colors) finish so the PNG shows the
    // settled frame a live window would show.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    while session.needs_next_frame() && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(16));
        let _ = session.tick_animations();
    }
    session.render_and_rasterize().expect("rasterize for QA");
    write_pixel_buffer_png(session.pixel_buffer(), &std::path::Path::new(&dir).join(name))
        .expect("write QA png");
}

fn key(session: &mut Session, key: Key, text: Option<&str>, mods: ModifiersState) {
    let _ = session.handle_keyboard_input(&key, text, mods).expect("key");
}

fn named(session: &mut Session, k: NamedKey, mods: ModifiersState) {
    key(session, Key::Named(k), None, mods);
}

fn value(session: &Session) -> String {
    let store = session.store();
    raw_text_input_value(store, store.find_by_test_id(TEXTAREA).expect("textarea")).to_owned()
}

/// Moves the textarea caret to byte `at` (`Cmd/Ctrl+Left` to the start, then `ArrowRight`).
fn caret_to(session: &mut Session, at: usize) {
    named(session, NamedKey::ArrowLeft, ModifiersState::SUPER);
    let text = value(session);
    for _ in text[..at].chars() {
        named(session, NamedKey::ArrowRight, ModifiersState::empty());
    }
}

/// First node under `root` (depth-first, document order) whose `data-slot` is `slot`.
fn slot_under(session: &Session, root: &str, slot: &str) -> NodeId {
    let store = session.store();
    let mut stack = vec![store.find_by_test_id(root).expect("root")];
    while let Some(id) = stack.pop() {
        if store.try_row::<DebugId>(id).is_some_and(|d| d.slot() == slot) {
            return id;
        }
        stack.extend(store.children(id).iter().rev());
    }
    panic!("no `{slot}` under `{root}`");
}

#[test]
fn kitchen_sink_skia_markdown_view_links_tasks_and_qa_pngs() {
    let mut s = session(1280.0, 2400.0);
    let _ = ensure_visible_in_viewport(&mut s, "ks-md-view");
    save_png(&mut s, "wave4-skia-kitchen-sink-md.png");
    click_test_id(&mut s, "ks-workbench-toggle");
    click_test_id(&mut s, "ks-theme-toggle");
    click_test_id(&mut s, "ks-workbench-toggle");
    save_png(&mut s, "wave4-skia-kitchen-sink-md-light.png");

    // An inline link is a span inside its paragraph: the topmost hit at its center is the link.
    let link = slot_under(&s, "ks-md-view", "md-link");
    let r = s.backend().layout_tree().scene().visual_rect_of(s.store(), link).expect("link rect");
    assert!(r.width > 0.0 && r.height > 0.0, "link laid out: {r:?}");
    let store = s.store();
    let hit = s
        .backend()
        .layout_tree()
        .scene()
        .hit_test_where(store, r.x + r.width * 0.5, r.y + r.height * 0.5, |_| true);
    assert!(
        core::iter::successors(hit, |&n| store.parent(n).filter(|&p| p != n)).any(|n| n == link),
        "link center must hit the link span, got {hit:?}"
    );

    // The sample's third task checkbox toggles its MarkdownView source on click.
    let checked = |s: &Session| {
        let id = s.store().find_by_test_id("md-task-checkbox-2").expect("task 2");
        s.store().try_row::<Accessibility>(id).expect("a11y").checked()
    };
    assert_eq!(checked(&s), Some(AriaTriState::False));
    click_test_id(&mut s, "md-task-checkbox-2");
    assert_eq!(checked(&s), Some(AriaTriState::True));
    click_test_id(&mut s, "md-task-checkbox-2");
    assert_eq!(checked(&s), Some(AriaTriState::False));

    // Recipe theme swap re-renders the document.
    click_test_id(&mut s, "ks-md-theme-soft");
    save_png(&mut s, "wave4-skia-kitchen-sink-md-soft.png");
    click_test_id(&mut s, "ks-md-theme-default");
}

#[test]
fn kitchen_sink_skia_markdown_input_bold_tab_and_list_continuation() {
    let mut s = session(1280.0, 1600.0);
    click_test_id(&mut s, TEXTAREA);
    let textarea = s.store().find_by_test_id(TEXTAREA).expect("textarea");
    assert_eq!(s.focused_node(), Some(textarea));
    save_png(&mut s, "wave4-skia-md-input-focused.png");

    // Mid-document Cmd/Ctrl+B wraps the selected word and keeps it selected.
    let start = value(&s).find("renderer").expect("draft word");
    caret_to(&mut s, start);
    for _ in 0.."renderer".len() {
        named(&mut s, NamedKey::ArrowRight, ModifiersState::SHIFT);
    }
    assert_eq!(s.selected_text().as_deref(), Some("renderer"));
    key(&mut s, Key::Character("b".into()), None, shortcut());
    assert!(value(&s).contains("**table** **renderer**;"), "bold mid-document: {:?}", value(&s));
    assert_eq!(s.selected_text().as_deref(), Some("renderer"), "selection restored inside the markers");
    assert_eq!(s.focused_node(), Some(textarea));

    // Tab / Shift+Tab indent and outdent the caret line without moving focus.
    let line = value(&s).find("- [ ] Mention").expect("task line");
    caret_to(&mut s, line + 2);
    named(&mut s, NamedKey::Tab, ModifiersState::empty());
    assert!(value(&s).contains("\n  - [ ] Mention completion"), "Tab indents: {:?}", value(&s));
    assert_eq!(s.focused_node(), Some(textarea), "Tab keeps focus in the editor");
    named(&mut s, NamedKey::Tab, ModifiersState::SHIFT);
    assert!(value(&s).contains("\n- [ ] Mention completion"), "Shift+Tab outdents: {:?}", value(&s));
    assert_eq!(s.focused_node(), Some(textarea));

    // Enter at the end of a task item continues the list with an unchecked task.
    let end = value(&s).find("Mention completion").expect("task text") + "Mention completion".len();
    caret_to(&mut s, end);
    key(&mut s, Key::Named(NamedKey::Enter), Some("\r"), ModifiersState::empty());
    assert!(
        value(&s).contains("- [ ] Mention completion\n- [ ] "),
        "Enter continues the task list: {:?}",
        value(&s)
    );
    save_png(&mut s, "wave4-skia-md-input-edited.png");
}
