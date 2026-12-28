//! A style that somebody edits in the source changes on screen without a build, everywhere it is
//! used.

use nativeview_abi::{FrameId, NodeId};
use nativeview_reactive::Signal;
use nativeview_store::Rgba;
use nativeview_style::{SemanticColor, StyleSpec, ThemeValues, TypedStyle, tw};
use nativeview_style_live::{Code, Edit, LiveTemplate, TemplateOp, call_program};
use nativeview_tables::rules::StyleRules;
use nativeview_tables::tables::{Layout, Responsive, Visual};
use nativeview_view::{
    For, KeepAliveSwitch, LeafNode, Node, ReactiveSurface, ScopedTheme, Show, View, component, view,
};

use crate::session::{Session, px};
use crate::support::{Source, mount, node};

const HERE: Source = this_file!("edits.rs");

fn color(theme: &ThemeValues, role: SemanticColor) -> Rgba {
    theme.color(role).into()
}

#[component]
fn Tile(id: &'static str) -> impl View {
    view! {
        Node(test_id: id, class: "p-[4px] opacity-50") { // @tile
            Text("tile")
        }
    }
}

#[test]
fn a_class_changes_in_every_use_of_the_component() {
    let (mut s, more) = Session::with(HERE, false, |more| {
        Node::new()
            .child(Tile::new("a"))
            .child(Tile::new("b"))
            .child(Show::new(move || more.get(), || Tile::new("later")))
    });
    let before: Vec<NodeId> = ["a", "b"].map(|id| node(&s.surface, id)).into();
    s.class("tile", "p-[4px] opacity-50", "p-[9px] opacity-50");
    assert_eq!(["a", "b"].map(|id| s.padding(id)), [px(9.0); 2]);
    assert_eq!(["a", "b"].map(|id| s.opacity(id)), [0.5; 2]);
    assert_eq!(
        ["a", "b"].map(|id| node(&s.surface, id)).to_vec(),
        before,
        "nothing is mounted again"
    );

    // What comes later has it too, and follows the next edit.
    s.set(more, true);
    assert_eq!(s.padding("later"), px(9.0));
    s.class("tile", "p-[4px] opacity-50", "opacity-25");
    assert_eq!(
        ["a", "b", "later"].map(|id| s.padding(id)),
        [px(0.0); 3],
        "a class that is gone is taken back"
    );
    assert_eq!(["a", "b", "later"].map(|id| s.opacity(id)), [0.25; 3]);

    s.undo_all();
    assert_eq!(["a", "b", "later"].map(|id| s.padding(id)), [px(4.0); 3]);
    assert_eq!(["a", "b", "later"].map(|id| s.opacity(id)), [0.5; 3]);
}

#[test]
fn a_builder_changes_without_touching_the_others() {
    let mut s = Session::new(HERE, || {
        Node::new().test_id("card").style(
            TypedStyle::new()
                .padding(4.0) // @padding
                .opacity(0.5) // @opacity
                .padding_left(1.0),
        )
    });
    s.call("padding", "padding(4.0)", "padding(8.0)");
    assert_eq!((s.padding("card"), s.opacity("card")), (px(8.0), 0.5));
    let left = |s: &Session| {
        s.surface
            .store()
            .row::<Layout>(node(&s.surface, "card"))
            .padding_left()
    };
    assert_eq!(left(&s), px(1.0), "what is written below still wins");
    s.call("opacity", "opacity(0.5)", "opacity(1.0)");
    assert_eq!((s.padding("card"), s.opacity("card")), (px(8.0), 1.0));
    s.undo_all();
    assert_eq!(
        (s.padding("card"), s.opacity("card"), left(&s)),
        (px(4.0), 0.5, px(1.0))
    );
}

#[test]
fn class_and_style_on_one_element_are_edited_apart() {
    let mut s = Session::new(HERE, || {
        view! {
            Node(
                test_id: "both",
                class: "p-[4px] opacity-50", // @both-class
                style: TypedStyle::new().opacity(0.75), // @both-style
            )
        }
    });
    s.class("both-class", "p-[4px] opacity-50", "p-[6px] opacity-10");
    assert_eq!((s.padding("both"), s.opacity("both")), (px(6.0), 0.75));
    s.call("both-style", "opacity(0.75)", "opacity(0.25)");
    assert_eq!((s.padding("both"), s.opacity("both")), (px(6.0), 0.25));
}

/// A modifier of its own wins over class and style, however they change.
#[test]
fn a_modifier_stays_above_the_edited_class() {
    let mut s = Session::new(HERE, || {
        Node::new()
            .test_id("card")
            .class(tw!("p-[4px] opacity-50")) // @under
            .opacity(0.9)
    });
    s.class("under", "p-[4px] opacity-50", "p-[5px] opacity-10");
    assert_eq!((s.padding("card"), s.opacity("card")), (px(5.0), 0.9));
    s.undo_all();
    assert_eq!((s.padding("card"), s.opacity("card")), (px(4.0), 0.9));
}

