//! Deterministic task numbering (subtree base offsets, independent of source lines), per-document
//! isolation of nested `MarkdownView`s, rendered-only component children, and controlled
//! re-render round trips through `on_toggle_task`.

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{FrameId, NodeId};
use nativeview_markdown::{BlocksView, MarkdownCallbacks, MarkdownView};
use nativeview_mdx::{Block, Inline, ListItem};
use nativeview_reactive::LocalSignal;
use nativeview_store::NodeStore;
use nativeview_tables::TestIdExt;
use nativeview_tables::tables::{Accessibility, AriaRole, AriaTriState, DebugId};
use nativeview_view::AnyView;

use crate::rich_text_support::{ancestor_where, mount, press, text_node};

type Toggles = Rc<RefCell<Vec<(usize, bool)>>>;

/// Task checkbox of the list item whose body contains text run `text`.
fn checkbox_for(store: &NodeStore, text: &str) -> NodeId {
    let run = text_node(store, text);
    let item = ancestor_where(store, run, |id| {
        store
            .try_row::<DebugId>(id)
            .is_some_and(|d| d.slot() == "md-list-item")
    })
    .unwrap_or_else(|| panic!("`{text}` inside a list item"));
    *store
        .children(item)
        .iter()
        .find(|&&c| {
            store
                .try_row::<Accessibility>(c)
                .is_some_and(|a| a.role() == Some(AriaRole::Checkbox))
        })
        .expect("task checkbox")
}

fn checked(store: &NodeStore, id: NodeId) -> Option<AriaTriState> {
    store.try_row::<Accessibility>(id).and_then(|a| a.checked())
}

fn logging(log: &Toggles) -> MarkdownCallbacks {
    let log = Rc::clone(log);
    MarkdownCallbacks::new().with_on_toggle_task(move |i, c| log.borrow_mut().push((i, c)))
}

#[test]
fn same_line_nested_tasks_get_sequential_indices() {
    let toggles: Toggles = Rc::default();
    let cbs = logging(&toggles);
    let (mut surface, _backend) = mount(720.0, move || {
        MarkdownView::new("- [ ] - [x] nested\n- [ ] after\n".to_owned()).callbacks(Some(cbs))
    });
    for i in 0..3 {
        let id = surface
            .store()
            .get_by_test_id(&format!("md-task-checkbox-{i}"))
            .unwrap_or_else(|_| panic!("checkbox {i}"));
        press(&mut surface, id);
    }
    assert!(
        surface
            .store()
            .get_by_test_id("md-task-checkbox-3")
            .is_err(),
        "exactly three tasks"
    );
    assert_eq!(
        toggles.borrow().as_slice(),
        [(0, true), (1, false), (2, true)]
    );
    assert_eq!(
        checkbox_for(surface.store(), "nested"),
        surface
            .store()
            .get_by_test_id("md-task-checkbox-1")
            .unwrap()
    );
}

fn task(label: &str, checked: bool, blocks: Vec<Block>) -> ListItem {
    let mut item_blocks = vec![Block::Paragraph {
        content: vec![Inline::Text(label.into())],
        line: 0,
    }];
    item_blocks.extend(blocks);
    ListItem {
        checked: Some(checked),
        blocks: item_blocks,
        line: 0,
    }
}

fn list(items: Vec<ListItem>) -> Block {
    Block::List {
        ordered: false,
        start: 1,
        items,
        line: 0,
    }
}

#[test]
fn synthetic_line_zero_ast_tasks_number_in_document_order() {
    let toggles: Toggles = Rc::default();
    let cbs = logging(&toggles);
    // Every node carries `line: 0`, as programmatic / transformed ASTs often do.
    let ast = vec![
        list(vec![
            task("a", false, vec![list(vec![task("b", true, vec![])])]),
            task("c", false, vec![]),
        ]),
        Block::Blockquote {
            blocks: vec![list(vec![task("d", true, vec![])])],
            line: 0,
        },
    ];
    let (mut surface, _backend) = mount(720.0, move || {
        MarkdownView::new("---".to_owned()).callbacks(Some(cbs.with_custom_block(move |b| {
            matches!(b, Block::ThematicBreak { .. })
                .then(|| AnyView::new(BlocksView::new(ast.clone(), "ast".into())))
        })))
    });
    for label in ["d", "c", "b", "a"] {
        let id = checkbox_for(surface.store(), label);
        press(&mut surface, id);
    }
    assert_eq!(
        toggles.borrow().as_slice(),
        [(3, false), (2, true), (1, false), (0, true)]
    );
}

