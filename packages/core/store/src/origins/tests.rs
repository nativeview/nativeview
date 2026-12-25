use core::panic::Location;
use std::sync::Arc;

use super::{enter, writer, ApplyAlone, OriginResolver, Place, StyleWrite, ValueOrigin, Writer};
use crate::inspect::{OverrideLedger, OverrideValue};
use crate::{
    ChangeSet, NodeId, NodeStore, NvTable, Rgba, SemanticColorBindings, SemanticColorSlot, Str,
    Transaction, SEMANTIC_COLOR_COUNT,
};

#[allow(dead_code)]
#[derive(NvTable)]
#[nv_table(name = "test.origins_box", storage = "dense")]
struct Box2 {
    #[effect(layout)]
    width: f32,
    #[effect(layout)]
    height: f32,
    /// Shares a word with `clip`.
    #[effect(paint)]
    round: bool,
    #[effect(paint)]
    clip: bool,
    #[effect(paint)]
    depth: Option<f32>,
    #[effect(measure)]
    label: Str,
}

#[allow(dead_code)]
#[derive(NvTable)]
#[nv_table(name = "test.origins_scroll", storage = "sparse")]
struct ScrollBox {
    #[effect(layout)]
    bar: f32,
}

#[allow(dead_code)]
#[derive(NvTable)]
#[nv_table(name = "nv.visual", storage = "dense")]
struct Paint {
    #[effect(paint)]
    background: Rgba,
}

#[track_caller]
fn here() -> Place {
    Location::caller()
}

fn store_with_node() -> (NodeStore, NodeId) {
    let mut store = NodeStore::new();
    let node = store.tx().create();
    (store, node)
}

fn origin(store: &NodeStore, node: NodeId, field: &str) -> Option<ValueOrigin> {
    OriginResolver::default().value(store, node, Box2::DESC.key, field)
}

fn place(store: &NodeStore, node: NodeId, field: &str) -> Option<Place> {
    origin(store, node, field).map(|o| o.place)
}

