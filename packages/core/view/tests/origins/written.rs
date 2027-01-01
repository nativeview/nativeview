//! Elements, builders, classes, recipes, and components lead to the line they are written in.

use nativeview_abi::{ColorRgba, FrameId, NodeId};
use nativeview_engine::devtools::{NodeOrigin, SourcePlace};
use nativeview_reactive::Signal;
use nativeview_store::NvTable;
use nativeview_style::{recipe, tw, SlotRecipe, StyleSpec, TypedStyle};
use nativeview_tables::tables::{Accessibility, DebugId, Interaction, Layout, TextContent, Typography, Visual};
use nativeview_view::{
    component, view, AnyView, AriaProps, For, LeafNode, ListItem, Node, ReactiveSurface, Show, TextProp,
    View,
};

use crate::support::{mount, node, places, text, Source};

const HERE: Source = this_file!("written.rs");

#[track_caller]
fn assert_at(place: &SourcePlace, marker: &str, starts_with: &str) {
    HERE.assert_at(place, marker, starts_with);
}

#[track_caller]
fn assert_field<T: NvTable>(surface: &ReactiveSurface, id: NodeId, field: &str, marker: &str, text: &str) {
    HERE.assert_field::<T>(surface, id, field, marker, text);
}

#[test]
fn elements_lead_to_their_line_in_a_template() {
    let surface = mount(|| {
        view! {
            Node(class: "p-4") { // @tpl-node
                Text("in a template") // @tpl-text
                "a literal" // @tpl-literal
                LeafNode(class: "w-4") // @tpl-leaf
                Node(test_id: "configured") { // @tpl-configured
                    Text("inside", class: "text-lg") // @tpl-inside
                }
            }
        }
    });
    let place = |id| surface.origin_of(id, false).place.unwrap();
    let outer = surface.store().children(NodeId::ROOT)[0];
    let children = surface.store().children(outer).to_vec();
    assert_at(&place(outer), "tpl-node", "Node(");
    assert_at(&place(children[0]), "tpl-text", "Text(");
    assert_at(&place(children[1]), "tpl-literal", "\"a literal\"");
    assert_at(&place(children[2]), "tpl-leaf", "LeafNode(");
    assert_at(&place(children[3]), "tpl-configured", "Node(");
    assert_at(&place(text(&surface, "inside")), "tpl-inside", "Text(");

    assert_field::<Layout>(&surface, outer, "padding_top", "tpl-node", "\"p-4\"");
    assert_field::<TextContent>(&surface, children[0], "text", "tpl-text", "Text(");
    assert_field::<TextContent>(&surface, children[1], "text", "tpl-literal", "\"a literal\"");
    assert_field::<Layout>(&surface, children[2], "width", "tpl-leaf", "\"w-4\"");
    assert_field::<DebugId>(&surface, children[3], "test_id", "tpl-configured", "test_id:");
    assert_field::<Typography>(&surface, text(&surface, "inside"), "font_size", "tpl-inside", "\"text-lg\"");
}

#[test]
fn builders_lead_to_each_call() {
    let surface = mount(|| {
        Node::new() // @b-node
            .test_id("card") // @b-id
            .style(TypedStyle::new().padding(4.0)) // @b-padding
            .opacity(0.5) // @b-opacity
            .aria(AriaProps::new().label("Card")) // @b-aria
            .child(LeafNode::new().test_id("leaf").width(nativeview_store::Length::points(3.0))) // @b-leaf
            .child(ListItem().test_id("item")) // @b-item
    });
    let card = node(&surface, "card");
    assert_at(&surface.origin_of(card, false).place.unwrap(), "b-node", "Node::new()");
    assert_field::<DebugId>(&surface, card, "test_id", "b-id", "test_id(");
    assert_field::<Layout>(&surface, card, "padding_top", "b-padding", "padding(");
    assert_field::<Visual>(&surface, card, "opacity", "b-opacity", "opacity(");
    assert_field::<Accessibility>(&surface, card, "label", "b-aria", "aria(");
    let leaf = node(&surface, "leaf");
    assert_at(&surface.origin_of(leaf, false).place.unwrap(), "b-leaf", "LeafNode::new()");
    assert_field::<Layout>(&surface, leaf, "width", "b-leaf", "width(");
    let item = node(&surface, "item");
    assert_at(&surface.origin_of(item, false).place.unwrap(), "b-item", "ListItem()");
}

