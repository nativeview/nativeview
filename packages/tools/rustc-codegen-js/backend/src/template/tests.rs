use super::*;

fn path(text: &str) -> Vec<Step> {
    parse_path(text).expect("the test paths are well formed")
}

fn hole(path_text: &str, kind: HoleKind) -> Hole {
    Hole {
        path: path(path_text),
        kind,
        name: String::new(),
        reactive: false,
        effect_group: None,
    }
}

fn template(html: &str, holes: Vec<Hole>, events: &[&str]) -> Template {
    Template {
        html: html.to_owned(),
        hydratable: false,
        is_import_node: false,
        is_svg: false,
        holes,
        events: events.iter().map(|event| (*event).to_owned()).collect(),
    }
}

// ------------------------------------------------------------------ paths

#[test]
fn a_path_is_a_run_of_walk_steps() {
    assert_eq!(path(""), []);
    assert_eq!(path("c"), [Step::FirstChild]);
    assert_eq!(path("cnn"), [Step::FirstChild, Step::NextSibling, Step::NextSibling]);
    assert_eq!(
        parse_path("cx").unwrap_err(),
        "`x` is not a walk step (`c` or `n`)"
    );
}

#[test]
fn an_anchors_parent_is_its_walk_without_the_last_descent() {
    // `<div><span></span><!><span></span>`: the anchor is the root's second child, and the
    // element it is inserted into is the root itself.
    assert_eq!(hole("cn", HoleKind::Child).anchor_parent(), Some(&[][..]));
    // A nested element's anchor: `root.firstChild` is the element, and the anchor is two
    // children into it.
    assert_eq!(
        hole("ccn", HoleKind::Child).anchor_parent(),
        Some(&[Step::FirstChild][..])
    );
    // A walk that never descends reaches a sibling of the root, which no element encloses.
    assert_eq!(hole("n", HoleKind::Child).anchor_parent(), None);
}

// ------------------------------------------------------------------- tree

#[test]
fn the_tree_tells_an_anchor_apart_from_an_element() {
    // The sole-child case: the walk reaches the element the value goes into.
    let tree = Tree::parse("<div><p></p></div>");
    assert_eq!(tree.kind_at(&path("")), Some(NodeKind::Element));
    assert_eq!(tree.kind_at(&path("c")), Some(NodeKind::Element));

    // The anchored case: the same walk, and it reaches a comment instead.
    let tree = Tree::parse("<div><!></div>");
    assert_eq!(tree.kind_at(&path("c")), Some(NodeKind::Comment));

    // Text is neither, and a walk off the end of the tree reaches nothing.
    let tree = Tree::parse("<div>Hello <!></div>");
    assert_eq!(tree.kind_at(&path("c")), Some(NodeKind::Text));
    assert_eq!(tree.kind_at(&path("cn")), Some(NodeKind::Comment));
    assert_eq!(tree.kind_at(&path("cnn")), None);
}

