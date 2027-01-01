//! What Chrome computes for a value that a rule sets, and for the same value on the node itself.
//!
//! `CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node $PWD/scripts/wasm-browser-test-runner.mjs" cargo test -p nativeview-backend-web --target wasm32-unknown-unknown --test wasm_patch_fields`

#![cfg(target_arch = "wasm32")]

use std::collections::BTreeMap;

use nativeview_backend_web::WebBackend;
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, RowPatch};
use nativeview_tables::container::ContainerQuery;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::rules::{StyleRule, StyleRules};
use nativeview_tables::tables::{
    register_core_tables, ContainerType, Layout, Responsive, TextContent, Typography,
};
use nativeview_tables::StylePatchExt;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

mod patch_fields;
use patch_fields::{NotInRules, Way, AROUND};

/// What computes to something else and is right, or is not about rules.
const DIFFERS: &[NotInRules] = &[
    NotInRules {
        fields: &[
            ("nv.interaction", "capture_mode"),
            ("nv.interaction", "disabled"),
            ("nv.interaction", "inert"),
            ("nv.layout", "direction"),
            ("nv.scroll", "virtual_total_height"),
            ("nv.scroll", "virtual_total_width"),
        ],
        properties: &["cursor", "user-select", "touch-action", "interactivity", "unicode-bidi", "contain"],
        why: "comes from an attribute or a class of the element, which only the node has",
    },
    NotInRules {
        fields: &[("nv.layout", "display"), ("nv.layout", "min_width"), ("nv.layout", "min_height"), ("nv.layout", "max_width")],
        properties: &["display", "min-", "max-"],
        why: "the default of the node is that of its element (`inline`, `0`, `100%` for text), which a \
              rule cannot name. It says `flex`, `auto` and `none`",
    },
    NotInRules {
        fields: &[("nv.layout", "position")],
        properties: &["top", "bottom", "inset"],
        why: "the browser computes the place in the page, and every box has another",
    },
    NotInRules {
        fields: &[
            ("nv.interaction", "hit_outset_top"),
            ("nv.interaction", "hit_outset_right"),
            ("nv.interaction", "hit_outset_bottom"),
            ("nv.interaction", "hit_outset_left"),
        ],
        properties: &[""],
        why: "without outsets the ring around the hit area stays, as large as the node",
    },
    NotInRules {
        fields: &[("nv.scroll", "fading_edge_length")],
        properties: &["-webkit-mask", "mask", "animation", "scrollbar-width"],
        why: "the class of a fade stays, and its animation runs without a mask to change",
    },
    NotInRules {
        fields: &[("nv.visual", "mask_image")],
        properties: &["-webkit-mask-position", "mask-composite", "mask-mode", "mask-position", "mask-repeat", "mask-size"],
        why: "a rule sets what the mask it replaces may have set, to values that look the same",
    },
    NotInRules {
        fields: &[
            ("nv.scroll", "scroll_padding_top"),
            ("nv.scroll", "scroll_padding_right"),
            ("nv.scroll", "scroll_padding_bottom"),
            ("nv.scroll", "scroll_padding_left"),
        ],
        properties: &["scroll-padding"],
        why: "`0` and `auto` are the same",
    },
    NotInRules {
        fields: &[("nv.transform", "perspective_origin_x"), ("nv.transform", "perspective_origin_y")],
        properties: &["perspective-origin"],
        why: "a node without perspective leaves it out",
    },
    NotInRules {
        fields: &[("nv.visual", "overflow_x"), ("nv.visual", "overflow_y")],
        properties: &["overflow"],
        why: "a scroller ignores its own overflow for its axes. A rule is how it stops to scroll",
    },
    NotInRules {
        fields: &[
            ("nv.visual", "background_fill"),
            ("nv.visual", "border_corner_join"),
            ("nv.visual", "box_borders"),
            ("nv.visual", "border_style"),
            ("nv.visual", "border_width"),
        ],
        properties: &[
            "background-origin",
            "border-top-style",
            "border-right-style",
            "border-bottom-style",
            "border-left-style",
            "border-block-start-style",
            "border-block-end-style",
            "border-inline-start-style",
            "border-inline-end-style",
        ],
        why: "an origin without an image, and a style without a width",
    },
    NotInRules {
        fields: &[("nv.visual", "outline_style"), ("nv.visual", "outline_color"), ("nv.visual", "outline_width")],
        properties: &["outline"],
        why: "the parts of an outline that is not drawn",
    },
    NotInRules {
        fields: &[("nv.typography", "max_lines")],
        properties: &["-webkit-box-orient", "text-overflow"],
        why: "only count for `-webkit-box` and where the overflow is hidden",
    },
    NotInRules {
        fields: &[
            ("nv.visual", "border_radius"),
            ("nv.visual", "corner_radius_mode"),
            ("nv.visual", "corner_curve"),
            ("nv.visual", "corner_shape"),
        ],
        properties: &["border-", "corner-", "top", "right", "bottom", "left", "inset"],
        why: "on a node with a radius per corner a rule for all corners wins, and `position: relative` \
              of the drawn border stays",
    },
];

