//! What Chrome computes while two rules set one field each, and for a node that has both values.
//!
//! `scripts/backend-web-browser-tests.sh` runs this.

#![cfg(target_arch = "wasm32")]

use std::collections::{BTreeMap, BTreeSet};

use nativeview_abi::table::{FieldDesc, TableDesc};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{Layout, TextContent, register_core_tables};
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

mod patch_fields;
use patch_fields::browser::{DIFFERS, Page, breathe, differences};
use patch_fields::{AROUND, Sample, Way, body, changed, css_of, declarations, same_property};

wasm_bindgen_test_configure!(run_in_browser);

type Fields = &'static [(&'static str, &'static str)];

/// Two fields that one declaration or value of CSS stands for. While two rules set one each, CSS
/// takes the later rule, and the other field keeps the value of the node.
struct NotTogether {
    fields: [Fields; 2],
    properties: &'static [&'static str],
    why: &'static str,
}

const TRANSFORM: Fields = &[
    ("nv.transform", "rotate_deg"),
    ("nv.transform", "rotate_x"),
    ("nv.transform", "rotate_y"),
    ("nv.transform", "scale_x"),
    ("nv.transform", "scale_y"),
    ("nv.transform", "skew_x"),
    ("nv.transform", "skew_y"),
    ("nv.transform", "translate_x"),
    ("nv.transform", "translate_y"),
    ("nv.transform", "translate_z"),
];
const SNAP: Fields = &[
    ("nv.scroll", "scroll_snap_axis"),
    ("nv.scroll", "scroll_snap_strictness"),
    ("nv.scroll", "paging"),
];
const CLAMP: Fields = &[
    ("nv.typography", "max_lines"),
    ("nv.typography", "text_overflow"),
    ("nv.typography", "text_overflow_token"),
    ("nv.typography", "white_space"),
];
const CORNERS: Fields = &[
    ("nv.visual", "border_shape"),
    ("nv.visual", "border_radius"),
    ("nv.visual", "corner_radius_mode"),
    ("nv.visual", "corner_curve"),
    ("nv.visual", "corner_shape"),
    ("nv.visual", "corners_logical"),
    ("nv.visual", "clip_path"),
];

/// `docs/BACKLOG.md` has the item for these.
const NOT_TOGETHER: &[NotTogether] = &[
    NotTogether {
        fields: [TRANSFORM, TRANSFORM],
        properties: &["transform"],
        why: "one list of functions",
    },
    NotTogether {
        fields: [
            &[("nv.transform", "origin_x")],
            &[("nv.transform", "origin_y")],
        ],
        properties: &["transform-origin"],
        why: "one value for both axes",
    },
    NotTogether {
        fields: [SNAP, SNAP],
        properties: &["scroll-snap-type"],
        why: "one value for axis, strictness and pages",
    },
    NotTogether {
        fields: [
            &[("nv.scroll", "overflow_anchor")],
            &[("nv.scroll", "maintain_visible_content_position")],
        ],
        properties: &["overflow-anchor"],
        why: "one value for both, where the second one wins on a node",
    },
    NotTogether {
        fields: [
            &[("nv.interaction", "suppress_touch_action")],
            &[("nv.interaction", "authored_touch_action")],
        ],
        properties: &["touch-action"],
        why: "one value for both, where the first one wins on a node",
    },
    NotTogether {
        fields: [CLAMP, CLAMP],
        properties: &[
            "-webkit-",
            "display",
            "max-",
            "text-overflow",
            "height",
            "block-size",
            "perspective-origin",
            "transform-origin",
        ],
        why: "which of the three ways to clamp depends on all of them",
    },
    NotTogether {
        fields: [
            &[
                ("nv.typography", "max_lines"),
                ("nv.typography", "white_space"),
            ],
            &[
                ("nv.layout", "display"),
                ("nv.layout", "max_height"),
                ("nv.scroll", "scrollbars"),
            ],
        ],
        properties: &[
            "display",
            "overflow",
            "max-",
            "height",
            "block-size",
            "inline-size",
            "width",
            "perspective-origin",
            "transform-origin",
        ],
        why: "a clamp is made of `display`, `overflow` and `max-height`",
    },
    NotTogether {
        fields: [CORNERS, CORNERS],
        properties: &["border-", "corner-", "clip-path"],
        why: "the radii of a box come from the shape, the radius, the mode and the curve",
    },
    NotTogether {
        fields: [
            &[("nv.visual", "box_borders")],
            &[("nv.visual", "border_width"), ("nv.visual", "border_style")],
        ],
        properties: &[
            "border-",
            "width",
            "height",
            "block-size",
            "inline-size",
            "perspective-origin",
            "transform-origin",
        ],
        why: "a side wins over the line around the box, also over one of a later rule",
    },
    NotTogether {
        fields: [
            &[("nv.visual", "background_fill")],
            &[("nv.visual", "background")],
        ],
        properties: &["background-color"],
        why: "a fill replaces the color, and the color of a later rule lies below the fill",
    },
];

