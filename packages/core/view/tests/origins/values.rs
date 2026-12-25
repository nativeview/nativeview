//! Texts, and values of elements, that somebody edits in the source change on screen without a build.

use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::{ColorRgba, NodeId};
use nativeview_reactive::Signal;
use nativeview_store::Length;
use nativeview_style_live::{Code, Edit, Expr, Part};
use nativeview_tables::media::MediaQuery;
use nativeview_tables::tables::{DebugId, Display, Layout, Responsive, TextContent, Visual};
use nativeview_view::{
    component, view, ErrorBoundary, For, KeepAliveSwitch, LeafNode, Modifier, MountCx, Node, Show, View,
};

use crate::session::{px, Session};
use crate::support::{node, places, text, Source};

const HERE: Source = this_file!("values.rs");

/// The texts on screen, in the order of the tree.
fn texts(s: &Session) -> Vec<String> {
    let store = s.surface.store();
    let (mut open, mut found) = (vec![NodeId::ROOT], Vec::new());
    while let Some(id) = open.pop() {
        let text = store.try_row::<TextContent>(id).map(|row| row.text().to_owned());
        found.extend(text.filter(|text| !text.is_empty()));
        open.extend(store.children(id).iter().rev());
    }
    found
}

fn part(text: &str) -> Part {
    Part::Str(text.into())
}

#[component]
fn Plan(id: &'static str) -> impl View {
    view! {
        Node(test_id: id, opacity: 0.5) { // @plan
            Text("Free") // @plan-title
            Text("0 €", class: "font-bold") // @plan-price
            "forever" // @plan-note
        }
    }
}

#[test]
fn texts_and_values_change_in_every_use_of_the_component() {
    let (mut s, more) = Session::with(HERE, false, |more| {
        view! {
            Node {
                Plan("a")
                Plan("b")
                Show(move || more.get(), || Plan::new("later"))
            }
        }
    });
    let ids = ["a", "b"].map(|id| node(&s.surface, id));
    s.value("plan-title", "Text(", "\"Pro\"");
    s.value("plan-price", "Text(", "\"9 €\"");
    s.value("plan-note", "\"forever\"", "\"a month\"");
    s.value("plan", "opacity:", "1.0");
    assert_eq!(texts(&s), ["Pro", "9 €", "a month"].repeat(2));
    assert_eq!(["a", "b"].map(|id| s.opacity(id)), [1.0; 2]);
    assert_eq!(["a", "b"].map(|id| node(&s.surface, id)), ids, "nothing is mounted again");

    // What comes later has it too, and follows the next edit.
    s.set(more, true);
    assert_eq!(texts(&s), ["Pro", "9 €", "a month"].repeat(3));
    s.value("plan-title", "Text(", "\"Team\"");
    s.value("plan", "opacity:", "0.25");
    assert_eq!(texts(&s), ["Team", "9 €", "a month"].repeat(3));
    assert_eq!(["a", "b", "later"].map(|id| s.opacity(id)), [0.25; 3]);

    s.undo_all();
    assert_eq!(texts(&s), ["Free", "0 €", "forever"].repeat(3));
    assert_eq!(["a", "b", "later"].map(|id| s.opacity(id)), [0.5; 3]);
}

/// The words around an expression change, it can move, and it can be left out. What it shows stays
/// alive.
#[test]
fn a_text_keeps_its_expressions() {
    let (mut s, count) = Session::with(HERE, 3u32, |count| {
        let name = String::from("Ada");
        view! {
            Node {
                Text("{name}: {count} of {count.get() + 7} {{open}}") // @count
                "{name:>5}|" // @padded
            }
        }
    });
    assert_eq!(texts(&s), ["Ada: 3 of 10 {open}", "  Ada|"]);
    s.text("count", "Text(", &[Part::Hole(1), part(" {left} for "), Part::Hole(0)]);
    s.text("padded", "\"{name", &[part("["), Part::Hole(0), part("]")]);
    assert_eq!(texts(&s), ["3 {left} for Ada", "[  Ada]"], "the format of an expression belongs to it");
    s.set(count, 4);
    assert_eq!(texts(&s), ["4 {left} for Ada", "[  Ada]"]);
    s.text("count", "Text(", &[Part::Hole(2), part("/"), Part::Hole(2)]);
    assert_eq!(texts(&s)[0], "11/11");
    s.set(count, 5);
    assert_eq!(texts(&s)[0], "12/12", "a text follows what its new parts read");
    s.text("count", "Text(", &[part("nothing")]);
    s.set(count, 6);
    assert_eq!(texts(&s)[0], "nothing");
    s.undo_all();
    assert_eq!(texts(&s), ["Ada: 6 of 13 {open}", "  Ada|"]);
    s.set(count, 7);
    assert_eq!(texts(&s)[0], "Ada: 7 of 14 {open}");
}

