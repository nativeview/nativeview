//! `text-overflow` cuts: a paragraph clamped by `max_lines` with `TextOverflow::Clip` / `Token`
//! paints the longest grapheme prefix that fits plus its token, measured with the scene's text
//! measurer (here the deterministic heuristic: `font_size * 0.58` per char, so `5.8` at `10`,
//! line height `13.5`). Layout keeps sizing the full text.

use std::num::NonZeroU16;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use nativeview_abi::{NvTextParagraphView, TextRunFlags, NV_PARAGRAPH_FLAG_STORE_TEXT_SLAB};
use nativeview_engine::Viewport;
use nativeview_engine::editing::is_grapheme_boundary;
use nativeview_layout::{
    HeuristicTextMeasurer, LaidOutScene, TaffyStoreLayout, TextMeasurer, TextStyle,
    paragraph_runs, paragraph_text_str,
};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Transaction};
use nativeview_tables::tables::{
    Direction, Layout, TextContent, TextOverflow, Typography, WhiteSpace,
};
use nativeview_test_support::count_allocs;

/// [`HeuristicTextMeasurer`] counting paragraph measurements.
#[derive(Default)]
struct Counting(AtomicUsize);

impl TextMeasurer for Counting {
    fn measure(&self, text: &str, style: &TextStyle<&str>, max_width: Option<f32>) -> (f32, f32) {
        HeuristicTextMeasurer.measure(text, style, max_width)
    }

    fn measure_paragraph(&self, p: &NvTextParagraphView, max_width: Option<f32>) -> (f32, f32) {
        self.0.fetch_add(1, Ordering::Relaxed);
        HeuristicTextMeasurer.measure_paragraph(p, max_width)
    }
}

struct Fixture {
    store: NodeStore,
    scene: LaidOutScene<TaffyStoreLayout>,
    measurer: Arc<Counting>,
    text: NodeId,
}

impl Fixture {
    /// One paragraph `text` (font 10, `width` wide) styled by `style`.
    fn new(text: &str, width: f32, style: impl FnOnce(&mut Transaction<'_>, NodeId)) -> Self {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let node = {
            let mut tx = store.tx();
            let node = tx.create();
            tx.set_children(NodeId::ROOT, &[node]);
            tx.edit::<TextContent>(node).text(text);
            tx.edit::<Typography>(node).font_size(10.0);
            tx.edit::<Layout>(node).width(Length::points(width));
            style(&mut tx, node);
            tx.commit_into(&mut changes);
            node
        };
        let measurer = Arc::new(Counting::default());
        let mut scene = LaidOutScene::with_text_measurer(TaffyStoreLayout::new(), measurer.clone());
        scene.set_viewport(Viewport { width: 400.0, height: 400.0, scale_factor: 1.0 });
        scene.commit_frame(&store, &changes);
        Self { store, scene, measurer, text: node }
    }

