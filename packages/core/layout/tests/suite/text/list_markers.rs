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

#[test]
fn media_and_state_hidden_items_are_excluded_from_native_counting() {
    use nativeview_engine::InteractionTracker;
    use nativeview_engine::tracker::PointerKey;
    use nativeview_tables::StylePatchExt;
    use nativeview_tables::interaction::InteractionState;
    use nativeview_tables::media::MediaQuery;
    use nativeview_tables::rules::{RulePredicate, StyleRule, StyleRules};
    use nativeview_tables::tables::Responsive;

    let (mut store, mut changes, mut layout) = (NodeStore::new(), ChangeSet::default(), TaffyStoreLayout::new());
    let l = build(&mut store, &mut changes, ListStyleType::Decimal, 4);
    layout.sync_changes(&store, &changes);
    let mut tx = store.tx();
    // Item 1 hidden on narrow viewports (< 600px) via `show_on`.
    let (w0, w1) = Responsive::pack_media_query(MediaQuery::min_width(600));
    tx.edit::<Responsive>(l.items[1]).show_on_widths(w0).show_on_env(w1);
    // Item 2 hidden via `@media (max-width: 500px)` StyleRule.
    let media_hide = StyleRules::new(vec![StyleRule::new(
        RulePredicate::media(MediaQuery::max_width(500)),
        nativeview_store::RowPatch::new().display(Display::None),
    )]);
    tx.edit::<Responsive>(l.items[2]).style_rules(Some(&media_hide));
    // Item 0 hidden when `:hover` state is active.
    let state_hide = StyleRules::new(vec![StyleRule::new(
        RulePredicate::state(InteractionState::HOVER),
        nativeview_store::RowPatch::new().display(Display::None),
    )]);
    tx.edit::<Responsive>(l.items[0]).style_rules(Some(&state_hide));
    tx.commit_into(&mut changes);

    // Wide viewport (800px): all 4 visible -> 1., 2., 3., 4.
    let wide = Viewport { width: 800.0, height: 600.0, scale_factor: 1.0 };
    layout.sync_changes(&store, &changes);
    layout.compute_layout(&store, NodeId::ROOT, wide);
    assert_eq!(texts(&layout, &store, &l.markers), ["1. ", "2. ", "3. ", "4. "]);

    // Narrow viewport (400px): items 1 & 2 hidden by show_on / @media -> items 0 & 3 count as 1., 2.
    layout.compute_layout(&store, NodeId::ROOT, VP);
    assert_eq!(texts(&layout, &store, &[l.markers[0], l.markers[3]]), ["1. ", "2. "]);

    // Back to wide viewport, then hover item 0 -> state rule hides item 0, items 1..3 count as 1., 2., 3.
    let mut interaction = InteractionTracker::new();
    layout.compute_layout_with_interaction(&store, NodeId::ROOT, wide, Some(&interaction));
    assert_eq!(texts(&layout, &store, &l.markers), ["1. ", "2. ", "3. ", "4. "]);

    let dirty = interaction.pointer_move_with(PointerKey::MOUSE, Some(l.items[0]), |_| None).to_vec();
    let _ = layout.sync_interaction_paragraphs(&store, &interaction, &dirty);
    layout.compute_layout_with_interaction(&store, NodeId::ROOT, wide, Some(&interaction));
    assert_eq!(texts(&layout, &store, &l.markers[1..]), ["1. ", "2. ", "3. "]);
}