wasm_bindgen_test_configure!(run_in_browser);

fn document() -> web_sys::Document {
    web_sys::window().expect("window").document().expect("document")
}

fn mount_root() -> web_sys::Element {
    let root = document().create_element("div").expect("a mount root");
    document().body().expect("body").append_child(&root).expect("a mount root");
    root
}

fn element(root: &web_sys::Element, id: NodeId) -> web_sys::Element {
    root.query_selector(&format!("[data-nv-id=\"{}\"]", id.raw())).expect("a selector").expect("the element")
}

/// `property: value of a / value of b`, a line per property that is not the same.
fn differences(a: &web_sys::Element, b: &web_sys::Element) -> Vec<String> {
    let compare = js_sys::Function::new_with_args(
        "a,b",
        "const out = [];
         for (const part of ['', '::before']) {
           const [x, y] = [a, b].map((e) => getComputedStyle(e, part || null));
           for (const name of x) {
             const [v, w] = [x.getPropertyValue(name), y.getPropertyValue(name)];
             if (v !== w) out.push(`${name}${part}: ${v} / ${w}`);
           }
         }
         return out.join('\\n');",
    );
    let out = compare.call2(&JsValue::NULL, a, b).expect("computed styles").as_string().expect("text");
    out.lines().map(str::to_owned).collect()
}

#[wasm_bindgen_test]
fn a_rule_comes_to_the_same_computed_style_as_the_node_itself() {
    register_core_tables();
    patch_fields::mark_all_used();
    let (mut gaps, mut compared): (BTreeMap<String, String>, usize) = (BTreeMap::new(), 0);
    for (around, table) in
        AROUND.into_iter().flat_map(|around| patch_fields::tables().map(|table| (around, table)))
    {
        let root = mount_root();
        let mut web = WebBackend::mount_into(root.clone());
        let (mut store, mut changes, mut cases) = (NodeStore::new(), ChangeSet::default(), Vec::new());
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
                        res.tx().edit::<TextContent>(id).text("words that need more than one line here");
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
        web.commit(&store, &changes).expect("commit");
        for (field, name, [own, set, _, cleared, default]) in cases {
            for (what, want, got) in [("set", own, set), ("cleared", default, cleared)] {
                compared += 1;
                for line in differences(&element(&root, want), &element(&root, got)) {
                    let property = line.split(':').next().expect("a property");
                    let known = patch_fields::not_in_rules(table, field, property).is_some()
                        || DIFFERS.iter().any(|entry| entry.covers(table, field, property));
                    if !known && !property.starts_with("--") {
                        gaps.entry(format!("{}.{} {what} {property}", table.name, field.name))
                            .or_insert_with(|| format!("{name} beside {around:?}: {line}"));
                    }
                }
            }
        }
        root.remove();
    }
    assert!(compared > 2000, "{compared}");
    let list: Vec<String> = gaps.iter().map(|(what, at)| format!("{what} ({at})")).collect();
    assert!(list.is_empty(), "{} gaps (node / rule)\n{}", list.len(), list.join("\n"));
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
        tx.edit::<Typography>(id).font_size(16.0).line_height(Length::points(20.0));
        tx.edit::<Responsive>(id).style_rules(Some(&StyleRules::new(vec![rule])));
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
        expected.push((base(&mut tx, StyleRule::media(MediaQuery::min_width(600), patch())), css));
        expected.push((base(&mut tx, StyleRule::container(ContainerQuery::min_width(600), patch())), css));
    }
    let outer = tx.create();
    tx.edit::<Layout>(outer).container_type(ContainerType::InlineSize);
    tx.set_children(outer, &expected.iter().map(|(id, _)| *id).collect::<Vec<_>>());
    tx.set_children(NodeId::ROOT, &[outer]);
    tx.commit_into(&mut changes);
    let mut web = WebBackend::new();
    web.commit(&store, &changes).expect("commit");
    let html = web.render_ssr_document(&store, &Default::default());

    // A frame has a viewport of its own.
    let frame = document().create_element("iframe").expect("a frame");
    document().body().expect("body").append_child(&frame).expect("a frame");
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
            .call3(&JsValue::NULL, &frame, &html.map_or(JsValue::NULL, JsValue::from_str), &width.into())
            .expect("computed styles");
        out.unchecked_into::<js_sys::Array>().iter().map(|v| v.as_string().expect("text")).collect()
    };
    let narrow = vec!["16px 20px".to_owned(); expected.len()];
    let wide: Vec<String> = expected.iter().map(|(_, css)| format!("30px {css}")).collect();
    assert_eq!(at(Some(&html), 400), narrow);
    assert_eq!(at(None, 800), wide);
    assert_eq!(at(None, 400), narrow, "and back");
    frame.remove();
}