    fn edit(&mut self, f: impl FnOnce(&mut Transaction<'_>, NodeId)) {
        let mut changes = ChangeSet::default();
        let mut tx = self.store.tx();
        f(&mut tx, self.text);
        tx.commit_into(&mut changes);
        self.scene.commit_frame(&self.store, &changes);
    }

    /// The painted text; also checks that the published span still addresses the logical text.
    fn painted(&self) -> String {
        let view = self.scene.paragraphs().expect("laid-out paragraphs").paragraph_view(&self.store, self.text).expect("a paragraph view");
        let painted = paragraph_text_str(&view).to_owned();
        let spoken = spoken(&self.scene, &self.store, self.text);
        assert_eq!(spoken, self.measured(), "the published logical text is the full text");
        let span = *self.scene.paragraphs().expect("laid-out paragraphs").paragraph_of(self.text).expect("a paragraph");
        assert_eq!(span.is_truncated(), painted != spoken, "truncation state of {painted:?}");
        painted
    }

    fn measured(&self) -> String {
        let view = self.scene.paragraphs().expect("laid-out paragraphs").layout_paragraph_view(&self.store, self.text).expect("a paragraph view");
        paragraph_text_str(&view).to_owned()
    }

    fn measures(&self) -> usize {
        self.measurer.0.load(Ordering::Relaxed)
    }
}

/// The logical text of paragraph `id` resolved from its published span's `full_text_{off,len}`
/// the way hosts read it (the span's slab), cross-checked with `paragraph_text_str`.
fn spoken(scene: &LaidOutScene<TaffyStoreLayout>, store: &NodeStore, id: NodeId) -> String {
    let paras = scene.paragraphs().expect("laid-out paragraphs");
    let span = paras.paragraph_of(id).expect("a paragraph");
    let slab = if span.flags & NV_PARAGRAPH_FLAG_STORE_TEXT_SLAB != 0 { store.text_slab() } else { paras.text_slab() };
    let range = span.full_text_off.as_usize()..span.full_text_off.as_usize() + span.full_text_len.as_usize();
    let spoken = core::str::from_utf8(&slab[range]).expect("UTF-8 text").to_owned();
    assert_eq!(paras.paragraph_text_str(store, id), Some(spoken.as_str()));
    spoken
}

fn clamp(lines: u16, overflow: TextOverflow, token: &str) -> impl FnOnce(&mut Transaction<'_>, NodeId) {
    let token = token.to_owned();
    move |tx, n| {
        let t = tx
            .edit::<Typography>(n)
            .max_lines(NonZeroU16::new(lines))
            .white_space(if lines == 1 { WhiteSpace::NoWrap } else { WhiteSpace::Normal })
            .text_overflow(overflow);
        if token.is_empty() {
            t.text_overflow_token(None);
        } else {
            t.text_overflow_token_with(|out| nativeview_store::TextRes::write_str(out, &token));
        }
    }
}

#[test]
fn single_line_token_and_clip_keep_the_longest_fitting_prefix() {
    // 60pt fits 10 chars: "Hello" + "…more" (5 + 5), trailing space trimmed.
    let f = Fixture::new("Hello wonderful world", 60.0, clamp(1, TextOverflow::Token, "…more"));
    assert_eq!(f.painted(), "Hello…more");
    let spaced = Fixture::new("Hello wonderful world", 60.0, clamp(1, TextOverflow::Token, "… more"));
    assert_eq!(spaced.painted(), "Hell… more", "spaces inside the token are kept");
    assert_eq!(f.measured(), "Hello wonderful world", "layout measures the full text");
    let f = Fixture::new("Hello wonderful world", 60.0, clamp(1, TextOverflow::Clip, ""));
    assert_eq!(f.painted(), "Hello wond");
    // An empty token clips.
    let f = Fixture::new("Hello wonderful world", 60.0, clamp(1, TextOverflow::Token, ""));
    assert_eq!(f.painted(), "Hello wond");
    // Ellipsis is the token `…` (the token string is ignored).
    let f = Fixture::new("Hello wonderful world", 60.0, clamp(1, TextOverflow::Ellipsis, "…more"));
    assert_eq!(f.painted(), "Hello won…");
}

#[test]
fn fitting_text_is_never_cut_and_layout_size_ignores_the_cut() {
    let f = Fixture::new("Short", 60.0, clamp(1, TextOverflow::Token, "…more"));
    assert_eq!(f.painted(), "Short");
    let cut = Fixture::new("Hello wonderful world", 60.0, clamp(1, TextOverflow::Token, "…more"));
    let plain = Fixture::new("Hello wonderful world", 60.0, clamp(1, TextOverflow::Ellipsis, ""));
    assert_eq!(cut.scene.layout_of(cut.text), plain.scene.layout_of(plain.text));
}

#[test]
fn multi_line_clamp_places_the_token_on_the_last_line() {
    // 10 chars per line, 2 lines: 19 chars + "+".
    let f = Fixture::new("abcdefghijklmnopqrstuvwxyz", 60.0, clamp(2, TextOverflow::Token, "+"));
    assert_eq!(f.painted(), "abcdefghijklmnopqrs+");
    let rect = f.scene.layout_of(f.text).unwrap();
    assert!((rect.height - 27.0).abs() < 0.01, "clamped to 2 lines: {rect:?}");
    // Hard line breaks count as lines too.
    let f = Fixture::new("one\ntwo\nthree", 60.0, clamp(2, TextOverflow::Token, "…"));
    assert_eq!(f.painted(), "one\ntwo…");
}

#[test]
fn a_token_wider_than_the_box_is_painted_alone() {
    let f = Fixture::new("Hello wonderful world", 20.0, clamp(1, TextOverflow::Token, "…read more"));
    assert_eq!(f.painted(), "…read more");
}

#[test]
fn cuts_never_split_grapheme_clusters() {
    let text = "ab👨‍👩‍👧‍👦👍🏽🇩🇪e\u{301}fghij";
    for width in (5..=120).step_by(3) {
        let f = Fixture::new(text, width as f32, clamp(1, TextOverflow::Clip, ""));
        let painted = f.painted();
        assert!(text.starts_with(&painted), "{painted:?} is a prefix at {width}");
        assert!(is_grapheme_boundary(text, painted.len()), "{painted:?} ends on a grapheme boundary");
    }
}

#[test]
fn rtl_text_keeps_its_logical_start() {
    let text = "שלום עולם יפה מאוד";
    let f = Fixture::new(text, 60.0, |tx, n| {
        clamp(1, TextOverflow::Token, "…")(tx, n);
        tx.edit::<Layout>(n).direction(Direction::Rtl);
    });
    let painted = f.painted();
    assert!(painted.ends_with('…') && text.starts_with(painted.trim_end_matches('…')), "{painted:?}");
    assert_eq!(painted.chars().count(), 10);
}

#[test]
fn multi_run_cuts_keep_run_styles_and_style_the_token_like_the_last_kept_run() {
    let mut store_child = NodeId::NULL;
    let f = Fixture::new("Read ", 60.0, |tx, n| {
        clamp(1, TextOverflow::Token, "…")(tx, n);
        let child = tx.create();
        tx.set_children(n, &[child]);
        tx.edit::<TextContent>(child).text("the full article");
        tx.edit::<Typography>(child).font_weight(700);
        store_child = child;
    });
    // 10 chars fit: "Read the" + "…" (the space before the token is trimmed).
    let view = f.scene.paragraphs().unwrap().paragraph_view(&f.store, f.text).unwrap();
    let runs = paragraph_runs(&view);
    assert_eq!(paragraph_text_str(&view), "Read the…");
    assert_eq!(runs.len(), 3, "root run, cut child run, token run");
    assert_eq!((runs[0].text_off.raw(), runs[0].text_len.raw()), (0, 5));
    assert_eq!((runs[1].text_off.raw(), runs[1].text_len.raw(), runs[1].font_weight), (5, 3, 700));
    assert_eq!(runs[2].node_id, store_child);
    assert_eq!((runs[2].text_off.raw(), runs[2].text_len.raw(), runs[2].font_weight), (8, 3, 700));
    assert!(!runs[2].run_flags.contains(TextRunFlags::HIDDEN));
    // The multi-run logical text stays in the paragraph text slab, uncopied.
    assert_eq!(spoken(&f.scene, &f.store, f.text), "Read the full article");
    let span = f.scene.paragraphs().unwrap().paragraph_of(f.text).unwrap();
    assert!(span.is_truncated() && span.flags & NV_PARAGRAPH_FLAG_STORE_TEXT_SLAB == 0);
}

#[test]
fn inherited_token_and_responses_to_edits() {
    let mut f = Fixture::new("Hello wonderful world", 60.0, clamp(1, TextOverflow::Token, "…more"));
    assert_eq!(f.painted(), "Hello…more");
    // Width change: re-cut.
    f.edit(|tx, n| { tx.edit::<Layout>(n).width(Length::points(90.0)); });
    assert_eq!(f.painted(), "Hello wond…more");
    // Token change.
    f.edit(|tx, n| {
        tx.edit::<Typography>(n)
            .text_overflow_token(Some(&nativeview_store::TextRes::from("›")));
    });
    assert_eq!(f.painted(), "Hello wonderfu›");
    // Text that now fits republishes the full text.
    f.edit(|tx, n| { tx.edit::<TextContent>(n).text("Hi"); });
    assert_eq!(f.painted(), "Hi");
    // Back to Ellipsis.
    f.edit(|tx, n| {
        tx.edit::<TextContent>(n).text("Hello wonderful world");
        tx.edit::<Typography>(n).text_overflow(TextOverflow::Ellipsis);
    });
    assert_eq!(f.painted(), "Hello wonderfu…");
    // Dropping the clamp republishes the full text.
    f.edit(|tx, n| { tx.edit::<Typography>(n).max_lines(None); });
    assert_eq!(f.painted(), "Hello wonderful world");

    // A parent's overflow reaches its text.
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let text = {
        let mut tx = store.tx();
        let [parent, text] = [(); 2].map(|_| tx.create());
        tx.set_children(NodeId::ROOT, &[parent]);
        tx.set_children(parent, &[text]);
        clamp(1, TextOverflow::Token, "…")(&mut tx, parent);
        tx.edit::<Typography>(parent).font_size(10.0);
        tx.edit::<Layout>(parent).width(Length::points(60.0));
        tx.edit::<TextContent>(text).text("Hello wonderful world");
        tx.commit_into(&mut changes);
        text
    };
    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    scene.set_viewport(Viewport { width: 400.0, height: 400.0, scale_factor: 1.0 });
    scene.commit_frame(&store, &changes);
    let view = scene.paragraphs().unwrap().paragraph_view(&store, text).unwrap();
    assert_eq!(paragraph_text_str(&view), "Hello won…");
    assert_eq!(spoken(&scene, &store, text), "Hello wonderful world");
}

#[test]
fn clean_frames_and_recompiles_reuse_the_cut_without_measuring() {
    let mut f = Fixture::new("Hello wonderful world", 60.0, clamp(1, TextOverflow::Token, "…more"));
    let before = f.measures();
    let empty = ChangeSet::default();
    for _ in 0..3 {
        f.scene.commit_frame(&f.store, &empty);
    }
    assert_eq!(f.measures(), before, "clean frames measure nothing");
    // A paint-only recompile restores the full text, then the memoized cut is re-applied.
    f.edit(|tx, n| { tx.edit::<Typography>(n).color(nativeview_store::Rgba::rgb(200, 0, 0)); });
    assert_eq!(f.painted(), "Hello…more");
    assert_eq!(f.measures(), before, "the memoized cut is reused");
}

#[test]
fn resizing_between_widths_allocates_nothing_once_warm() {
    let vp = |width| Viewport { width, height: 400.0, scale_factor: 1.0 };
    let mut f = Fixture::new("Hello wonderful world, a long paragraph", 60.0, |tx, n| {
        clamp(1, TextOverflow::Token, "…more")(tx, n);
        tx.edit::<Layout>(n).width(Length::percent(15.0));
    });
    let empty = ChangeSet::default();
    let frame = |f: &mut Fixture, width: f32| {
        f.scene.set_viewport(vp(width));
        f.scene.commit_frame(&f.store, &empty);
        f.painted()
    };
    let (narrow, wide) = (frame(&mut f, 400.0), frame(&mut f, 600.0));
    assert_eq!((narrow.as_str(), wide.as_str()), ("Hello…more", "Hello wond…more"));
    for _ in 0..2 {
        frame(&mut f, 400.0);
        frame(&mut f, 600.0);
    }
    let ((), allocs) = count_allocs(|| {
        for _ in 0..4 {
            f.scene.set_viewport(vp(400.0));
            f.scene.commit_frame(&f.store, &empty);
            f.scene.set_viewport(vp(600.0));
            f.scene.commit_frame(&f.store, &empty);
        }
    });
    assert_eq!(allocs, 0, "re-cutting on resize allocates nothing once warm");
    assert_eq!(frame(&mut f, 400.0), "Hello…more");
}

#[test]
fn responsive_text_overflow_token_and_semantic_color_patch_update_live() {
    use nativeview_abi::{ColorRgba, SemanticColor};
    use nativeview_store::{Rgba, RowPatch, SEMANTIC_COLOR_COUNT, TextRes};
    use nativeview_tables::media::MediaQuery;
    use nativeview_tables::rules::{RulePredicate, StyleRule, StyleRules};
    use nativeview_tables::tables::{Responsive, Visual};
    use nativeview_tables::StylePatchExt;

    let mut light = [ColorRgba::TRANSPARENT; SEMANTIC_COLOR_COUNT];
    light[SemanticColor::Primary.index()] = ColorRgba::rgb(37, 99, 235);
    light[SemanticColor::Muted.index()] = ColorRgba::rgb(100, 116, 139);

    let mut dark = [ColorRgba::TRANSPARENT; SEMANTIC_COLOR_COUNT];
    dark[SemanticColor::Primary.index()] = ColorRgba::rgb(96, 165, 250);
    dark[SemanticColor::Muted.index()] = ColorRgba::rgb(148, 163, 184);

    let mut f = Fixture::new("Hello wonderful world", 60.0, |tx, n| {
        tx.set_root_token_palette(light);
        clamp(1, TextOverflow::Ellipsis, "")(tx, n);
        tx.with_temp_resources(|scope| {
            let tok_id = scope.intern(&TextRes::from("…more"));
            let p = RowPatch::new()
                .text_overflow(TextOverflow::Token)
                .text_overflow_token_id(tok_id)
                .bind_bg_semantic(SemanticColor::Primary, Some(0.5))
                .bind_color_semantic(SemanticColor::Muted, None);
            scope.tx().edit::<Responsive>(n).style_rules(Some(&StyleRules::new(vec![
                StyleRule::new(RulePredicate::media(MediaQuery::min_width(500)), p),
            ])));
        });
    });

    // At width 400 (initial): media rule inactive -> base ellipsis.
    assert_eq!(f.painted(), "Hello won…");

    // At width 600: media rule activates -> custom TextRes token + Light semantic colors.
    let empty = ChangeSet::default();
    f.scene.set_viewport(Viewport { width: 600.0, height: 400.0, scale_factor: 1.0 });
    f.scene.commit_frame(&f.store, &empty);
    assert_eq!(f.painted(), "Hello…more");

    let light_bg = f.scene.effective_visual(&f.store, f.text).background;
    assert_eq!(
        light_bg,
        nativeview_store::SemanticColorSlot::role_alpha(SemanticColor::Primary.index() as u8, 0.5)
            .resolve(&light)
            .unwrap()
    );
    let light_run_color = {
        let pv = f.scene.paragraphs().unwrap().paragraph_view(&f.store, f.text).unwrap();
        paragraph_runs(&pv)[0].color
    };
    assert_eq!(light_run_color, Rgba::from(light[SemanticColor::Muted.index()]).0);

    // Flip root palette to Dark without touching the node: both effective_visual and paragraph run
    // color update live!
    let mut changes = ChangeSet::default();
    {
        let mut tx = f.store.tx();
        tx.set_root_token_palette(dark);
        tx.commit_into(&mut changes);
    }
    assert!(changes.tokens_changed);
    f.scene.commit_frame(&f.store, &changes);

    let dark_bg = f.scene.effective_visual(&f.store, f.text).background;
    assert_eq!(
        dark_bg,
        nativeview_store::SemanticColorSlot::role_alpha(SemanticColor::Primary.index() as u8, 0.5)
            .resolve(&dark)
            .unwrap()
    );
    let dark_run_color = {
        let pv = f.scene.paragraphs().unwrap().paragraph_view(&f.store, f.text).unwrap();
        paragraph_runs(&pv)[0].color
    };
    assert_eq!(dark_run_color, Rgba::from(dark[SemanticColor::Muted.index()]).0);
    let _ = Visual::BACKGROUND;
}

#[test]
fn inline_span_responsive_semantic_bg_and_ancestor_responsive_semantic_text_update_on_palette_flip() {
    use nativeview_abi::{ColorRgba, SemanticColor};
    use nativeview_store::{Rgba, RowPatch, SEMANTIC_COLOR_COUNT};
    use nativeview_tables::media::MediaQuery;
    use nativeview_tables::rules::{RulePredicate, StyleRule, StyleRules};
    use nativeview_tables::tables::Responsive;
    use nativeview_tables::StylePatchExt;

    let mut light = [ColorRgba::TRANSPARENT; SEMANTIC_COLOR_COUNT];
    light[SemanticColor::Primary.index()] = ColorRgba::rgb(37, 99, 235);
    light[SemanticColor::Muted.index()] = ColorRgba::rgb(100, 116, 139);

    let mut dark = [ColorRgba::TRANSPARENT; SEMANTIC_COLOR_COUNT];
    dark[SemanticColor::Primary.index()] = ColorRgba::rgb(96, 165, 250);
    dark[SemanticColor::Muted.index()] = ColorRgba::rgb(148, 163, 184);

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (para_with_span, leaf_under_resp) = {
        let mut tx = store.tx();
        tx.set_root_token_palette(light);

        // Case 1 (Blocker 2): Paragraph root with an inline Span carrying `md:bg-primary`.
        let para = tx.create();
        tx.edit::<Layout>(para).width(Length::points(200.0));
        tx.edit::<TextContent>(para).text("");
        let span = tx.create();
        tx.edit::<TextContent>(span).text("Badge");
        let span_patch = RowPatch::new().bind_bg_semantic(SemanticColor::Primary, None);
        tx.edit::<Responsive>(span).style_rules(Some(&StyleRules::new(vec![StyleRule::new(
            RulePredicate::media(MediaQuery::min_width(500)),
            span_patch,
        )])));
        tx.set_children(para, &[span]);

        // Case 2 (Blocker 3): Box ancestor carrying `md:text-muted`, with a plain leaf Text child
        // (NO own Responsive, NO own Interaction, NO own SemanticColorBindings, NO children).
        let resp_box = tx.create();
        tx.edit::<Layout>(resp_box).width(Length::points(200.0));
        let anc_patch = RowPatch::new().bind_color_semantic(SemanticColor::Muted, None);
        tx.edit::<Responsive>(resp_box).style_rules(Some(&StyleRules::new(vec![StyleRule::new(
            RulePredicate::media(MediaQuery::min_width(500)),
            anc_patch,
        )])));
        let leaf = tx.create();
        tx.edit::<TextContent>(leaf).text("Inherited leaf");
        tx.set_children(resp_box, &[leaf]);

        tx.set_children(NodeId::ROOT, &[para, resp_box]);
        tx.commit_into(&mut changes);
        (para, leaf)
    };

    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    scene.set_viewport(Viewport { width: 400.0, height: 400.0, scale_factor: 1.0 });
    scene.commit_frame(&store, &changes);

    // Narrow viewport (400 < 500): `md` inactive -> span bg is transparent.
    {
        let pv = scene.paragraphs().unwrap().paragraph_view(&store, para_with_span).unwrap();
        assert_eq!(paragraph_runs(&pv)[0].background, 0);
    }

    // Wide viewport (600 >= 500): `md` activates -> inline span gets Light Primary bg, and leaf
    // text inherits Light Muted color from its Responsive box ancestor.
    let empty = ChangeSet::default();
    scene.set_viewport(Viewport { width: 600.0, height: 400.0, scale_factor: 1.0 });
    scene.commit_frame(&store, &empty);
    {
        let pv_span = scene.paragraphs().unwrap().paragraph_view(&store, para_with_span).unwrap();
        assert_eq!(
            paragraph_runs(&pv_span)[0].background,
            Rgba::from(light[SemanticColor::Primary.index()]).0,
            "md:bg-primary on inline span must activate at md width"
        );
        let pv_leaf = scene.paragraphs().unwrap().paragraph_view(&store, leaf_under_resp).unwrap();
        assert_eq!(
            paragraph_runs(&pv_leaf)[0].color,
            Rgba::from(light[SemanticColor::Muted.index()]).0,
            "leaf text must inherit md:text-muted from Responsive box ancestor"
        );
    }

    // O(1) root palette flip Light -> Dark (zero node writes): BOTH the inline span's background
    // AND the plain leaf Text's ancestor-inherited color must update live!
    {
        let mut tx = store.tx();
        tx.set_root_token_palette(dark);
        tx.commit_into(&mut changes);
    }
    assert!(changes.tokens_changed);
    assert!(changes.touched.is_empty());
    scene.commit_frame(&store, &changes);
    {
        let pv_span = scene.paragraphs().unwrap().paragraph_view(&store, para_with_span).unwrap();
        assert_eq!(
            paragraph_runs(&pv_span)[0].background,
            Rgba::from(dark[SemanticColor::Primary.index()]).0,
            "md:bg-primary on inline span must update on palette flip"
        );
        let pv_leaf = scene.paragraphs().unwrap().paragraph_view(&store, leaf_under_resp).unwrap();
        assert_eq!(
            paragraph_runs(&pv_leaf)[0].color,
            Rgba::from(dark[SemanticColor::Muted.index()]).0,
            "leaf text inheriting md:text-muted from Responsive ancestor must update on palette flip"
        );
    }
}