#[test]
fn outside_markers_align_to_first_line_baseline_across_sizes_wrapping_padding_and_rtl() {
    use nativeview_layout::{HeuristicTextMeasurer, TextMeasurer, TextStyle};
    use nativeview_tables::tables::{AlignItems, FlexDirection};

    let (mut store, mut changes, mut layout) = (NodeStore::new(), ChangeSet::default(), TaffyStoreLayout::new());
    let l = build(&mut store, &mut changes, ListStyleType::Decimal, 4);
    layout.sync_changes(&store, &changes);
    let [t0, t1, t2, t3] = [0, 1, 2, 3].map(|i| store.children(l.items[i])[1]);
    let mut tx = store.tx();
    // Item 0: 28px multi-line wrapped heading text with 14px marker + top padding.
    tx.edit::<Layout>(l.items[0]).padding_top(Length::points(12.0)).width(Length::points(120.0));
    tx.edit::<Typography>(l.markers[0]).font_size(14.0);
    tx.edit::<Typography>(t0).font_size(28.0);
    tx.edit::<TextContent>(t0).text("Wrapped heading text across several lines");

    // Item 1: taller row container with centered text (marker must align to text baseline, not box top).
    tx.edit::<Layout>(l.items[1])
        .flex_direction(FlexDirection::Row)
        .align_items(AlignItems::Center)
        .height(Length::points(80.0));
    tx.edit::<Typography>(l.markers[1]).font_size(16.0);
    tx.edit::<Typography>(t1).font_size(16.0);

    // Item 2: larger marker (24px) than item text (14px).
    tx.edit::<Typography>(l.markers[2]).font_size(24.0);
    tx.edit::<Typography>(t2).font_size(14.0);

    // Item 3: RTL item with 24px text and 14px marker.
    tx.edit::<Layout>(l.items[3]).direction(Direction::Rtl).padding_top(Length::points(8.0));
    tx.edit::<Typography>(l.markers[3]).font_size(14.0);
    tx.edit::<Typography>(t3).font_size(24.0);
    tx.commit_into(&mut changes);

    frame(&mut layout, &store, &changes);

    let baseline_of = |fs: f32| HeuristicTextMeasurer.measure_metrics("Ag", &TextStyle::sized(fs), None).first_baseline;
    for (idx, (m_fs, t_fs)) in [(0, (14.0, 28.0)), (1, (16.0, 16.0)), (2, (24.0, 14.0)), (3, (14.0, 24.0))] {
        let m_rect = layout.layout_of(l.markers[idx]).unwrap();
        let t_rect = layout.layout_of(store.children(l.items[idx])[1]).unwrap();
        let m_base = m_rect.y + baseline_of(m_fs);
        let t_base = t_rect.y + baseline_of(t_fs);
        assert!(
            (m_base - t_base).abs() <= 1.0,
            "item {idx}: marker baseline ({m_base}, rect={m_rect:?}) != text first-line baseline ({t_base}, rect={t_rect:?})"
        );
    }
    // Verify item 0 actually wrapped to multiple lines and marker stayed on line 1 (not centered).
    let t0_rect = layout.layout_of(t0).unwrap();
    let m0_rect = layout.layout_of(l.markers[0]).unwrap();
    assert!(t0_rect.height > 60.0, "expected wrapped multi-line text: {t0_rect:?}");
    assert!(m0_rect.y < t0_rect.y + 30.0, "marker stayed on first line: {m0_rect:?} vs {t0_rect:?}");
    // Verify item 1 marker moved down with the centered text (not pinned to box top).
    let li1_rect = layout.layout_of(l.items[1]).unwrap();
    let m1_rect = layout.layout_of(l.markers[1]).unwrap();
    assert!(m1_rect.y > li1_rect.y + 20.0, "centered row marker moved to text baseline: {m1_rect:?} vs {li1_rect:?}");
}

