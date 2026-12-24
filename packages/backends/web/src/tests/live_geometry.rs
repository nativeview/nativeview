//! Live documents keep the box geometry of absolutely positioned nodes inline
//! ([`crate::StyleSheetCache::live`]), so virtualized cells share one structural rule.

use nativeview_abi::ColorRgba;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::interaction::InteractionState;
use nativeview_tables::rules::{RulePredicate, StyleRule, StyleRules};
use nativeview_tables::tables::{Layout, Overlay, OverlayFlags, Position, Responsive, Visual, register_core_tables};
use nativeview_tables::{RowPatch, StylePatchExt};

use crate::table_system::WebTableRegistry;
use crate::stylesheet::AppliedStyle;
use crate::{CssClassNaming, StyleSheetCache};

struct Doc {
    store: NodeStore,
    changes: ChangeSet,
    registry: WebTableRegistry,
}

impl Doc {
    fn new() -> Self {
        register_core_tables();
        Self { store: NodeStore::new(), changes: ChangeSet::default(), registry: WebTableRegistry::new() }
    }

    /// Mounts a cell the way `VirtualGrid2D` does.
    fn cell(&mut self, top: f32, left: f32) -> NodeId {
        let mut tx = self.store.tx();
        let cell = tx.create();
        tx.edit::<Layout>(cell)
            .position(Position::Absolute)
            .inset_top(Length::points(top))
            .inset_left(Length::points(left))
            .width(Length::points(104.0))
            .height(Length::points(34.0));
        tx.edit::<Visual>(cell).background(ColorRgba::rgb(0, 17, 34).into());
        tx.commit_into(&mut self.changes);
        cell
    }

