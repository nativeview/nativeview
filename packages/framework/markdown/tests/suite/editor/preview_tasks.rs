//! `MarkdownInput` preview checkboxes edit exactly the task the rendered `MarkdownView` numbers:
//! same-line nested tasks, MDX component children that do not render, and `:::demo` /
//! `<LiveDemo>` fallbacks that a `MarkdownHostContext` replaces.

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_markdown::{
    MarkdownCallbacks, MarkdownHost, MarkdownHostContext, MarkdownInputMode,
    provide_markdown_host_context,
};
use nativeview_mdx::{Block, IslandTrigger};
use nativeview_tables::TestIdExt;
use nativeview_tables::tables::AriaTriState;
use nativeview_view::{AnyView, Node, Text};

use super::harness::{Harness, Log, editor, last};

type Toggles = Rc<RefCell<Vec<(usize, bool)>>>;

/// Host that renders every demo itself (so fallback blocks never render).
struct DemoHost;

impl MarkdownHost for DemoHost {
    fn render_demo(
        &self,
        id: String,
        _hydrate: IslandTrigger,
        _height: Option<u32>,
        _title: Option<String>,
        _code_override: Option<String>,
        _fallback_blocks: Vec<Block>,
        _scope_key: String,
    ) -> Option<AnyView> {
        Some(AnyView::new(
            Node::new()
                .test_id(format!("host-demo-{id}"))
                .child(Text(format!("Host demo {id}"))),
        ))
    }
}

/// A preview editor over `doc` in `mode`, optionally under a [`DemoHost`] context.
fn preview(doc: &'static str, mode: MarkdownInputMode, host: bool) -> (Harness, Log, Toggles) {
    let log = Log::default();
    let toggles = Toggles::default();
    let (l, t) = (Rc::clone(&log), Rc::clone(&toggles));
    let h = Harness::new(move || {
        if host {
            provide_markdown_host_context(MarkdownHostContext::new(DemoHost));
        }
        let t = Rc::clone(&t);
        editor(doc, &l).initial_mode(mode).callbacks(Some(
            MarkdownCallbacks::new().with_on_toggle_task(move |i, c| t.borrow_mut().push((i, c))),
        ))
    });
    (h, log, toggles)
}

fn checkbox(h: &Harness, i: usize) -> Option<AriaTriState> {
    h.a11y(&format!("md-task-checkbox-{i}")).checked()
}

fn task_count(h: &Harness) -> usize {
    (0..)
        .find(|i| {
            h.store()
                .get_by_test_id(&format!("md-task-checkbox-{i}"))
                .is_err()
        })
        .unwrap_or_default()
}

#[test]
fn same_line_nested_tasks_toggle_their_own_checkbox() {
    let doc = "- [ ] - [x] nested\n- [ ] after";
    let (mut h, log, toggles) = preview(doc, MarkdownInputMode::Split, false);
    assert_eq!(task_count(&h), 3);
    assert_eq!(checkbox(&h, 1), Some(AriaTriState::True));
    h.press("md-task-checkbox-1");
    assert_eq!(last(&log), "- [ ] - [ ] nested\n- [ ] after");
    assert_eq!(checkbox(&h, 0), Some(AriaTriState::False));
    assert_eq!(checkbox(&h, 1), Some(AriaTriState::False));
    h.press("md-task-checkbox-0");
    assert_eq!(last(&log), "- [x] - [ ] nested\n- [ ] after");
    assert_eq!(checkbox(&h, 0), Some(AriaTriState::True));
    assert_eq!(checkbox(&h, 1), Some(AriaTriState::False));
    h.press("md-task-checkbox-2");
    assert_eq!(last(&log), "- [x] - [ ] nested\n- [x] after");
    assert_eq!(
        toggles.borrow().as_slice(),
        [(1, false), (0, true), (2, true)]
    );
}

#[test]
fn unrendered_component_children_are_skipped_in_split_and_preview_modes() {
    let doc = "\
<Steps>
<Step title=\"One\">
- [ ] step task
</Step>
<Callout>
- [ ] dropped (not a Step)
</Callout>
</Steps>

<Badge label=\"x\">
- [ ] dropped badge body
</Badge>

- [ ] trailing";
    for mode in [MarkdownInputMode::Split, MarkdownInputMode::Preview] {
        let (mut h, log, toggles) = preview(doc, mode, false);
        assert_eq!(task_count(&h), 2, "{mode:?}");
        h.press("md-task-checkbox-1");
        let toggled = last(&log);
        assert!(toggled.ends_with("- [x] trailing"), "{mode:?}: {toggled}");
        assert!(toggled.contains("- [ ] dropped (not a Step)"));
        assert!(toggled.contains("- [ ] dropped badge body"));
        h.press("md-task-checkbox-0");
        assert!(last(&log).contains("- [x] step task"), "{mode:?}");
        assert_eq!(toggles.borrow().as_slice(), [(1, true), (0, true)]);
    }
}

const DEMOS: &str = "\
:::demo{id=\"counter\"}
- [ ] directive fallback
:::

<LiveDemo id=\"clock\">
- [ ] component fallback
</LiveDemo>

- [ ] after";

#[test]
fn host_rendered_demos_number_no_fallback_tasks() {
    let (mut h, log, toggles) = preview(DEMOS, MarkdownInputMode::Split, true);
    assert!(h.store().get_by_test_id("host-demo-counter").is_ok());
    assert!(h.store().get_by_test_id("host-demo-clock").is_ok());
    assert_eq!(task_count(&h), 1);
    h.press("md-task-checkbox-0");
    let toggled = last(&log);
    assert!(toggled.ends_with("- [x] after"), "{toggled}");
    assert!(
        toggled.contains("- [ ] directive fallback")
            && toggled.contains("- [ ] component fallback")
    );
    assert_eq!(toggles.borrow().as_slice(), [(0, true)]);
}

#[test]
fn demo_fallbacks_without_a_host_are_numbered() {
    let (mut h, log, _) = preview(DEMOS, MarkdownInputMode::Split, false);
    assert_eq!(task_count(&h), 3);
    h.press("md-task-checkbox-1");
    assert!(last(&log).contains("- [x] component fallback"));
    h.press("md-task-checkbox-2");
    assert!(last(&log).ends_with("- [x] after"));
}
