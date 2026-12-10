//! Headless `MarkdownInput` integration: host selection sync, toolbar `aria-pressed`, controlled
//! and uncontrolled values, native-insertion input rules, shortcuts, mention navigation, and
//! Undo/Redo selection restoration.

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{
    EventBatchBuf, EventFlags, FrameId, KeyEventInput, NodeId, SurfaceId, TimestampUs,
};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_markdown::{MarkdownInput, MarkdownInputMode, TextSelection};
use nativeview_reactive::LocalSignal;
use nativeview_store::NodeStore;
use nativeview_tables::TestIdExt;
use nativeview_tables::tables::{
    Accessibility, AccessibilityRef, AriaRole, AriaTriState, TextContent,
};
use nativeview_text_input::{TextInput as TextInputTable, TextInputEvent, TextInputEventBufExt};
use nativeview_ui::{AppBrand, Appearance, ThemeConfig, ThemeProvider};
use nativeview_view::{ReactiveSurface, View};

use super::ops::{caret, sel};

type Log = Rc<RefCell<Vec<String>>>;

struct Harness {
    surface: ReactiveSurface,
    backend: HeadlessBackend,
    frame: u64,
    ts: u64,
}

impl Harness {
    fn new<V: View + 'static>(build: impl Fn() -> V + 'static) -> Self {
        let surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            let theme = ThemeConfig::new(AppBrand::Default).resolve(Appearance::LIGHT);
            ThemeProvider::new().theme(theme).children(build())
        });
        let mut h = Self {
            surface,
            backend: HeadlessBackend::new(),
            frame: 0,
            ts: 0,
        };
        h.commit();
        h
    }

    fn commit(&mut self) {
        self.frame += 1;
        self.surface
            .commit_to(FrameId(self.frame), &mut self.backend)
            .expect("commit");
    }

    fn run<R>(&self, f: impl FnOnce() -> R) -> R {
        self.surface.run_in_runtime(f)
    }

    fn store(&self) -> &NodeStore {
        self.surface.store()
    }

    fn id(&self, test_id: &str) -> NodeId {
        self.store()
            .get_by_test_id(test_id)
            .unwrap_or_else(|_| panic!("missing test_id `{test_id}`"))
    }

    fn dispatch(&mut self, fill: impl FnOnce(&mut EventBatchBuf, NodeId, TimestampUs)) {
        self.ts += 10;
        let ta = self.id("ed-textarea");
        let mut batch = EventBatchBuf::with_capacity(2, 128);
        fill(&mut batch, ta, TimestampUs(self.ts));
        self.surface.dispatch_events(batch.as_validated());
        self.commit();
    }

    fn select(&mut self, s: TextSelection) {
        self.dispatch(|b, n, ts| b.push_selection_change(SurfaceId::ROOT, n, ts, s));
    }

    fn type_text(&mut self, text: &str, s: TextSelection) {
        self.dispatch(|b, n, ts| {
            b.push_text_change_with_selection(SurfaceId::ROOT, n, ts, text, s)
        });
    }

    fn key(&mut self, key: &'static str, flags: EventFlags) {
        self.dispatch(|b, node, timestamp| {
            b.push_key_down(KeyEventInput {
                surface: SurfaceId::ROOT,
                node,
                timestamp,
                key,
                code: key,
                flags,
                key_code: 0,
            });
        });
    }

    fn press(&mut self, test_id: &str) {
        let id = self.id(test_id);
        let mut batch = EventBatchBuf::with_capacity(1, 0);
        batch.push_press(SurfaceId::ROOT, id, TimestampUs::ZERO, 2.0, 2.0);
        self.surface.dispatch_events(batch.as_validated());
        self.commit();
    }

    fn row(&self) -> (String, TextSelection, u32, u32) {
        let r = self
            .store()
            .try_row::<TextInputTable>(self.id("ed-textarea"))
            .expect("text input row");
        (
            r.value().to_owned(),
            TextSelection::new(r.selection_start(), r.selection_end()),
            r.value_gen(),
            r.selection_gen(),
        )
    }

    fn a11y(&self, test_id: &str) -> AccessibilityRef<'_> {
        self.store()
            .try_row::<Accessibility>(self.id(test_id))
            .expect("a11y row")
    }

    fn text_of(&self, test_id: &str) -> String {
        let mut out = String::new();
        let mut stack = vec![self.id(test_id)];
        while let Some(id) = stack.pop() {
            if let Some(t) = self.store().try_row::<TextContent>(id) {
                out.push_str(t.text());
                out.push('|');
            }
            stack.extend(self.store().children(id).iter().rev());
        }
        out
    }
}