/// One value of each kind: numbers, lengths, colors, switches, texts, and some that can be left out.
#[test]
fn every_kind_of_value_changes() {
    let mut s = Session::new(HERE, || {
        view! {
            Node {
                Node(
                    test_id: "box",
                    width: Length::percent(50.0), // @width
                    bg: ColorRgba::BLACK, // @bg
                    z_index: 1, // @z
                    is_group: false, // @group
                    debug_id: "before", // @debug
                    display: Display::Flex, // @display
                    show_on: MediaQuery::compact(), // @show
                )
            }
        }
    });
    let debug_id = |s: &Session| {
        s.surface.store().row::<DebugId>(node(&s.surface, "box")).id().to_owned()
    };
    let z = |s: &Session| s.surface.store().row::<Visual>(node(&s.surface, "box")).z_index();
    let display = |s: &Session| s.surface.store().row::<Layout>(node(&s.surface, "box")).display();
    let widths = |s: &Session| s.surface.store().row::<Responsive>(node(&s.surface, "box")).show_on_widths();
    s.value("width", "width:", "Length::points(12.0)");
    s.value("bg", "bg:", "ColorRgba::WHITE");
    s.value("z", "z_index:", "-3");
    s.value("group", "is_group:", "true");
    s.value("debug", "debug_id:", "\"after\"");
    s.value("display", "display:", "Display::Grid");
    s.value("show", "show_on:", "MediaQuery::min_width(700)");
    assert_eq!((s.width("box"), s.background("box")), (px(12.0), ColorRgba::WHITE.into()));
    assert_eq!((z(&s), debug_id(&s).as_str()), (Some(-3), "after"));
    assert_eq!((display(&s), widths(&s)), (Display::Grid, Responsive::pack_media_query(MediaQuery::min_width(700)).0));
    s.value("z", "z_index:", "None");
    assert_eq!(z(&s), None);
    s.undo_all();
    assert_eq!((s.width("box"), s.background("box")), (Length::percent(50.0), ColorRgba::BLACK.into()));
    assert_eq!((z(&s), debug_id(&s).as_str()), (Some(1), "before"));
    assert_eq!((display(&s), widths(&s)), (Display::Flex, Responsive::pack_media_query(MediaQuery::compact()).0));
}

/// The last one wins, also when it is not the one that was edited.
#[test]
fn values_are_written_again_in_their_order() {
    let (mut s, on) = Session::with(HERE, true, |on| {
        LeafNode::new()
            .test_id("leaf")
            .opacity(0.1) // @first
            .opacity(0.2) // @second
            .width(px(1.0)) // @static-width
            .width(move || px(if on.get() { 10.0 } else { 20.0 }))
    });
    s.value("first", "opacity(", "0.9");
    assert_eq!(s.opacity("leaf"), 0.2);
    s.value("second", "opacity(", "0.8");
    assert_eq!(s.opacity("leaf"), 0.8);
    s.value("static-width", "width(", "Length::points(5.0)");
    assert_eq!(s.width("leaf"), px(10.0), "the value of the signal is still on top");
    s.set(on, false);
    assert_eq!((s.width("leaf"), s.opacity("leaf")), (px(20.0), 0.8));
    s.undo_all();
    assert_eq!((s.width("leaf"), s.opacity("leaf")), (px(20.0), 0.2));
}

/// Code that sets a value of its own on the node stays on top.
#[test]
fn a_modifier_behind_the_values_stays() {
    struct Dimmed;
    impl Modifier for Dimmed {
        fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
            cx.tx.edit::<Visual>(node).opacity(0.9);
        }
    }
    let mut s = Session::new(HERE, || LeafNode::new().test_id("leaf").opacity(0.5).z_index(1).with(Dimmed)); // @dimmed
    s.value("dimmed", "z_index(", "2");
    let z = |s: &Session| s.surface.store().row::<Visual>(node(&s.surface, "leaf")).z_index();
    assert_eq!((s.opacity("leaf"), z(&s)), (0.9, Some(2)));
    s.value("dimmed", "opacity(", "0.1");
    assert_eq!((s.opacity("leaf"), z(&s)), (0.9, Some(2)), "it is not on screen");
    s.undo_all();
    assert_eq!((s.opacity("leaf"), z(&s)), (0.9, Some(1)));
}

/// An expression that panics while an edit is shown fails like at any other time: in its boundary.
#[test]
fn a_fault_during_an_edit_stays_in_its_boundary() {
    let broken = Rc::new(Cell::new(false));
    let is_broken = Rc::clone(&broken);
    let mut s = Session::new(HERE, move || {
        let inside = move || {
            let is_broken = Rc::clone(&is_broken);
            view! { Text("{number(is_broken.get())} items") } // @breaks
        };
        Node::new()
            .child(ErrorBoundary::new(inside, |_, _| "caught"))
            .child(view! { Text("outside", opacity: 0.5) }) // @outside
    });
    assert_eq!(texts(&s), ["1 items", "outside"]);
    broken.set(true);
    s.text("breaks", "Text(", &[Part::Hole(0), part(" things")]);
    s.value("outside", "opacity:", "0.75");
    assert_eq!(texts(&s), ["caught", "outside"]);
}

