//! OpenType features and superscript / subscript in compiled paragraphs: every run carries its
//! inherited feature list in the paragraph's flat settings slab, and `vertical-align: super | sub`
//! resolves once in core into a smaller run size plus a baseline shift (hosts only paint them).

use nativeview_abi::{NvTextParagraphView, NvTextRun};
use nativeview_engine::Viewport;
use nativeview_layout::{
    LaidOutScene, TaffyStoreLayout, paragraph_run_features, paragraph_run_variations,
    paragraph_runs, paragraph_text_str,
};
use nativeview_store::{ChangeSet, NodeId, NodeStore, ResourceId, RowPatch, Transaction};
use nativeview_tables::font_settings::{FontFeature, FontFeatures, FontTag};
use nativeview_tables::media::MediaQuery;
use nativeview_tables::rules::{RulePredicate, StyleRule, StyleRules};
use nativeview_tables::tables::{Responsive, TextContent, Typography, VerticalAlign};
use nativeview_tables::StylePatchExt;
use nativeview_test_support::count_allocs;

const SCALE: f32 = VerticalAlign::SCRIPT_FONT_SCALE;

struct Para {
    store: NodeStore,
    scene: LaidOutScene<TaffyStoreLayout>,
    root: NodeId,
}

impl Para {
    /// A 20pt paragraph `root` built by `build`, laid out at `width`.
    fn new(width: f32, build: impl FnOnce(&mut Transaction<'_>, NodeId)) -> Self {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let root = {
            let mut tx = store.tx();
            let root = tx.create();
            tx.set_children(NodeId::ROOT, &[root]);
            tx.edit::<Typography>(root).font_size(20.0);
            build(&mut tx, root);
            tx.commit_into(&mut changes);
            root
        };
        let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
        scene.set_viewport(Viewport { width, height: 400.0, scale_factor: 1.0 });
        scene.commit_frame(&store, &changes);
        Self { store, scene, root }
    }

    fn view(&self) -> NvTextParagraphView {
        self.scene
            .paragraphs()
            .expect("paragraphs")
            .paragraph_view(&self.store, self.root)
            .expect("paragraph view")
    }