impl NotTogether {
    fn covers(&self, pair: [(&str, &str); 2], property: &str) -> bool {
        let [a, b] = self.fields;
        let of = |x: (&str, &str), y: (&str, &str)| a.contains(&x) && b.contains(&y);
        (of(pair[0], pair[1]) || of(pair[1], pair[0]))
            && self
                .properties
                .iter()
                .any(|start| property.starts_with(start))
    }
}

/// A value of a field, and what it says alone: as a style of the node and in a rule.
struct Said {
    field: (&'static TableDesc, &'static FieldDesc),
    sample: Sample,
    properties: Vec<String>,
}

#[wasm_bindgen_test]
async fn two_rules_come_to_the_same_computed_style_as_a_node_with_both_values() {
    register_core_tables();
    patch_fields::mark_all_used();
    let (mut gaps, mut used, mut compared) =
        (BTreeMap::<String, String>::new(), BTreeSet::new(), 0);
    for (round, around) in AROUND.into_iter().enumerate() {
        breathe().await;
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let (mut tx, mut alone) = (store.tx(), Vec::new());
        tx.with_temp_resources(|res| {
            for table in patch_fields::tables() {
                for field in table.fields {
                    let mut samples = patch_fields::samples(table, field, res);
                    samples.retain(|sample| sample.set != sample.clear);
                    // The first value in one round and the last in the next: all pairs of all values
                    // would take minutes.
                    let sample = if round % 2 == 0 {
                        samples.pop()
                    } else {
                        samples.into_iter().next()
                    };
                    if let Some(sample) = sample {
                        let ids = [Way::Own, Way::SetByRule, Way::Unset].map(|way| {
                            let id = res.tx().create();
                            patch_fields::style(way, around, &sample, id, res);
                            id
                        });
                        alone.push((
                            Said {
                                field: (table, field),
                                sample,
                                properties: Vec::new(),
                            },
                            ids,
                        ));
                    }
                }
            }
        });
        let ids: Vec<NodeId> = alone.iter().flat_map(|(_, ids)| *ids).collect();
        tx.set_children(NodeId::ROOT, &ids);
        tx.commit_into(&mut ChangeSet::default());
        let said: Vec<Said> = alone
            .into_iter()
            .map(|(mut said, ids)| {
                let [(own, _), (_, rules), (unset, _)] = ids.map(|id| css_of(&store, id));
                let own = changed(&own, &unset)
                    .into_iter()
                    .chain(changed(&unset, &own));
                let rules = rules
                    .iter()
                    .flat_map(|rule| declarations(body(&rule.css_rule)));
                said.properties = own.chain(rules).map(|(name, _)| name.to_owned()).collect();
                said
            })
            .collect();
        let mut tx = store.tx();
        let (mut boxes, mut cases) = (Vec::new(), Vec::new());
        tx.with_temp_resources(|res| {
            for (a, b) in said.iter().flat_map(|a| said.iter().map(move |b| (a, b))) {
                let meet = || {
                    a.properties
                        .iter()
                        .any(|x| b.properties.iter().any(|y| same_property(x, y)))
                };
                if core::ptr::eq(a.field.1, b.field.1) || !meet() {
                    continue;
                }
                let ids = [false, true].map(|by_rules| {
                    let (outer, id) = (res.tx().create(), res.tx().create());
                    res.tx()
                        .edit::<Layout>(outer)
                        .width(Length::points(200.0))
                        .height(Length::points(100.0))
                        .flex_shrink(0.0);
                    res.tx()
                        .edit::<TextContent>(id)
                        .text("words that need more than one line here");
                    patch_fields::style_pair(by_rules, around, [&a.sample, &b.sample], id, res);
                    res.tx().set_children(outer, &[id]);
                    boxes.push(outer);
                    id
                });
                cases.push((a, b, ids));
            }
        });
        tx.set_children(NodeId::ROOT, &boxes);
        tx.commit_into(&mut changes);
        let page = Page::from_server(&store, &changes);
        for (a, b, [want, got]) in cases {
            compared += 1;
            for line in differences(&[""], &page.element(want), &page.element(got)) {
                let property = line.split(':').next().expect("a property");
                let alone = [a, b].into_iter().any(|one| {
                    let (table, field) = one.field;
                    patch_fields::not_in_rules(table, field, property).is_some()
                        || patch_fields::not_on_this_node(around, table, field, property)
                        || DIFFERS
                            .iter()
                            .any(|entry| entry.covers(table, field, property))
                });
                if alone || property.starts_with("--") {
                    continue;
                }
                let names = [a, b].map(|one| (one.field.0.name, one.field.1.name));
                if let Some(known) = NOT_TOGETHER
                    .iter()
                    .position(|entry| entry.covers(names, property))
                {
                    used.insert(known);
                } else {
                    let [x, y] = names.map(|(table, field)| format!("{table}.{field}"));
                    gaps.entry(format!("{x} + {y} {property}"))
                        .or_insert_with(|| {
                            format!(
                                "{}, {} beside {around:?}: {line}",
                                a.sample.name, b.sample.name
                            )
                        });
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
        "{} gaps (node / rules)\n{}",
        list.len(),
        list.join("\n")
    );
    for (index, entry) in NOT_TOGETHER.iter().enumerate() {
        assert!(
            used.contains(&index),
            "{:?} go together now, take them off the list: {}",
            entry.fields,
            entry.why
        );
    }
}