/// Each way a class reaches the screen: a constant, one that is made once, colors of the theme that
/// the store follows, and one that is resolved for each theme. Inside and outside of a theme scope.
#[test]
fn every_kind_of_class_follows_an_edit_and_the_theme() {
    #[rustfmt::skip]
    fn kinds() -> impl View {
        Node::new()
            .child(LeafNode::new().test_id("const").class(tw!("opacity-50"))) // @const
            .child(LeafNode::new().test_id("once").class(tw!("opacity-50 blur-[2px]"))) // @once
            .child(LeafNode::new().test_id("semantic").class(tw!("bg-card opacity-50"))) // @semantic
            .child(LeafNode::new().test_id("themed").class(tw!("bg-card opacity-50 p-1 dark:p-2"))) // @themed
    }
    let kind = |s: &mut Session, dark: Option<Signal<bool>>| {
        for (id, built) in [
            ("const", "opacity-50"),
            ("once", "opacity-50 blur-[2px]"),
            ("semantic", "bg-card opacity-50"),
            ("themed", "bg-card opacity-50 p-1 dark:p-2"),
        ] {
            s.class(id, built, "bg-primary p-[3px] dark:p-[7px] opacity-25");
        }
        for id in ["const", "once", "semantic", "themed"] {
            assert_eq!((s.opacity(id), s.padding(id)), (0.25, px(3.0)), "{id}");
            assert_eq!(
                s.background(id),
                color(&ThemeValues::light(), SemanticColor::Primary),
                "{id}"
            );
        }
        if let Some(dark) = dark {
            s.set(dark, true);
            for id in ["const", "once", "semantic", "themed"] {
                assert_eq!(s.padding(id), px(7.0), "{id} follows the theme");
                assert_eq!(
                    s.background(id),
                    color(&ThemeValues::dark(), SemanticColor::Primary),
                    "{id}"
                );
            }
        }
        s.undo_all();
        let theme = if dark.is_some() {
            ThemeValues::dark()
        } else {
            ThemeValues::light()
        };
        for id in ["const", "once", "semantic", "themed"] {
            assert_eq!(s.opacity(id), 0.5, "{id}");
        }
        assert_eq!(s.background("const"), Rgba::default());
        assert_eq!(s.background("semantic"), color(&theme, SemanticColor::Card));
        assert_eq!(s.background("themed"), color(&theme, SemanticColor::Card));
        assert_eq!(
            s.padding("themed"),
            px(if dark.is_some() { 8.0 } else { 4.0 })
        );
        assert_eq!(s.padding("semantic"), px(0.0));
    };
    kind(&mut Session::new(HERE, kinds), None);
    let (mut s, dark) = Session::with(HERE, false, |dark| {
        let theme = move || {
            if dark.get() {
                ThemeValues::dark()
            } else {
                ThemeValues::light()
            }
        };
        ScopedTheme::new(theme).child(kinds())
    });
    kind(&mut s, Some(dark));
}

#[test]
fn a_class_that_depends_on_a_signal_keeps_its_edit() {
    let (mut s, on) = Session::with(HERE, false, |on| {
        Node::new()
            .child(
                LeafNode::new()
                    .test_id("class")
                    .class(move || -> StyleSpec {
                        if on.get() {
                            tw!("p-[1px]") // @when-on
                        } else {
                            tw!("p-[2px]") // @when-off
                        }
                    }),
            )
            .child(LeafNode::new().test_id("style").style(move || {
                TypedStyle::new().padding(if on.get() { 1.0 } else { 2.0 }) // @computed
            }))
    });
    s.class("when-on", "p-[1px]", "p-[10px]");
    assert_eq!(s.padding("class"), px(2.0), "the other branch is on screen");
    s.set(on, true);
    assert_eq!(s.padding("class"), px(10.0));
    s.class("when-off", "p-[2px]", "p-[20px]");
    s.set(on, false);
    assert_eq!(s.padding("class"), px(20.0));
    s.call("computed", "padding(", "padding(30.0)");
    assert_eq!(s.padding("style"), px(30.0));
    s.set(on, true);
    assert_eq!(
        (s.padding("class"), s.padding("style")),
        (px(10.0), px(30.0))
    );
    s.undo_all();
    assert_eq!((s.padding("class"), s.padding("style")), (px(1.0), px(1.0)));
}