fn number(is_broken: bool) -> u32 {
    assert!(!is_broken, "broken on purpose");
    1
}

/// A value of an element wins over its class, whichever of them was edited last.
#[test]
fn a_value_stays_above_the_class() {
    let mut s = Session::new(HERE, || {
        view! {
            LeafNode(
                test_id: "leaf",
                opacity: 0.5, // @above
                class: "opacity-10 p-[1px]", // @below
            )
        }
    });
    s.class("below", "opacity-10 p-[1px]", "opacity-20 p-[2px]");
    assert_eq!((s.opacity("leaf"), s.padding("leaf")), (0.5, px(2.0)));
    s.value("above", "opacity:", "0.75");
    assert_eq!((s.opacity("leaf"), s.padding("leaf")), (0.75, px(2.0)));
    s.class("below", "opacity-10 p-[1px]", "opacity-30 p-[3px]");
    assert_eq!((s.opacity("leaf"), s.padding("leaf")), (0.75, px(3.0)));
    s.undo_all();
    assert_eq!((s.opacity("leaf"), s.padding("leaf")), (0.5, px(1.0)));
}

#[test]
fn rows_and_hidden_views_follow() {
    let (mut s, shown) = Session::with(HERE, 2u32, |shown| {
        view! {
            Node {
                For(
                    move || (0..shown.get()).collect::<Vec<_>>(),
                    |i| *i,
                    |i| view! { Text("row", test_id: format!("row-{i}"), opacity: 0.5) }, // @row
                )
                KeepAliveSwitch(shown, |&k: &u32| view! { Text("tab", test_id: format!("tab-{k}")) }) // @tab
            }
        }
    });
    s.set(shown, 1);
    s.value("row", "Text(", "\"line\"");
    s.value("tab", "Text(", "\"page\"");
    assert_eq!(texts(&s), ["line", "tab", "page"], "nothing runs in a hidden view");
    s.set(shown, 2);
    assert_eq!(texts(&s), ["line", "line", "page", "page"], "it has the edit when it comes back");
    s.set(shown, 0);
    s.undo_all();
    s.set(shown, 1);
    assert_eq!(texts(&s), ["row", "page", "tab", "tab"], "the last one is still hidden");
    s.set(shown, 2);
    assert_eq!(texts(&s), ["row", "row", "tab", "tab", "tab"]);
}

/// The compiler accepts only what has the type of the input. `nv` checks it. An app that gets
/// something else all the same shows what it was built with.
#[test]
fn a_value_of_another_type_changes_nothing() {
    let mut s = Session::new(HERE, || {
        view! {
            Node {
                LeafNode(test_id: "leaf", opacity: 0.5) // @typed
                Text("text") // @typed-text
            }
        }
    });
    s.value("typed", "opacity:", "\"dark\"");
    s.value("typed-text", "Text(", "4.0");
    assert_eq!((s.opacity("leaf"), texts(&s)), (0.5, vec!["text".to_owned()]));
    s.text("typed", "opacity:", &[part("a")]);
    s.edit("typed-text", "Text(", Code::Style(Expr::Block(Vec::new())));
    assert_eq!((s.opacity("leaf"), texts(&s)), (0.5, vec!["text".to_owned()]));

    // What nobody knows is refused, and all stays as it is.
    s.value("typed", "opacity:", "0.75");
    let (line, column) = (HERE.line_of("typed-text"), 17);
    let code = Code::Value(Expr::Const("theme::GAP".into()));
    s.edits.push(Edit { file: file!().into(), line, column, code });
    assert!(s.send().is_err());
    s.reconcile();
    assert_eq!(s.opacity("leaf"), 0.75);
}

#[test]
fn an_edited_value_still_leads_to_its_place() {
    let mut s = Session::new(HERE, || view! { Node { Text("Plans", opacity: 0.5) } }); // @origin
    let id = text(&s.surface, "Plans");
    s.value("origin", "Text(", "\"Prices\"");
    s.value("origin", "opacity:", "0.75");
    assert_eq!(text(&s.surface, "Prices"), id);
    HERE.assert_field::<TextContent>(&s.surface, id, "text", "origin", "Text(");
    HERE.assert_field::<Visual>(&s.surface, id, "opacity", "origin", "opacity:");
    let written = places::<TextContent>(&s.surface.origin_of(id, true), "text");
    assert_eq!(written.len(), 1, "it was written twice, in one place");
}

#[test]
fn a_node_that_is_gone_is_left_alone() {
    let (mut s, open) = Session::with(HERE, true, |open: Signal<bool>| {
        Show::new(move || open.get(), || view! { Text("inside", test_id: "inside", opacity: 0.5) }) // @gone
    });
    s.value("gone", "Text(", "\"changed\"");
    s.set(open, false);
    s.value("gone", "Text(", "\"again\"");
    s.undo_all();
    s.set(open, true);
    assert_eq!((texts(&s), s.opacity("inside")), (vec!["inside".to_owned()], 0.5));
}