#[test]
fn nested_markdown_view_numbers_its_own_tasks_from_zero() {
    let outer: Toggles = Rc::default();
    let inner: Toggles = Rc::default();
    let outer_cbs = logging(&outer);
    let inner_cbs = logging(&inner);
    let (mut surface, _backend) = mount(720.0, move || {
        let cbs = outer_cbs.with_custom_block(move |b| {
            matches!(b, Block::ThematicBreak { .. }).then(|| {
                AnyView::new(
                    MarkdownView::new("- [ ] inner zero\n- [x] inner one\n".to_owned())
                        .callbacks(Some(inner_cbs.clone()))
                        .scope_prefix("inner".to_owned()),
                )
            })
        });
        MarkdownView::new("- [ ] outer zero\n\n---\n\n- [x] outer one\n".to_owned())
            .callbacks(Some(cbs))
    });
    for label in ["inner one", "outer one", "inner zero", "outer zero"] {
        let id = checkbox_for(surface.store(), label);
        press(&mut surface, id);
    }
    assert_eq!(outer.borrow().as_slice(), [(1, false), (0, true)]);
    assert_eq!(inner.borrow().as_slice(), [(1, false), (0, true)]);
}

#[test]
fn component_children_that_do_not_render_are_not_numbered() {
    let toggles: Toggles = Rc::default();
    let cbs = logging(&toggles);
    let src = "\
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

- [x] trailing
";
    let (mut surface, _backend) = mount(720.0, move || {
        MarkdownView::new(src.to_owned()).callbacks(Some(cbs))
    });
    let trailing = checkbox_for(surface.store(), "trailing");
    press(&mut surface, trailing);
    let step = checkbox_for(surface.store(), "step task");
    press(&mut surface, step);
    assert_eq!(toggles.borrow().as_slice(), [(1, false), (0, true)]);
}

/// Sets the `index`-th GFM task marker (`[ ]` / `[x]`) of `src` to `checked`.
fn set_task(src: &str, index: usize, checked: bool) -> String {
    let mut seen = 0;
    let mut out = String::with_capacity(src.len());
    for line in src.split_inclusive('\n') {
        let trimmed = line.trim_start();
        let indent = line.len() - trimmed.len();
        let is_task = trimmed.starts_with("- [ ] ") || trimmed.starts_with("- [x] ");
        if is_task && seen == index {
            out.push_str(&line[..indent]);
            out.push_str(if checked { "- [x] " } else { "- [ ] " });
            out.push_str(&trimmed[6..]);
        } else {
            out.push_str(line);
        }
        seen += usize::from(is_task);
    }
    out
}

#[test]
fn controlled_source_signal_round_trips_task_toggles() {
    let toggles: Toggles = Rc::default();
    let log = Rc::clone(&toggles);
    let (mut surface, mut backend) = mount(720.0, move || {
        let source = LocalSignal::new("- [ ] alpha\n  - [x] beta\n".to_owned());
        let cbs = MarkdownCallbacks::new().with_on_toggle_task(move |i, c| {
            log.borrow_mut().push((i, c));
            source.with_mut(|s| *s = set_task(s, i, c));
        });
        MarkdownView::new(move || source.get()).callbacks(Some(cbs))
    });
    let frame = |surface: &mut nativeview_view::ReactiveSurface, backend: &mut _, n| {
        surface.commit_to(FrameId(n), backend).expect("commit");
    };

    let alpha = checkbox_for(surface.store(), "alpha");
    assert_eq!(checked(surface.store(), alpha), Some(AriaTriState::False));
    press(&mut surface, alpha);
    frame(&mut surface, &mut backend, 2);
    let alpha = checkbox_for(surface.store(), "alpha");
    assert_eq!(checked(surface.store(), alpha), Some(AriaTriState::True));
    press(&mut surface, alpha);
    frame(&mut surface, &mut backend, 3);
    let alpha = checkbox_for(surface.store(), "alpha");
    assert_eq!(checked(surface.store(), alpha), Some(AriaTriState::False));

    let beta = checkbox_for(surface.store(), "beta");
    press(&mut surface, beta);
    frame(&mut surface, &mut backend, 4);
    let beta = checkbox_for(surface.store(), "beta");
    assert_eq!(checked(surface.store(), beta), Some(AriaTriState::False));
    assert_eq!(
        toggles.borrow().as_slice(),
        [(0, true), (0, false), (1, false)]
    );
}