fn editor(initial: &str, log: &Log) -> MarkdownInput {
    let log = Rc::clone(log);
    MarkdownInput::new()
        .initial_value(initial.to_owned())
        .id_prefix("ed".to_owned())
        .on_change(move |v: String| log.borrow_mut().push(v))
}

fn last(log: &Log) -> String {
    log.borrow().last().cloned().unwrap_or_default()
}

const META: EventFlags = EventFlags::MOD_META;

#[test]
fn toolbar_formats_the_host_selection_mid_document_and_restores_it() {
    let log = Log::default();
    let l = Rc::clone(&log);
    let mut h = Harness::new(move || editor("Intro 🚀\nHello world 你好\nEnd", &l));
    let doc = "Intro 🚀\nHello world 你好\nEnd";
    let s = doc.find("world").unwrap();
    h.select(sel(s, s + 5));
    assert_eq!(h.a11y("ed-fmt-bold").pressed(), Some(AriaTriState::False));

    h.press("ed-fmt-bold");
    let bolded = "Intro 🚀\nHello **world** 你好\nEnd";
    let (value, selection, value_gen, sel_gen) = h.row();
    assert_eq!((value.as_str(), last(&log).as_str()), (bolded, bolded));
    assert_eq!(selection, sel(s + 2, s + 7));
    assert!(value_gen > 0 && sel_gen > 0);
    assert_eq!(h.a11y("ed-fmt-bold").pressed(), Some(AriaTriState::True));
    assert_eq!(h.a11y("ed-fmt-italic").pressed(), Some(AriaTriState::False));

    // Host moves the caret into the CJK text; bold is no longer active.
    let cjk = bolded.find("你好").unwrap() + 3;
    h.select(caret(cjk));
    assert_eq!(h.a11y("ed-fmt-bold").pressed(), Some(AriaTriState::False));
    h.press("ed-fmt-code");
    assert_eq!(last(&log), "Intro 🚀\nHello **world** 你`code`好\nEnd");

    // Undo restores text and the pre-command selection; Redo re-applies it.
    h.press("ed-undo");
    let (v, sel_after_undo, _, gen_undo) = h.row();
    assert_eq!(v, bolded);
    assert_eq!(sel_after_undo, sel(s + 2, s + 7));
    h.press("ed-redo");
    let (v, sel_after_redo, _, gen_redo) = h.row();
    assert_eq!(v, "Intro 🚀\nHello **world** 你`code`好\nEnd");
    assert_eq!(sel_after_redo, sel(cjk + 1, cjk + 5));
    assert!(gen_redo > gen_undo);

    // Caret inside the bold word toggles it off.
    h.select(caret(s + 4));
    h.press("ed-fmt-bold");
    assert_eq!(last(&log), "Intro 🚀\nHello world 你`code`好\nEnd");
    assert_eq!(h.row().1, caret(s + 2));
}

