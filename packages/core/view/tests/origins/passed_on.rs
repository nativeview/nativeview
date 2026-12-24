//! What the engine only passes on leads to the app: strings, boxes that a control adds, and
//! everything that runs later than the code that asked for it.

use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::{EdgeInsets, FrameId, NodeId, SurfaceId};
use nativeview_reactive::{FlatStateOwned, Signal};
use nativeview_store::origins::{enter, writer, Writer};
use nativeview_style::{tw, ThemeValues, TypedStyle};
use nativeview_tables::tables::{DebugId, Interaction, Layout, TextContent};
use nativeview_view::{
    component, view, AnyView, ChildrenFn, For, KeepAliveSwitch, LeafNode, Modifier, MountBudget, MountCx, Node,
    ProgressiveMount, ReactiveSurface, SafeArea, ScopedTheme, Show, Text, View,
};

use crate::support::{mount, node, text, Source};

const HERE: Source = this_file!("passed_on.rs");

/// A surface whose root reads a signal, and the signal.
fn mount_with<T: FlatStateOwned, V: View + 'static>(
    value: T,
    root: impl FnOnce(Signal<T>) -> V + 'static,
) -> (ReactiveSurface, Signal<T>) {
    let slot = Rc::new(Cell::new(None));
    let out = Rc::clone(&slot);
    let surface = mount(move || {
        let signal = Signal::new(value);
        out.set(Some(signal));
        root(signal)
    });
    (surface, slot.take().unwrap())
}

fn set<T: FlatStateOwned>(surface: &mut ReactiveSurface, signal: Signal<T>, value: T, frame: u64) {
    surface.run_in_runtime(|| signal.set(value));
    surface.reconcile(FrameId(frame));
}

#[component]
fn Panel(render: ChildrenFn) -> impl View {
    render.call()
}

#[component]
fn Word() -> impl View { // @word
    "a word"
}

#[component]
fn Later(on: Signal<bool>) -> impl View { // @later
    Show::new(move || on.get(), || "later")
}

#[test]
fn strings_lead_to_whoever_gave_them() {
    let (mut surface, on) = mount_with(false, |on| {
        Node::new()
            .child(ScopedTheme::new(ThemeValues::light()).child("themed")) // @themed
            .child(SafeArea::new().child("safe")) // @safe
            .child(Panel::new(ChildrenFn::new(|| "made"))) // @made
            .child(Panel::new(|| "closure")) // @closure
            .child(Panel::builder().render(|| "built")) // @built
            .child(Word::new())
            .child(Later::new(on))
            .child(Show::new(move || on.get(), || "shown")) // @shown
    });
    set(&mut surface, on, true, 2);
    for (content, marker) in [
        ("themed", "themed"),
        ("safe", "safe"),
        ("made", "made"),
        ("closure", "closure"),
        ("built", "built"),
        // A component that returns a string is all there is to see of it.
        ("a word", "word"),
        ("later", "later"),
        ("shown", "shown"),
    ] {
        let origin = surface.origin_of(text(&surface, content), true);
        let place = origin.place.unwrap();
        assert_eq!((place.file.as_str(), place.line), (file!(), HERE.line_of(marker)), "{content}");
        HERE.assert_all_fields(&surface, text(&surface, content), marker);
    }
}

#[test]
fn boxes_that_a_control_adds_lead_to_the_control() {
    let (mut surface, key) = mount_with(0u8, |key| {
        Node::new()
            .child(
                SafeArea::new() // @area
                    .test_id("area")
                    .base_padding(EdgeInsets::all(3.0))
                    .nv_style(TypedStyle::new().gap(5.0)) // @area-style
                    .child(LeafNode::new()),
            )
            .child(view! {
                Node(test_id: "switch") {
                    {KeepAliveSwitch::new(move || key.get(), |key: &u8| format!("tab {key}"))} // @switch
                }
            })
            .child(view! {
                Node(test_id: "list") {
                    {rows()} // @rows
                }
            })
    });
    let area = node(&surface, "area");
    HERE.assert_node(&surface, area, "area", "SafeArea::new()");
    HERE.assert_field::<Layout>(&surface, area, "padding_top", "area", "SafeArea::new()");
    HERE.assert_field::<DebugId>(&surface, area, "test_id", "area", "SafeArea::new()");
    HERE.assert_field::<Layout>(&surface, area, "row_gap", "area-style", "gap(");

    set(&mut surface, key, 1, 2);
    let tabs = surface.store().children(node(&surface, "switch")).to_vec();
    assert_eq!(tabs.len(), 2, "the hidden tab stays");
    for tab in tabs {
        HERE.assert_node(&surface, tab, "switch", "KeepAliveSwitch::new(");
        HERE.assert_all_fields(&surface, tab, "switch");
        let label = surface.store().children(tab)[0];
        HERE.assert_field::<TextContent>(&surface, label, "text", "switch", "KeepAliveSwitch::new(");
    }

    let spacer = *surface.store().children(node(&surface, "list")).last().unwrap();
    HERE.assert_node(&surface, spacer, "rows", "rows()");
    HERE.assert_all_fields(&surface, spacer, "rows");
}

