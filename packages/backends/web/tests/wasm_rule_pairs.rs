//! What Chrome computes while two rules set one field each, and for a node that has both values.
//!
//! `scripts/backend-web-browser-tests.sh` runs this.

#![cfg(target_arch = "wasm32")]

use std::collections::{BTreeMap, BTreeSet};

use nativeview_abi::table::{FieldDesc, TableDesc};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{Layout, TextContent, Visual, register_core_tables};
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

mod patch_fields;
use patch_fields::browser::{DIFFERS, Page, breathe, differences};
use patch_fields::{
    AROUND, Around, Sample, Takes, Way, body, changed, css_of, declarations, same_property,
};

wasm_bindgen_test_configure!(run_in_browser);

type Fields = &'static [(&'static str, &'static str)];

/// Two fields that one declaration or value of CSS stands for, or that depend on each other.
struct NotTogether {
    fields: [Fields; 2],
    /// What the two rules do with the fields, in the order of `fields`. Empty for everything.
    takes: &'static [[Takes; 2]],
    /// `false` if the first field comes first in the rules.
    either_order: bool,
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

/// `docs/BACKLOG.md` has the item for these.
const NOT_TOGETHER: &[NotTogether] = &[
    NotTogether {
        fields: [TRANSFORM, TRANSFORM],
        takes: &[],
        either_order: true,
        properties: &["transform"],
        why: "one list of functions",
    },
    NotTogether {
        fields: [
            &[("nv.transform", "origin_x")],
            &[("nv.transform", "origin_y")],
        ],
        takes: &[],
        either_order: true,
        properties: &["transform-origin"],
        why: "one value for both axes",
    },
    NotTogether {
        fields: [SNAP, SNAP],
        takes: &[],
        either_order: true,
        properties: &["scroll-snap-type"],
        why: "one value for axis, strictness and pages",
    },
    NotTogether {
        fields: [
            &[("nv.scroll", "overflow_anchor")],
            &[("nv.scroll", "maintain_visible_content_position")],
        ],
        takes: &[],
        either_order: true,
        properties: &["overflow-anchor"],
        why: "one value for both, where the second one wins on a node",
    },
    NotTogether {
        fields: [
            &[("nv.interaction", "suppress_touch_action")],
            &[("nv.interaction", "authored_touch_action")],
        ],
        takes: &[],
        either_order: true,
        properties: &["touch-action"],
        why: "one value for both, where the first one wins on a node",
    },
    NotTogether {
        fields: [CLAMP, CLAMP],
        takes: &[],
        either_order: true,
        properties: &[
            "-webkit-",
            "display",
            "overflow",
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
                ("nv.typography", "text_overflow"),
                ("nv.typography", "white_space"),
            ],
            &[
                ("nv.layout", "display"),
                ("nv.layout", "max_height"),
                ("nv.scroll", "scrollbars"),
            ],
        ],
        takes: &[],
        either_order: true,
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
        fields: [
            &[("nv.visual", "background_fill")],
            &[("nv.visual", "background")],
        ],
        takes: &[],
        either_order: true,
        properties: &["background-color"],
        why: "a fill replaces the color, and the color of a later rule lies below the fill",
    },
    NotTogether {
        fields: [
            &[("nv.visual", "corner_curve")],
            &[
                ("nv.visual", "border_radius"),
                ("nv.visual", "corner_radius_mode"),
                ("nv.visual", "border_shape"),
            ],
        ],
        takes: &[],
        either_order: true,
        properties: &["border-", "corner-"],
        why: "a continuous corner is a radius and a `corner-shape` that depend on each other",
    },
    NotTogether {
        fields: [
            &[
                ("nv.visual", "border_radius"),
                ("nv.visual", "border_shape"),
            ],
            &[("nv.visual", "corner_radius_mode")],
        ],
        takes: &[[Takes::Back, Takes::Set]],
        either_order: true,
        properties: &["border-"],
        why: "a node gives its own radius to the concentric corners inside it, and a rule that makes \
              the node itself concentric reads that one",
    },
    NotTogether {
        fields: [
            &[("nv.visual", "border_shape")],
            &[("nv.visual", "corner_radius_mode")],
        ],
        takes: &[[Takes::Set, Takes::Back], [Takes::Back, Takes::Back]],
        either_order: true,
        properties: &["border-"],
        why: "the rule with the mode gives back the corners of the node, not those of a rule",
    },
    NotTogether {
        fields: [
            &[("nv.visual", "corner_shape")],
            &[("nv.visual", "corner_radius_mode")],
        ],
        takes: &[[Takes::Back, Takes::Back], [Takes::Back, Takes::Set]],
        either_order: true,
        properties: &["border-"],
        why: "each of the two hides the radius of the node, and neither rule knows that the other ends",
    },
    NotTogether {
        fields: [
            &[("nv.visual", "corner_shape")],
            &[("nv.visual", "corner_curve")],
        ],
        takes: &[[Takes::Back, Takes::Set]],
        either_order: false,
        properties: &["border-", "corner-"],
        why: "a curve has nothing to change on a node with square corners",
    },
];