#[test]
fn the_tree_follows_the_shapes_the_emitter_writes() {
    // A hydratable marker pair takes two child positions, and the two markers are told
    // apart: only the closing one is reached through `_$getNextMarker`.
    let tree = Tree::parse("<span>a<!$><!/>b<!$><!/></span>");
    assert_eq!(tree.kind_at(&path("c")), Some(NodeKind::Text));
    assert_eq!(tree.kind_at(&path("cn")), Some(NodeKind::MarkerOpen));
    assert_eq!(tree.kind_at(&path("cnn")), Some(NodeKind::MarkerClose));
    assert_eq!(tree.kind_at(&path("cnnn")), Some(NodeKind::Text));
    assert_eq!(tree.kind_at(&path("cnnnn")), Some(NodeKind::MarkerOpen));
    // All three comment forms anchor a child hole, which is the question the emitter asks.
    assert!(NodeKind::Comment.is_comment());
    assert!(NodeKind::MarkerOpen.is_comment());
    assert!(NodeKind::MarkerClose.is_comment());
    assert!(!NodeKind::Element.is_comment());
    assert!(!NodeKind::Text.is_comment());

    // A void element takes one position and has no children.
    let tree = Tree::parse(r#"<div id="main"><input type="text"><span></span></div>"#);
    assert_eq!(tree.kind_at(&path("c")), Some(NodeKind::Element));
    assert_eq!(tree.kind_at(&path("cn")), Some(NodeKind::Element));
    assert_eq!(tree.kind_at(&path("cc")), None);

    // An unclosed tag is closed by the end of the fragment, as the parser would.
    let tree = Tree::parse("<div>Hello ");
    assert_eq!(tree.kind_at(&path("c")), Some(NodeKind::Text));

    // A `>` inside an attribute value does not end the tag.
    let tree = Tree::parse(r#"<div title="a > b"><span></span></div>"#);
    assert_eq!(tree.kind_at(&path("c")), Some(NodeKind::Element));
}

#[test]
fn adjacent_text_is_one_node() {
    // Two literal runs with nothing between them merge, so `nextSibling` skips past both.
    let tree = Tree::parse("<p>ab<!></p>");
    assert_eq!(tree.kind_at(&path("c")), Some(NodeKind::Text));
    assert_eq!(tree.kind_at(&path("cn")), Some(NodeKind::Comment));
}

// ------------------------------------------------------------------- walk

/// Plans a walk over `html` with numbered stand-ins for the temporaries a call site would
/// allocate. A `_$getNextMarker` pair is spelled as the call, so the statements show which
/// node it was handed.
fn plan_over(html: &str, paths: &[&str]) -> (Walk, Vec<String>) {
    let tree = Tree::parse(html);
    let owned: Vec<Vec<Step>> = paths.iter().map(|text| path(text)).collect();
    let borrowed: Vec<&[Step]> = owned.iter().map(Vec::as_slice).collect();
    let bound = std::cell::RefCell::new(Vec::new());
    let name = |expr: Expr, wrap: fn(String) -> String| {
        let mut bound = bound.borrow_mut();
        let name = format!("$t{}", bound.len());
        bound.push(format!("{name} = {}", wrap(jsast::expr_to_string(&expr))));
        jsast::id(name)
    };
    let walk = Walk::plan(
        jsast::id("root"),
        &tree,
        &borrowed,
        |expr| name(expr, |text| text),
        |expr| name(expr, |text| format!("getNextMarker({text})")),
    );
    (walk, bound.into_inner())
}

/// Plans a walk over a tree with no marker pair in it, where only the paths matter.
fn plan(paths: &[&str]) -> (Walk, Vec<String>) {
    plan_over("<div><span></span><!><!></div>", paths)
}

#[test]
fn a_walk_names_every_prefix_once() {
    let (walk, bound) = plan(&["cn", "cnn"]);
    assert_eq!(
        bound,
        [
            "$t0 = root.firstChild",
            "$t1 = $t0.nextSibling",
            "$t2 = $t1.nextSibling",
        ]
    );
    // The root, plus the three named steps.
    assert_eq!(walk.len(), 4);
    assert_eq!(jsast::expr_to_string(&walk.at(&path("")).unwrap()), "root");
    assert_eq!(jsast::expr_to_string(&walk.at(&path("cnn")).unwrap()), "$t2");
}

#[test]
fn two_holes_under_one_element_share_their_prefix() {
    // `<div><span></span><!><!></div>`: both anchors walk through the same first child.
    let (walk, bound) = plan(&["cn", "cnn"]);
    assert_eq!(bound.len(), 3, "a shared prefix is walked once");
    assert_eq!(jsast::expr_to_string(&walk.at(&path("c")).unwrap()), "$t0");

    // Two separate branches share only the root.
    let (_, bound) = plan_over("<div><p><span></span></p></div>", &["c", "cc"]);
    assert_eq!(bound, ["$t0 = root.firstChild", "$t1 = $t0.firstChild"]);
}

#[test]
fn a_marker_pair_is_closed_by_the_node_after_the_opening_marker() {
    // `<span>Hello <!$><!/>`: the hole's own walk is `cn`, the `<!$>`. Its `<!/>` is what
    // `_$getNextMarker` returns, and what it is handed is the node *after* the `<!$>` -- on the
    // server, the first node of the rendered value.
    let (walk, bound) = plan_over("<span>Hello <!$><!/></span>", &["cn", "cnn"]);
    assert_eq!(
        bound,
        [
            "$t0 = root.firstChild",
            "$t1 = $t0.nextSibling",
            "$t2 = getNextMarker($t1.nextSibling)",
        ]
    );
    // The pair belongs to the opening marker, and the closing one is its first element.
    assert_eq!(jsast::expr_to_string(&walk.marker_pair(&path("cn")).unwrap()), "$t2");
    assert_eq!(jsast::expr_to_string(&walk.at(&path("cnn")).unwrap()), "$t2[0]");
    assert!(walk.marker_pair(&path("c")).is_none());
}

#[test]
fn a_walk_past_a_marker_pair_re_bases_on_its_closing_marker() {
    // `<span><!$><!/> John`: the text after the pair is not two siblings past the `<!$>` on the
    // server, because the rendered value sits between the markers. It is one sibling past the
    // `<!/>` the pair names.
    let (walk, bound) = plan_over("<span><!$><!/> John</span>", &["c", "cnn"]);
    assert_eq!(
        bound,
        [
            "$t0 = root.firstChild",
            "$t1 = getNextMarker($t0.nextSibling)",
            "$t2 = $t1[0].nextSibling",
        ]
    );
    assert_eq!(jsast::expr_to_string(&walk.at(&path("cnn")).unwrap()), "$t2");

    // Two pairs in one child list: the second `<!$>` is reached from the first `<!/>`, and its
    // own pair from there again. This is the case a raw walk gets wrong twice over.
    // Both pairs are asked for, exactly as `abi/` asks for the `<!/>` of every hydratable
    // child hole.
    let (walk, bound) =
        plan_over("<span><!$><!/> <!$><!/></span>", &["cn", "cnn", "cnnn", "cnnnn"]);
    assert_eq!(
        bound,
        [
            "$t0 = root.firstChild",
            "$t1 = getNextMarker($t0.nextSibling)",
            "$t2 = $t1[0].nextSibling",
            "$t3 = $t2.nextSibling",
            "$t4 = getNextMarker($t3.nextSibling)",
        ]
    );
    assert_eq!(jsast::expr_to_string(&walk.marker_pair(&path("cnnn")).unwrap()), "$t4");
}

#[test]
fn a_walk_of_no_paths_is_the_root_alone() {
    let (walk, bound) = plan(&[]);
    assert!(bound.is_empty(), "a template with no holes walks nowhere");
    assert_eq!(walk.len(), 1);
    assert_eq!(jsast::expr_to_string(&walk.at(&path("")).unwrap()), "root");
    assert!(walk.at(&path("c")).is_none());
}

// ----------------------------------------------------------------- events

#[test]
fn delegated_events_are_unioned_deduplicated_and_sorted() {
    let first = template("<button>", vec![], &["click"]);
    let second = template("<input>", vec![], &["input", "click"]);
    assert_eq!(delegated_events([&first, &second].into_iter()), ["click", "input"]);
    // A payload that repeats a name registers one listener, not two.
    let repeated = template("<button>", vec![], &["click", "click"]);
    assert_eq!(delegated_events([&repeated].into_iter()), ["click"]);
    assert!(delegated_events([&template("<div>", vec![], &[])].into_iter()).is_empty());
}

#[test]
fn a_cloner_is_keyed_by_its_html_and_its_construction_flags() {
    let plain = template("<div>Hello ", vec![], &[]);
    let same_html_hydratable = Template { hydratable: true, ..plain.clone() };
    assert_eq!(plain.cloner_key(), same_html_hydratable.cloner_key());
    assert_ne!(plain.cloner_key(), template("<div>Hi ", vec![], &[]).cloner_key());
    // The key describes the value, so it never mentions where the template came from, and an
    // unflagged template keys on its HTML alone.
    assert_eq!(plain.cloner_key(), "tmpl\u{1}<div>Hello ");

    // The flags are part of the cloner, not of the text: two templates with one HTML and
    // different flags are two construction routines and must not intern together.
    let imported = Template { is_import_node: true, ..plain.clone() };
    let svg = Template { is_svg: true, ..plain.clone() };
    assert_ne!(plain.cloner_key(), imported.cloner_key());
    assert_ne!(plain.cloner_key(), svg.cloner_key());
    assert_ne!(imported.cloner_key(), svg.cloner_key());
}

#[test]
fn an_svg_walk_starts_inside_the_wrapper() {
    // The HTML the payload carries for corpus 09's `rootRect`, wrapper and all. Rooted at the
    // wrapper, the empty walk would reach the `<svg>`; rooted correctly it reaches the `<rect>`
    // the template is actually of.
    let wrapped = Template {
        is_svg: true,
        ..template(r#"<svg><rect x="50"><!></rect></svg>"#, vec![], &[])
    };
    let tree = wrapped.tree();
    assert_eq!(tree.kind_at(&path("")), Some(NodeKind::Element));
    assert_eq!(tree.kind_at(&path("c")), Some(NodeKind::Comment));
    assert_eq!(tree.kind_at(&path("cc")), None);

    // Without the flag the same text is read as the wrapper being the root, which is what the
    // pair exists to keep from happening by halves.
    let unwrapped = Template { is_svg: false, ..wrapped.clone() };
    assert_eq!(unwrapped.tree().kind_at(&path("c")), Some(NodeKind::Element));
}

#[test]
fn a_path_renders_as_the_properties_it_reads() {
    assert_eq!(render_path(&path("")), "root");
    assert_eq!(render_path(&path("cn")), "root.firstChild.nextSibling");
}
