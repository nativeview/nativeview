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
        self.scene.paragraphs().expect("laid-out paragraphs").paragraph_view(&self.store, self.root).expect("a paragraph at the root")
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
        .map(|s| (FontTag::from_be_u32(s.tag).expect("a valid tag").as_str().to_owned(), s.value))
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