#[test]
fn line_toolbar_state_reflects_caret_line() {
    let log = Log::default();
    let l = Rc::clone(&log);
    let mut h = Harness::new(move || editor("## Title\n- [ ] task\n1. one", &l));
    h.select(caret(4));
    assert_eq!(h.a11y("ed-fmt-heading").pressed(), Some(AriaTriState::True));
    assert_eq!(h.a11y("ed-fmt-task").pressed(), Some(AriaTriState::False));
    h.select(caret(14));
    assert_eq!(h.a11y("ed-fmt-task").pressed(), Some(AriaTriState::True));
    assert_eq!(h.a11y("ed-fmt-list").pressed(), Some(AriaTriState::False));
    h.select(caret(23));
    assert_eq!(h.a11y("ed-fmt-ordered").pressed(), Some(AriaTriState::True));
    h.press("ed-fmt-ordered");
    assert_eq!(last(&log), "## Title\n- [ ] task\none");
    h.press("ed-fmt-heading");
    assert_eq!(last(&log), "## Title\n- [ ] task\n# one");
}

#[test]
fn native_enter_tab_and_shift_tab_become_smart_edits() {
    let log = Log::default();
    let l = Rc::clone(&log);
    let mut h = Harness::new(move || editor("- foo", &l));
    h.select(caret(5));
    // Host inserted "\n" and reported the caret after it.
    h.type_text("- foo\n", caret(6));
    assert_eq!(last(&log), "- foo\n- ");
    assert_eq!(h.row().0, "- foo\n- ");
    assert_eq!(h.row().1, caret(8));
    // Enter on the empty item exits the list.
    h.type_text("- foo\n- \n", caret(9));
    assert_eq!(last(&log), "- foo\n");
    assert_eq!(h.row().1, caret(6));
    // Typing is accepted as-is.
    h.type_text("- foo\nbar", caret(9));
    assert_eq!(last(&log), "- foo\nbar");
    // Host inserted a tab: the line is indented instead.
    h.type_text("- foo\nb\tar", caret(8));
    assert_eq!(last(&log), "- foo\n  bar");
    assert_eq!(h.row().1, caret(9));
    // Shift+Tab outdents.
    h.key("Tab", EventFlags::MOD_SHIFT);
    assert_eq!(last(&log), "- foo\nbar");
    assert_eq!(h.row().1, caret(7));
    // A plain newline in a paragraph stays a plain newline.
    h.type_text("- foo\nbar\n", caret(10));
    assert_eq!(last(&log), "- foo\nbar\n");
}

#[test]
fn composition_and_hosts_without_selection_reports_are_handled() {
    let log = Log::default();
    let l = Rc::clone(&log);
    let mut h = Harness::new(move || editor("- a", &l));
    // No selection report: the caret is inferred from the diff.
    h.dispatch(|b, n, ts| b.push_text_change(SurfaceId::ROOT, n, ts, "- a\n"));
    assert_eq!(last(&log), "- a\n- ");
    // During IME composition, inserted newlines are left alone.
    h.dispatch(|b, n, ts| {
        b.push_composition(SurfaceId::ROOT, n, ts, TextInputEvent::CompositionStart, "")
    });
    h.type_text("- a\n- b\n", caret(8));
    assert_eq!(last(&log), "- a\n- b\n");
    h.dispatch(|b, n, ts| {
        b.push_composition(SurfaceId::ROOT, n, ts, TextInputEvent::CompositionEnd, "b")
    });
    // Shortcuts are ignored while composing.
    h.key("b", META.union(EventFlags::COMPOSING));
    assert_eq!(last(&log), "- a\n- b\n");
}