    fn edit(&mut self, f: impl FnOnce(&mut Transaction<'_>)) {
        let mut changes = ChangeSet::default();
        let mut tx = self.store.tx();
        f(&mut tx);
        tx.commit_into(&mut changes);
        self.scene.commit_frame(&self.store, &changes);
    }
}

fn features(tx: &mut Transaction<'_>, node: NodeId, list: &[FontFeature]) {
    let feats = FontFeatures::new(list.iter().copied());
    tx.with_temp_resources(|r| {
        let id = r.intern(&feats);
        r.tx().edit::<Typography>(node).font_features_id(id);
    });
}

fn tags(view: &NvTextParagraphView, run: &NvTextRun) -> Vec<(String, f32)> {
    paragraph_run_features(view, run)
        .iter()
        .map(|s| (FontTag::from_be_u32(s.tag).expect("font tag").as_str().to_owned(), s.value))
        .collect()
}

fn child(tx: &mut Transaction<'_>, parent: NodeId, text: &str) -> NodeId {
    let c = tx.create();
    let mut kids = tx.store().children(parent).to_vec();
    kids.push(c);
    tx.set_children(parent, &kids);
    tx.edit::<TextContent>(c).text(text);
    c
}

/// `£32` + superscript `.50` under a tabular-figures parent: both runs keep `tnum`, the cents
/// shrink to `20 * SCALE` and rise by `20 * SUPER_SHIFT_EM`.
#[test]
fn currency_cents_inherit_tabular_figures_and_resolve_superscript_in_core() {
    let p = Para::new(300.0, |tx, root| {
        tx.edit::<TextContent>(root).text("£32");
        features(tx, root, &[FontFeature::on(FontTag::TNUM)]);
        let cents = child(tx, root, ".50");
        tx.edit::<Typography>(cents).vertical_align(VerticalAlign::Super);
    });
    let view = p.view();
    let runs = paragraph_runs(&view);
    assert_eq!(paragraph_text_str(&view), "£32.50");
    assert_eq!(runs.len(), 2);
    assert_eq!((runs[0].font_size, runs[0].baseline_shift), (20.0, 0.0));
    assert_eq!(runs[1].font_size, 20.0 * SCALE);
    assert_eq!(runs[1].baseline_shift, 20.0 * VerticalAlign::SUPER_SHIFT_EM);
    for r in runs {
        assert_eq!(tags(&view, r), [("tnum".to_owned(), 1.0)], "features reach every run");
        assert_ne!(r.font_features, 0);
        assert!(paragraph_run_variations(&view, r).is_empty());
    }
}

#[test]
fn explicit_size_wins_scripts_nest_and_subscript_lowers() {
    let mut ids = [NodeId::NULL; 3];
    let p = Para::new(400.0, |tx, root| {
        tx.edit::<TextContent>(root).text("x");
        let sized = child(tx, root, "a");
        tx.edit::<Typography>(sized).vertical_align(VerticalAlign::Super).font_size(8.0);
        let outer = child(tx, root, "b");
        tx.edit::<Typography>(outer).vertical_align(VerticalAlign::Super);
        let inner = child(tx, outer, "c");
        tx.edit::<Typography>(inner).vertical_align(VerticalAlign::Super);
        let sub = child(tx, root, "d");
        tx.edit::<Typography>(sub).vertical_align(VerticalAlign::Sub);
        // A plain child of a superscript inherits its size and shift without re-applying them.
        let plain = child(tx, outer, "e");
        ids = [outer, inner, plain];
    });
    let view = p.view();
    let runs = paragraph_runs(&view);
    let by_text: Vec<(&str, f32, f32)> = runs
        .iter()
        .map(|r| {
            let t = &paragraph_text_str(&view)[r.text_off.as_usize()..][..r.text_len.as_usize()];
            (t, r.font_size, r.baseline_shift)
        })
        .collect();
    let shift = VerticalAlign::SUPER_SHIFT_EM;
    let (s1, s2) = (20.0 * SCALE, 20.0 * SCALE * SCALE);
    assert_eq!(
        by_text,
        [
            ("x", 20.0, 0.0),
            ("a", 8.0, 20.0 * shift),
            ("b", s1, 20.0 * shift),
            ("c", s2, 20.0 * shift + s1 * shift),
            ("e", s1, 20.0 * shift),
            ("d", s1, -20.0 * VerticalAlign::SUB_SHIFT_EM),
        ]
    );
    let _ = ids;
}

#[test]
fn a_node_with_its_own_features_replaces_the_inherited_list_and_none_resets() {
    let p = Para::new(400.0, |tx, root| {
        tx.edit::<TextContent>(root).text("1");
        features(tx, root, &[FontFeature::on(FontTag::TNUM), FontFeature::on(FontTag::ZERO)]);
        let own = child(tx, root, "2");
        features(tx, own, &[FontFeature::on(FontTag::SMCP)]);
        let reset = child(tx, root, "3");
        tx.edit::<Typography>(reset).font_features_id(ResourceId::NONE);
    });
    let view = p.view();
    let runs = paragraph_runs(&view);
    assert_eq!(tags(&view, &runs[0]), [("tnum".to_owned(), 1.0), ("zero".to_owned(), 1.0)]);
    assert_eq!(tags(&view, &runs[1]), [("smcp".to_owned(), 1.0)]);
    assert!(tags(&view, &runs[2]).is_empty());
    assert_eq!(runs[2].font_features, 0);
}

#[test]
fn media_patches_resolve_superscript_like_rows() {
    let mut cents = NodeId::NULL;
    let mut p = Para::new(300.0, |tx, root| {
        tx.edit::<TextContent>(root).text("£32");
        cents = child(tx, root, ".50");
        tx.edit::<Responsive>(cents).style_rules(Some(&StyleRules::new(vec![StyleRule::new(
            RulePredicate::media(MediaQuery::min_width(600)),
            RowPatch::new().vertical_align(VerticalAlign::Super),
        )])));
    });
    assert_eq!(paragraph_runs(&p.view())[1].baseline_shift, 0.0);
    p.scene.set_viewport(Viewport { width: 800.0, height: 400.0, scale_factor: 1.0 });
    p.edit(|_| {});
    let view = p.view();
    let r = paragraph_runs(&view)[1];
    assert_eq!((r.font_size, r.baseline_shift), (20.0 * SCALE, 20.0 * VerticalAlign::SUPER_SHIFT_EM));
}

#[test]
fn recolouring_a_featured_superscript_paragraph_allocates_nothing_once_warm() {
    let mut cents = NodeId::NULL;
    let mut p = Para::new(300.0, |tx, root| {
        tx.edit::<TextContent>(root).text("£32");
        features(tx, root, &[FontFeature::on(FontTag::TNUM), FontFeature::on(FontTag::stylistic_set(1).unwrap())]);
        cents = child(tx, root, ".50");
        tx.edit::<Typography>(cents).vertical_align(VerticalAlign::Super);
    });
    // Only the frame commit is counted: building the edit's `ChangeSet` allocates by design.
    let colour_frame = |p: &mut Para, i: u32| {
        let mut changes = ChangeSet::default();
        let mut tx = p.store.tx();
        let c = if i % 2 == 0 { nativeview_store::Rgba::rgb(200, 0, 0) } else { nativeview_store::Rgba::rgb(0, 0, 200) };
        tx.edit::<Typography>(cents).color(c);
        tx.commit_into(&mut changes);
        let (_, allocs) = count_allocs(|| p.scene.commit_frame(&p.store, &changes));
        allocs
    };
    for i in 0..4 {
        colour_frame(&mut p, i);
    }
    let allocs: usize = (4..8).map(|i| colour_frame(&mut p, i)).sum();
    assert_eq!(allocs, 0, "paint-only edits of a paragraph with features must not allocate");
    let view = p.view();
    assert_eq!(tags(&view, &paragraph_runs(&view)[1]).len(), 2);
}

#[test]
fn flex_and_grid_order_sorts_visual_and_paint_order_stably_with_negatives() {
    use nativeview_layout::{
        NoResponsivePatches, SceneStackingStyleSource, StackingPlan, StyleCascade,
        TaffyStoreLayout,
    };
    use nativeview_store::{Length, NodeStore};
    use nativeview_tables::layout_ext::GridTrack;
    use nativeview_tables::tables::{
        core_realization_order, register_core_tables, Display, FlexDirection, GridLayout,
        GridTracks, Layout,
    };

    register_core_tables();
    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut layout = TaffyStoreLayout::new();
    let mut changes = ChangeSet::default();
    let (row, a, b, c, d) = {
        let mut tx = store.tx();
        let row = tx.create();
        tx.edit::<Layout>(row)
            .display(Display::Flex)
            .flex_direction(FlexDirection::Row)
            .width(Length::points(400.0))
            .height(Length::points(40.0));
        let (a, b, c, d) = (tx.create(), tx.create(), tx.create(), tx.create());
        tx.edit::<Layout>(a).width(Length::points(50.0)).height(Length::points(20.0)).order(2);
        tx.edit::<Layout>(b).width(Length::points(50.0)).height(Length::points(20.0)).order(-5);
        tx.edit::<Layout>(c).width(Length::points(50.0)).height(Length::points(20.0)).order(0);
        tx.edit::<Layout>(d).width(Length::points(50.0)).height(Length::points(20.0)).order(0);
        tx.set_children(row, &[a, b, c, d]);
        tx.set_children(NodeId::ROOT, &[row]);
        tx.commit_into(&mut changes);
        (row, a, b, c, d)
    };
    let vp = Viewport { width: 400.0, height: 200.0, scale_factor: 1.0 };
    layout.sync_changes(&store, &changes);
    layout.compute_layout(&store, NodeId::ROOT, vp);
    assert_eq!(
        (
            layout.layout_of(b).unwrap().x,
            layout.layout_of(c).unwrap().x,
            layout.layout_of(d).unwrap().x,
            layout.layout_of(a).unwrap().x,
        ),
        (0.0, 50.0, 100.0, 150.0)
    );
    let mut plan = StackingPlan::default();
    let style_src = SceneStackingStyleSource::new(
        StyleCascade { responsive: &NoResponsivePatches, interaction: None, inert: None },
        |_, t| t,
    );
    plan.build(&store, &[], &[], &style_src);
    let pos = |id| plan.item_idx_for_node(id).expect("node in plan");
    assert!(pos(b) < pos(c) && pos(c) < pos(d) && pos(d) < pos(a));

    let mut tx = store.tx();
    tx.edit::<Layout>(a).order(-10);
    tx.commit_into(&mut changes);
    layout.sync_changes(&store, &changes);
    layout.compute_layout(&store, NodeId::ROOT, vp);
    assert_eq!((layout.layout_of(a).unwrap().x, layout.layout_of(b).unwrap().x), (0.0, 50.0));

    let mut tx = store.tx();
    tx.edit::<Layout>(row).display(Display::Grid);
    tx.edit::<GridLayout>(row).template_columns(Some(&GridTracks::new(vec![
        GridTrack::Px(80.0), GridTrack::Px(80.0), GridTrack::Px(80.0), GridTrack::Px(80.0),
    ])));
    tx.commit_into(&mut changes);
    layout.sync_changes(&store, &changes);
    layout.compute_layout(&store, NodeId::ROOT, vp);
    assert_eq!(
        (
            layout.layout_of(a).unwrap().x,
            layout.layout_of(b).unwrap().x,
            layout.layout_of(c).unwrap().x,
            layout.layout_of(d).unwrap().x,
        ),
        (0.0, 80.0, 160.0, 240.0)
    );
}

#[test]
fn text_wrap_balance_pretty_and_nowrap_affect_paragraph_measurement() {
    use nativeview_layout::TaffyStoreLayout;
    use nativeview_store::{Length, NodeStore};
    use nativeview_tables::tables::{
        core_realization_order, register_core_tables, Direction, Layout, TextWrap,
    };

    register_core_tables();
    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut layout = TaffyStoreLayout::new();
    let mut changes = ChangeSet::default();
    let heading = "Designing balanced multi-line headings that read clearly";
    let orphan_para = "Short intro sentence with a tiny tail word ok";
    let (normal, balanced, nowrap, rtl_balanced, greedy_orphan, pretty_orphan) = {
        let mut tx = store.tx();
        let make = |tx: &mut nativeview_store::Transaction<'_>, txt: &str, max_w: f32, wrap: TextWrap, rtl: bool| {
            let p = tx.create();
            tx.edit::<Layout>(p).max_width(Length::points(max_w));
            if rtl { tx.edit::<Layout>(p).direction(Direction::Rtl); }
            tx.edit::<Typography>(p).font_size(16.0).text_wrap(wrap);
            tx.edit::<TextContent>(p).text(txt);
            p
        };
        let (n, b, nw, rb, go, po) = (
            make(&mut tx, heading, 240.0, TextWrap::Wrap, false),
            make(&mut tx, heading, 240.0, TextWrap::Balance, false),
            make(&mut tx, heading, 240.0, TextWrap::NoWrap, false),
            make(&mut tx, heading, 240.0, TextWrap::Balance, true),
            make(&mut tx, orphan_para, 360.0, TextWrap::Wrap, false),
            make(&mut tx, orphan_para, 360.0, TextWrap::Pretty, false),
        );
        tx.set_children(NodeId::ROOT, &[n, b, nw, rb, go, po]);
        tx.commit_into(&mut changes);
        (n, b, nw, rb, go, po)
    };
    layout.sync_changes(&store, &changes);
    layout.compute_layout(&store, NodeId::ROOT, Viewport { width: 400.0, height: 400.0, scale_factor: 1.0 });
    let (rn, rb, rnw, rrtl, rgo, rpo) = (
        layout.layout_of(normal).unwrap(),
        layout.layout_of(balanced).unwrap(),
        layout.layout_of(nowrap).unwrap(),
        layout.layout_of(rtl_balanced).unwrap(),
        layout.layout_of(greedy_orphan).unwrap(),
        layout.layout_of(pretty_orphan).unwrap(),
    );
    assert!(rn.height > rnw.height, "normal={rn:?} nowrap={rnw:?}");
    assert_eq!(rb.height, rn.height, "balanced={rb:?} normal={rn:?}");
    assert!(rb.width <= rn.width, "balanced={rb:?} normal={rn:?}");
    assert_eq!(rrtl.height, rb.height, "RTL balanced height parity");
    // Pretty preserves the line count while rebalancing the orphan final line.
    assert_eq!(rpo.height, rgo.height, "pretty={rpo:?} greedy={rgo:?}");
    assert!(rpo.width <= rgo.width, "pretty={rpo:?} greedy={rgo:?}");
}