#[component]
fn Frame(children: AnyView) -> impl View {
    let empty = children.is_empty();
    view! {
        Node(test_id: if empty { "frame-empty" } else { "frame" }) {
            {children}
        }
    }
}

#[test]
fn a_string_leads_to_where_it_was_given() {
    let surface = mount(|| {
        let owned = String::from("owned");
        Node::new()
            .child("literal") // @s-child
            .children(("first", "second")) // @s-children
            .child(view! {
                Node {
                    {owned} // @s-expr
                    Frame {
                        {"nested"} // @s-nested
                    }
                }
            })
            .child(Frame::new().children("input")) // @s-input
            .child(Frame::new())
    });
    let place = |s: &str| surface.origin_of(text(&surface, s), false).place.unwrap();
    assert_at(&place("literal"), "s-child", "child(");
    assert_at(&place("first"), "s-children", "children(");
    assert_at(&place("second"), "s-children", "children(");
    assert_at(&place("owned"), "s-expr", "owned");
    assert_at(&place("nested"), "s-nested", "\"nested\"");
    assert_at(&place("input"), "s-input", "children(");
    assert_field::<TextContent>(&surface, text(&surface, "owned"), "text", "s-expr", "owned");
    // Recording does not hide that a component got no children.
    node(&surface, "frame-empty");
}

#[test]
fn every_kind_of_style_builder_records() {
    let surface = mount(|| {
        Node::new().test_id("n").style(
            TypedStyle::new()
                .blur(2.0) // @k-filter
                .backdrop_blur(3.0) // @k-backdrop
                .tabular_nums(), // @k-font
        )
    });
    let id = node(&surface, "n");
    assert_field::<Visual>(&surface, id, "filter", "k-filter", "blur(");
    assert_field::<Visual>(&surface, id, "backdrop_filter", "k-backdrop", "backdrop_blur(");
    assert_field::<Typography>(&surface, id, "font_features", "k-font", "tabular_nums(");
}

#[test]
fn a_covered_value_names_both_places() {
    let surface = mount(|| {
        Node::new()
            .test_id("n")
            .class(tw!("p-4 opacity-50")) // @c-class
            .style(TypedStyle::new().padding(9.0)) // @c-style
            .opacity(0.25) // @c-opacity
    });
    let origin = surface.origin_of(node(&surface, "n"), true);
    let padding = places::<Layout>(&origin, "padding_top");
    assert_eq!(padding.len(), 2);
    assert_at(&padding[0], "c-style", "padding(");
    assert_at(&padding[1], "c-class", "\"p-4 opacity-50\"");
    let opacity = places::<Visual>(&origin, "opacity");
    assert_at(&opacity[0], "c-opacity", "opacity(");
    assert_at(&opacity[1], "c-class", "\"p-4 opacity-50\"");
}

#[test]
fn equal_class_text_in_two_places_stays_apart() {
    let surface = mount(|| {
        view! {
            Node {
                Node(test_id: "a", class: "bg-primary p-2 hover:opacity-50") // @same-a
                Node(test_id: "b", class: "bg-primary p-2 hover:opacity-50") // @same-b
            }
        }
    });
    for (id, marker) in [("a", "same-a"), ("b", "same-b")] {
        let id = node(&surface, id);
        assert_field::<Layout>(&surface, id, "padding_top", marker, "\"bg-primary");
        assert_field::<Visual>(&surface, id, "background", marker, "\"bg-primary");
    }
}

