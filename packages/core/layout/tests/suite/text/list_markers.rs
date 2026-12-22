//! List markers (`::marker`): core numbers every `GeneratedText::ListMarker` node once (start,
//! reversed, nested lists, hidden items, renumbering on edits), outside markers hang before the
//! item's inline-start edge, inside markers stay in flow, and a list without a marker style
//! generates no marker box.

use nativeview_engine::Viewport;
use nativeview_layout::{InheritedText, ParagraphStore, TaffyStoreLayout};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::tables::{
    Accessibility, AriaRole, Direction, Display, GeneratedText, Layout, ListStylePosition,
    ListStyleType, TextContent, Typography,
};
use nativeview_test_support::count_allocs;

const VP: Viewport = Viewport { width: 400.0, height: 600.0, scale_factor: 1.0 };

struct List {
    list: NodeId,
    items: Vec<NodeId>,
    markers: Vec<NodeId>,
}

/// Creates a list item (`[marker, text]`) under nothing; the caller attaches it.
fn item(tx: &mut nativeview_store::Transaction<'_>, label: &str) -> (NodeId, NodeId) {
    let [li, marker, text] = [(); 3].map(|_| tx.create());
    tx.set_children(li, &[marker, text]);
    tx.edit::<Accessibility>(li).role(Some(AriaRole::ListItem));
    tx.edit::<TextContent>(marker).generated(GeneratedText::ListMarker);
    tx.edit::<Accessibility>(marker).hidden(true);
    tx.edit::<TextContent>(text).text(label);
    (li, marker)
}

fn build(store: &mut NodeStore, changes: &mut ChangeSet, kind: ListStyleType, n: usize) -> List {
    let mut tx = store.tx();
    let list = tx.create();
    tx.set_children(NodeId::ROOT, &[list]);
    tx.edit::<Accessibility>(list).role(Some(AriaRole::List)).ordered(kind.is_counting());
    tx.edit::<Typography>(list).list_style_type(kind);
    tx.edit::<Layout>(list).padding_left(Length::points(40.0)).width(Length::points(300.0));
    let (items, markers): (Vec<_>, Vec<_>) = (0..n).map(|i| item(&mut tx, &format!("Item {i}"))).unzip();
    tx.set_children(list, &items);
    tx.commit_into(changes);
    List { list, items, markers }
}

fn frame(layout: &mut TaffyStoreLayout, store: &NodeStore, changes: &ChangeSet) {
    layout.sync_changes(store, changes);
    layout.compute_layout(store, NodeId::ROOT, VP);
}

fn texts(layout: &TaffyStoreLayout, store: &NodeStore, markers: &[NodeId]) -> Vec<String> {
    markers
        .iter()
        .map(|&m| layout.paragraphs().paragraph_text_str(store, m).unwrap_or_default().to_owned())
        .collect()
}

#[test]
fn markers_number_items_and_hang_outside_the_item() {
    let (mut store, mut changes, mut layout) = (NodeStore::new(), ChangeSet::default(), TaffyStoreLayout::new());
    let l = build(&mut store, &mut changes, ListStyleType::Decimal, 3);
    frame(&mut layout, &store, &changes);
    assert_eq!(texts(&layout, &store, &l.markers), ["1. ", "2. ", "3. "]);
    for (&li, &marker) in l.items.iter().zip(&l.markers) {
        let (item, m) = (layout.layout_of(li).unwrap(), layout.layout_of(marker).unwrap());
        assert!(m.width > 0.0 && m.height > 0.0, "marker {m:?}");
        assert!((m.x + m.width - item.x).abs() < 0.5, "outside marker ends at the item's start edge: {m:?} vs {item:?}");
        assert!((m.y - item.y).abs() < 0.5, "marker sits on the item's first line");
    }
    // The marker is out of flow: the item text starts at the item's own edge.
    let text = store.children(l.items[0])[1];
    assert!((layout.layout_of(text).unwrap().x - layout.layout_of(l.items[0]).unwrap().x).abs() < 0.5);
}