#[test]
fn warmed_ordered_contents_stacking_plan_allocates_zero_bytes() {
    use nativeview_layout::{
        NoResponsivePatches, SceneStackingStyleSource, StackingPlan, StyleCascade,
    };
    use nativeview_store::{Length, NodeStore};
    use nativeview_tables::tables::{core_realization_order, register_core_tables, Display, Layout};

    register_core_tables();
    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT).display(Display::Flex);
        let wrapper = tx.create();
        tx.edit::<Layout>(wrapper).display(Display::Contents);
        let (a, b, c) = (tx.create(), tx.create(), tx.create());
        tx.edit::<Layout>(a).width(Length::points(40.0)).height(Length::points(20.0)).order(2);
        tx.edit::<Layout>(b).width(Length::points(40.0)).height(Length::points(20.0)).order(-1);
        tx.edit::<Layout>(c).width(Length::points(40.0)).height(Length::points(20.0)).order(0);
        tx.set_children(wrapper, &[a, b]);
        tx.set_children(NodeId::ROOT, &[wrapper, c]);
        tx.commit_into(&mut changes);
    }
    let no_resp = NoResponsivePatches;
    let cascade = StyleCascade { responsive: &no_resp, interaction: None, inert: None };
    let src = SceneStackingStyleSource::new(cascade, |_, tf| tf);
    let mut plan = StackingPlan::default();
    // Warm up scratch capacity once.
    plan.build(&store, &[], &[], &src);
    // Steady-state rebuild over ordered `display: contents` Flex tree must allocate 0 bytes.
    let (_, allocs) = count_allocs(|| {
        for _ in 0..8 {
            plan.build(&store, &[], &[], &src);
        }
    });
    assert_eq!(allocs, 0, "warmed ordered/contents StackingPlan::build allocated {allocs} times");
}