const SHARED: StyleSpec = tw!("p-3"); // @const

#[test]
fn a_constant_leads_to_its_definition() {
    let surface = mount(|| Node::new().test_id("n").class(SHARED));
    assert_field::<Layout>(&surface, node(&surface, "n"), "padding_top", "const", "\"p-3\"");
}

recipe! {
    struct ChipRecipe {
        slots: { root },
        base: {
            root: "px-2 opacity-90", // @recipe-base
        },
        variants: {
            loud: bool {
                true => {
                    root: "bg-white px-6", // @recipe-loud
                },
                false => {
                    root: "bg-black", // @recipe-quiet
                },
            },
        },
        default_variants: { loud: false },
    }
}

fn chip(loud: bool) -> StyleSpec {
    ChipRecipe.resolve_slots(&ChipRecipeProps { loud }).root
}

#[test]
fn a_recipe_leads_to_the_layer_that_set_the_value() {
    let surface = mount(|| {
        Node::new()
            .child(Node::new().test_id("quiet").class(chip(false)))
            .child(Node::new().test_id("loud").class(chip(true)))
    });
    let quiet = node(&surface, "quiet");
    assert_field::<Layout>(&surface, quiet, "padding_left", "recipe-base", "\"px-2");
    assert_field::<Visual>(&surface, quiet, "background", "recipe-quiet", "\"bg-black\"");
    let loud = node(&surface, "loud");
    assert_field::<Layout>(&surface, loud, "padding_left", "recipe-loud", "\"bg-white");
    assert_field::<Visual>(&surface, loud, "opacity", "recipe-base", "\"px-2");
}

recipe! {
    struct NoteRecipe {
        slots: { root },
        base: {
            root: "bg-card p-[1px]", // @note-base
        },
        variants: {
            wide: bool {
                true => {
                    root: "p-[7px]", // @note-wide
                },
                false => {
                    root: "p-[2px] dark:opacity-50", // @note-dark
                },
            },
        },
        default_variants: { wide: false },
    }
}

/// Recording must not change how a style reaches the screen, or a development build has other bugs
/// than a release build.
#[test]
fn recipes_with_theme_colors_stay_what_they_are() {
    let note = |wide| NoteRecipe.resolve_slots(&NoteRecipeProps { wide }).root;
    assert!(matches!(note(true), StyleSpec::ConstPacked(_)), "{:?}", note(true));
    assert!(matches!(note(false), StyleSpec::Themed { .. }), "{:?}", note(false));
    assert!(matches!(tw!("bg-card p-[1px]"), StyleSpec::ConstPacked(_)));

    let surface = mount(move || {
        Node::new()
            .child(Node::new().test_id("wide").class(note(true)))
            .child(Node::new().test_id("dark").class(note(false)))
    });
    for (id, padding) in [("wide", "note-wide"), ("dark", "note-dark")] {
        let id = node(&surface, id);
        assert_field::<Visual>(&surface, id, "background", "note-base", "\"bg-card p-[1px]\"");
        assert_field::<Layout>(&surface, id, "padding_top", padding, "\"p-");
        let padding = places::<Layout>(&surface.origin_of(id, true), "padding_top");
        assert_eq!(padding.len(), 2, "the covered layer is named too");
    }
}