#[test]
fn start_reversed_and_renumbering_follow_ol_semantics() {
    let (mut store, mut changes, mut layout) = (NodeStore::new(), ChangeSet::default(), TaffyStoreLayout::new());
    let mut l = build(&mut store, &mut changes, ListStyleType::Decimal, 3);
    frame(&mut layout, &store, &changes);

    let mut tx = store.tx();
    tx.edit::<Accessibility>(l.list).reversed(true);
    tx.commit_into(&mut changes);
    frame(&mut layout, &store, &changes);
    assert_eq!(texts(&layout, &store, &l.markers), ["3. ", "2. ", "1. "]);

    let mut tx = store.tx();
    tx.edit::<Accessibility>(l.list).reversed(false).list_start(Some(-1));
    tx.commit_into(&mut changes);
    frame(&mut layout, &store, &changes);
    assert_eq!(texts(&layout, &store, &l.markers), ["-1. ", "0. ", "1. "]);

    // Insert at the front, then hide the second item: later items renumber, hidden ones skip.
    let mut tx = store.tx();
    tx.edit::<Accessibility>(l.list).list_start(None);
    let (li, marker) = item(&mut tx, "New");
    l.items.insert(0, li);
    l.markers.insert(0, marker);
    tx.set_children(l.list, &l.items);
    tx.commit_into(&mut changes);
    frame(&mut layout, &store, &changes);
    assert_eq!(texts(&layout, &store, &l.markers), ["1. ", "2. ", "3. ", "4. "]);

    let mut tx = store.tx();
    tx.edit::<Layout>(l.items[1]).display(Display::None);
    tx.commit_into(&mut changes);
    frame(&mut layout, &store, &changes);
    let shown = [l.markers[0], l.markers[2], l.markers[3]];
    assert_eq!(texts(&layout, &store, &shown), ["1. ", "2. ", "3. "]);

    // Removing an item renumbers the rest.
    let mut tx = store.tx();
    tx.set_children(l.list, &[l.items[2], l.items[3]]);
    tx.commit_into(&mut changes);
    frame(&mut layout, &store, &changes);
    assert_eq!(texts(&layout, &store, &[l.markers[2], l.markers[3]]), ["1. ", "2. "]);
}

#[test]
fn styles_templates_colors_and_nested_lists() {
    let (mut store, mut changes, mut layout) = (NodeStore::new(), ChangeSet::default(), TaffyStoreLayout::new());
    let l = build(&mut store, &mut changes, ListStyleType::UpperRoman, 2);
    let first = l.items[0];
    let mut kids = store.children(first).to_vec();
    let mut tx = store.tx();
    let nested = tx.create();
    tx.edit::<Accessibility>(nested).role(Some(AriaRole::List));
    let (a, am) = item(&mut tx, "Nested a");
    let (b, bm) = item(&mut tx, "Nested b");
    tx.set_children(nested, &[a, b]);
    kids.push(nested);
    tx.set_children(first, &kids);
    tx.edit::<Typography>(nested)
        .list_style_type(ListStyleType::LowerAlpha)
        .list_marker(Some(&nativeview_store::TextRes::from("({n}) ")));
    tx.edit::<Typography>(l.list).marker_color(Some(Rgba(0xff00_00ff)));
    tx.commit_into(&mut changes);
    frame(&mut layout, &store, &changes);

    assert_eq!(texts(&layout, &store, &l.markers), ["I. ", "II. "]);
    assert_eq!(texts(&layout, &store, &[am, bm]), ["(a) ", "(b) "], "nested lists count on their own");
    let view = layout.paragraphs().paragraph_view(&store, am).unwrap();
    let run = nativeview_layout::paragraph_runs(&view)[0];
    assert_eq!(run.color, 0xff00_00ff, "marker color inherits into nested markers");

    // Changing the outer style restyles every marker below it.
    let mut tx = store.tx();
    tx.edit::<Typography>(l.list).list_style_type(ListStyleType::Disc);
    tx.commit_into(&mut changes);
    frame(&mut layout, &store, &changes);
    assert_eq!(texts(&layout, &store, &l.markers), ["• ", "• "]);
    assert_eq!(texts(&layout, &store, &[am]), ["(a) "]);
}