#[test]
fn inline_block_widget_spans_wrap_across_lines_rtl_and_dynamic_type() {
    use nativeview_abi::{NV_PARAGRAPH_FLAG_HAS_PLACEHOLDERS, TextRunFlags};
    use nativeview_layout::{
        NoResponsivePatches, SceneStackingStyleSource, StackingPlan, StyleCascade,
        TaffyStoreLayout,
    };
    use nativeview_store::{Length, NodeStore};
    use nativeview_tables::tables::{
        core_realization_order, register_core_tables, Direction, Display, Layout,
    };

    register_core_tables();
    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut layout = TaffyStoreLayout::new();
    let mut changes = ChangeSet::default();
    let (para, kbd, badge) = {
        let mut tx = store.tx();
        let para = tx.create();
        tx.edit::<Layout>(para).width(Length::points(220.0));
        tx.edit::<Typography>(para).font_size(16.0);
        tx.edit::<TextContent>(para).text("");
        let t1 = tx.create();
        tx.edit::<TextContent>(t1).text("Press ");
        let kbd = tx.create();
        tx.edit::<Layout>(kbd).display(Display::InlineBlock).width(Length::points(64.0)).height(Length::points(24.0));
        let t2 = tx.create();
        tx.edit::<TextContent>(t2).text(" to open palette with ");
        let badge = tx.create();
        tx.edit::<Layout>(badge).display(Display::InlineFlex).width(Length::points(48.0)).height(Length::points(20.0));
        let t3 = tx.create();
        tx.edit::<TextContent>(t3).text(" live search.");
        tx.set_children(para, &[t1, kbd, t2, badge, t3]);
        tx.set_children(NodeId::ROOT, &[para]);
        tx.commit_into(&mut changes);
        (para, kbd, badge)
    };
    let vp = Viewport { width: 400.0, height: 600.0, scale_factor: 1.0 };
    layout.sync_changes(&store, &changes);
    layout.compute_layout(&store, NodeId::ROOT, vp);

    assert!(store.is_inline_context_root(para));
    assert!(!store.is_inline(kbd) && store.is_inline_box(kbd));
    assert!(!store.is_inline(badge) && store.is_inline_box(badge));
    let span = layout.paragraphs().paragraph_of(para).expect("paragraph span");
    assert_ne!(span.flags & NV_PARAGRAPH_FLAG_HAS_PLACEHOLDERS, 0);
    let ph: Vec<_> = layout.paragraphs().paragraph_runs_slice(para).iter()
        .filter(|r| r.run_flags.contains(TextRunFlags::PLACEHOLDER)).collect();
    assert_eq!((ph.len(), ph[0].node_id, ph[1].node_id), (2, kbd, badge));

    let (rp, rk, rb) = (layout.layout_of(para).unwrap(), layout.layout_of(kbd).unwrap(), layout.layout_of(badge).unwrap());
    assert_eq!((rk.width, rk.height, rb.width, rb.height), (64.0, 24.0, 48.0, 20.0));
    assert!(rk.x > 0.0 && rk.x + rk.width <= rp.width + 1.0, "rk={rk:?}");
    assert!(rb.y > rk.y, "badge must wrap onto lower line: rk={rk:?} rb={rb:?}");
    assert!(rp.height >= rb.y + rb.height - 1.0, "rp={rp:?} rb={rb:?}");

    let mut plan = StackingPlan::default();
    let style_src = SceneStackingStyleSource::new(
        StyleCascade { responsive: &NoResponsivePatches, interaction: None, inert: None },
        |_, t| t,
    );
    plan.build(&store, &[], &[], &style_src);
    let pos = |id| plan.item_idx_for_node(id).unwrap();
    assert!(pos(para) < pos(kbd) && pos(kbd) < pos(badge));

    let mut tx = store.tx();
    tx.edit::<Typography>(para).font_size(32.0);
    tx.commit_into(&mut changes);
    layout.sync_changes(&store, &changes);
    layout.compute_layout(&store, NodeId::ROOT, vp);
    assert!(layout.layout_of(para).unwrap().height > rp.height, "Dynamic Type 200% expands height");

    let mut tx = store.tx();
    tx.edit::<Typography>(para).font_size(16.0);
    tx.edit::<Layout>(para).width(Length::points(360.0)).direction(Direction::Rtl);
    tx.commit_into(&mut changes);
    layout.sync_changes(&store, &changes);
    layout.compute_layout(&store, NodeId::ROOT, vp);
    assert!(layout.layout_of(kbd).unwrap().x > 160.0, "RTL places widget near right edge");
}