#[test]
fn group_peer_and_has_state_rules_renumber_sibling_list_markers() {
    use nativeview_tables::StylePatchExt;
    use nativeview_tables::interaction::InteractionState;
    use nativeview_tables::rules::{HasChildPredicate, RulePredicate, StyleRule, StyleRules, TargetStateMatch};
    use nativeview_tables::tables::{AriaTriState, Interaction, Responsive};

    let (mut store, mut changes, mut layout) = (NodeStore::new(), ChangeSet::default(), TaffyStoreLayout::new());
    let mut tx = store.tx();
    let group = tx.create();
    let list = tx.create();
    tx.set_children(NodeId::ROOT, &[group]);
    tx.edit::<Interaction>(group).is_group(true);
    tx.edit::<Accessibility>(list).role(Some(AriaRole::List)).ordered(true);
    tx.edit::<Typography>(list).list_style_type(ListStyleType::Decimal);

    let mut items = Vec::new();
    let mut markers = Vec::new();
    let mut txts = Vec::new();
    for label in ["peer-trigger", "peer-hidden", "group-hidden", "has-hidden", "tail"] {
        let [li, mk, txt] = [(); 3].map(|_| tx.create());
        tx.set_children(li, &[mk, txt]);
        tx.edit::<Accessibility>(li).role(Some(AriaRole::ListItem));
        tx.edit::<TextContent>(mk).generated(GeneratedText::ListMarker);
        tx.edit::<Accessibility>(mk).hidden(true);
        tx.edit::<Typography>(mk).list_style_position(ListStylePosition::Outside);
        tx.edit::<TextContent>(txt).text(label);
        items.push(li);
        markers.push(mk);
        txts.push(txt);
    }
    tx.set_children(group, &[list]);
    tx.set_children(list, &items);

    // Item 0 is a `.peer` checkbox; item 1 hides on `peer-checked`.
    tx.edit::<Interaction>(items[0]).is_peer(true);
    let peer_rule = StyleRules::new(vec![StyleRule::new(
        RulePredicate::default().with_peer(TargetStateMatch::unnamed(InteractionState::CHECKED)),
        nativeview_store::RowPatch::new().display(Display::None),
    )]);
    tx.edit::<Responsive>(items[1]).style_rules(Some(&peer_rule));

    // Item 2 hides on `group-open` (controlled by `group`'s `Accessibility::expanded`).
    let group_rule = StyleRules::new(vec![StyleRule::new(
        RulePredicate::default().with_group(TargetStateMatch::unnamed(InteractionState::OPEN)),
        nativeview_store::RowPatch::new().display(Display::None),
    )]);
    tx.edit::<Responsive>(items[2]).style_rules(Some(&group_rule));

    // Item 3 hides on `:has(:checked)` (controlled by a child checkbox inside item 3).
    let has_child = tx.create();
    tx.set_children(items[3], &[markers[3], txts[3], has_child]);
    let has_rule = StyleRules::new(vec![StyleRule::new(
        RulePredicate::default().with_has_child(HasChildPredicate::state(InteractionState::CHECKED, true)),
        nativeview_store::RowPatch::new().display(Display::None),
    )]);
    tx.edit::<Responsive>(items[3]).style_rules(Some(&has_rule));
    tx.commit_into(&mut changes);

    frame(&mut layout, &store, &changes);
    assert_eq!(texts(&layout, &store, &markers), ["1. ", "2. ", "3. ", "4. ", "5. "]);

    // 1. Toggle `.peer` checked -> hides item 1, tail renumbers from 5 -> 4.
    let mut tx = store.tx();
    tx.edit::<Accessibility>(items[0]).checked(Some(AriaTriState::True));
    tx.commit_into(&mut changes);
    frame(&mut layout, &store, &changes);
    assert_eq!(texts(&layout, &store, &[markers[0], markers[2], markers[3], markers[4]]), ["1. ", "2. ", "3. ", "4. "]);

    // 2. Toggle `.group` expanded -> hides item 2, tail renumbers from 4 -> 3.
    let mut tx = store.tx();
    tx.edit::<Accessibility>(group).expanded(Some(AriaTriState::True));
    tx.commit_into(&mut changes);
    frame(&mut layout, &store, &changes);
    assert_eq!(texts(&layout, &store, &[markers[0], markers[3], markers[4]]), ["1. ", "2. ", "3. "]);

    // 3. Toggle child checked -> `:has(:checked)` hides item 3, tail renumbers from 3 -> 2.
    let mut tx = store.tx();
    tx.edit::<Accessibility>(has_child).checked(Some(AriaTriState::True));
    tx.commit_into(&mut changes);
    frame(&mut layout, &store, &changes);
    assert_eq!(texts(&layout, &store, &[markers[0], markers[4]]), ["1. ", "2. "]);
}

