//! Raw-prop scenarios: CSS slots, ARIA/input mapping, semantic retags, image fit and canvas
//! draw lists, each across multi-frame add/update/remove sequences.

use nve_abi::{
    ColorRgba, ComponentKind as K, Dimension, LayoutProps, RawPropValue as V, StyleProps,
    ROOT_NODE_ID as ROOT,
};
use nve_components::canvas_ir::DrawListBuilder;

use crate::frame;
use crate::scenarios::{edge_draw_list, full_draw_list, nodes, s, sc, style};

pub fn raw_prop_scenarios() -> Vec<(&'static str, Vec<Vec<u8>>)> {
    vec![
        sc(
            "raw_css_props",
            vec![
                frame(|b| {
                    let ids = nodes(b, K::View, 2..=6);
                    b.set_raw_prop(2, "fontWeight", &s(" bold "));
                    b.set_raw_prop(2, "text-align", &s("center"));
                    b.set_raw_prop(2, "boxShadow", &s("0 1px 2px rgba(0,0,0,0.25)"));
                    b.set_raw_prop(2, "overflow", &s("hidden"));
                    b.set_raw_prop(2, "flexWrap", &s(" wrap "));
                    b.set_raw_prop(3, "flex_wrap", &s("NoWrap"));
                    b.set_raw_prop(4, "flex-wrap", &s("wrap-reverse"));
                    b.set_raw_prop(3, "font_weight", &V::I64(700));
                    b.set_raw_prop(3, "textAlign", &s("LEFT"));
                    b.set_raw_prop(3, "box_shadow", &s("None"));
                    b.set_raw_prop(3, "overflow", &s("Visible"));
                    b.set_raw_prop(4, "font-weight", &V::F64(600.5));
                    b.set_raw_prop(4, "text_align", &s("start"));
                    b.set_raw_prop(4, "box-shadow", &V::Bool(true));
                    b.set_raw_prop(5, "font-weight", &s("\u{85}\u{3000}600\u{2028}"));
                    b.set_raw_prop(5, "text-align", &s("\u{feff}right"));
                    b.set_raw_prop(5, "fontWeight", &s("normal"));
                    b.set_raw_prop(6, "font-weight", &s("400"));
                    b.set_raw_prop(6, "text-align", &s("   "));
                    b.set_raw_prop(6, "overflow", &V::F64(f64::NAN));
                    b.set_children(ROOT, &ids);
                }),
                frame(|b| {
                    b.set_raw_prop(2, "fontWeight", &V::Null);
                    b.set_raw_prop(2, "overflow", &s("scroll"));
                    b.set_raw_prop(2, "flex-wrap", &V::Null);
                    b.set_raw_prop(3, "flex-wrap", &s("wrap"));
                    b.set_raw_prop(3, "font_weight", &V::Bytes(vec![1, 2]));
                    b.set_raw_prop(4, "box-shadow", &s("inset 0 0 0 1px #00ff00"));
                }),
            ],
        ),
        sc(
            "raw_css_inheritance",
            vec![
                frame(|b| {
                    b.create_node(2, K::Text, None);
                    b.create_node(3, K::Text, None);
                    b.create_node(4, K::Text, None);
                    b.set_text(3, "leaf");
                    b.set_text(4, "leaf 2");
                    b.set_raw_prop(2, "fontWeight", &s("bold"));
                    b.set_raw_prop(2, "textAlign", &s("center"));
                    b.set_style(2, &style(ColorRgba::rgb(9, 9, 9)));
                    b.set_children(2, &[3, 4]);
                    b.set_children(ROOT, &[2]);
                }),
                frame(|b| {
                    b.set_raw_prop(2, "fontWeight", &s("300"));
                    b.set_raw_prop(4, "fontWeight", &s("900"));
                }),
            ],
        ),
        sc(
            "object_fit",
            vec![
                frame(|b| {
                    let values = [
                        s("cover"),
                        s(" STRETCH "),
                        s("center"),
                        s("contain"),
                        s("fill"),
                        s("None"),
                        s("scale-down"),
                        s("scaledown"),
                        s("bogus"),
                        V::I64(1),
                        V::I64(3),
                        V::I64(9),
                        V::I64(-1),
                        V::F64(1.0),
                        V::Bool(true),
                    ];
                    let keys = ["resizeMode", "resize_mode", "objectFit", "object-fit"];
                    let mut ids = Vec::new();
                    for (i, v) in values.iter().enumerate() {
                        let id = 2 + i as u32;
                        b.create_node(id, if i % 2 == 0 { K::Image } else { K::View }, None);
                        b.set_raw_prop(id, keys[i % 4], v);
                        ids.push(id);
                    }
                    b.set_children(ROOT, &ids);
                }),
                frame(|b| {
                    b.set_raw_prop(2, "resizeMode", &V::Null);
                    b.set_raw_prop(3, "resize_mode", &s("contain"));
                }),
            ],
        ),
        sc(
            "aria_mapping",
            vec![
                frame(|b| {
                    let ids = nodes(b, K::View, 2..=6);
                    b.set_raw_prop(2, "accessibilityLabel", &s("Close \"dialog\" <now> & go"));
                    b.set_raw_prop(2, "accessibilityRole", &s("button"));
                    b.set_raw_prop(2, "accessibilityHint", &s("Closes it"));
                    b.set_raw_prop(3, "accessibility_label", &s("snake"));
                    b.set_raw_prop(3, "accessibility_role", &s("listitem"));
                    b.set_raw_prop(3, "accessibility_hint", &s("hint"));
                    b.set_raw_prop(4, "accessibilityLabel", &s(""));
                    b.set_raw_prop(4, "accessibilityRole", &V::I64(3));
                    b.set_raw_prop(5, "accessibilityLabel", &V::Null);
                    b.set_raw_prop(
                        5,
                        "accessibility_label",
                        &s("shadowed by the camelCase Null"),
                    );
                    b.set_raw_prop(6, "accessibility_label", &s("only snake"));
                    b.set_children(ROOT, &ids);
                }),
                frame(|b| {
                    b.set_raw_prop(2, "accessibilityLabel", &V::Null);
                    b.set_raw_prop(2, "accessibilityHint", &s(""));
                    b.set_raw_prop(3, "accessibility_role", &V::Bool(true));
                }),
            ],
        ),
        sc(
            "disabled_readonly_secure",
            vec![
                frame(|b| {
                    let truthy = [
                        V::Bool(true),
                        s("yes"),
                        s(" FALSE "),
                        s("0"),
                        s("off"),
                        s("No"),
                        s(""),
                        V::I64(1),
                        V::I64(0),
                        V::F64(0.0),
                        V::F64(f64::NAN),
                        V::Null,
                        V::Bytes(vec![1]),
                        s("\u{85}"),
                    ];
                    let mut ids = Vec::new();
                    for (i, v) in truthy.iter().enumerate() {
                        let id = 2 + i as u32;
                        b.create_node(
                            id,
                            if i % 3 == 0 {
                                K::TextInput
                            } else {
                                K::Pressable
                            },
                            None,
                        );
                        b.set_raw_prop(id, "disabled", v);
                        b.set_raw_prop(id, ["readOnly", "read_only", "readonly"][i % 3], v);
                        b.set_raw_prop(id, ["secureTextEntry", "secure_text_entry"][i % 2], v);
                        ids.push(id);
                    }
                    b.set_children(ROOT, &ids);
                }),
                frame(|b| {
                    b.set_raw_prop(2, "disabled", &V::Bool(false));
                    b.set_raw_prop(2, "secureTextEntry", &s("off"));
                    b.set_raw_prop(5, "readOnly", &V::Null);
                }),
            ],
        ),
        sc(
            "semantic_tags",
            vec![
                frame(|b| {
                    let ids = nodes(b, K::Text, 2..=9);
                    let levels = [
                        V::I64(1),
                        s(" 3 "),
                        V::F64(5.9),
                        V::I64(9),
                        V::I64(0),
                        V::Null,
                        s("99999999999999999999"),
                        s("abc"),
                    ];
                    for (id, lv) in ids.iter().zip(levels) {
                        b.set_raw_prop(*id, "accessibilityRole", &s("heading"));
                        if lv != V::Null {
                            b.set_raw_prop(
                                *id,
                                ["ariaLevel", "aria-level", "aria_level"][*id as usize % 3],
                                &lv,
                            );
                        }
                        b.set_text(*id, "Heading");
                    }
                    let roles = [
                        "navigation",
                        " Main ",
                        "article",
                        "complementary",
                        "banner",
                        "contentinfo",
                        "code",
                        "codeblock",
                        "link",
                        "link",
                    ];
                    let mut more = Vec::new();
                    for (i, role) in roles.iter().enumerate() {
                        let id = 20 + i as u32;
                        b.create_node(id, if i % 2 == 0 { K::View } else { K::Text }, None);
                        if id != 21 {
                            b.set_text(id, "body"); // 21 gets an element child (text + children diverge)
                        }
                        b.set_raw_prop(id, "accessibility_role", &s(role));
                        more.push(id);
                    }
                    b.set_raw_prop(28, "href", &s(" /docs "));
                    b.set_raw_prop(29, "href", &s("  "));
                    b.create_node(40, K::Text, None);
                    b.set_text(40, "child");
                    b.set_children(21, &[40]);
                    b.set_children(ROOT, &[ids, more].concat());
                }),
                frame(|b| {
                    b.set_raw_prop(2, "accessibilityRole", &s("none"));
                    b.set_raw_prop(27, "accessibility_role", &s("main"));
                    b.set_raw_prop(28, "href", &V::Null);
                    b.set_raw_prop(29, "href", &s("/now"));
                    b.set_raw_prop(21, "accessibility_role", &s("CODEBLOCK"));
                    b.set_text(27, "after");
                }),
            ],
        ),
        sc(
            "images",
            vec![
                frame(|b| {
                    let ids = nodes(b, K::Image, 2..=6);
                    b.set_raw_prop(2, "uri", &s("https://x.test/a.png?q=1&r=\"2\""));
                    b.set_raw_prop(2, "alt", &s("A <b>"));
                    b.set_raw_prop(3, "src", &s("/src.png"));
                    b.set_raw_prop(3, "uri", &s("/uri.png"));
                    b.set_raw_prop(4, "alt", &s(""));
                    b.set_raw_prop(4, "src", &s(""));
                    b.set_raw_prop(5, "src", &V::Null);
                    b.set_raw_prop(5, "uri", &s("/hidden-by-null-src.png"));
                    b.set_raw_prop(6, "uri", &V::I64(5));
                    b.set_children(ROOT, &ids);
                }),
                frame(|b| {
                    b.set_raw_prop(2, "uri", &V::Null);
                    b.set_raw_prop(3, "src", &V::Null);
                }),
            ],
        ),
        sc(
            "inputs",
            vec![
                frame(|b| {
                    let ids = nodes(b, K::TextInput, 2..=3);
                    b.set_text(2, "hello");
                    b.set_raw_prop(2, "placeholder", &s("Type…"));
                    b.set_raw_prop(2, "maxLength", &V::I64(40));
                    b.set_text(3, "");
                    b.set_children(ROOT, &ids);
                }),
                frame(|b| b.set_text(2, "hello world 🌍")),
            ],
        ),
        sc(
            "canvas_draw_lists",
            vec![
                frame(|b| {
                    let ids = nodes(b, K::SkiaCanvas, 2..=9);
                    let full = full_draw_list();
                    let bytes = full_draw_list().finish();
                    let attr = full.to_attr_string();
                    b.set_raw_prop(2, "drawList", &V::Bytes(bytes.clone()));
                    b.set_raw_prop(3, "draw_list", &s(&attr));
                    b.set_raw_prop(4, "drawList", &s(attr.trim_start_matches("nve-draw1;b64,")));
                    b.set_raw_prop(5, "drawList", &s("nve-draw1;b64,@@@@"));
                    b.set_raw_prop(6, "drawList", &V::Bytes(bytes[..bytes.len() - 1].to_vec()));
                    let mut nan = bytes.clone();
                    nan[16..20].copy_from_slice(&f32::NAN.to_le_bytes()); // FillRect.x is never a color
                    nan[15] = 2;
                    b.set_raw_prop(7, "drawList", &V::Bytes(nan));
                    b.set_raw_prop(8, "drawList", &V::Bytes(DrawListBuilder::new().finish()));
                    b.set_raw_prop(9, "drawList", &V::I64(1));
                    b.create_node(10, K::View, None);
                    b.set_raw_prop(10, "drawList", &V::Bytes(bytes));
                    b.create_node(11, K::SkiaCanvas, None);
                    b.set_raw_prop(11, "drawList", &V::Bytes(edge_draw_list().finish()));
                    b.set_layout(
                        2,
                        &LayoutProps {
                            width: Dimension::Points(64.0),
                            height: Dimension::Points(32.0),
                            ..LayoutProps::default()
                        },
                    );
                    b.set_children(ROOT, &[ids, vec![10, 11]].concat());
                }),
                frame(|b| {
                    b.set_raw_prop(2, "drawList", &V::Null);
                    b.set_raw_prop(5, "drawList", &V::Bytes(full_draw_list().finish()));
                }),
            ],
        ),
        sc(
            "prototype_and_reserved_keys",
            vec![
                frame(|b| {
                    for (id, k) in [
                        (2, K::View),
                        (3, K::Image),
                        (4, K::SkiaCanvas),
                        (5, K::SkiaCanvas),
                        (6, K::View),
                    ] {
                        b.create_node(id, k, None);
                    }
                    b.set_raw_prop(2, "constructor", &s("c"));
                    b.set_raw_prop(2, "__proto__", &s("p"));
                    b.set_raw_prop(2, "toString", &V::Bool(true));
                    b.set_raw_prop(2, "hasOwnProperty", &V::I64(7));
                    b.set_raw_prop(2, "valueOf", &V::F64(1.25));
                    b.set_raw_prop(2, "accessibilityRole", &s("Constructor"));
                    b.set_raw_prop(3, "objectFit", &s("constructor"));
                    b.set_raw_prop(3, "uri", &s("a.png"));
                    b.set_raw_prop(4, "drawList", &V::Bytes(full_draw_list().finish()));
                    b.set_raw_prop(4, "constructor", &s("x"));
                    b.set_raw_prop(4, "toString", &s("y"));
                    // A canvas retagged by its role is a <nav>: never painted.
                    b.set_raw_prop(5, "drawList", &V::Bytes(full_draw_list().finish()));
                    b.set_raw_prop(5, "accessibilityRole", &s("navigation"));
                    b.set_layout(
                        5,
                        &LayoutProps {
                            width: Dimension::Points(10.0),
                            ..LayoutProps::default()
                        },
                    );
                    b.set_raw_prop(6, "style", &s("color:red"));
                    b.set_raw_prop(6, "Data-NVE-Id", &s("99"));
                    b.set_text(6, "x");
                    b.set_children(ROOT, &[2, 3, 4, 5, 6]);
                }),
                frame(|b| {
                    b.set_raw_prop(2, "accessibilityRole", &s("__proto__"));
                    b.set_raw_prop(6, "STYLE", &s("again"));
                    b.set_style(
                        6,
                        &StyleProps {
                            opacity: 0.5,
                            ..StyleProps::default()
                        },
                    );
                }),
            ],
        ),
        sc(
            "unicode_and_empty_strings",
            vec![frame(|b| {
                let texts = [
                    "héllo wörld",
                    "😀👍🏽👨‍👩‍👧",
                    "مرحبا بالعالم",
                    "שלום \u{200f}עולם",
                    "e\u{301}",
                    "日本語テキスト",
                    "",
                    "<b>&amp;</b>",
                    "tab\tnew\nline",
                    "\u{0}\u{7f}",
                ];
                let mut ids = Vec::new();
                for (i, t) in texts.iter().enumerate() {
                    let id = 2 + i as u32;
                    b.create_node(id, K::Text, None);
                    b.set_text(id, t);
                    b.set_raw_prop(id, "title", &s(t));
                    ids.push(id);
                }
                b.set_raw_prop(2, "accessibilityLabel", &s("ラベル 🏷️"));
                b.set_raw_prop(3, "text-align", &s(""));
                b.set_raw_prop(4, "href", &s(""));
                b.set_children(ROOT, &ids);
            })],
        ),
        sc(
            // Every serialized channel carries markup metacharacters: text, the style attribute
            // (raw CSS slot values), mapped ARIA attributes and image src/alt.
            "html_escaping",
            vec![
                frame(|b| {
                    let evil = "</div><script>alert(\"x\")</script>&amp;'";
                    b.create_node(2, K::Text, None);
                    b.set_text(2, evil);
                    b.set_raw_prop(2, "box-shadow", &s("0 0 1px \"q\" <i>&"));
                    b.set_raw_prop(2, "font-weight", &s("\"><b>"));
                    b.set_raw_prop(2, "accessibilityLabel", &s(evil));
                    b.create_node(3, K::Image, None);
                    b.set_raw_prop(3, "src", &s("a.png?x=\"1\"&y=<2>"));
                    b.set_raw_prop(3, "alt", &s("\"alt\" & <alt>"));
                    b.create_node(4, K::View, None);
                    b.set_raw_prop(4, "accessibilityRole", &s("\" onclick=\"x"));
                    b.set_children(ROOT, &[2, 3, 4]);
                }),
                frame(|b| {
                    b.set_text(2, "&lt;already-escaped&gt; & \"quotes\"");
                    b.set_raw_prop(2, "box-shadow", &s("none"));
                }),
            ],
        ),
    ]
}