#[test]
fn inside_markers_stay_in_flow_and_none_generates_no_box() {
    let (mut store, mut changes, mut layout) = (NodeStore::new(), ChangeSet::default(), TaffyStoreLayout::new());
    let l = build(&mut store, &mut changes, ListStyleType::Decimal, 2);
    let mut tx = store.tx();
    for &li in &l.items {
        tx.edit::<Layout>(li).flex_direction(nativeview_tables::tables::FlexDirection::Row);
    }
    tx.edit::<Typography>(l.list).list_style_position(ListStylePosition::Inside);
    tx.commit_into(&mut changes);
    frame(&mut layout, &store, &changes);
    let (item, m) = (layout.layout_of(l.items[0]).unwrap(), layout.layout_of(l.markers[0]).unwrap());
    assert!((m.x - item.x).abs() < 0.5, "inside marker starts the item: {m:?} vs {item:?}");
    let text = layout.layout_of(store.children(l.items[0])[1]).unwrap();
    assert!((text.x - (m.x + m.width)).abs() < 0.5, "item text follows the marker");

    let mut tx = store.tx();
    tx.edit::<Typography>(l.list).list_style_type(ListStyleType::None);
    tx.commit_into(&mut changes);
    frame(&mut layout, &store, &changes);
    assert_eq!(texts(&layout, &store, &l.markers), ["", ""]);
    let m = layout.layout_of(l.markers[0]).map_or(0.0, |r| r.width);
    assert_eq!(m, 0.0, "no marker, no box");
    let text = layout.layout_of(store.children(l.items[0])[1]).unwrap();
    assert!((text.x - layout.layout_of(l.items[0]).unwrap().x).abs() < 0.5);
}

#[test]
fn rtl_outside_markers_hang_on_the_right() {
    let (mut store, mut changes, mut layout) = (NodeStore::new(), ChangeSet::default(), TaffyStoreLayout::new());
    let l = build(&mut store, &mut changes, ListStyleType::Decimal, 1);
    let mut tx = store.tx();
    tx.edit::<Layout>(l.list).direction(Direction::Rtl).padding_left(Length::points(0.0)).padding_right(Length::points(40.0));
    tx.commit_into(&mut changes);
    frame(&mut layout, &store, &changes);
    let (item, m) = (layout.layout_of(l.items[0]).unwrap(), layout.layout_of(l.markers[0]).unwrap());
    assert!((m.x - (item.x + item.width)).abs() < 0.5, "RTL marker starts at the item's right edge: {m:?} vs {item:?}");
}

#[test]
fn renumbering_a_long_list_is_linear_and_allocation_free_when_warm() {
    let (mut store, mut changes, mut layout) = (NodeStore::new(), ChangeSet::default(), TaffyStoreLayout::new());
    let l = build(&mut store, &mut changes, ListStyleType::Decimal, 500);
    frame(&mut layout, &store, &changes);
    assert_eq!(texts(&layout, &store, &l.markers[498..]), ["499. ", "500. "]);

    // The counter path alone: a paragraph store numbering 100..=599 (same digit count either
    // way) renumbers all 500 markers on every `reversed` flip without allocating once warm.
    let mut tx = store.tx();
    tx.edit::<Accessibility>(l.list).list_start(Some(100));
    for &m in &l.markers {
        tx.edit::<Typography>(m).list_style_type(ListStyleType::Decimal);
    }
    tx.commit_into(&mut changes);
    let mut paras = ParagraphStore::new();
    let sync = |paras: &mut ParagraphStore, store: &NodeStore, changes: &ChangeSet| {
        paras.sync_changes(store, changes, InheritedText::default(), None, false);
    };
    let flip = |store: &mut NodeStore, changes: &mut ChangeSet, reversed: bool| {
        let mut tx = store.tx();
        tx.edit::<Accessibility>(l.list).list_start(Some(if reversed { 599 } else { 100 })).reversed(reversed);
        tx.commit_into(changes);
    };
    sync(&mut paras, &store, &changes);
    for reversed in [true, false] {
        flip(&mut store, &mut changes, reversed);
        sync(&mut paras, &store, &changes);
    }
    flip(&mut store, &mut changes, true);
    let ((), allocs) = count_allocs(|| sync(&mut paras, &store, &changes));
    assert_eq!(allocs, 0);
    assert_eq!(paras.paragraph_text_str(&store, l.markers[0]), Some("599. "));
    assert_eq!(paras.paragraph_text_str(&store, l.markers[499]), Some("100. "));
}
