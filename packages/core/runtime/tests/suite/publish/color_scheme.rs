//! The published `color_scheme` scene fact (`NV_COLOR_SCHEME_*`): the app's outermost declared
//! `color-scheme` (shallowest displayed declaring node, first in tree order), which hosts apply to
//! the system chrome they own (status / navigation bars, `theme-color`). Re-derived only when a
//! commit touches its inputs or the cascade epochs move; clean frames republish it allocation-free.

use nativeview_abi::{SceneFact, NV_COLOR_SCHEME_DARK, NV_COLOR_SCHEME_LIGHT, NV_COLOR_SCHEME_NONE};
use nativeview_engine::Viewport;
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, RowPatch, Transaction};
use nativeview_tables::media::MediaQuery;
use nativeview_tables::rules::{RulePredicate, StyleRule, StyleRules};
use nativeview_tables::tables::{ColorSchemeHint, Display, Layout, Responsive, Visual};
use nativeview_test_support::count_allocs;
use nv_runtime::{RuntimeBuilder, SurfaceRuntime};

fn viewport(width: f32) -> Viewport {
    Viewport { width, height: 600.0, scale_factor: 1.0 }
}

fn scheme(rt: &SurfaceRuntime) -> u8 {
    let guard = rt.acquire_scene().expect("acquire");
    let facts = guard.facts().expect("valid fact table");
    let value = u32::from_le_bytes(facts.bytes(SceneFact::ColorScheme).try_into().expect("one u32"));
    u8::try_from(value).expect("an NV_COLOR_SCHEME_* value")
}

struct Session {
    rt: SurfaceRuntime,
    store: NodeStore,
    changes: ChangeSet,
    enc: WireEncoder,
    buf: Vec<u8>,
}

impl Session {
    fn new() -> Self {
        Self {
            rt: RuntimeBuilder::new().viewport(viewport(1200.0)).build(),
            store: NodeStore::new(),
            changes: ChangeSet::default(),
            enc: WireEncoder::default(),
            buf: Vec::new(),
        }
    }