#[test]
fn shortcuts_cover_formats_history_and_submit_without_breaking_typing() {
    let log = Log::default();
    let submitted = Log::default();
    let (l, sub) = (Rc::clone(&log), Rc::clone(&submitted));
    let mut h = Harness::new(move || {
        let sub = Rc::clone(&sub);
        editor("word", &l).on_submit(move |v: String| sub.borrow_mut().push(v))
    });
    let all = sel(0, 4);
    h.select(all);
    for (key, flags, expected) in [
        ("b", META, "**word**"),
        ("i", EventFlags::MOD_CTRL, "***word***"),
        ("z", META, "**word**"),
        ("Z", META.union(EventFlags::MOD_SHIFT), "***word***"),
        ("z", META, "**word**"),
        ("y", EventFlags::MOD_CTRL, "***word***"),
    ] {
        h.key(key, flags);
        assert_eq!(last(&log), expected, "{key} {flags:?}");
    }
    h.type_text("word", all);
    h.select(all);
    h.key("X", META.union(EventFlags::MOD_SHIFT));
    assert_eq!(last(&log), "~~word~~");
    h.key("e", META);
    assert_eq!(last(&log), "~~`word`~~");
    h.key("k", META);
    assert_eq!(last(&log), "~~`[word](https://)`~~");
    h.type_text("word", all);
    h.select(all);
    h.key("C", META.union(EventFlags::MOD_SHIFT));
    assert_eq!(last(&log), "```\nword\n```");
    let count = log.borrow().len();
    // Plain letters, Cmd+C (copy) and AltGr chords are not shortcuts.
    h.key("b", EventFlags::EMPTY);
    h.key("c", META);
    h.key("b", EventFlags::MOD_CTRL.union(EventFlags::MOD_ALT));
    assert_eq!(log.borrow().len(), count);
    h.key("Enter", META);
    assert_eq!(submitted.borrow().as_slice(), ["```\nword\n```"]);
}

#[test]
fn mention_list_is_keyboard_navigable_with_aria_state() {
    let log = Log::default();
    let l = Rc::clone(&log);
    let mut h = Harness::new(move || {
        editor("", &l).mention_provider(Some(Rc::new(|q: &str| {
            ["alice", "bob", "carol"]
                .into_iter()
                .filter(|n| n.starts_with(q))
                .map(str::to_owned)
                .collect()
        })))
    });
    assert_eq!(h.a11y("ed-textarea").expanded(), Some(AriaTriState::False));
    h.type_text("Hi @", caret(4));
    assert!(h.store().get_by_test_id("ed-mentions").is_ok());
    assert_eq!(h.a11y("ed-textarea").expanded(), Some(AriaTriState::True));
    assert_eq!(h.a11y("ed-textarea").role(), Some(AriaRole::ComboBox));
    assert_eq!(h.a11y("ed-mentions").role(), Some(AriaRole::ListBox));
    let selected = |h: &Harness| {
        ["alice", "bob", "carol"]
            .into_iter()
            .filter(|n| h.a11y(&format!("ed-mention-{n}")).selected() == Some(AriaTriState::True))
            .collect::<Vec<_>>()
    };
    assert_eq!(selected(&h), ["alice"]);
    h.key("ArrowDown", EventFlags::EMPTY);
    assert_eq!(selected(&h), ["bob"]);
    // A host that also moved the native caret on ArrowDown gets the caret restored.
    let sel_gen = h.row().3;
    h.select(caret(0));
    assert_eq!(h.row().1, caret(4));
    assert!(h.row().3 > sel_gen);
    assert_eq!(selected(&h), ["bob"]);
    h.key("ArrowUp", EventFlags::EMPTY);
    h.key("ArrowUp", EventFlags::EMPTY);
    assert_eq!(selected(&h), ["carol"], "ArrowUp wraps");
    // Enter (host-inserted newline) completes the active item at the real query range.
    h.type_text("Hi @\n", caret(5));
    assert_eq!(last(&log), "Hi @carol ");
    assert_eq!(h.row().1, caret(10));
    assert!(h.store().get_by_test_id("ed-mentions").is_err());
    // Escape dismisses until the query changes; Tab completes.
    h.type_text("Hi @carol @b", caret(12));
    assert!(h.store().get_by_test_id("ed-mention-bob").is_ok());
    h.key("Escape", EventFlags::EMPTY);
    assert!(h.store().get_by_test_id("ed-mentions").is_err());
    h.type_text("Hi @carol @", caret(11));
    assert!(h.store().get_by_test_id("ed-mentions").is_ok());
    h.type_text("Hi @carol @\t", caret(12));
    assert_eq!(last(&log), "Hi @carol @alice ");
    // Pointer selection of an option still works.
    h.type_text("Hi @carol @alice @c", caret(19));
    h.press("ed-mention-carol");
    assert_eq!(last(&log), "Hi @carol @alice @carol ");
}