    fn edit(&mut self, f: impl FnOnce(&mut nativeview_store::Transaction<'_>)) {
        let mut tx = self.store.tx();
        f(&mut tx);
        tx.commit_into(&mut self.changes);
    }

    fn resolve(&self, sheet: &mut StyleSheetCache, id: NodeId) -> std::rc::Rc<AppliedStyle> {
        sheet.resolve_node(&self.store, id, &self.registry)
    }
}

#[test]
fn cells_at_unique_positions_share_one_rule() {
    for naming in [CssClassNaming::Readable, CssClassNaming::Compact] {
        let mut doc = Doc::new();
        let mut sheet = StyleSheetCache::live().with_class_naming(naming);
        let first = doc.cell(0.0, 0.0);
        let shared = doc.resolve(&mut sheet, first).classes.clone();
        // Every scroll step mounts fresh nodes at new places; scrolling back revisits them.
        for step in (0..200).chain((0..200).rev()) {
            let cell = doc.cell(34.0 * step as f32, 104.0 * (step % 7) as f32);
            let style = doc.resolve(&mut sheet, cell);
            assert_eq!(style.classes, shared, "only the geometry differs between cells");
            assert!(style.inline_fallback.starts_with("width:104px;height:34px;"), "{}", style.inline_fallback);
            assert!(style.inline_fallback.contains("top:") && style.inline_fallback.contains("left:"));
            assert!(!style.inline_fallback.contains("background"), "{}", style.inline_fallback);
            doc.edit(|tx| tx.remove(cell));
        }
        assert_eq!(sheet.rule_count(), 1);
    }
}

/// The layer and spacer of `ScrollEdge::Hold` change with every placed row.
#[test]
fn a_sticky_box_keeps_its_class_while_its_size_and_insets_change() {
    let mut doc = Doc::new();
    let mut sheet = StyleSheetCache::live();
    let layer = doc.cell(0.0, 0.0);
    doc.edit(|tx| {
        tx.edit::<Layout>(layer).position(Position::Sticky);
    });
    let class = doc.resolve(&mut sheet, layer).classes.clone();
    for step in 1..100 {
        doc.edit(|tx| {
            tx.edit::<Layout>(layer)
                .height(Length::points(400.0 + step as f32))
                .inset_top(Length::points(-(step as f32)))
                .inset_bottom(Length::points(-(step as f32)));
        });
        let style = doc.resolve(&mut sheet, layer);
        assert_eq!(style.classes, class);
        assert!(style.inline_fallback.contains(&format!("top:-{step}px")), "{}", style.inline_fallback);
        assert!(style.inline_fallback.contains(&format!("bottom:-{step}px")), "{}", style.inline_fallback);
    }
    assert_eq!(sheet.rule_count(), 1);
}

#[test]
fn a_moving_node_keeps_its_class() {
    let mut doc = Doc::new();
    let mut sheet = StyleSheetCache::live();
    let cell = doc.cell(0.0, 0.0);
    let class = doc.resolve(&mut sheet, cell).classes.clone();
    for step in 1..100 {
        doc.edit(|tx| {
            tx.edit::<Layout>(cell).inset_top(Length::points(step as f32));
        });
        let style = doc.resolve(&mut sheet, cell);
        assert_eq!(style.classes, class);
        assert!(style.inline_fallback.contains(&format!("top:{step}px;")), "{}", style.inline_fallback);
    }
    assert_eq!(sheet.rule_count(), 1);
}

#[test]
fn geometry_another_rule_can_set_stays_in_the_class() {
    let mut doc = Doc::new();
    let mut sheet = StyleSheetCache::live();
    let hovered = doc.cell(1.0, 0.0);
    let overlay = doc.cell(2.0, 0.0);
    let in_flow = doc.cell(3.0, 0.0);
    doc.edit(|tx| {
        tx.edit::<Responsive>(hovered).style_rules(Some(&StyleRules::new(vec![StyleRule::new(
            RulePredicate::state(InteractionState::HOVER),
            RowPatch::new().width_px(200.0),
        )])));
        tx.edit::<Overlay>(overlay).options(OverlayFlags::OPEN);
        tx.edit::<Layout>(in_flow).position(Position::Relative);
    });
    for id in [hovered, overlay, in_flow] {
        let style = doc.resolve(&mut sheet, id);
        assert!(style.inline_fallback.is_empty(), "{}", style.inline_fallback);
    }
}

#[test]
fn serialized_documents_have_no_inline_geometry() {
    let mut doc = Doc::new();
    let mut sheet = StyleSheetCache::new();
    for i in 0..5 {
        let cell = doc.cell(34.0 * i as f32, 0.0);
        assert!(doc.resolve(&mut sheet, cell).inline_fallback.is_empty());
    }
    assert_eq!(sheet.rule_count(), 5);
}

#[test]
fn hydrated_nodes_keep_their_ssr_class_and_new_cells_do_not_add_one() {
    let mut doc = Doc::new();
    let hydrated = doc.cell(68.0, 0.0);
    let ssr = doc.resolve(&mut StyleSheetCache::new(), hydrated);
    let mut sheet = StyleSheetCache::live();
    sheet.seed_ssr_hashes(ssr.classes.split_ascii_whitespace());
    let seeded = sheet.rule_count();
    let live = doc.resolve(&mut sheet, hydrated);
    assert_eq!((&live.classes, live.inline_fallback.as_str()), (&ssr.classes, ""));
    assert_eq!(sheet.rule_count(), seeded, "hydration inserts nothing");
    for i in 10..60 {
        let cell = doc.cell(34.0 * i as f32, 0.0);
        assert!(!doc.resolve(&mut sheet, cell).inline_fallback.is_empty());
    }
    assert_eq!(sheet.rule_count(), seeded + 1);
}

#[test]
fn hashes_seeded_after_a_resolve_apply_to_the_next_one() {
    let mut doc = Doc::new();
    let cell = doc.cell(68.0, 0.0);
    let ssr = doc.resolve(&mut StyleSheetCache::new(), cell);
    let mut sheet = StyleSheetCache::live();
    assert!(!doc.resolve(&mut sheet, cell).inline_fallback.is_empty());
    sheet.seed_ssr_hashes(ssr.classes.split_ascii_whitespace());
    assert_eq!(doc.resolve(&mut sheet, cell).classes, ssr.classes);
}

#[test]
fn past_the_rule_budget_cells_still_share_the_class_they_have() {
    let mut doc = Doc::new();
    let mut sheet = StyleSheetCache::live();
    let first = doc.cell(0.0, 0.0);
    let shared = doc.resolve(&mut sheet, first).classes.clone();
    let filler: Vec<String> = (0..crate::MAX_DYNAMIC_RULES).map(|i| format!("nfill{i}")).collect();
    sheet.seed_ssr_hashes(filler.iter().map(String::as_str));
    let cell = doc.cell(34.0, 104.0);
    let style = doc.resolve(&mut sheet, cell);
    assert_eq!(style.classes, shared);
    assert!(!style.inline_fallback.contains("background"));
    // A style the sheet does not know goes inline whole.
    doc.edit(|tx| {
        tx.edit::<Visual>(cell).background(ColorRgba::rgb(9, 9, 9).into());
    });
    let style = doc.resolve(&mut sheet, cell);
    assert_eq!(style.classes, "nv");
    assert!(style.inline_fallback.contains("background") && style.inline_fallback.contains("top:34px"));
}