fn rows() -> impl View {
    ProgressiveMount::new(0..200u32, |i, _| if i % 2 == 0 { AnyView::new(LeafNode::new()) } else { AnyView::empty() })
        .budget(MountBudget { initial_count: 1, ..MountBudget::DEFAULT })
        .estimated_item_height(10.0)
}

#[test]
fn rows_that_mount_in_later_frames_lead_to_the_list() {
    let mut surface = mount(|| {
        view! {
            Node(test_id: "list") {
                {ProgressiveMount::new(0..40u32, |i, _| format!("row {i}")) // @progressive
                    .budget(MountBudget { initial_count: 1, ..MountBudget::DEFAULT })}
            }
        }
    });
    for frame in 2..60 {
        surface.tick(frame * 16);
        surface.reconcile(FrameId(frame));
    }
    for i in [0, 1, 39] {
        HERE.assert_node(&surface, text(&surface, &format!("row {i}")), "progressive", "ProgressiveMount::new(");
    }
}

/// Writes when the node is on the surface, and again when the modifier goes away.
struct WhileMounted;

impl Modifier for WhileMounted {
    fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
        cx.on_node_post_mount(node, move |tx| {
            tx.edit::<Interaction>(node).focusable(true);
        });
        cx.on_node_cleanup(node, |tx, node| {
            tx.edit::<Interaction>(node).focusable(true).tab_index(Some(4));
        });
    }
}

#[test]
fn hooks_lead_to_the_modifier_that_asked_for_them() {
    let (mut surface, on) = mount_with(true, |on| {
        Node::new()
            .child(LeafNode::new().test_id("always").with(WhileMounted)) // @hook
            .child(LeafNode::new().test_id("when").when(move || on.get(), || WhileMounted)) // @when
    });
    HERE.assert_field::<Interaction>(&surface, node(&surface, "always"), "focusable", "hook", "with(");
    HERE.assert_field::<Interaction>(&surface, node(&surface, "when"), "focusable", "when", "when(");
    set(&mut surface, on, false, 2);
    HERE.assert_field::<Interaction>(&surface, node(&surface, "when"), "tab_index", "when", "when(");
}

#[test]
fn a_surface_inside_another_one_writes_for_itself() {
    let outer = core::panic::Location::caller();
    for around in [Writer::At(outer), Writer::Style, Writer::Tool] {
        let _outer = enter(around);
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
            Node::new().test_id("inner").children(For::new(|| vec![1], |i: &i32| *i, |_| Text("row"))) // @inner
        });
        surface.reconcile(FrameId(1));
        HERE.assert_node(&surface, node(&surface, "inner"), "inner", "Node::new()");
        HERE.assert_field::<DebugId>(&surface, node(&surface, "inner"), "test_id", "inner", "test_id(");
        HERE.assert_node(&surface, text(&surface, "row"), "inner", "Text(");
        drop(surface);
        assert_eq!(writer(), around, "the outer surface goes on");
    }
}

#[test]
fn an_unmounted_component_leaves_nothing_behind() {
    let (mut surface, on) = mount_with(true, |on| Show::new(move || on.get(), || Word::new()));
    for frame in 2..12 {
        let words = surface.component_trace().unwrap().live_frames();
        assert_eq!(words.len(), usize::from(frame % 2 == 0), "frame {frame}");
        assert!(words.iter().all(|word| word.places.is_some()));
        set(&mut surface, on, frame % 2 == 1, frame);
    }
}

#[cfg(feature = "hot-reload")]
#[test]
fn a_hot_patch_keeps_the_places() {
    use nativeview_engine::HotPatchMsg;
    use nativeview_view::AnchoredView;

    let mut surface = mount(|| AnchoredView::new(7, Node::new().class(tw!("p-4")).child(Text("before")))); // @patched
    let patch = |generation, content: &str| HotPatchMsg::TemplatePatch {
        generation,
        template_key: 7,
        node_path: Vec::new(),
        target_test_id: None,
        row_patch_words: Vec::new(),
        text_updates: vec![(0, content.into())],
        text_replacements: Vec::new(),
    };
    assert!(surface.enqueue_hot_patch(&patch(1, "queued")));
    surface.reconcile(FrameId(2));
    HERE.assert_field::<TextContent>(&surface, text(&surface, "queued"), "text", "patched", "Text(");
    assert!(surface.apply_hot_patch_now(&patch(2, "now")));
    HERE.assert_field::<TextContent>(&surface, text(&surface, "now"), "text", "patched", "Text(");
}
