//! What Chrome computes for a value that a rule sets, and for the same value on the node itself.
//!
//! `scripts/backend-web-browser-tests.sh` runs this.

#![cfg(target_arch = "wasm32")]

use std::collections::BTreeMap;

use nativeview_backend_web::WebBackend;
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, RowPatch};
use nativeview_tables::StylePatchExt;
use nativeview_tables::container::ContainerQuery;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::rules::{StyleRule, StyleRules};
use nativeview_tables::tables::{
    ContainerType, Display, Layout, Responsive, TextContent, Typography, register_core_tables,
};
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

mod patch_fields;
use patch_fields::browser::{DIFFERS, Page, append, breathe, differences};
use patch_fields::{AROUND, Around, Way};

wasm_bindgen_test_configure!(run_in_browser);

#[wasm_bindgen_test]
async fn a_rule_comes_to_the_same_computed_style_as_the_node_itself() {
    register_core_tables();
    patch_fields::mark_all_used();
    let (mut gaps, mut compared): (BTreeMap<String, String>, usize) = (BTreeMap::new(), 0);
    for (around, table) in AROUND.into_iter().flat_map(|around| {
        patch_fields::tables()
            .into_iter()
            .map(move |table| (around, table))
    }) {
        breathe().await;
        let (mut store, mut changes, mut cases) =
            (NodeStore::new(), ChangeSet::default(), Vec::new());
        let mut tx = store.tx();
        let mut boxes = Vec::new();
        tx.with_temp_resources(|res| {
            for field in table.fields {
                for sample in patch_fields::samples(table, field, res) {
                    let ids = Way::ALL.map(|way| {
                        // Each in a box of its own, so none moves another.
                        let (outer, id) = (res.tx().create(), res.tx().create());
                        res.tx()
                            .edit::<Layout>(outer)
                            .width(Length::points(200.0))
                            .height(Length::points(100.0))
                            .flex_shrink(0.0);
                        res.tx()
                            .edit::<TextContent>(id)
                            .text("words that need more than one line here");
                        patch_fields::style(way, around, &sample, id, res);
                        res.tx().set_children(outer, &[id]);
                        boxes.push(outer);
                        id
                    });
                    cases.push((field, sample.name, ids));
                }
            }
        });
        tx.set_children(NodeId::ROOT, &boxes);
        tx.commit_into(&mut changes);
        let page = if table.name == "nv.visual" || !around.reset().is_empty() {
            Page::from_server(&store, &changes, around.reset())
        } else {
            Page::live(&store, &changes)
        };
        for (field, name, [own, set, _, cleared, default]) in cases {
            for (what, want, got) in [("set", own, set), ("cleared", default, cleared)] {
                if around == Around::NoRow && what == "cleared" {
                    continue;
                }
                compared += 1;
                for line in differences(&["", "::before"], &page.element(want), &page.element(got))
                {
                    let property = line.split(':').next().expect("a property");
                    let known = patch_fields::not_computed(table, field, property)
                        || patch_fields::not_on_this_node(around, table, field, property)
                        || DIFFERS
                            .iter()
                            .any(|entry| entry.covers(table, field, property));
                    if !known && !property.starts_with("--") {
                        gaps.entry(format!("{}.{} {what} {property}", table.name, field.name))
                            .or_insert_with(|| format!("{name} beside {around:?}: {line}"));
                    }
                }
            }
        }
    }
    assert!(compared > 2000, "{compared}");
    let list: Vec<String> = gaps
        .iter()
        .map(|(what, at)| format!("{what} ({at})"))
        .collect();
    assert!(
        list.is_empty(),
        "{} gaps (node / rule)\n{}",
        list.len(),
        list.join("\n")
    );
}

