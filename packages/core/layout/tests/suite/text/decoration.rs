//! Color, thickness and offset of decoration lines in compiled runs, where every host reads them.

use nativeview_abi::NvTextRun;
use nativeview_engine::Viewport;
use nativeview_layout::{LaidOutScene, TaffyStoreLayout};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba, RowPatch, Transaction};
use nativeview_tables::media::MediaQuery;
use nativeview_tables::rules::{RulePredicate, StyleRule, StyleRules};
use nativeview_tables::tables::{Responsive, TextContent, TextDecoration, Typography};

const RED: Rgba = Rgba::rgb(255, 0, 0);
const BLUE: Rgba = Rgba::rgb(0, 0, 255);

struct Para {
    store: NodeStore,
    scene: LaidOutScene<TaffyStoreLayout>,
    root: NodeId,
    span: NodeId,
}

impl Para {
    /// An underlined 20pt paragraph "one " with a span "two" in it.
    fn new(build: impl FnOnce(&mut Transaction<'_>, NodeId, NodeId)) -> Self {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let mut tx = store.tx();
        let (root, span) = (tx.create(), tx.create());
        tx.set_children(NodeId::ROOT, &[root]);
        tx.set_children(root, &[span]);
        tx.edit::<Typography>(root)
            .font_size(20.0)
            .text_decoration(TextDecoration::UNDERLINE);
        tx.edit::<TextContent>(root).text("one ");
        tx.edit::<TextContent>(span).text("two");
        build(&mut tx, root, span);
        tx.commit_into(&mut changes);
        let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
        scene.set_viewport(Viewport { width: 300.0, height: 400.0, scale_factor: 1.0 });
        scene.commit_frame(&store, &changes);
        Self { store, scene, root, span }
    }

    fn edit(&mut self, f: impl FnOnce(&mut Transaction<'_>, NodeId, NodeId)) {
        let mut changes = ChangeSet::default();
        let mut tx = self.store.tx();
        f(&mut tx, self.root, self.span);
        tx.commit_into(&mut changes);
        self.scene.commit_frame(&self.store, &changes);
    }

    fn runs(&self) -> &[NvTextRun] {
        self.scene.paragraphs().expect("paragraphs").paragraph_runs_slice(self.root)
    }

    /// `(color, thickness, offset)` of each run.
    fn lines(&self) -> Vec<(u32, Option<f32>, Option<f32>)> {
        let line = |r: &NvTextRun| (r.decoration_color(), r.decoration_thickness(), r.underline_offset());
        self.runs().iter().map(line).collect()
    }
}

#[test]
fn nothing_set_follows_the_color_of_each_text() {
    let mut p = Para::new(|tx, _, span| {
        tx.edit::<Typography>(span).color(BLUE);
    });
    assert!(p.runs().iter().all(|r| r.text_decoration_set == 0));
    assert_eq!(p.lines(), [(Rgba::BLACK.0, None, None), (BLUE.0, None, None)]);
    p.edit(|tx, root, _| {
        tx.edit::<Typography>(root).color(RED);
    });
    assert_eq!(p.lines()[0].0, RED.0, "a new color of the text is that of its line");
}

#[test]
fn a_span_inherits_and_overrides_and_goes_back() {
    let p = Para::new(|tx, root, span| {
        tx.edit::<Typography>(root)
            .text_decoration_color(Some(RED))
            .text_decoration_thickness(Length::points(2.0))
            .text_underline_offset(Length::points(4.0));
        tx.edit::<Typography>(span)
            .color(BLUE)
            .text_decoration_color(None)
            .text_decoration_thickness(Length::AUTO);
    });
    assert_eq!(
        p.lines(),
        [(RED.0, Some(2.0), Some(4.0)), (BLUE.0, None, Some(4.0))],
        "`None` and `auto` in a span win over what it inherits"
    );
}

#[test]
fn a_percentage_counts_from_the_size_of_its_own_text() {
    let p = Para::new(|tx, root, span| {
        tx.edit::<Typography>(root)
            .text_decoration_thickness(Length::percent(10.0))
            .text_underline_offset(Length::percent(-5.0));
        tx.edit::<Typography>(span).font_size(40.0);
    });
    assert_eq!(
        p.lines(),
        [(Rgba::BLACK.0, Some(2.0), Some(-1.0)), (Rgba::BLACK.0, Some(4.0), Some(-2.0))]
    );
}

#[test]
fn zero_is_a_value_and_what_is_no_length_of_a_text_is_auto() {
    for (thickness, offset, expected) in [
        (Length::ZERO, Length::ZERO, (Some(0.0), Some(0.0))),
        (Length::points(-1.0), Length::points(-1.0), (None, Some(-1.0))),
        (Length::vw(1.0), Length::vh(1.0), (None, None)),
        (Length::cqw(1.0), Length::MIN_CONTENT, (None, None)),
    ] {
        let p = Para::new(|tx, root, _| {
            tx.edit::<Typography>(root)
                .text_decoration_thickness(thickness)
                .text_underline_offset(offset);
        });
        let (_, t, o) = p.lines()[0];
        assert_eq!((t, o), expected, "{thickness:?} {offset:?}");
    }
}

#[test]
fn a_change_paints_and_does_not_lay_out() {
    let mut p = Para::new(|_, _, _| {});
    let hashes = |p: &Para| {
        let paragraphs = p.scene.paragraphs().expect("paragraphs");
        (paragraphs.layout_hash(p.root), paragraphs.paint_hash(p.root))
    };
    let mut before = hashes(&p);
    type Edit = fn(&mut Transaction<'_>, NodeId);
    let edits: [Edit; 3] = [
        |tx, id| { let _ = tx.edit::<Typography>(id).text_decoration_color(Some(RED)); },
        |tx, id| { let _ = tx.edit::<Typography>(id).text_decoration_thickness(Length::points(3.0)); },
        |tx, id| { let _ = tx.edit::<Typography>(id).text_underline_offset(Length::points(5.0)); },
    ];
    for edit in edits {
        p.edit(|tx, _, span| edit(tx, span));
        let after = hashes(&p);
        assert_eq!(after.0, before.0, "layout stays");
        assert_ne!(after.1, before.1, "paint changes");
        before = after;
    }
    assert_eq!(p.lines()[1], (RED.0, Some(3.0), Some(5.0)), "the run in place has all three");
}

#[test]
fn a_rule_sets_them() {
    let p = Para::new(|tx, _, span| {
        let mut patch = RowPatch::new();
        patch
            .set(Typography::TEXT_DECORATION_COLOR, Some(RED))
            .set(Typography::TEXT_DECORATION_THICKNESS, Length::percent(10.0))
            .set(Typography::TEXT_UNDERLINE_OFFSET, Length::points(3.0));
        let rule = StyleRule::new(RulePredicate::default().with_media(MediaQuery::min_width(100)), patch);
        tx.edit::<Responsive>(span).style_rules(Some(&StyleRules::new(vec![rule])));
    });
    assert_eq!(p.lines()[1], (RED.0, Some(2.0), Some(3.0)));
}