#[test]
fn outside_marker_empty_item_and_placeholder_paragraph_first_line_baseline() {
    use nativeview_layout::{HeuristicTextMeasurer, TextMeasurer, TextStyle};

    let (mut store, mut changes, mut layout) = (NodeStore::new(), ChangeSet::default(), TaffyStoreLayout::new());
    let mut tx = store.tx();
    let list = tx.create();
    tx.set_children(NodeId::ROOT, &[list]);
    tx.edit::<Accessibility>(list).role(Some(AriaRole::List)).ordered(true);
    tx.edit::<Typography>(list).list_style_type(ListStyleType::Decimal);

    // Item 0: empty TextContent("") with padding_top = 10 -> marker must sit at y = top (10), never negative.
    let [li_empty, mk_empty, txt_empty] = [(); 3].map(|_| tx.create());
    tx.set_children(li_empty, &[mk_empty, txt_empty]);
    tx.edit::<Accessibility>(li_empty).role(Some(AriaRole::ListItem));
    tx.edit::<Layout>(li_empty).padding_top(Length::points(10.0));
    tx.edit::<TextContent>(mk_empty).generated(GeneratedText::ListMarker);
    tx.edit::<Accessibility>(mk_empty).hidden(true);
    tx.edit::<Typography>(mk_empty).font_size(16.0);
    tx.edit::<TextContent>(txt_empty).text("");

    // Item 1: wrapped multi-line paragraph containing an inline-block badge placeholder.
    let [li_ph, mk_ph, para, span_a, badge, span_b] = [(); 6].map(|_| tx.create());
    tx.set_children(li_ph, &[mk_ph, para]);
    tx.set_children(para, &[span_a, badge, span_b]);
    tx.edit::<Accessibility>(li_ph).role(Some(AriaRole::ListItem));
    tx.edit::<Layout>(li_ph).width(Length::points(120.0));
    tx.edit::<TextContent>(mk_ph).generated(GeneratedText::ListMarker);
    tx.edit::<Accessibility>(mk_ph).hidden(true);
    tx.edit::<Typography>(mk_ph).font_size(16.0);
    tx.edit::<Layout>(span_a).display(Display::Inline);
    tx.edit::<TextContent>(span_a).text("Lead ");
    tx.edit::<Typography>(span_a).font_size(16.0);
    tx.edit::<Layout>(badge)
        .display(Display::InlineBlock)
        .width(Length::points(24.0))
        .height(Length::points(16.0));
    tx.edit::<Layout>(span_b).display(Display::Inline);
    tx.edit::<TextContent>(span_b).text(" wrapped across multiple lines in a narrow column");
    tx.edit::<Typography>(span_b).font_size(16.0);

    tx.set_children(list, &[li_empty, li_ph]);
    tx.commit_into(&mut changes);

    frame(&mut layout, &store, &changes);

    let li_empty_rect = layout.layout_of(li_empty).unwrap();
    let mk_empty_rect = layout.layout_of(mk_empty).unwrap();
    assert!(
        (mk_empty_rect.y - (li_empty_rect.y + 10.0)).abs() <= 1.0,
        "empty item outside marker should sit at padding_top, not negative: {mk_empty_rect:?} vs {li_empty_rect:?}"
    );

    let para_rect = layout.layout_of(para).unwrap();
    let mk_ph_rect = layout.layout_of(mk_ph).unwrap();
    let baseline16 = HeuristicTextMeasurer.measure_metrics("Ag", &TextStyle::sized(16.0), None).first_baseline;
    assert!(para_rect.height > 50.0, "expected multi-line wrapped placeholder paragraph: {para_rect:?}");
    let mk_base = mk_ph_rect.y + baseline16;
    let line1_base = para_rect.y + baseline16;
    assert!(
        (mk_base - line1_base).abs() <= 2.0,
        "placeholder paragraph outside marker should align to line 1 baseline ({line1_base}), got {mk_base} (mk={mk_ph_rect:?}, para={para_rect:?})"
    );
}

