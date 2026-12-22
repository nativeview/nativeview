//! End-to-end `NV02` wire-boundary test proving `TokenTable` replication (`Op::SyncTokens`)
//! makes `WordOpKind::SemanticColor` in `StyleRules` (`checked:bg-primary`,
//! `peer-checked/chk:bg-primary`, `has-[:checked]:border-primary`, `data-[state=open]:bg-accent`)
//! and `ScopedTheme` palettes publish exact resolved colors into `NvSceneView`.

use nativeview_abi::ColorRgba;
use nativeview_engine::Viewport;
use nativeview_store::wire::WireEncoder;
use nativeview_store::{
    ChangeSet, Length, NodeId, NodeStore, Rgba, RowPatch, SemanticColorSlot, TokenPaletteId,
    SEMANTIC_COLOR_COUNT,
};
use nativeview_tables::interaction::InteractionState;
use nativeview_tables::rules::{
    AttrMatch, HasChildPredicate, NodeSelectors, RulePredicate, StyleRule, StyleRules,
    TargetStateMatch,
};
use nativeview_tables::tables::{Accessibility, AriaTriState, Interaction, Layout, Responsive, Visual};
use nv_runtime::RuntimeBuilder;

use super::semantic_tokens::read_table_words;

const SLOT_PRIMARY: SemanticColorSlot = SemanticColorSlot::role(0);
const SLOT_ACCENT: SemanticColorSlot = SemanticColorSlot::role(1);

fn palette_with(primary: ColorRgba, accent: ColorRgba) -> [ColorRgba; SEMANTIC_COLOR_COUNT] {
    let mut cols = [ColorRgba::TRANSPARENT; SEMANTIC_COLOR_COUNT];
    cols[0] = primary;
    cols[1] = accent;
    cols
}