#[test]
fn controlled_value_syncs_both_ways_and_reverts_rejected_edits() {
    let value = Rc::new(RefCell::new(None::<LocalSignal<String>>));
    let accept = Rc::new(RefCell::new(true));
    let (v, a) = (Rc::clone(&value), Rc::clone(&accept));
    let mut h = Harness::new(move || {
        let sig = LocalSignal::new("# Doc".to_owned());
        *v.borrow_mut() = Some(sig);
        let a = Rc::clone(&a);
        MarkdownInput::new()
            .initial_value("ignored".to_owned())
            .value(move || Some(sig.get()))
            .id_prefix("ed".to_owned())
            .initial_mode(MarkdownInputMode::Split)
            .show_stats(true)
            .on_change(move |next: String| {
                if *a.borrow() {
                    sig.set(next);
                }
            })
    });
    let sig = value.borrow().expect("signal");
    assert_eq!(h.row().0, "# Doc");
    assert!(h.text_of("ed-preview").contains("Doc"));
    assert_eq!(h.text_of("ed-stats"), "2 words|5 characters|");

    h.type_text("# Doc and 🚀", caret(14));
    assert_eq!(h.run(|| sig.peek()), "# Doc and 🚀");
    let echo_gen = h.row().2;
    assert_eq!(
        echo_gen, 0,
        "accepted typing is not echoed back to the host"
    );
    assert_eq!(h.text_of("ed-stats"), "4 words|11 characters|");

    // External change: pushed to the host with a new value_gen and a clamped selection.
    h.run(|| sig.set("Reset".to_owned()));
    h.commit();
    let (val, s, value_gen, _) = h.row();
    assert_eq!((val.as_str(), s), ("Reset", caret(5)));
    assert!(value_gen > echo_gen);
    // Undo reaches the pre-reset text.
    h.press("ed-undo");
    assert_eq!(h.run(|| sig.peek()), "# Doc and 🚀");

    // A parent that rejects the edit keeps the editor on its value.
    *accept.borrow_mut() = false;
    let before = h.row().2;
    h.type_text("# Doc and 🚀!", caret(15));
    let (val, _, value_gen, _) = h.row();
    assert_eq!(val, "# Doc and 🚀");
    assert!(value_gen > before);
}

#[test]
fn preview_task_checkboxes_edit_the_source_as_undoable_commands() {
    let log = Log::default();
    let app_toggles = Rc::new(RefCell::new(Vec::<(usize, bool)>::new()));
    let (l, t) = (Rc::clone(&log), Rc::clone(&app_toggles));
    let mut h = Harness::new(move || {
        let t = Rc::clone(&t);
        let cbs = nativeview_markdown::MarkdownCallbacks::new()
            .with_on_toggle_task(move |i, c| t.borrow_mut().push((i, c)));
        editor("- [ ] a\n```\n- [ ] code\n```\n- [ ] 🚀 b", &l)
            .initial_mode(MarkdownInputMode::Split)
            .callbacks(Some(cbs))
    });
    h.select(caret(3));
    h.press("md-task-checkbox-1");
    assert_eq!(last(&log), "- [ ] a\n```\n- [ ] code\n```\n- [x] 🚀 b");
    assert_eq!(app_toggles.borrow().as_slice(), [(1, true)]);
    assert_eq!(h.row().1, caret(3), "the editor selection is kept");
    h.press("ed-undo");
    assert_eq!(last(&log), "- [ ] a\n```\n- [ ] code\n```\n- [ ] 🚀 b");
}