/// What a node with both values cannot show: the later rule wins over the earlier one, as on native
/// hosts.
const LATER_WINS: &[NotTogether] = &[
    NotTogether {
        fields: [
            &[("nv.visual", "border_shape")],
            &[
                ("nv.visual", "border_radius"),
                ("nv.visual", "corner_curve"),
            ],
        ],
        takes: &[[Takes::Set, Takes::Set], [Takes::Set, Takes::Back]],
        either_order: false,
        properties: &["border-", "corner-"],
        why: "a rule for all corners changes those of a shape",
    },
    NotTogether {
        fields: [
            &[("nv.visual", "corner_shape")],
            &[("nv.visual", "border_shape")],
        ],
        takes: &[[Takes::Set, Takes::Set]],
        either_order: false,
        properties: &["border-", "corner-"],
        why: "a shape brings its own corners",
    },
    NotTogether {
        fields: [
            &[("nv.visual", "corner_shape")],
            &[("nv.visual", "corner_curve")],
        ],
        takes: &[[Takes::Set, Takes::Set], [Takes::Set, Takes::Back]],
        either_order: false,
        properties: &["border-", "corner-"],
        why: "a curve stands for a shape",
    },
    NotTogether {
        fields: [
            &[("nv.visual", "corner_curve")],
            &[("nv.visual", "corner_shape")],
        ],
        takes: &[[Takes::Set, Takes::Back]],
        either_order: false,
        properties: &["border-", "corner-"],
        why: "a shape stands for a curve",
    },
    NotTogether {
        fields: [
            &[("nv.visual", "box_borders")],
            &[("nv.visual", "border_width"), ("nv.visual", "border_style")],
        ],
        takes: &[[Takes::Set, Takes::Set], [Takes::Set, Takes::Back]],
        either_order: false,
        properties: &[
            "border-",
            "width",
            "height",
            "block-size",
            "inline-size",
            "perspective-origin",
            "transform-origin",
        ],
        why: "a rule for the line around the box takes the single sides back",
    },
];

impl NotTogether {
    fn covers(&self, pair: [(&str, &str); 2], takes: [Takes; 2], property: &str) -> bool {
        let of = |[x, y]: [(&str, &str); 2], takes: [Takes; 2]| {
            self.fields[0].contains(&x)
                && self.fields[1].contains(&y)
                && (self.takes.is_empty() || self.takes.contains(&takes))
        };
        let ([x, y], [first, second]) = (pair, takes);
        (of(pair, takes) || (self.either_order && of([y, x], [second, first])))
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
                        let ids =
                            [Way::Own, Way::SetByRule, Way::Unset, Way::ClearedByRule].map(|way| {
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
                let [(own, _), (_, set), (unset, _), (_, back)] = ids.map(|id| css_of(&store, id));
                let own = changed(&own, &unset)
                    .into_iter()
                    .chain(changed(&unset, &own));
                let rules = set
                    .iter()
                    .chain(&back)
                    .flat_map(|rule| declarations(body(&rule.css_rule)));
                said.properties = own.chain(rules).map(|(name, _)| name.to_owned()).collect();
                said
            })
            .collect();
        const TAKES: [[Takes; 2]; 4] = [
            [Takes::Set, Takes::Set],
            [Takes::Set, Takes::Back],
            [Takes::Back, Takes::Set],
            [Takes::Back, Takes::Back],
        ];
        // Without a row the node has nothing that a rule could take back.
        for takes in TAKES
            .into_iter()
            .take(if around == Around::NoRow { 1 } else { 4 })
        {
            breathe().await;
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
                    let pair = [(&a.sample, takes[0]), (&b.sample, takes[1])];
                    let ids = [false, true].map(|by_rules| {
                        let (outer, id) = (res.tx().create(), res.tx().create());
                        res.tx()
                            .edit::<Layout>(outer)
                            .width(Length::points(200.0))
                            .height(Length::points(100.0))
                            .flex_shrink(0.0);
                        if matches!(around, Around::Concentric | Around::ConcentricShape) {
                            // Something round to be concentric with.
                            res.tx().edit::<Visual>(outer).border_radius(30.0);
                        }
                        res.tx()
                            .edit::<TextContent>(id)
                            .text("words that need more than one line here");
                        patch_fields::style_pair(by_rules, around, pair, id, res);
                        res.tx().set_children(outer, &[id]);
                        boxes.push(outer);
                        id
                    });
                    cases.push((a, b, ids));
                }
            });
            tx.set_children(NodeId::ROOT, &boxes);
            tx.commit_into(&mut changes);
            let page = Page::from_server(&store, &changes, around.reset());
            for (a, b, [want, got]) in cases {
                compared += 1;
                for line in differences(&[""], &page.element(want), &page.element(got)) {
                    let property = line.split(':').next().expect("a property");
                    let alone = [a, b].into_iter().any(|one| {
                        let (table, field) = one.field;
                        patch_fields::not_computed(table, field, property)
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
                        .chain(LATER_WINS)
                        .position(|entry| entry.covers(names, takes, property))
                    {
                        used.insert(known);
                    } else {
                        let [x, y] = names.map(|(table, field)| format!("{table}.{field}"));
                        gaps.entry(format!(
                            "{x} {:?} + {y} {:?} {property}",
                            takes[0], takes[1]
                        ))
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
    for (index, entry) in NOT_TOGETHER.iter().chain(LATER_WINS).enumerate() {
        assert!(
            used.contains(&index),
            "{:?} go together now, take them off the list: {}",
            entry.fields,
            entry.why
        );
    }
}
