//! Interactive task-list checkboxes (`on_toggle_task`) and code-block selection / horizontal
//! scrolling.

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{FrameId, NodeId};
use nativeview_markdown::{
    MarkdownCallbacks, MarkdownView, StreamingMarkdownHandle, StreamingMarkdownView,
};
use nativeview_store::NodeStore;
use nativeview_tables::TestIdExt;
use nativeview_tables::tables::{
    Accessibility, AriaRole, AriaTriState, DebugId, Interaction, ListStyleType, Overflow, Scroll,
    ScrollAxes, Typography, UserSelect, Visual,
};

use crate::rich_text_support::{
    all_by_test_id, ancestor_where, code_run, dfs, effective_user_select, key_down, mount,
    mount_markdown, own_user_select, paragraph_root_of, press,
};

type Toggles = Rc<RefCell<Vec<(usize, bool)>>>;

const TASKS: &str = "\
- [ ] first
- [x] second
  - [ ] nested third
- plain

> - [x] quoted fourth

:::callout{kind=\"info\" title=\"Todo\"}
- [ ] callout fifth
:::

<Callout kind=\"tip\">
- [x] component sixth
</Callout>
";

fn by_slot(store: &NodeStore, slot: &str) -> Vec<NodeId> {
    dfs(store)
        .into_iter()
        .filter(|&id| {
            store
                .try_row::<DebugId>(id)
                .is_some_and(|d| d.slot() == slot)
        })
        .collect()
}

fn checkbox(store: &NodeStore, index: usize) -> NodeId {
    store
        .get_by_test_id(&format!("md-task-checkbox-{index}"))
        .unwrap_or_else(|_| panic!("task checkbox {index}"))
}

#[test]
fn task_checkboxes_toggle_with_document_order_indices_via_press_and_keyboard() {
    let toggles: Toggles = Rc::default();
    let log = Rc::clone(&toggles);
    let (mut surface, _backend) = mount(720.0, move || {
        let cbs = MarkdownCallbacks::new()
            .with_on_toggle_task(move |idx, checked| log.borrow_mut().push((idx, checked)));
        MarkdownView::new(TASKS.to_owned()).callbacks(Some(cbs))
    });

    let expected = [false, true, false, true, false, true];
    let store = surface.store();
    for (idx, &checked) in expected.iter().enumerate() {
        let id = checkbox(store, idx);
        let a11y = store.try_row::<Accessibility>(id).expect("checkbox a11y");
        assert_eq!(a11y.role(), Some(AriaRole::Checkbox), "task {idx}");
        let want = if checked {
            AriaTriState::True
        } else {
            AriaTriState::False
        };
        assert_eq!(a11y.checked(), Some(want), "task {idx}");
        assert!(
            store
                .try_row::<Interaction>(id)
                .is_some_and(|i| i.focusable())
        );
        assert_eq!(effective_user_select(store, id), UserSelect::None);
    }
    assert!(
        store.get_by_test_id("md-task-checkbox-6").is_err(),
        "exactly six tasks"
    );
    // Item text stays selectable prose next to the non-selectable control.
    let text_root = paragraph_root_of(store, "nested third");
    assert_eq!(own_user_select(store, text_root), UserSelect::Text);

    let first = checkbox(surface.store(), 0);
    press(&mut surface, first);
    let second = checkbox(surface.store(), 1);
    press(&mut surface, second);
    let nested = checkbox(surface.store(), 2);
    key_down(&mut surface, nested, " ");
    let quoted = checkbox(surface.store(), 3);
    // Checkboxes toggle on Space only (Enter submits forms on the web).
    key_down(&mut surface, quoted, "Enter");
    key_down(&mut surface, quoted, " ");
    let callout = checkbox(surface.store(), 4);
    key_down(&mut surface, callout, "a");
    press(&mut surface, callout);
    let component = checkbox(surface.store(), 5);
    press(&mut surface, component);

    assert_eq!(
        toggles.borrow().as_slice(),
        [
            (0, true),
            (1, false),
            (2, true),
            (3, false),
            (4, true),
            (5, false)
        ]
    );
}

#[test]
fn tasks_are_read_only_checkboxes_without_on_toggle_task() {
    let (surface, _backend) = mount_markdown(TASKS);
    let store = surface.store();
    assert!(all_by_test_id(store, "md-task-checkbox-0").is_empty());
    let checkboxes: Vec<NodeId> = dfs(store)
        .into_iter()
        .filter(|&id| {
            store
                .try_row::<Accessibility>(id)
                .is_some_and(|a| a.role() == Some(AriaRole::Checkbox))
        })
        .collect();
    assert_eq!(checkboxes.len(), 6, "one read-only checkbox per task");
    for cb in checkboxes {
        let inter = store.try_row::<Interaction>(cb);
        assert!(
            inter.is_some_and(|i| i.disabled()),
            "static tasks cannot be toggled"
        );
        assert!(
            store
                .try_row::<Accessibility>(cb)
                .unwrap()
                .checked()
                .is_some()
        );
    }
    // Every item keeps its engine marker; tasks switch it off (`list-none`), bullets keep it.
    let items = by_slot(store, "md-list-item");
    assert_eq!(items.len(), 7, "six tasks + one bullet");
    let marker_styles: Vec<_> = items
        .iter()
        .map(|&li| {
            let marker = store.children(li)[0];
            assert!(
                store
                    .try_row::<DebugId>(marker)
                    .is_some_and(|d| d.slot() == "md-list-marker")
            );
            assert_eq!(own_user_select(store, marker), UserSelect::None);
            store.try_row::<Typography>(li).map(|t| t.list_style_type())
        })
        .collect();
    let none = Some(ListStyleType::None);
    assert_eq!(marker_styles, [none, none, none, None, none, none, none]);
}

#[test]
fn streaming_tail_tasks_continue_committed_task_numbering() {
    let toggles: Toggles = Rc::default();
    let log = Rc::clone(&toggles);
    let handle = StreamingMarkdownHandle::new();
    let view_handle = handle.clone();
    let (mut surface, mut backend) = mount(720.0, move || {
        let cbs = MarkdownCallbacks::new()
            .with_on_toggle_task(move |idx, checked| log.borrow_mut().push((idx, checked)));
        StreamingMarkdownView::new(view_handle).callbacks(Some(cbs))
    });
    handle.push_chunk("- [ ] one\n- [x] two\n\nNext paragraph.\n\n");
    handle.push_chunk("- [ ] three\n- [x] four");
    assert!(handle.committed_len() >= 2, "first list committed");
    assert_eq!(handle.tail_len(), 1, "second list still streaming");
    surface
        .commit_to(FrameId(2), &mut backend)
        .expect("stream frame");

    let four = checkbox(surface.store(), 3);
    press(&mut surface, four);
    let two = checkbox(surface.store(), 1);
    key_down(&mut surface, two, " ");
    assert_eq!(toggles.borrow().as_slice(), [(3, false), (1, false)]);
}

const CODE: &str = "\
```rust showLineNumbers
let very_long_identifier_number_one = another_really_long_function_name(argument_one, argument_two, argument_three);
fn short() {}
```
";

#[test]
fn code_block_selects_tokens_not_chrome_and_scrolls_long_lines_horizontally() {
    let (surface, backend) = mount(320.0, || MarkdownView::new(CODE.to_owned()));
    let store = surface.store();

    let line_roots = all_by_test_id(store, "md-code-tokens");
    assert_eq!(line_roots.len(), 2);
    for &root in &line_roots {
        assert!(
            store.is_inline_context_root(root),
            "one NvParagraphSpan per code line"
        );
        assert_eq!(own_user_select(store, root), UserSelect::Text);
    }
    let line_root = |token| {
        ancestor_where(store, code_run(store, token), |id| {
            store.is_inline_context_root(id)
        })
    };
    assert_eq!(line_root("let"), Some(line_roots[0]));
    assert_eq!(line_root("fn"), Some(line_roots[1]));

    let numbers = by_slot(store, "md-code-line-number");
    assert_eq!(numbers.len(), 2);
    for &n in &numbers {
        assert_eq!(own_user_select(store, n), UserSelect::None, "gutter");
    }
    for slot in ["md-code-line-marker", "md-code-header"] {
        for id in by_slot(store, slot) {
            assert_eq!(own_user_select(store, id), UserSelect::None, "{slot}");
        }
    }
    for slot in ["md-code-copy", "md-code-copy-label", "md-code-lang"] {
        for id in by_slot(store, slot) {
            assert_eq!(effective_user_select(store, id), UserSelect::None, "{slot}");
        }
    }
    let copy = store
        .get_by_test_id("md-code-copy-md-0")
        .expect("copy button");
    assert_eq!(effective_user_select(store, copy), UserSelect::None);

    let body = by_slot(store, "md-code-body")[0];
    assert_eq!(
        store.try_row::<Scroll>(body).map(|s| s.axes()),
        Some(ScrollAxes::Horizontal)
    );
    assert_eq!(
        store.try_row::<Visual>(body).map(|v| v.overflow_x()),
        Some(Overflow::Auto)
    );

    let lines = store.get_by_test_id("md-code-lines").expect("lines column");
    let body_rect = backend.layout_of(body).expect("body rect");
    let lines_rect = backend.layout_of(lines).expect("lines rect");
    assert!(
        body_rect.width <= 320.0,
        "body fits the viewport: {body_rect:?}"
    );
    assert!(
        lines_rect.width > body_rect.width * 1.5,
        "long line overflows into horizontal scroll: lines={lines_rect:?} body={body_rect:?}"
    );
    let long = backend.layout_of(line_roots[0]).expect("long line");
    let short = backend.layout_of(line_roots[1]).expect("short line");
    assert!(
        long.height < short.height * 1.5,
        "code lines never wrap: long={long:?} short={short:?}"
    );
    let number_rect = backend.layout_of(numbers[0]).expect("gutter rect");
    let number_rect_2 = backend.layout_of(numbers[1]).expect("gutter rect 2");
    assert!(
        (number_rect.x - number_rect_2.x).abs() < 0.5,
        "gutter stays aligned"
    );
}

#[test]
fn multi_code_block_page_uses_single_reactive_boundary_per_block_and_paragraph() {
    use nativeview_reactive::LocalSignal;
    use nativeview_ui::{Theme, ThemeProvider};
    use nativeview_web_html::HtmlDataAttrs;

    const MULTI_BLOCK_DOC: &str = "\
# Quickstart

Install `nativeview` with **zero** boilerplate and *native* speed via [the CLI](https://nativeview.org/cli).

```rust
use nativeview::prelude::*;

#[component]
pub fn Counter(initial: i32) -> impl View {
    let count = Signal::new(initial);
    Node::new()
        .style(TypedStyle::new().flex_col().gap(8.0).padding(16.0))
        .on_press(move |_| count.update(|n| *n += 1))
        .child(Text(move || format!(\"Count: {}\", count.get())))
}
```

Run `cargo nv dev` to launch the **hot-reload** server, then edit `src/main.rs` and watch *instant* updates.

```rust
pub fn render_scene(store: &mut NodeStore, frame_id: FrameId) -> &[u8] {
    let root = store.root();
    let count = store.live_nodes().count();
    if count > 0 {
        store.commit(frame_id)
    } else {
        &[]
    }
}
```

Configure `Cargo.toml` with `default-features = false` for **Companion WASM** guests or `features = [\"web\"]` for *browser* hydration.

```rust
pub struct AppConfig {
    pub title: String,
    pub dark_mode: bool,
    pub max_items: usize,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self { title: String::from(\"NativeView\"), dark_mode: true, max_items: 128 }
    }
}
```
";

    let t0 = std::time::Instant::now();
    let theme_slot = std::rc::Rc::new(std::cell::Cell::new(None::<LocalSignal<Theme>>));
    let slot_for_mount = std::rc::Rc::clone(&theme_slot);
    let (mut surface, _backend) = mount(900.0, move || {
        let sig = LocalSignal::new(Theme::DARK);
        slot_for_mount.set(Some(sig));
        ThemeProvider::new()
            .theme(move || sig.get())
            .children(MarkdownView::new(MULTI_BLOCK_DOC.to_owned()))
    });
    let elapsed_us = t0.elapsed().as_micros();
    let store = surface.store();
    let live_nodes = store.live_nodes().count();
    let data_attrs_rows = store
        .live_nodes()
        .filter(|&id| store.has::<HtmlDataAttrs>(id))
        .count();

    // Flipping theme wakes every theme-subscribed effect in the document.
    let sig = theme_slot.get().expect("theme signal mounted");
    sig.set(Theme::LIGHT);
    let flush = surface.runtime().flush();
    let theme_effects_run = flush.effects_run;
    let _ = surface.reconcile(FrameId(2));

    eprintln!(
        "[perf/markdown] multi_code_block_doc: live_nodes={live_nodes} theme_effects_run={theme_effects_run} html_data_attrs_rows={data_attrs_rows} mount_us={elapsed_us}"
    );

    // 3 Rust code blocks (~30 lines, ~200+ syntax tokens) + 1 heading + 3 paragraphs:
    // Previously this created 250+ per-token/per-line/per-span reactive effects.
    // With single reactive boundaries per code block & paragraph, total theme effects stay well under 80.
    assert!(
        theme_effects_run < 80,
        "expected < 80 theme effects with single-boundary code blocks & paragraphs, got {theme_effects_run}"
    );
    #[cfg(not(feature = "web-dom"))]
    assert_eq!(
        data_attrs_rows, 0,
        "non-web-dom build must emit 0 HtmlDataAttrs rows"
    );
}
