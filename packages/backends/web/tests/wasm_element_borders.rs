//! The border of a rule on every kind of element, against the same border on the node itself. An
//! element has a border of its own in the base layer or in the browser.
//!
//! `scripts/backend-web-browser-tests.sh` runs this.

#![cfg(target_arch = "wasm32")]

use nativeview_backend_web::WebBackend;
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba, RowPatch, RowPatchView};
use nativeview_tables::media::MediaQuery;
use nativeview_tables::rules::{StyleRule, StyleRules};
use nativeview_tables::tables::{
    BorderStyle, BoxBorders, Responsive, TextContent, Visual, register_core_tables,
};
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

mod patch_fields;
use patch_fields::browser::append;

wasm_bindgen_test_configure!(run_in_browser);

/// Every tag of `SemanticElement` and of the modules, and every input that the browser draws.
const ELEMENTS: &str = "div dialog details summary form p span strong em s code kbd br pre table thead \
    tbody tr th td nav main article aside header footer section button label tfoot caption colgroup \
    col hr a img video canvas iframe ul ol li h1 blockquote fieldset legend progress meter select \
    textarea input:text input:checkbox input:radio input:range input:color input:date input:file \
    input:search input:button svg div.reset button.reset a.reset table.reset";

/// The color comes from the element where neither the node nor the base layer says one. A `reset` has
/// a class of a module in the base layer with `border: 0`, which is `none` in the color of the text.
const OWN_COLOR: &[&str] = &["hr", "select", "input", "reset"];