#[test]
fn rules_change_with_their_class() {
    #[rustfmt::skip]
    let mut s = Session::new(HERE, || LeafNode::new().test_id("button").class(tw!("hover:opacity-50"))); // @rule
    let rules = |s: &Session| {
        let id = node(&s.surface, "button");
        let store = s.surface.store();
        let rules = store.try_row::<Responsive>(id).map(|row| row.style_rules());
        rules
            .and_then(|rules| store.resource::<StyleRules>(rules))
            .map_or(0, |rules| rules.iter().count())
    };
    assert_eq!(rules(&s), 1);
    s.class(
        "rule",
        "hover:opacity-50",
        "hover:opacity-50 focus:opacity-25",
    );
    assert_eq!(rules(&s), 2);
    s.class("rule", "hover:opacity-50", "p-[4px]");
    assert_eq!((rules(&s), s.padding("button")), (0, px(4.0)));
    s.undo_all();
    assert_eq!((rules(&s), s.padding("button")), (1, px(0.0)));
}

#[test]
fn rows_of_a_list_follow_and_can_leave() {
    #[rustfmt::skip]
    let (mut s, count) = Session::with(HERE, 3u32, |count| {
        For::new(
            move || (0..count.get()).collect::<Vec<_>>(),
            |i| *i,
            |i| LeafNode::new().test_id(format!("row-{i}")).class(tw!("p-[4px]")), // @row
        )
    });
    s.set(count, 1);
    s.class("row", "p-[4px]", "p-[5px]");
    assert_eq!(s.padding("row-0"), px(5.0));
    s.set(count, 3);
    assert_eq!(s.padding("row-2"), px(5.0));
    s.set(count, 0);
    s.undo_all();
    s.set(count, 1);
    assert_eq!(s.padding("row-0"), px(4.0));
}

#[test]
fn a_view_that_is_hidden_comes_back_with_the_edit() {
    let (mut s, tab) = Session::with(HERE, 0u32, |tab| {
        KeepAliveSwitch::new(tab, |&k: &u32| {
            LeafNode::new()
                .test_id(format!("tab-{k}"))
                .class(tw!("p-[4px]")) // @kept
        })
    });
    s.set(tab, 1);
    s.class("kept", "p-[4px]", "p-[8px]");
    assert_eq!(s.padding("tab-1"), px(8.0));
    s.set(tab, 0);
    assert_eq!(s.padding("tab-0"), px(8.0));
    s.undo_all();
    assert_eq!(s.padding("tab-0"), px(4.0));
    s.set(tab, 1);
    assert_eq!(s.padding("tab-1"), px(4.0));
}

/// Without the trace nobody knows what a style that was applied once is on.
#[test]
fn a_surface_that_traces_nothing_says_so() {
    let mut s = Session::new(HERE, || {
        LeafNode::new().test_id("leaf").class(tw!("p-[4px]"))
    });
    s.surface.set_component_trace_enabled(false);
    assert!(s.send().is_err());
}

/// `nv` then builds. Until it is done, what was edited before stays on screen.
#[test]
fn an_edit_the_app_does_not_know_is_refused_and_changes_nothing() {
    #[rustfmt::skip]
    let mut s = Session::new(HERE, || LeafNode::new().test_id("leaf").style(TypedStyle::new().padding(4.0))); // @refused
    s.call("refused", "padding(4.0)", "padding(6.0)");
    let line = HERE.line_of("refused");
    let good = s.edits.clone();
    s.edits.push(Edit {
        file: file!().into(),
        line: 1,
        column: 2,
        code: Code::Style(call_program("padding(theme::GAP)").unwrap()),
    });
    assert_eq!(
        s.send(),
        Err(format!("{}:1:2: `GAP` needs a build", file!()))
    );
    s.reconcile();
    assert_eq!(s.padding("leaf"), px(6.0));
    assert!(s.surface.set_source_edits(b"broken").is_err());
    // Another file, or another column of the same line, is another place.
    s.edits = good;
    s.edits[0].column += 1;
    s.edits.push(Edit {
        file: "src/other.rs".into(),
        line,
        column: 1,
        code: Code::Style(call_program("padding(1.0)").unwrap()),
    });
    s.send().unwrap();
    assert_eq!(s.padding("leaf"), px(4.0));
}

/// Two windows of one process show the same source.
#[test]
fn a_second_surface_follows() {
    let root = || LeafNode::new().test_id("leaf").class(tw!("p-[4px]")); // @twice
    let mut s = Session::new(HERE, root);
    let mut other = mount(root);
    s.class("twice", "p-[4px]", "p-[8px]");
    let padding = |surface: &ReactiveSurface| {
        surface
            .store()
            .row::<Layout>(node(surface, "leaf"))
            .padding_top()
    };
    assert_eq!((s.padding("leaf"), padding(&other)), (px(8.0), px(4.0)));
    assert!(other.has_dirty_work(), "it knows without being told");
    other.reconcile(FrameId(2));
    assert_eq!(padding(&other), px(8.0));
    assert!(!other.has_dirty_work());
    let mut late = mount(root);
    late.reconcile(FrameId(2));
    assert_eq!(padding(&late), px(8.0));
}