#[test]
fn a_branch_that_runs_later_leads_to_its_own_place() {
    let slot = std::rc::Rc::new(std::cell::Cell::new(None));
    let out = std::rc::Rc::clone(&slot);
    let mut surface = mount(move || {
        let on = Signal::new(false);
        out.set(Some(on));
        Node::new()
            .child(Node::new().test_id("style").style(move || {
                if on.get() {
                    TypedStyle::new().padding(8.0) // @on-style
                } else {
                    TypedStyle::new().padding(2.0) // @off-style
                }
            }))
            .child(Node::new().test_id("class").class(move || {
                if on.get() {
                    tw!("p-8 opacity-50") // @on-class
                } else {
                    tw!("p-2") // @off-class
                }
            }))
            // Both branches give the same value: the place still changes.
            .child(Node::new().test_id("equal").style(move || {
                if on.get() {
                    TypedStyle::new().padding(5.0) // @on-equal
                } else {
                    TypedStyle::new().padding_xy(5.0, 5.0) // @off-equal
                }
            }))
            .child(Node::new().test_id("prop").opacity(move || if on.get() { 0.5 } else { 0.25 })) // @prop
    });
    let on = slot.get().unwrap();
    let check = |surface: &ReactiveSurface, prefix: &str| {
        for kind in ["style", "class", "equal"] {
            let places = places::<Layout>(&surface.origin_of(node(surface, kind), true), "padding_top");
            assert_eq!(places.len(), 1, "{prefix}-{kind}: the other branch is gone");
            assert_eq!(places[0].line, HERE.line_of(&format!("{prefix}-{kind}")), "{prefix}-{kind}");
        }
        assert_field::<Visual>(surface, node(surface, "prop"), "opacity", "prop", "opacity(");
    };
    check(&surface, "off");
    for (frame, value) in [(2, true), (3, false), (4, true)] {
        surface.run_in_runtime(|| on.set(value));
        surface.reconcile(FrameId(frame));
        check(&surface, if value { "on" } else { "off" });
    }
    surface.run_in_runtime(|| on.set(false));
    surface.reconcile(FrameId(5));
    let class = surface.origin_of(node(&surface, "class"), true);
    let opacity = class.fields.iter().find(|f| f.table == Visual::DESC.key.0 && f.field == "opacity");
    assert!(opacity.is_none(), "a cleared value has no place: {opacity:?}");
}

#[component]
fn Badge(title: TextProp, #[prop(default)] wide: bool) -> impl View { // @badge
    view! {
        Node(class: if wide { tw!("p-6") } else { tw!("p-1") }) {
            Text(title) // @badge-title
        }
    }
}

#[component]
fn Plain() -> impl View { // @plain
    Node::new().test_id("plain")
}

#[component]
fn Page() -> impl View { // @page
    view! {
        Node {
            {Badge::new("Second")} // @use-new
            {Badge::builder().wide(false).title("Third")} // @use-builder
            Badge( // @use-badge
                title: "First", // @use-title
                wide: true, // @use-wide
            )
            Plain() // @use-plain
        }
    }
}

#[test]
fn components_lead_to_definition_use_and_inputs() {
    let surface = mount(Page::new);
    let components = |id| surface.origin_of(id, false).components;

    let first = components(text(&surface, "First"));
    assert_eq!(first.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["Page", "Badge"]);
    assert_at(first[0].defined.as_ref().unwrap(), "page", "Page()");
    let badge = &first[1];
    assert_at(badge.defined.as_ref().unwrap(), "badge", "Badge(title");
    assert_at(badge.used.as_ref().unwrap(), "use-badge", "Badge(");
    assert_eq!(badge.inputs.len(), 2);
    assert_eq!(badge.inputs[0].0, "title");
    assert_at(&badge.inputs[0].1, "use-title", "title:");
    assert_eq!(badge.inputs[1].0, "wide");
    assert_at(&badge.inputs[1].1, "use-wide", "wide:");

    let plain = components(node(&surface, "plain"));
    assert_at(plain[1].defined.as_ref().unwrap(), "plain", "Plain()");
    assert_at(plain[1].used.as_ref().unwrap(), "use-plain", "Plain");
    assert!(plain[1].inputs.is_empty());

    let second = &components(text(&surface, "Second"))[1];
    assert_at(second.used.as_ref().unwrap(), "use-new", "Badge::new(");
    assert_eq!(second.inputs.len(), 1, "a default is not an input");
    assert_eq!(second.inputs[0].1.line, HERE.line_of("use-new"));

    let third = &components(text(&surface, "Third"))[1];
    assert_at(third.used.as_ref().unwrap(), "use-builder", "Badge::builder(");
    assert_eq!(third.inputs.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(), ["title", "wide"]);
    assert_at(&third.inputs[0].1, "use-builder", "title(");

    // The element is in the body of the component, whoever uses it.
    for title in ["First", "Second", "Third"] {
        let origin = surface.origin_of(text(&surface, title), false);
        assert_at(&origin.place.unwrap(), "badge-title", "Text(title)");
    }
}