#[wasm_bindgen_test]
fn a_rule_draws_the_border_that_the_node_itself_draws_on_every_element() {
    register_core_tables();
    patch_fields::mark_all_used();
    let red = || Rgba::rgb(255, 0, 0);
    let width = || RowPatch::new().with(Visual::BORDER_WIDTH, 3.0);
    let line = || width().with(Visual::BORDER_COLOR, red());
    let style = |style| RowPatch::new().with(Visual::BORDER_STYLE, style);
    let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
    let mut tx = store.tx();
    let mut cases = Vec::new();
    tx.with_temp_resources(|res| {
        let mut sides = BoxBorders::EMPTY;
        sides.set_side_width(0, 5.0);
        let plain = res.intern(&sides);
        sides.set_side_style(0, BorderStyle::Dotted);
        let dotted = res.intern(&sides);
        let mut style_only = BoxBorders::EMPTY;
        style_only.set_side_style(0, BorderStyle::Dotted);
        let only_dotted = res.intern(&style_only);
        let side = |id| RowPatch::new().with_res_id(Visual::BOX_BORDERS, id);
        let solid = || style(BorderStyle::Solid);
        let dashed = || style(BorderStyle::Dashed);
        let none = || style(BorderStyle::None);
        for (what, base, rules) in [
            ("width", RowPatch::new(), vec![width()]),
            ("line", RowPatch::new(), vec![line()]),
            (
                "line without a width",
                RowPatch::new(),
                vec![line().with(Visual::BORDER_WIDTH, 0.0)],
            ),
            (
                "line in two rules",
                RowPatch::new(),
                vec![width(), RowPatch::new().with(Visual::BORDER_COLOR, red())],
            ),
            ("dashed below", RowPatch::new(), vec![dashed(), line()]),
            ("dashed above", RowPatch::new(), vec![line(), dashed()]),
            ("none below", RowPatch::new(), vec![none(), line()]),
            ("none above", RowPatch::new(), vec![line(), none()]),
            ("solid above", RowPatch::new(), vec![line(), solid()]),
            ("side", RowPatch::new(), vec![line(), side(plain)]),
            (
                "dashed side",
                RowPatch::new(),
                vec![dashed(), line(), side(plain)],
            ),
            ("dotted side", RowPatch::new(), vec![line(), side(dotted)]),
            ("dotted side of the node", side(dotted), vec![line()]),
            ("plain side of the node", side(plain), vec![line()]),
            ("dashed node", dashed(), vec![line()]),
            (
                "node with a line",
                line(),
                vec![width().with(Visual::BORDER_WIDTH, 6.0)],
            ),
        ] {
            let ids = [false, true].map(|by_rules| {
                let id = res.tx().create();
                res.tx().edit::<TextContent>(id).text("text");
                // A rule for the line around the box takes the width of a side of the node away.
                let base = match what {
                    "dotted side of the node" if !by_rules => side(only_dotted),
                    "plain side of the node" if !by_rules => RowPatch::new(),
                    _ => base.clone(),
                };
                let own = [&base]
                    .into_iter()
                    .chain(rules.iter().filter(|_| !by_rules));
                for patch in own {
                    let words = patch_fields::patch_words(patch);
                    res.tx()
                        .apply_row_patch(id, RowPatchView::from_words(&words).expect("a patch"));
                }
                if by_rules {
                    let rules = rules.iter().zip(1..).map(|(patch, width)| {
                        StyleRule::media(MediaQuery::min_width(width), patch.clone())
                    });
                    let rules = StyleRules::new(rules.collect::<Vec<_>>());
                    res.tx().edit::<Responsive>(id).style_rules(Some(&rules));
                }
                id
            });
            cases.push((what, ids));
        }
    });
    let ids: Vec<NodeId> = cases.iter().flat_map(|(_, ids)| *ids).collect();
    tx.set_children(NodeId::ROOT, &ids);
    tx.commit_into(&mut changes);
    let mut web = WebBackend::new();
    web.commit(&store, &changes).expect("commit");
    let html = web.render_ssr_document(&store, &Default::default());
    let frame = append("iframe");
    let read = js_sys::Function::new_with_args(
        "frame,html,ids,tags",
        "frame.style.cssText = 'border:0;width:1000px;height:800px';
         const doc = frame.contentDocument;
         doc.open(); doc.write(html + '<style>@layer nv-base{.reset{border:0}}</style>'); doc.close();
         const out = [];
         for (const tag of tags.split(/ +/)) {
           const [name, type] = tag.split(/[:.]/);
           const styles = ids.split(' ').map((id) => {
             const like = doc.querySelector(`[data-nv-id=\"${id}\"]`);
             const e = name === 'svg' ? doc.createElementNS('http://www.w3.org/2000/svg', name) : doc.createElement(name);
             if (tag.includes(':')) e.type = type;
             e.setAttribute('class', like.getAttribute('class') + (tag.includes('.') ? ' reset' : ''));
             if (like.getAttribute('style')) e.setAttribute('style', like.getAttribute('style'));
             doc.body.append(e);
             const s = frame.contentWindow.getComputedStyle(e);
             const value = ['top', 'right', 'bottom', 'left'].map((side) =>
               ['width', 'style', 'color'].map((part) => s.getPropertyValue(`border-${side}-${part}`)).join(' ')).join(', ');
             e.remove();
             return value;
           });
           styles.forEach((value, i) => out.push(`${tag}|${i}|${value}`));
         }
         return out.join('\\n');",
    );
    let list = ids
        .iter()
        .map(|id| id.raw().to_string())
        .collect::<Vec<_>>()
        .join(" ");
    let args = js_sys::Array::of4(&frame, &html.into(), &list.into(), &ELEMENTS.into());
    let out = read
        .apply(&JsValue::NULL, &args)
        .expect("computed styles")
        .as_string()
        .expect("text");
    frame.unchecked_into::<web_sys::Element>().remove();
    let values: Vec<&str> = out.lines().collect();
    let mut wrong = Vec::new();
    for of_element in values.chunks(ids.len()) {
        for (pair, (what, _)) in of_element.chunks(2).zip(&cases) {
            let [(tag, own), (_, rule)] = [pair[0], pair[1]].map(|line| {
                let mut parts = line.splitn(3, '|');
                (parts.next().expect("a tag"), parts.nth(1).expect("a value"))
            });
            let own_color = tag.split([':', '.']).any(|part| OWN_COLOR.contains(&part));
            let same = if *what == "line without a width" {
                // A node cannot say so, and keeps the line that the browser draws.
                rule.matches("0px ").count() == 4
            } else if own_color && !own.contains("rgb(255, 0, 0)") {
                // Only the widths and the styles.
                let parts = |value: &str| {
                    value
                        .split(", ")
                        .filter_map(|side| side.split_once("px "))
                        .map(|(width, rest)| {
                            (
                                width.to_owned(),
                                rest.split(' ').next().unwrap_or_default().to_owned(),
                            )
                        })
                        .collect::<Vec<_>>()
                };
                parts(own) == parts(rule)
            } else {
                own == rule
            };
            if !same {
                wrong.push(format!("{tag}, {what}: node {own} / rule {rule}"));
            }
            if *what == "line" {
                assert!(
                    own.starts_with("3px solid rgb(255, 0, 0)")
                        || ["br", "input:checkbox", "input:radio"].contains(&tag),
                    "{tag}: {own}"
                );
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "{} borders\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}