/// A style write that runs a function.
struct Run(fn(&mut Transaction<'_>, NodeId));

impl ApplyAlone for Run {
    fn apply_alone(&self, tx: &mut Transaction<'_>, node: NodeId) {
        (self.0)(tx, node);
    }
}

#[track_caller]
fn style_write(run: fn(&mut Transaction<'_>, NodeId)) -> StyleWrite {
    StyleWrite { place: Location::caller(), alone: Arc::new(Run(run)) }
}

/// Applies `writes` the way a style does.
fn show(tx: &mut Transaction<'_>, node: NodeId, writes: &[StyleWrite]) {
    tx.add_style_writes(node, writes);
    let _style = enter(Writer::Style);
    for w in writes {
        w.alone.apply_alone(tx, node);
    }
}

#[test]
fn a_field_leads_to_the_caller_that_wrote_it() {
    let (mut store, node) = store_with_node();
    let mut tx = store.tx();
    let at = here(); tx.edit::<Box2>(node).width(4.0);
    drop(tx);
    let found = place(&store, node, "width").unwrap();
    assert_eq!((found.file(), found.line()), (at.file(), at.line()));
}

#[test]
fn a_field_nobody_wrote_has_no_place() {
    let (mut store, node) = store_with_node();
    assert_eq!(origin(&store, node, "width"), None, "no table");
    store.tx().edit::<Box2>(node).width(4.0);
    assert_eq!(origin(&store, node, "height"), None, "default");
    assert_eq!(origin(&store, node, "no_such_field"), None);
    assert_eq!(origin(&store, NodeId::NULL, "width"), None);
}

#[test]
fn the_current_writer_wins_over_the_caller() {
    let (mut store, node) = store_with_node();
    let at = here();
    {
        let _modifier = enter(Writer::At(at));
        store.tx().edit::<Box2>(node).width(4.0);
        store.tx().set(node, Box2::HEIGHT, 5.0);
    }
    assert_eq!(place(&store, node, "width"), Some(at));
    assert_eq!(place(&store, node, "height"), Some(at));
    assert_eq!(writer(), Writer::Caller, "the writer ends with its scope");
}

#[test]
fn writers_nest_and_come_back_after_a_panic() {
    let (outer, inner) = (here(), here());
    let _outer = enter(Writer::At(outer));
    let caught = std::panic::catch_unwind(|| {
        let _inner = enter(Writer::At(inner));
        assert_eq!(writer(), Writer::At(inner));
        std::panic::resume_unwind(Box::new(()));
    });
    assert!(caught.is_err());
    assert_eq!(writer(), Writer::At(outer));
}

#[test]
fn the_last_write_counts_even_when_the_value_is_the_same() {
    let (mut store, node) = store_with_node();
    let (first, second) = (here(), here());
    for at in [first, second] {
        let _w = enter(Writer::At(at));
        store.tx().edit::<Box2>(node).width(4.0).label("same");
    }
    assert_eq!(place(&store, node, "width"), Some(second));
    assert_eq!(place(&store, node, "label"), Some(second));
}

#[test]
fn fields_that_share_a_word_keep_their_own_places() {
    let (mut store, node) = store_with_node();
    let (round, clip) = (here(), here());
    {
        let _w = enter(Writer::At(round));
        store.tx().edit::<Box2>(node).round(true);
    }
    {
        let _w = enter(Writer::At(clip));
        store.tx().edit::<Box2>(node).clip(true);
    }
    assert_eq!(place(&store, node, "round"), Some(round));
    assert_eq!(place(&store, node, "clip"), Some(clip));
}

/// An edit in the source shows where nothing else was set on top of it, field by field.
#[test]
fn an_edit_changes_only_what_its_place_still_sets() {
    let (mut store, node) = store_with_node();
    let (edited, later) = (here(), here());
    let write = |store: &mut NodeStore, writer, size: f32, on: bool, label: &str| {
        let _w = enter(writer);
        store.tx().edit::<Box2>(node).width(size).height(size).round(on).clip(on).depth(Some(size)).label(label);
    };
    let read = |store: &NodeStore| {
        let row = store.row::<Box2>(node);
        (row.width(), row.height(), row.round(), row.clip(), row.depth(), row.label().to_owned())
    };
    write(&mut store, Writer::At(edited), 1.0, false, "built");
    write(&mut store, Writer::Edited(edited), 2.0, true, "edited");
    assert_eq!(read(&store), (2.0, 2.0, true, true, Some(2.0), "edited".to_owned()));
    {
        let _w = enter(Writer::At(later));
        store.tx().edit::<Box2>(node).height(9.0).clip(false).label("later");
    }
    write(&mut store, Writer::Edited(edited), 3.0, true, "again");
    assert_eq!(read(&store), (3.0, 9.0, true, false, Some(3.0), "later".to_owned()));
    assert_eq!(place(&store, node, "width"), Some(edited));
    assert_eq!(place(&store, node, "clip"), Some(later));
    // What nobody set can be set by an edit.
    let bar = |store: &NodeStore| store.row::<ScrollBox>(node).bar();
    {
        let _w = enter(Writer::Edited(edited));
        store.tx().edit::<ScrollBox>(node).bar(5.0);
    }
    assert_eq!(bar(&store), 5.0);
}

#[test]
fn a_value_in_two_words_leads_to_its_writer() {
    let (mut store, node) = store_with_node();
    let at = here();
    let _w = enter(Writer::At(at));
    store.tx().edit::<Box2>(node).depth(Some(2.0)).label("text");
    assert_eq!(place(&store, node, "depth"), Some(at));
    assert_eq!(place(&store, node, "label"), Some(at));
}

#[test]
fn a_node_leads_to_the_place_that_created_it() {
    let mut store = NodeStore::new();
    let at = here(); let plain = store.tx().create();
    assert_eq!(store.created_at(plain).map(|p| p.line()), Some(at.line()));
    let _element = enter(Writer::At(at));
    let element = store.tx().create();
    assert_eq!(store.created_at(element), Some(at));
}

#[test]
fn a_reused_node_starts_without_a_past() {
    let (mut store, node) = store_with_node();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    tx.edit::<Box2>(node).width(4.0);
    tx.append_child(NodeId::ROOT, node);
    show(&mut tx, node, &[style_write(|tx, n| { tx.edit::<Box2>(n).height(1.0); })]);
    tx.commit_into(&mut changes);
    let mut tx = store.tx();
    tx.remove(node);
    tx.commit_into(&mut changes);
    assert_eq!(store.created_at(node), None);

    let mut reused = None;
    for _ in 0..4 {
        let mut tx = store.tx();
        let next = tx.create();
        if next.node_index() == node.node_index() {
            reused = Some(next);
        }
        tx.commit_into(&mut changes);
    }
    let next = reused.expect("the slot is used again");
    assert!(store.style_writes(next).is_empty());
    assert_eq!(origin(&store, next, "width"), None);
}

#[test]
fn a_detached_table_is_forgotten() {
    let (mut store, node) = store_with_node();
    let mut tx = store.tx();
    tx.edit::<Box2>(node).width(4.0);
    tx.detach::<Box2>(node);
    tx.attach::<Box2>(node);
    drop(tx);
    assert_eq!(origin(&store, node, "width"), None);
}

#[test]
fn a_tool_override_keeps_the_place_in_the_source() {
    let (mut store, node) = store_with_node();
    let at = here();
    {
        let _w = enter(Writer::At(at));
        store.tx().edit::<Box2>(node).width(4.0);
    }
    let mut ledger = OverrideLedger::default();
    let mut tx = store.tx();
    ledger
        .apply_by_name(&mut tx, node, Box2::DESC.name, "width", &OverrideValue::F32(9.0))
        .unwrap();
    drop(tx);
    assert_eq!(store.row::<Box2>(node).width(), 9.0);
    assert_eq!(place(&store, node, "width"), Some(at));
    assert!(ledger.reset_node(&mut store.tx(), node));
    assert_eq!(place(&store, node, "width"), Some(at));
}

#[test]
fn a_style_value_leads_to_the_write_that_set_it() {
    let (mut store, node) = store_with_node();
    let width = style_write(|tx, n| { tx.edit::<Box2>(n).width(4.0); });
    let height = style_write(|tx, n| { tx.edit::<Box2>(n).height(8.0); });
    show(&mut store.tx(), node, &[width.clone(), height.clone()]);
    assert_eq!(origin(&store, node, "width"), Some(ValueOrigin { place: width.place, others: vec![] }));
    assert_eq!(origin(&store, node, "height"), Some(ValueOrigin { place: height.place, others: vec![] }));
}

#[test]
fn covered_writes_are_listed_latest_first() {
    let (mut store, node) = store_with_node();
    let writes = [
        style_write(|tx, n| { tx.edit::<Box2>(n).width(1.0); }),
        style_write(|tx, n| { tx.edit::<Box2>(n).width(2.0); }),
        style_write(|tx, n| { tx.edit::<Box2>(n).width(3.0); }),
    ];
    show(&mut store.tx(), node, &writes);
    let found = origin(&store, node, "width").unwrap();
    assert_eq!(found.place, writes[2].place);
    assert_eq!(found.others, [writes[1].place, writes[0].place]);
}

#[test]
fn a_modifier_covers_the_style() {
    let (mut store, node) = store_with_node();
    let width = style_write(|tx, n| { tx.edit::<Box2>(n).width(1.0); });
    show(&mut store.tx(), node, std::slice::from_ref(&width));
    let at = here();
    let _w = enter(Writer::At(at));
    store.tx().edit::<Box2>(node).width(5.0);
    assert_eq!(
        origin(&store, node, "width"),
        Some(ValueOrigin { place: at, others: vec![width.place] })
    );
}

#[test]
fn a_write_whose_value_is_not_shown_does_not_take_the_place() {
    // The style merged both writes and kept the first value.
    let (mut store, node) = store_with_node();
    let shown = style_write(|tx, n| { tx.edit::<Box2>(n).width(1.0); });
    let hidden = style_write(|tx, n| { tx.edit::<Box2>(n).width(2.0); });
    let mut tx = store.tx();
    tx.add_style_writes(node, &[shown.clone(), hidden.clone()]);
    {
        let _style = enter(Writer::Style);
        tx.edit::<Box2>(node).width(1.0);
    }
    drop(tx);
    let found = origin(&store, node, "width").unwrap();
    assert_eq!((found.place, found.others), (shown.place, vec![hidden.place]));
}

#[test]
fn a_style_that_is_gone_leaves_no_place() {
    let (mut store, node) = store_with_node();
    let base = style_write(|tx, n| { tx.edit::<Box2>(n).width(1.0); });
    let old = style_write(|tx, n| { tx.edit::<Box2>(n).height(1.0); });
    let mut tx = store.tx();
    show(&mut tx, node, std::slice::from_ref(&base));
    show(&mut tx, node, std::slice::from_ref(&old));
    tx.remove_style_writes(node, std::slice::from_ref(&old));
    {
        let _style = enter(Writer::Style);
        tx.edit::<Box2>(node).height(0.0);
    }
    drop(tx);
    assert_eq!(origin(&store, node, "height"), None);
    assert_eq!(place(&store, node, "width"), Some(base.place), "the other style stays");
}

#[test]
fn a_style_applied_again_is_listed_once() {
    let (mut store, node) = store_with_node();
    let write = style_write(|tx, n| { tx.edit::<Box2>(n).width(1.0); });
    for _ in 0..3 {
        show(&mut store.tx(), node, std::slice::from_ref(&write));
    }
    assert_eq!(store.style_writes(node).len(), 1);
}

#[test]
fn a_write_that_needs_another_table_is_found() {
    let (mut store, node) = store_with_node();
    let bar = style_write(|tx, n| {
        if tx.store().has::<ScrollBox>(n) {
            tx.edit::<ScrollBox>(n).bar(3.0);
        }
    });
    let mut resolver = OriginResolver::default();
    let mut tx = store.tx();
    tx.edit::<Box2>(node).width(1.0);
    show(&mut tx, node, std::slice::from_ref(&bar));
    drop(tx);
    assert_eq!(resolver.value(&store, node, ScrollBox::DESC.key, "bar"), None);
    let mut tx = store.tx();
    tx.attach::<ScrollBox>(node);
    show(&mut tx, node, std::slice::from_ref(&bar));
    drop(tx);
    let found = resolver.value(&store, node, ScrollBox::DESC.key, "bar");
    assert_eq!(found.map(|o| o.place), Some(bar.place), "the resolver does not keep the old answer");
}

#[test]
fn a_theme_color_is_compared_in_the_theme_that_is_active() {
    let (mut store, node) = store_with_node();
    let theme = |rgb: u8| [nativeview_abi::ColorRgba::rgb(rgb, rgb, rgb); SEMANTIC_COLOR_COUNT];
    let token = style_write(|tx, n| {
        tx.set_semantic_colors(
            n,
            SemanticColorBindings { background: SemanticColorSlot::role(0), ..SemanticColorBindings::EMPTY },
        );
        let color = tx.store().resolve_semantic_color(n, SemanticColorSlot::role(0));
        tx.edit::<Paint>(n).background(color.map_or(Rgba::rgb(1, 1, 1), Rgba::from));
    });
    let literal = style_write(|tx, n| { tx.edit::<Paint>(n).background(Rgba::rgb(9, 9, 9)); });
    let mut tx = store.tx();
    let palette = tx.set_root_token_palette(theme(9));
    show(&mut tx, node, &[literal.clone(), token.clone()]);
    drop(tx);
    let mut resolver = OriginResolver::default();
    // The row keeps the color of the first theme, which is also that of the literal.
    for rgb in [9, 200, 9] {
        store.tx().update_token_palette(palette, theme(rgb));
        let found = resolver.value(&store, node, Paint::DESC.key, "background").unwrap();
        assert_eq!((found.place, found.others), (token.place, vec![literal.place]), "theme {rgb}");
    }
}

#[test]
fn code_that_runs_again_replaces_its_style() {
    let (mut store, node) = store_with_node();
    let wide = style_write(|tx, n| { tx.edit::<Box2>(n).width(3.0); });
    let round = |tx: &mut Transaction<'_>, n: NodeId| { tx.edit::<Box2>(n).round(true); };
    let at = here();
    for _ in 0..50 {
        // The same line, a new style each time.
        let again = [wide.clone(), StyleWrite { place: at, alone: Arc::new(Run(round)) }];
        show(&mut store.tx(), node, &again);
    }
    assert_eq!(store.style_writes(node).len(), 2);
    assert_eq!(place(&store, node, "width"), Some(wide.place));
    assert_eq!(place(&store, node, "round"), Some(at));
}

#[test]
fn bits_that_are_written_again_leave_nothing_behind() {
    let (mut store, node) = store_with_node();
    let mut tx = store.tx();
    for i in 0..100 {
        // Two fields in one word, one after the other and together.
        tx.edit::<Box2>(node).round(i % 2 == 0);
        tx.edit::<Box2>(node).clip(i % 3 == 0);
        tx.edit::<Box2>(node).round(i % 2 == 1).clip(i % 3 == 1);
    }
    drop(tx);
    let fields = &store.origins.get(node).unwrap().fields;
    assert!(fields.len() <= 2, "{fields:?}");
    assert!(fields.iter().enumerate().all(|(i, a)| {
        fields[i + 1..].iter().all(|b| (a.slot, a.word) != (b.slot, b.word) || a.mask & b.mask == 0)
    }));
}

#[test]
fn code_of_a_component_writes_for_its_caller() {
    let (mut store, node) = store_with_node();
    let component = here();
    let mut tx = store.tx();
    {
        let _component = enter(Writer::Component(component));
        tx.edit::<Box2>(node).width(2.0);
    }
    drop(tx);
    let width = place(&store, node, "width").unwrap();
    assert_eq!((width.file(), width.line()), (file!(), line!() - 4));
}
