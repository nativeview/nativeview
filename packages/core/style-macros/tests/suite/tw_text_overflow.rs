//! `tw!` truncation utilities: `line-clamp-<n>|[<n>]|none`, `text-ellipsis|clip`,
//! `text-overflow-[<token>]` (quotes optional, `_` = space), `truncate`, responsive / state
//! patches (strings stay out of them), and the store roundtrip incl. clearing dropped fields.

use std::num::NonZeroU16;

use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_style::{tw, StyleEnv, ThemeValues, TypedStyle};
use nativeview_tables::tables::{
    register_core_tables, Overflow, TextOverflow, Typography, WhiteSpace,
};

fn resolve(spec: nativeview_style::StyleSpec) -> TypedStyle {
    spec.resolve(&ThemeValues::light(), &StyleEnv::default())
}

fn ext(spec: nativeview_style::StyleSpec) -> nativeview_style::TextExt {
    resolve(spec).text_ext_value().expect("text ext").clone()
}

#[test]
fn clamp_and_overflow_utilities() {
    assert_eq!(ext(tw!("line-clamp-3")).max_lines, Some(NonZeroU16::new(3)));
    assert_eq!(ext(tw!("line-clamp-[12]")).max_lines, Some(NonZeroU16::new(12)));
    assert_eq!(ext(tw!("line-clamp-none")).max_lines, Some(None));
    assert_eq!(ext(tw!("text-ellipsis")).text_overflow, Some(TextOverflow::Ellipsis));
    assert_eq!(ext(tw!("text-clip")).text_overflow, Some(TextOverflow::Clip));
    for (spec, token) in [
        (tw!("text-overflow-[…more]"), "…more"),
        (tw!("text-overflow-[…_more]"), "… more"),
        (tw!(r#"text-overflow-["…_read_more"]"#), "… read more"),
        (tw!("text-overflow-['›']"), "›"),
        (tw!(r"text-overflow-[a\_b]"), "a_b"),
        (tw!("text-overflow-[]"), ""),
    ] {
        let e = ext(spec);
        assert_eq!(e.text_overflow, Some(TextOverflow::Token));
        assert_eq!(e.text_overflow_token.as_deref(), Some(token));
    }
    // The last overflow utility wins.
    let e = ext(tw!("text-overflow-[›] text-clip"));
    assert_eq!(e.text_overflow, Some(TextOverflow::Clip));
}

#[test]
fn truncate_is_a_one_line_ellipsis_clamp() {
    let s = resolve(tw!("truncate"));
    assert_eq!(s.white_space, Some(WhiteSpace::NoWrap));
    let e = s.text_ext_value().unwrap();
    assert_eq!(e.max_lines, Some(NonZeroU16::new(1)));
    assert_eq!(e.text_overflow, Some(TextOverflow::Ellipsis));
    // A later token keeps the one-line clamp.
    let e = ext(tw!("truncate text-overflow-[…more]"));
    assert_eq!((e.max_lines, e.text_overflow), (Some(NonZeroU16::new(1)), Some(TextOverflow::Token)));
    let _ = Overflow::Hidden;
}

#[test]
fn clamp_mode_and_tokens_travel_in_patches() {
    let s = resolve(tw!("line-clamp-2 md:line-clamp-4 hover:text-clip hover:text-overflow-[…_more]"));
    let rules = s.style_rules();
    assert_eq!(rules.len(), 2);
    let hover = rules
        .iter()
        .find(|r| r.predicate.state.self_mask == nativeview_tables::interaction::InteractionState::HOVER)
        .expect("hover rule");
    assert_eq!(
        hover.patch.text_overflow_token.as_deref(),
        Some("… more")
    );
}

#[test]
fn clamp_and_token_round_trip_through_the_store_and_clear_when_dropped() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let full = resolve(tw!("line-clamp-2 text-overflow-[…_more]"));
    let node = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        full.apply_initial_to_tx(&mut tx, n, None);
        tx.commit_into(&mut changes);
        n
    };
    let t = store.row::<Typography>(node);
    assert_eq!(t.max_lines(), NonZeroU16::new(2));
    assert_eq!(t.text_overflow(), TextOverflow::Token);
    assert_eq!(store.text_res(t.text_overflow_token()), "… more");

    let next = resolve(tw!("text-clip"));
    let mut tx = store.tx();
    full.clear_diff_from(Some(&next), &mut tx, node, None);
    next.apply_to_tx_with_prev(Some(&full), &mut tx, node, None);
    tx.commit_into(&mut changes);
    let t = store.row::<Typography>(node);
    assert_eq!(t.text_overflow(), TextOverflow::Clip);
    assert!(!t.is_max_lines_explicit());
    assert!(!t.is_text_overflow_token_explicit());
}