#[test]
fn nv02_wire_roundtrip_resolves_semantic_style_rules_and_scoped_palettes() {
    let root_primary = ColorRgba::rgb(37, 99, 235);
    let root_accent = ColorRgba::rgb(224, 242, 254);
    let scoped_primary = ColorRgba::rgb(6, 182, 212);

    let mut src = NodeStore::new();
    let mut enc = WireEncoder::default();
    let mut wire = Vec::new();
    let mut changes = ChangeSet::default();

    let (chk, peer_target, container, data_node, scoped_node) = {
        let mut tx = src.tx();
        tx.set_root_token_palette(palette_with(root_primary, root_accent));

        let container = tx.create();
        let chk = tx.create();
        let peer_target = tx.create();
        let data_node = tx.create();
        let scoped_anchor = tx.create();
        let scoped_node = tx.create();

        tx.set_children(NodeId::ROOT, &[container, data_node, scoped_anchor]);
        tx.set_children(container, &[chk, peer_target]);
        tx.set_children(scoped_anchor, &[scoped_node]);

        for &n in &[container, chk, peer_target, data_node, scoped_anchor, scoped_node] {
            tx.edit::<Layout>(n)
                .width(Length::points(100.0))
                .height(Length::points(40.0));
        }

        // `chk`: checked:bg-primary + named peer `chk`.
        let mut p_primary_bg = RowPatch::new();
        p_primary_bg.set_semantic_color(Visual::BACKGROUND, SLOT_PRIMARY);
        let chk_rules = StyleRules::new(vec![StyleRule::new(
            RulePredicate::state(InteractionState::CHECKED),
            p_primary_bg.clone(),
        )]);
        tx.edit::<Visual>(chk).background(Rgba::rgb(255, 255, 255));
        tx.edit::<Interaction>(chk).is_peer(true);
        tx.edit::<Responsive>(chk)
            .selector_meta(Some(&NodeSelectors::new().with_peer_name("chk")))
            .style_rules(Some(&chk_rules));

        // `peer_target`: peer-checked/chk:bg-primary.
        let peer_rules = StyleRules::new(vec![StyleRule::new(
            RulePredicate::state(InteractionState::NONE)
                .with_peer(TargetStateMatch::named("chk", InteractionState::CHECKED)),
            p_primary_bg.clone(),
        )]);
        tx.edit::<Visual>(peer_target).background(Rgba::rgb(240, 240, 240));
        tx.edit::<Responsive>(peer_target).style_rules(Some(&peer_rules));

        // `container`: has-[:checked]:border-primary.
        let mut p_primary_border = RowPatch::new();
        p_primary_border.set_semantic_color(Visual::BORDER_COLOR, SLOT_PRIMARY);
        let has_rules = StyleRules::new(vec![StyleRule::new(
            RulePredicate::state(InteractionState::NONE)
                .with_has_child(HasChildPredicate::state(InteractionState::CHECKED, false)),
            p_primary_border,
        )]);
        tx.edit::<Visual>(container).border_color(Rgba::rgb(200, 200, 200));
        tx.edit::<Responsive>(container).style_rules(Some(&has_rules));

        // `data_node`: data-[state=open]:bg-accent.
        let mut p_accent_bg = RowPatch::new();
        p_accent_bg.set_semantic_color(Visual::BACKGROUND, SLOT_ACCENT);
        let data_rules = StyleRules::new(vec![StyleRule::new(
            RulePredicate::state(InteractionState::NONE)
                .with_attr(AttrMatch::equals("state", "open")),
            p_accent_bg,
        )]);
        tx.edit::<Visual>(data_node).background(Rgba::rgb(255, 255, 255));
        tx.edit::<Responsive>(data_node)
            .selector_meta(Some(&NodeSelectors::new().with_data_attr("state", "closed")))
            .style_rules(Some(&data_rules));

        // `scoped_anchor` -> `scoped_node`: ScopedTheme cyan primary via `checked:bg-primary`.
        let pid = tx.alloc_scoped_token_palette(
            Some(TokenPaletteId::ROOT),
            Some("dark-cyan"),
            palette_with(scoped_primary, root_accent),
        );
        tx.bind_node_token_palette(scoped_anchor, pid);
        tx.edit::<Visual>(scoped_node).background(Rgba::rgb(0, 0, 0));
        tx.edit::<Accessibility>(scoped_node).checked(Some(AriaTriState::True));
        tx.edit::<Responsive>(scoped_node).style_rules(Some(&chk_rules));

        tx.commit_into(&mut changes);
        (chk, peer_target, container, data_node, scoped_node)
    };

    // Frame 1 over NV02 wire -> runtime replica.
    enc.encode(&src, &changes, &mut wire);
    let mut rt = RuntimeBuilder::new()
        .viewport(Viewport {
            width: 400.0,
            height: 400.0,
            scale_factor: 1.0,
        })
        .build();
    rt.submit_nv02(&wire).expect("submit frame 1");

    {
        let g = rt.acquire_scene().expect("scene 1");
        let v = g.view();
        assert_eq!(
            Visual::BACKGROUND.get(read_table_words::<Visual>(v, chk).unwrap()),
            Rgba::rgb(255, 255, 255)
        );
        assert_eq!(
            Visual::BACKGROUND.get(read_table_words::<Visual>(v, scoped_node).unwrap()),
            Rgba::from(scoped_primary),
            "scoped palette must replicate across NV02 wire and resolve StyleRules semantic colors"
        );
    }

    // Frame 2: toggle `chk` to checked and `data_node` to `data-state="open"` over NV02 delta!
    {
        let mut tx = src.tx();
        tx.edit::<Accessibility>(chk).checked(Some(AriaTriState::True));
        tx.edit::<Responsive>(data_node)
            .selector_meta(Some(&NodeSelectors::new().with_data_attr("state", "open")));
        tx.commit_into(&mut changes);
    }
    wire.clear();
    enc.encode(&src, &changes, &mut wire);
    rt.submit_nv02(&wire).expect("submit frame 2");

    {
        let g = rt.acquire_scene().expect("scene 2");
        let v = g.view();
        assert_eq!(
            Visual::BACKGROUND.get(read_table_words::<Visual>(v, chk).unwrap()),
            Rgba::from(root_primary),
            "checked:bg-primary must resolve across NV02 wire"
        );
        assert_eq!(
            Visual::BACKGROUND.get(read_table_words::<Visual>(v, peer_target).unwrap()),
            Rgba::from(root_primary),
            "peer-checked/chk:bg-primary must resolve across NV02 wire"
        );
        assert_eq!(
            Visual::BORDER_COLOR.get(read_table_words::<Visual>(v, container).unwrap()),
            Rgba::from(root_primary),
            "has-[:checked]:border-primary must resolve across NV02 wire"
        );
        assert_eq!(
            Visual::BACKGROUND.get(read_table_words::<Visual>(v, data_node).unwrap()),
            Rgba::from(root_accent),
            "data-[state=open]:bg-accent must resolve across NV02 wire"
        );
    }
}