#[test]
fn nested_flex_order_mutation_reorders_inner_container() {
    use nativeview_layout::TaffyStoreLayout;
    use nativeview_store::{Length, NodeStore};
    use nativeview_tables::tables::{core_realization_order, register_core_tables, Display, FlexDirection, Layout};

    register_core_tables();
    let (mut store, mut layout, mut changes) = (NodeStore::new(), TaffyStoreLayout::new(), ChangeSet::default());
    store.set_realization_order(core_realization_order());
    let (item_a, item_b) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT).display(Display::Flex);
        let [flex_a, flex_b, item_a, item_b] = [(); 4].map(|_| tx.create());
        tx.edit::<Layout>(flex_a).display(Display::Flex).width(Length::points(300.0));
        tx.edit::<Layout>(flex_b).display(Display::Flex).flex_direction(FlexDirection::Row).width(Length::points(200.0));
        tx.edit::<Layout>(item_a).width(Length::points(60.0)).height(Length::points(20.0));
        tx.edit::<Layout>(item_b).width(Length::points(60.0)).height(Length::points(20.0));
        tx.set_children(flex_b, &[item_a, item_b]);
        tx.set_children(flex_a, &[flex_b]);
        tx.set_children(NodeId::ROOT, &[flex_a]);
        tx.commit_into(&mut changes);
        (item_a, item_b)
    };
    let vp = Viewport { width: 400.0, height: 200.0, scale_factor: 1.0 };
    layout.sync_changes(&store, &changes);
    layout.compute_layout(&store, NodeId::ROOT, vp);
    assert!(layout.layout_of(item_a).unwrap().x < layout.layout_of(item_b).unwrap().x);
    { let mut tx = store.tx(); tx.edit::<Layout>(item_a).order(5); tx.commit_into(&mut changes); }
    layout.sync_changes(&store, &changes);
    layout.compute_layout(&store, NodeId::ROOT, vp);
    assert!(layout.layout_of(item_a).unwrap().x > layout.layout_of(item_b).unwrap().x);
}