/// Where a value comes from does not change when the value does.
#[test]
fn an_edited_value_still_leads_to_its_place() {
    #[rustfmt::skip]
    let mut s = Session::new(HERE, || LeafNode::new().test_id("leaf").class(tw!("p-[4px]"))); // @place
    let leaf = node(&s.surface, "leaf");
    HERE.assert_field::<Layout>(&s.surface, leaf, "padding_top", "place", "\"p-[4px]\"");
    s.class("place", "p-[4px]", "p-[8px] opacity-50");
    HERE.assert_field::<Layout>(&s.surface, leaf, "padding_top", "place", "\"p-[4px]\"");
    HERE.assert_field::<Visual>(&s.surface, leaf, "opacity", "place", "\"p-[4px]\"");
}

#[test]
fn template_edits_validate_upfront_and_diff_revisions_per_place() {
    #[track_caller]
    fn here_place() -> &'static core::panic::Location<'static> {
        core::panic::Location::caller()
    }

    let mut s = Session::new(HERE, || {
        LeafNode::new().test_id("leaf").class(tw!("p-[4px]"))
    });
    let place_a = here_place();
    let place_b = here_place();

    let tpl_v1 = LiveTemplate {
        built_hash: 0xAABB,
        ops: vec![TemplateOp::Keep(0), TemplateOp::Slot(0)],
        styles: Vec::new(),
        props: Vec::new(),
        texts: Vec::new(),
    };
    let tpl_v2 = LiveTemplate {
        built_hash: 0xAABB,
        ops: vec![TemplateOp::Slot(0), TemplateOp::Keep(0)],
        styles: Vec::new(),
        props: Vec::new(),
        texts: Vec::new(),
    };

    // 1. Initial template at place_a establishes a non-zero revision.
    s.edits.push(Edit {
        file: place_a.file().into(),
        line: place_a.line(),
        column: place_a.column(),
        code: Code::Template(tpl_v1.clone()),
    });
    s.send().unwrap();
    let rev_a1 = nativeview_view::origins::template_revision(place_a);
    assert!(rev_a1 > 0);
    assert_eq!(
        nativeview_view::origins::template_at(place_a),
        Some(tpl_v1.clone())
    );
    assert_eq!(nativeview_view::origins::template_revision(place_b), 0);

    // 2. Adding place_b while keeping place_a identical leaves place_a's revision untouched!
    s.edits.push(Edit {
        file: place_b.file().into(),
        line: place_b.line(),
        column: place_b.column(),
        code: Code::Template(tpl_v1.clone()),
    });
    s.send().unwrap();
    let rev_b1 = nativeview_view::origins::template_revision(place_b);
    assert_eq!(nativeview_view::origins::template_revision(place_a), rev_a1);
    assert!(rev_b1 > rev_a1);

    // 3. Malformed template (duplicate slot) fails upfront and preserves existing templates!
    let bad = LiveTemplate {
        built_hash: 0xAABB,
        ops: vec![TemplateOp::Slot(0), TemplateOp::Slot(0)],
        styles: Vec::new(),
        props: Vec::new(),
        texts: Vec::new(),
    };
    let mut bad_edits = s.edits.clone();
    bad_edits.push(Edit {
        file: place_a.file().into(),
        line: place_a.line() + 100,
        column: 1,
        code: Code::Template(bad),
    });
    let encoded = nativeview_codec::NvEncode::encode_to_vec(&bad_edits).unwrap();
    assert!(s.surface.set_source_edits(&encoded).is_err());
    assert_eq!(nativeview_view::origins::template_revision(place_a), rev_a1);
    assert_eq!(
        nativeview_view::origins::template_at(place_a),
        Some(tpl_v1.clone())
    );

    // 4. Updating place_a advances ONLY place_a's revision; place_b stays unchanged.
    s.edits[0].code = Code::Template(tpl_v2.clone());
    s.send().unwrap();
    let rev_a2 = nativeview_view::origins::template_revision(place_a);
    assert!(rev_a2 > rev_b1);
    assert_eq!(nativeview_view::origins::template_revision(place_b), rev_b1);
    assert_eq!(nativeview_view::origins::template_at(place_a), Some(tpl_v2));

    // 5. Reverting place_a returns its revision to 0 while place_b stays unchanged.
    s.edits.remove(0);
    s.send().unwrap();
    assert_eq!(nativeview_view::origins::template_revision(place_a), 0);
    assert_eq!(nativeview_view::origins::template_at(place_a), None);
    assert_eq!(nativeview_view::origins::template_revision(place_b), rev_b1);
}