#[wasm_bindgen_test]
fn font_size_and_line_height_change_together_with_the_width() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let base = |tx: &mut nativeview_store::Transaction<'_>, rule: StyleRule| {
        let id = tx.create();
        tx.edit::<TextContent>(id).text("text");
        tx.edit::<Typography>(id)
            .font_size(16.0)
            .line_height(Length::points(20.0));
        tx.edit::<Responsive>(id)
            .style_rules(Some(&StyleRules::new(vec![rule])));
        id
    };
    let heights = [
        (Length::points(44.0), "44px"),
        (Length::percent(150.0), "45px"),
        (Length::AUTO, "normal"),
    ];
    let mut expected = Vec::new();
    for (height, css) in heights {
        let patch = || RowPatch::new().font_size(30.0).line_height(height);
        expected.push((
            base(
                &mut tx,
                StyleRule::media(MediaQuery::min_width(600), patch()),
            ),
            css,
        ));
        expected.push((
            base(
                &mut tx,
                StyleRule::container(ContainerQuery::min_width(600), patch()),
            ),
            css,
        ));
    }
    let outer = tx.create();
    tx.edit::<Layout>(outer)
        .container_type(ContainerType::InlineSize);
    tx.set_children(
        outer,
        &expected.iter().map(|(id, _)| *id).collect::<Vec<_>>(),
    );
    tx.set_children(NodeId::ROOT, &[outer]);
    tx.commit_into(&mut changes);
    let mut web = WebBackend::new();
    web.commit(&store, &changes).expect("commit");
    let html = web.render_ssr_document(&store, &Default::default());

    // A frame has a viewport of its own.
    let frame = append("iframe");
    let read = js_sys::Function::new_with_args(
        "frame,html,width",
        "frame.style.cssText = `border:0;height:400px;width:${width}px`;
         const doc = frame.contentDocument;
         if (html) { doc.open(); doc.write(html); doc.close(); }
         return [...doc.querySelectorAll('.nv')].filter((e) => e.textContent === 'text' && !e.children.length)
           .map((e) => { const s = frame.contentWindow.getComputedStyle(e); return `${s.fontSize} ${s.lineHeight}`; });",
    );
    let at = |html: Option<&str>, width: u32| -> Vec<String> {
        let out = read
            .call3(
                &JsValue::NULL,
                &frame,
                &html.map_or(JsValue::NULL, JsValue::from_str),
                &width.into(),
            )
            .expect("computed styles");
        out.unchecked_into::<js_sys::Array>()
            .iter()
            .map(|v| v.as_string().expect("text"))
            .collect()
    };
    let narrow = vec!["16px 20px".to_owned(); expected.len()];
    let wide: Vec<String> = expected
        .iter()
        .map(|(_, css)| format!("30px {css}"))
        .collect();
    assert_eq!(at(Some(&html), 400), narrow);
    assert_eq!(at(None, 800), wide);
    assert_eq!(at(None, 400), narrow, "and back");
    frame.remove();
}

#[wasm_bindgen_test]
fn no_rule_shows_what_another_hides_on_a_live_page() {
    register_core_tables();
    let hide = || {
        StyleRule::media(
            MediaQuery::min_width(1),
            RowPatch::new().display(Display::None),
        )
    };
    let height = || RowPatch::new().with(Layout::MAX_HEIGHT, Length::points(60.0));
    let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
    let mut tx = store.tx();
    let cases = [
        (
            vec![
                hide(),
                StyleRule::media(MediaQuery::min_width(2), RowPatch::new().max_lines(0)),
            ],
            "none",
        ),
        (
            vec![
                hide(),
                StyleRule::media(MediaQuery::min_width(2), RowPatch::new().max_lines(3)),
            ],
            "none",
        ),
        (
            vec![hide(), StyleRule::media(MediaQuery::min_width(2), height())],
            "none",
        ),
        (
            vec![
                StyleRule::media(
                    MediaQuery::min_width(60_000),
                    RowPatch::new().display(Display::None),
                ),
                StyleRule::media(MediaQuery::min_width(2), RowPatch::new().max_lines(0)),
            ],
            "block",
        ),
    ]
    .map(|(rules, display)| {
        let id = tx.create();
        tx.edit::<TextContent>(id).text("text");
        tx.edit::<Typography>(id)
            .max_lines(core::num::NonZeroU16::new(2));
        tx.edit::<Responsive>(id)
            .style_rules(Some(&StyleRules::new(rules)));
        (id, display)
    });
    tx.set_children(NodeId::ROOT, &cases.map(|(id, _)| id));
    tx.commit_into(&mut changes);
    let page = Page::live(&store, &changes);
    let display = js_sys::Function::new_with_args("e", "return getComputedStyle(e).display");
    for (index, (id, expected)) in cases.into_iter().enumerate() {
        let got = display
            .call1(&JsValue::NULL, &page.element(id))
            .expect("a style")
            .as_string();
        assert_eq!(got.as_deref(), Some(expected), "{index}");
    }
}