#[test]
fn rows_and_branches_that_mount_later_have_places() {
    let slot = std::rc::Rc::new(std::cell::Cell::new(None));
    let out = std::rc::Rc::clone(&slot);
    let mut surface = mount(move || {
        let rows = Signal::new(1u32);
        out.set(Some(rows));
        Node::new()
            .child(For::new(
                move || (0..rows.get()).collect::<Vec<_>>(),
                |i: &u32| *i,
                |i| view! { Text({format!("row {}", i.get())}, class: "p-1") }, // @row
            ))
            .child(Show::new(
                move || rows.get() > 1,
                || Badge::new("Late"), // @late
            ))
    });
    surface.run_in_runtime(|| slot.get().unwrap().set(3));
    surface.reconcile(FrameId(2));
    for i in 0..3 {
        let row = text(&surface, &format!("row {i}"));
        assert_eq!(surface.origin_of(row, false).place.unwrap().line, HERE.line_of("row"));
        assert_field::<Layout>(&surface, row, "padding_top", "row", "\"p-1\"");
    }
    let late = surface.origin_of(text(&surface, "Late"), false);
    assert_at(late.components[0].used.as_ref().unwrap(), "late", "Badge::new(");
}

#[test]
fn events_and_writes_after_mount_keep_the_element_apart() {
    let surface = mount(|| {
        Node::new()
            .test_id("n")
            .bg(ColorRgba::rgb(1, 2, 3)) // @bg
            .tab_stop() // @press
    });
    let id = node(&surface, "n");
    assert_field::<Visual>(&surface, id, "background", "bg", "bg(");
    assert_field::<Interaction>(&surface, id, "focusable", "press", "tab_stop(");
}

trait TabStop {
    fn tab_stop(self) -> Self;
}

impl TabStop for Node {
    #[track_caller]
    fn tab_stop(self) -> Self {
        self.with(nativeview_view::table_fn(|tx, node| {
            tx.edit::<Interaction>(node).focusable(true);
        }))
    }
}

#[test]
fn an_unmounted_node_has_no_origin() {
    let slot = std::rc::Rc::new(std::cell::Cell::new(None));
    let out = std::rc::Rc::clone(&slot);
    let mut surface = mount(move || {
        let show = Signal::new(true);
        out.set(Some(show));
        Node::new().child(Show::new(move || show.get(), || Badge::new("Gone")))
    });
    let id = text(&surface, "Gone");
    surface.run_in_runtime(|| slot.get().unwrap().set(false));
    surface.reconcile(FrameId(2));
    assert_eq!(surface.origin_of(id, true), NodeOrigin::default());
}

#[component]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
fn Dot(size: u8, #[prop(default)] round: bool) -> impl View {
    let _ = (size, round);
    LeafNode::new()
}

#[test]
fn a_component_is_the_same_wherever_it_is_used() {
    let here = Dot::new(1);
    let there = Dot::new(1).round(false);
    let copy = here;
    assert_eq!(here, there);
    assert_eq!(copy, here);
    assert_eq!(here.cmp(&there), core::cmp::Ordering::Equal);
    assert_ne!(here, Dot::new(2));
    assert!(Dot::new(2) > there);
}

#[test]
fn an_expression_alone_keeps_its_type() {
    let leaf: LeafNode = view! { {LeafNode::new()} };
    let surface = mount(move || leaf.test_id("leaf")); // @only
    assert_field::<DebugId>(&surface, node(&surface, "leaf"), "test_id", "only", "test_id(");
}