    fn commit<R>(&mut self, f: impl FnOnce(&mut Transaction<'_>) -> R) -> R {
        let r = {
            let mut tx = self.store.tx();
            let r = f(&mut tx);
            tx.commit_into(&mut self.changes);
            r
        };
        self.buf.clear();
        self.enc.encode(&self.store, &self.changes, &mut self.buf);
        self.rt.submit_nv02(&self.buf).expect("submit");
        r
    }
}

#[test]
fn color_scheme_fact_is_the_outermost_displayed_declaration() {
    let mut s = Session::new();
    assert_eq!(scheme(&s.rt), NV_COLOR_SCHEME_NONE, "the never-published view");

    // root > [header > badge(light), theme(contents, auto) > page]: nothing declared yet.
    let (header, badge, theme, page) = s.commit(|tx| {
        let header = tx.create();
        let badge = tx.create();
        tx.set_children(header, &[badge]);
        let theme = tx.create();
        tx.edit::<Layout>(theme).display(Display::Contents);
        let page = tx.create();
        tx.edit::<Layout>(page).height(Length::points(100.0));
        tx.set_children(theme, &[page]);
        tx.set_children(NodeId::ROOT, &[header, theme]);
        (header, badge, theme, page)
    });
    assert_eq!(scheme(&s.rt), NV_COLOR_SCHEME_NONE, "no node declares a scheme: follow the OS");

    // A deeper declaration counts when nothing shallower declares one.
    s.commit(|tx| {
        tx.edit::<Visual>(badge).color_scheme(ColorSchemeHint::Light);
    });
    assert_eq!(scheme(&s.rt), NV_COLOR_SCHEME_LIGHT);

    // The shallower theme node wins although the badge comes first in tree order; a nested
    // declaration below the theme (a light card in a dark app) does not change the app's scheme.
    s.commit(|tx| {
        tx.edit::<Visual>(theme).color_scheme(ColorSchemeHint::Dark);
        tx.edit::<Visual>(page).color_scheme(ColorSchemeHint::Light);
    });
    assert_eq!(scheme(&s.rt), NV_COLOR_SCHEME_DARK, "display: contents declarers count");

    // A `color-scheme` word edit alone re-derives it.
    s.commit(|tx| {
        tx.edit::<Visual>(theme).color_scheme(ColorSchemeHint::Light);
    });
    assert_eq!(scheme(&s.rt), NV_COLOR_SCHEME_LIGHT);
    s.commit(|tx| {
        tx.edit::<Visual>(theme).color_scheme(ColorSchemeHint::Dark);
    });
    assert_eq!(scheme(&s.rt), NV_COLOR_SCHEME_DARK);

    // A hidden declarer declares nothing: the next level decides (the page's own light).
    s.commit(|tx| {
        tx.edit::<Layout>(theme).display(Display::None);
    });
    assert_eq!(scheme(&s.rt), NV_COLOR_SCHEME_LIGHT, "the badge (depth 2) is the outermost displayed one");
    s.commit(|tx| {
        tx.edit::<Layout>(header).display(Display::None);
    });
    assert_eq!(scheme(&s.rt), NV_COLOR_SCHEME_NONE, "every declarer hidden");
    s.commit(|tx| {
        tx.edit::<Layout>(header).display(Display::Flex);
        tx.edit::<Layout>(theme).display(Display::Contents);
    });
    assert_eq!(scheme(&s.rt), NV_COLOR_SCHEME_DARK);

    // Unrelated edits keep the value (and skip the walk).
    s.commit(|tx| {
        tx.edit::<Layout>(page).height(Length::points(180.0));
        tx.edit::<Visual>(page).opacity(0.5);
    });
    assert_eq!(scheme(&s.rt), NV_COLOR_SCHEME_DARK);

    // Removing the declarer re-derives from what is left.
    s.commit(|tx| {
        tx.set_children(NodeId::ROOT, &[header]);
        tx.remove(theme);
    });
    assert_eq!(scheme(&s.rt), NV_COLOR_SCHEME_LIGHT);
}

#[test]
fn color_scheme_fact_follows_responsive_rules_and_republishes_without_allocating() {
    let mut s = Session::new();
    s.commit(|tx| {
        let theme = tx.create();
        tx.edit::<Visual>(theme).color_scheme(ColorSchemeHint::Light);
        let mut patch = RowPatch::new();
        patch.set(Visual::COLOR_SCHEME, ColorSchemeHint::Dark);
        tx.edit::<Responsive>(theme)
            .style_rules(Some(&StyleRules::new(vec![StyleRule::new(
                RulePredicate::media(MediaQuery::max_width(800)),
                patch,
            )])));
        tx.set_children(NodeId::ROOT, &[theme]);
    });
    assert_eq!(scheme(&s.rt), NV_COLOR_SCHEME_LIGHT, "wide viewport: the base row");
    s.rt.set_viewport(viewport(600.0)).expect("set_viewport");
    let _ = s.rt.tick(0.0).expect("tick");
    assert_eq!(scheme(&s.rt), NV_COLOR_SCHEME_DARK, "the @media patch applies");
    s.rt.set_viewport(viewport(1200.0)).expect("set_viewport");
    let _ = s.rt.tick(0.0).expect("tick");
    assert_eq!(scheme(&s.rt), NV_COLOR_SCHEME_LIGHT);

    let _ = s.rt.tick(0.0).expect("tick");
    let (_, allocs) = count_allocs(|| {
        for _ in 0..32 {
            assert!(!s.rt.tick(0.0).expect("tick"));
        }
    });
    assert_eq!(allocs, 0, "clean frames republish color_scheme without allocating");
    assert_eq!(scheme(&s.rt), NV_COLOR_SCHEME_LIGHT);
}