#[test]
fn warmed_placeholder_paragraph_relayout_allocates_zero_bytes() {
    use nativeview_layout::TaffyStoreLayout;
    use nativeview_store::{Length, NodeStore};
    use nativeview_tables::tables::{core_realization_order, register_core_tables, Display, Layout, TextOverflow};

    register_core_tables();
    let (mut store, mut layout, mut changes) = (NodeStore::new(), TaffyStoreLayout::new(), ChangeSet::default());
    store.set_realization_order(core_realization_order());
    let (para, kbd) = {
        let mut tx = store.tx();
        let [para, t1, kbd, t2] = [(); 4].map(|_| tx.create());
        tx.edit::<Layout>(para).width(Length::points(260.0));
        tx.edit::<Typography>(para).font_size(16.0);
        tx.edit::<TextContent>(para).text("");
        tx.edit::<TextContent>(t1).text("Hit ");
        tx.edit::<Layout>(kbd).display(Display::InlineBlock).width(Length::points(50.0)).height(Length::points(22.0));
        tx.edit::<TextContent>(t2).text(" to search across files and symbols");
        tx.set_children(para, &[t1, kbd, t2]);
        tx.set_children(NodeId::ROOT, &[para]);
        tx.commit_into(&mut changes);
        (para, kbd)
    };
    let (vp_a, vp_b) = (Viewport { width: 320.0, height: 240.0, scale_factor: 1.0 }, Viewport { width: 220.0, height: 240.0, scale_factor: 1.0 });
    layout.sync_changes(&store, &changes);
    layout.compute_layout(&store, NodeId::ROOT, vp_a);
    layout.compute_layout(&store, NodeId::ROOT, vp_b);
    let (_, allocs) = count_allocs(|| {
        for i in 0..4 {
            { let mut tx = store.tx(); tx.edit::<Layout>(kbd).width(Length::points(52.0 + (i as f32) * 2.0)); tx.commit_into(&mut changes); }
            layout.sync_changes(&store, &changes);
            layout.compute_layout(&store, NodeId::ROOT, if i % 2 == 0 { vp_a } else { vp_b });
        }
    });
    assert_eq!(allocs, 0, "warmed mixed-widget paragraph relayout allocated {allocs} times");
    {
        let mut tx = store.tx();
        tx.edit::<Typography>(para).max_lines(core::num::NonZeroU16::new(1)).text_overflow(TextOverflow::Ellipsis);
        tx.edit::<Layout>(para).width(Length::points(140.0));
        tx.commit_into(&mut changes);
    }
    layout.sync_changes(&store, &changes);
    layout.compute_layout(&store, NodeId::ROOT, vp_a);
    let (_, clamped_allocs) = count_allocs(|| {
        for i in 0..4 {
            { let mut tx = store.tx(); tx.edit::<Layout>(kbd).width(Length::points(40.0 + (i as f32) * 2.0)); tx.commit_into(&mut changes); }
            layout.sync_changes(&store, &changes);
            layout.compute_layout(&store, NodeId::ROOT, vp_a);
        }
    });
    assert_eq!(clamped_allocs, 0, "warmed clamped placeholder relayout allocated {clamped_allocs} times");
}