#[test]
fn container_query_hidden_list_items_renumber_contiguously_and_relayout_zero_alloc() {
    use nativeview_tables::{ContainerQuery, StylePatchExt};
    use nativeview_tables::rules::{RulePredicate, StyleRule, StyleRules};
    use nativeview_tables::tables::{ContainerType, Responsive};

    // 1. `@container (max-width: 240px)` hiding item 1 renumbers items 0 & 2 -> "1. ", "2. ".
    let (mut store, mut changes, mut layout) = (NodeStore::new(), ChangeSet::default(), TaffyStoreLayout::new());
    let mut tx = store.tx();
    let host = tx.create();
    let list = tx.create();
    tx.set_children(NodeId::ROOT, &[host]);
    tx.set_children(host, &[list]);
    tx.edit::<Layout>(host)
        .container_type(ContainerType::InlineSize)
        .width(Length::points(360.0));
    tx.edit::<Accessibility>(list).role(Some(AriaRole::List)).ordered(true);
    tx.edit::<Typography>(list).list_style_type(ListStyleType::Decimal);
    tx.edit::<Layout>(list).padding_left(Length::points(36.0));
    let (items, markers): (Vec<_>, Vec<_>) = (0..3).map(|i| item(&mut tx, &format!("Row {i}"))).unzip();
    tx.set_children(list, &items);
    let cq_hide = StyleRules::new(vec![StyleRule::new(
        RulePredicate::container(ContainerQuery::max_width(240)),
        nativeview_store::RowPatch::new().display(Display::None),
    )]);
    tx.edit::<Responsive>(items[1]).style_rules(Some(&cq_hide));
    tx.commit_into(&mut changes);

    frame(&mut layout, &store, &changes);
    assert_eq!(texts(&layout, &store, &markers), ["1. ", "2. ", "3. "]);

    // Shrink container below 240px -> item 1 hides via @container, items 0 & 2 count as 1., 2.
    let mut tx = store.tx();
    tx.edit::<Layout>(host).width(Length::points(200.0));
    tx.commit_into(&mut changes);
    frame(&mut layout, &store, &changes);
    assert_eq!(texts(&layout, &store, &[markers[0], markers[2]]), ["1. ", "2. "]);

    // 2. Steady-state re-layout of a 100-item outside-marker list stays 0-alloc on `flex1d`.
    let (mut store2, mut changes2, mut layout2) = (NodeStore::new(), ChangeSet::default(), TaffyStoreLayout::new());
    let l = build(&mut store2, &mut changes2, ListStyleType::Decimal, 100);
    frame(&mut layout2, &store2, &changes2);
    // Warm steady-state scratch buffers across width edits.
    for w in [280.0f32, 320.0, 290.0] {
        let mut tx = store2.tx();
        tx.edit::<Layout>(l.list).width(Length::points(w));
        tx.commit_into(&mut changes2);
        frame(&mut layout2, &store2, &changes2);
    }
    let (_, allocs) = count_allocs(|| {
        for f in 0..10 {
            let mut tx = store2.tx();
            tx.edit::<Layout>(l.list).width(Length::points(260.0 + (f % 5) as f32 * 12.0));
            tx.commit_into(&mut changes2);
            layout2.sync_changes(&store2, &changes2);
            assert!(layout2.compute_layout(&store2, NodeId::ROOT, VP));
        }
    });
    assert_eq!(allocs, 0, "100-item outside-marker list steady-state relayout must allocate 0 times");
}
