//! `filter` / `backdrop-filter` from `Visual` filter lists: base declarations, hover rules that
//! extend or clear the base list, and `none`.

use nativeview_backend_web::WebBackend;
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, NodeId, NodeStore, ResourceId, Rgba, RowPatch};
use nativeview_tables::filter::{Filter, FilterList, FilterListRes};
use nativeview_tables::rules::{StyleRule, StyleRules};
use nativeview_tables::tables::{register_core_tables, Responsive, Visual};
use nativeview_tables::InteractionState;

fn ssr_css(setup: impl FnOnce(&mut nativeview_store::Transaction<'_>) -> NodeId) -> String {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let n = setup(&mut tx);
    tx.set_children(NodeId::ROOT, &[n]);
    tx.commit_into(&mut changes);
    let mut web = WebBackend::new();
    web.commit(&store, &changes).expect("web commit");
    web.render_ssr(&store).style_css
}

fn hover_filter(tx: &mut nativeview_store::Transaction<'_>, node: NodeId, list: Option<FilterList>) {
    tx.with_temp_resources(|scope| {
        let mut patch = RowPatch::new();
        let id = match list {
            Some(l) if !l.is_empty() => scope.intern(&FilterListRes(l)),
            _ => ResourceId::NONE,
        };
        patch.set_res_id(Visual::FILTER, id);
        scope.tx().edit::<Responsive>(node).style_rules(Some(&StyleRules::new(vec![
            StyleRule::state(InteractionState::HOVER, patch),
        ])));
    });
}

#[test]
fn base_and_hover_filters() {
    let css = ssr_css(|tx| {
        let n = tx.create();
        tx.edit::<Visual>(n)
            .filter(Some(&FilterListRes(FilterList::from([Filter::Blur(8.0)]))))
            .backdrop_filter(Some(&FilterListRes(FilterList::from([Filter::Blur(16.0), Filter::Saturate(1.8)]))));
        hover_filter(tx, n, Some(FilterList::from([Filter::Blur(8.0), Filter::Grayscale(1.0)])));
        n
    });
    assert!(css.contains("filter:blur(8px);"), "{css}");
    assert!(css.contains("backdrop-filter:blur(16px) saturate(1.8);-webkit-backdrop-filter:blur(16px) saturate(1.8);"), "{css}");
    assert!(css.contains(":hover{") || css.contains(":hover"), "{css}");
    assert!(css.contains("filter:blur(8px) grayscale(1);"), "{css}");
}

#[test]
fn hover_none_resets_the_base() {
    let css = ssr_css(|tx| {
        let n = tx.create();
        tx.edit::<Visual>(n).filter(Some(&FilterListRes(FilterList::from([
            Filter::DropShadow { x: 0.0, y: 4.0, blur: 6.0, spread: 0.0, color: Rgba::new(0, 0, 0, 128) },
        ]))));
        hover_filter(tx, n, None);
        n
    });
    assert!(css.contains("filter:drop-shadow(0 4px 6px rgba(0,0,0,"), "{css}");
    assert!(css.contains("filter:none;"), "{css}");
}

#[test]
fn nodes_without_filters_emit_nothing() {
    let css = ssr_css(|tx| {
        let n = tx.create();
        tx.edit::<Visual>(n).opacity(0.5);
        n
    });
    assert!(!css.contains("filter"), "{css}");
}