#[test]
fn clamped_centered_right_and_rtl_placeholder_widgets_align_with_ellipsis() {
    use nativeview_engine::InteractionTracker;
    use nativeview_layout::TaffyStoreLayout;
    use nativeview_store::{Length, NodeStore, RowPatch};
    use nativeview_tables::interaction::{FocusModality, InteractionState};
    use nativeview_tables::rules::{RulePredicate, StyleRule, StyleRules};
    use nativeview_tables::tables::{
        core_realization_order, register_core_tables, Direction, Display, Layout, Responsive, TextAlign, TextOverflow,
    };

    register_core_tables();
    let vp = Viewport { width: 320.0, height: 240.0, scale_factor: 1.0 };
    for (label, align, dir) in [
        ("center", TextAlign::Center, Direction::Ltr),
        ("right", TextAlign::Right, Direction::Ltr),
        ("rtl", TextAlign::Start, Direction::Rtl),
    ] {
        let (mut store, mut layout, mut changes) = (NodeStore::new(), TaffyStoreLayout::new(), ChangeSet::default());
        store.set_realization_order(core_realization_order());
        let (para, early_w, mid, late_w) = {
            let mut tx = store.tx();
            let [para, early, mid, late] = [(); 4].map(|_| tx.create());
            tx.edit::<Layout>(para).width(Length::points(180.0)).direction(dir);
            tx.edit::<Typography>(para).font_size(16.0).text_align(align)
                .max_lines(core::num::NonZeroU16::new(1)).text_overflow(TextOverflow::Ellipsis);
            tx.edit::<TextContent>(para).text("");
            tx.edit::<Layout>(early).display(Display::InlineBlock).width(Length::points(28.0)).height(Length::points(18.0));
            tx.edit::<TextContent>(mid).text(" very long trailing text that forces ellipsis cut ");
            tx.edit::<Layout>(late).display(Display::InlineBlock).width(Length::points(36.0)).height(Length::points(18.0));
            tx.set_children(para, &[early, mid, late]);
            tx.set_children(NodeId::ROOT, &[para]);
            tx.commit_into(&mut changes);
            (para, early, mid, late)
        };
        layout.sync_changes(&store, &changes);
        layout.compute_layout(&store, NodeId::ROOT, vp);
        let (rp, re, rl) = (layout.layout_of(para).expect("para"), layout.layout_of(early_w).expect("early"), layout.layout_of(late_w).unwrap_or_default());
        assert_eq!(rl.width, 0.0, "{label}: trailing clipped widget must have 0 width");
        let painted_v = layout.paragraphs().paragraph_view(&store, para).expect("painted view");
        let mut places = Vec::new();
        let _ = nativeview_layout::heuristic_layout_paragraph_placeholders(&painted_v, Some(rp.width), &mut places);
        let expected_x = places.iter().find(|p| p.node_id == early_w).expect("painted placement").x;
        assert!((re.x - (rp.x + expected_x)).abs() <= 1.5, "{label}: x={} expected={}", re.x, rp.x + expected_x);

        // Two-frame truncation-to-fitting regression: shortening text so it fits without ellipsis
        // must match fresh logical placement cleanly (zero double-subtraction!).
        { let mut tx = store.tx(); tx.edit::<TextContent>(mid).text(" ok"); tx.set_children(para, &[early_w, mid]); tx.commit_into(&mut changes); }
        layout.sync_changes(&store, &changes);
        layout.compute_layout(&store, NodeId::ROOT, vp);
        let fit_v = layout.paragraphs().paragraph_view(&store, para).expect("fit view");
        let _ = nativeview_layout::heuristic_layout_paragraph_placeholders(&fit_v, Some(rp.width), &mut places);
        let fit_expected_x = places.iter().find(|p| p.node_id == early_w).expect("fit placement").x;
        let fit_re = layout.layout_of(early_w).expect("fit early");
        assert!((fit_re.x - (rp.x + fit_expected_x)).abs() <= 1.5, "{label} fit: x={} expected={}", fit_re.x, rp.x + fit_expected_x);
    }

    // State-dependent (`:focus`) padding on a centered clamped paragraph preserves interaction width.
    let (mut store, mut layout, mut changes) = (NodeStore::new(), TaffyStoreLayout::new(), ChangeSet::default());
    store.set_realization_order(core_realization_order());
    let (para, early_w) = {
        let mut tx = store.tx();
        let [para, early, mid] = [(); 3].map(|_| tx.create());
        tx.edit::<Layout>(para).width(Length::points(180.0));
        tx.edit::<Typography>(para).font_size(16.0).text_align(TextAlign::Center)
            .max_lines(core::num::NonZeroU16::new(1)).text_overflow(TextOverflow::Ellipsis);
        tx.edit::<TextContent>(para).text("");
        tx.edit::<Layout>(early).display(Display::InlineBlock).width(Length::points(28.0)).height(Length::points(18.0));
        tx.edit::<TextContent>(mid).text(" very long trailing text forcing ellipsis ");
        let mut patch = RowPatch::new();
        patch.set(Layout::PADDING_LEFT, Length::points(30.0));
        patch.set(Layout::PADDING_RIGHT, Length::points(30.0));
        let rules = StyleRules::new(vec![StyleRule::new(RulePredicate::state(InteractionState::FOCUS), patch)]);
        tx.edit::<Responsive>(para).style_rules(Some(&rules));
        tx.set_children(para, &[early, mid]);
        tx.set_children(NodeId::ROOT, &[para]);
        tx.commit_into(&mut changes);
        (para, early)
    };
    let mut tracker = InteractionTracker::new();
    let _ = tracker.set_focus(Some(para), FocusModality::Keyboard);
    layout.sync_changes_with_interaction(&store, &changes, Some(&tracker));
    layout.compute_layout_with_interaction(&store, NodeId::ROOT, vp, Some(&tracker));
    let cw = layout.paragraphs().last_overflow_content_width(para).expect("overflow cw");
    assert!((cw - 120.0).abs() <= 1.0, "expected focus-padded content_w=120, got {cw}");
    let re = layout.layout_of(early_w).expect("focus early");
    assert!(re.x >= 30.0 && re.x + re.width <= 151.0, "focus widget must stay inside padded box: {re:?}");
}
