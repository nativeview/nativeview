//! Multi-frame CommandBuffer scenarios covering every DOM-visible semantic of the web mirror.

use nve_abi::{
    ColorRgba, CommandBufferBuilder, ComponentKind as K, Dimension, EdgeInsets, EventMask,
    FlexAlign, FlexDirection, FlexJustify, LayoutProps, RawPropValue as V, StyleProps,
    ROOT_NODE_ID as ROOT,
};
use nve_components::canvas_ir::DrawListBuilder;

use crate::frame;

type B = CommandBufferBuilder;

fn s(v: &str) -> V {
    V::String(v.to_owned())
}

fn nodes(b: &mut B, kind: K, ids: core::ops::RangeInclusive<u32>) -> Vec<u32> {
    ids.inspect(|&id| b.create_node(id, kind, None)).collect()
}

/// Draw list exercising every `NVE_DRAW1` op.
pub fn full_draw_list() -> DrawListBuilder {
    let mut d = DrawListBuilder::new();
    d.clear(ColorRgba::rgba(10, 20, 30, 255))
        .fill_rect(1.0, 2.0, 30.0, 40.0, ColorRgba::rgba(255, 0, 0, 128))
        .fill_rounded_rect(5.0, 6.0, 50.0, 20.0, 8.0, ColorRgba::rgb(0, 255, 0))
        .fill_circle(25.0, 25.0, 10.5, ColorRgba::rgb(0, 0, 255))
        .stroke_line(0.0, 0.0, 100.0, 50.0, 2.0, ColorRgba::rgb(1, 2, 3))
        .stroke_polyline(&[(0.0, 10.0), (10.0, 0.0), (20.0, 10.0)], 1.5, ColorRgba::rgb(9, 9, 9))
        .clip_rect(0.0, 0.0, 64.0, 32.0)
        .fill_rect(0.0, 0.0, 10.0, 10.0, ColorRgba::TRANSPARENT)
        .restore_clip();
    d
}

/// Every `paint_canvas_element` skip/clamp branch (expected calls in canvas.test.mjs).
pub fn edge_draw_list() -> DrawListBuilder {
    let red = ColorRgba::rgb(255, 0, 0);
    let mut d = DrawListBuilder::new();
    d.restore_clip() // no open clip: ignored
        .fill_rect(0.0, 0.0, 0.0, 10.0, red) // zero width
        .fill_rect(0.0, 0.0, 10.0, 10.0, ColorRgba::TRANSPARENT) // alpha 0
        .fill_rounded_rect(1.0, 2.0, 10.0, 4.0, 0.0, red) // radius 0 -> fillRect
        .fill_rounded_rect(0.0, 0.0, 10.0, 4.0, 9.0, red) // radius clamped to h/2
        .fill_rounded_rect(0.0, 0.0, 10.0, -1.0, 2.0, red) // negative height
        .fill_circle(5.0, 5.0, 0.0, red) // zero radius
        .stroke_line(0.0, 0.0, 1.0, 1.0, 0.0, red) // zero width
        .stroke_polyline(&[(1.0, 1.0)], 2.0, red) // one point
        .stroke_polyline(&[(0.0, 0.0), (1.0, 1.0)], 0.0, red) // zero width
        .clip_rect(0.0, 0.0, 5.0, 5.0)
        .clip_rect(1.0, 1.0, 2.0, 2.0)
        .restore_clip()
        .clear(ColorRgba::TRANSPARENT); // clears without a fill; one clip left open
    d
}

fn layouts() -> Vec<LayoutProps> {
    let dirs = [FlexDirection::Column, FlexDirection::Row, FlexDirection::ColumnReverse, FlexDirection::RowReverse];
    let justify = [
        FlexJustify::FlexStart, FlexJustify::Center, FlexJustify::FlexEnd,
        FlexJustify::SpaceBetween, FlexJustify::SpaceAround, FlexJustify::SpaceEvenly,
    ];
    let align = [FlexAlign::Stretch, FlexAlign::FlexStart, FlexAlign::Center, FlexAlign::FlexEnd, FlexAlign::Baseline];
    (0..6)
        .map(|i| LayoutProps {
            flex_direction: dirs[i % 4],
            justify_content: justify[i],
            align_items: align[i % 5],
            width: [Dimension::Points(120.0), Dimension::Percent(50.0), Dimension::Auto][i % 3],
            height: [Dimension::Auto, Dimension::Points(0.5), Dimension::Percent(12.25)][i % 3],
            min_width: if i % 2 == 0 { Dimension::Points(10.0) } else { Dimension::Auto },
            min_height: if i == 1 { Dimension::Percent(1.125) } else { Dimension::Auto },
            max_width: if i == 2 { Dimension::Points(999.0) } else { Dimension::Auto },
            max_height: if i == 3 { Dimension::Percent(75.5) } else { Dimension::Auto },
            flex_grow: i as f32 * 0.5,
            flex_shrink: 0.25,
            gap: 12.25,
            padding: EdgeInsets { top: 1.0, right: 2.0, bottom: 3.0, left: 4.0 },
            margin: EdgeInsets { top: -1.5, right: 0.0, bottom: 2.125, left: -0.0 },
        })
        .collect()
}

fn style(bg: ColorRgba) -> StyleProps {
    StyleProps {
        background: bg,
        text_color: ColorRgba::rgba(1, 2, 3, 1),
        border_color: ColorRgba::rgba(200, 100, 50, 128),
        border_width: 1.5,
        border_radius: 8.0,
        opacity: 0.5,
        font_size: 14.0,
        z_index: -3,
    }
}

fn sc(name: &'static str, frames: Vec<Vec<u8>>) -> (&'static str, Vec<Vec<u8>>) {
    (name, frames)
}

pub fn all() -> Vec<(&'static str, Vec<Vec<u8>>)> {
    let mut out = vec![
        sc("empty_frame", vec![frame(|_| {})]),
        sc("basic_tree", vec![frame(|b| {
            b.create_node(2, K::View, None);
            b.create_node(3, K::Text, None);
            b.set_text(3, "Hello");
            b.set_children(2, &[3]);
            b.set_children(ROOT, &[2]);
        })]),
        sc("all_kinds_and_masks", vec![frame(|b| {
            let kinds = [K::View, K::Text, K::ScrollView, K::Image, K::TextInput, K::Pressable, K::SkiaCanvas];
            for (i, k) in kinds.iter().enumerate() {
                b.create_node(2 + i as u32, *k, None);
            }
            b.create_node(9, K::Custom, Some("Chart📈"));
            b.set_event_mask(2, EventMask::PRESS);
            b.set_event_mask(3, EventMask::PRESS | EventMask::FOCUS | (1 << 40));
            b.set_event_mask(7, EventMask::PRESS);
            b.set_children(ROOT, &[2, 3, 4, 5, 6, 7, 8, 9]);
        }), frame(|b| {
            b.set_event_mask(2, EventMask::NONE);
            b.set_event_mask(4, EventMask::PRESS | EventMask::SCROLL);
        })]),
        sc("layout_enums_and_dims", vec![frame(|b| {
            let ids = nodes(b, K::View, 2..=7);
            for (id, l) in ids.iter().zip(layouts()) {
                b.set_layout(*id, &l);
            }
            b.set_children(ROOT, &ids);
        })]),
        sc("layout_extreme_numbers", vec![frame(|b| {
            let ids = nodes(b, K::View, 2..=5);
            let vals = [
                [1.0 / 3.0, 2.0 / 3.0, 0.0005, 0.0015],
                [1e20, -1e20, f32::MIN_POSITIVE, 123_456.79],
                [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -0.0],
                [0.0025, 99.9995, -0.0004, 16_777_216.0],
            ];
            for (id, v) in ids.iter().zip(vals) {
                b.set_layout(*id, &LayoutProps {
                    width: Dimension::Points(v[0]),
                    height: Dimension::Percent(v[1]),
                    flex_grow: v[2],
                    flex_shrink: v[3],
                    gap: v[0],
                    padding: EdgeInsets::all(v[1]),
                    margin: EdgeInsets { top: v[0], right: v[1], bottom: v[2], left: v[3] },
                    ..LayoutProps::default()
                });
                b.set_style(*id, &StyleProps { opacity: v[2], font_size: v[3], border_width: v[0], border_radius: v[1], ..StyleProps::default() });
            }
            b.set_children(ROOT, &ids);
        })]),
        sc("style_colors_and_reset", vec![frame(|b| {
            let ids = nodes(b, K::View, 2..=5);
            for (id, a) in ids.iter().zip([255, 0, 128, 1]) {
                b.set_style(*id, &style(ColorRgba::rgba(12, 34, 56, a)));
            }
            b.set_children(ROOT, &ids);
        }), frame(|b| {
            b.set_style(2, &StyleProps::default());
            b.set_style(3, &StyleProps { z_index: i32::MIN, ..StyleProps::default() });
            b.set_layout(4, &LayoutProps::default());
        })]),
    ];
    out.extend(raw_prop_scenarios());
    out.extend(structure_scenarios());
    out.extend(crate::native::scenarios());
    out
}

fn raw_prop_scenarios() -> Vec<(&'static str, Vec<Vec<u8>>)> {
    vec![
        sc("raw_css_props", vec![frame(|b| {
            let ids = nodes(b, K::View, 2..=6);
            b.set_raw_prop(2, "fontWeight", &s(" bold "));
            b.set_raw_prop(2, "text-align", &s("center"));
            b.set_raw_prop(2, "boxShadow", &s("0 1px 2px rgba(0,0,0,0.25)"));
            b.set_raw_prop(2, "overflow", &s("hidden"));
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
        }), frame(|b| {
            b.set_raw_prop(2, "fontWeight", &V::Null);
            b.set_raw_prop(2, "overflow", &s("scroll"));
            b.set_raw_prop(3, "font_weight", &V::Bytes(vec![1, 2]));
            b.set_raw_prop(4, "box-shadow", &s("inset 0 0 0 1px #00ff00"));
        })]),
        sc("raw_css_inheritance", vec![frame(|b| {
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
        }), frame(|b| {
            b.set_raw_prop(2, "fontWeight", &s("300"));
            b.set_raw_prop(4, "fontWeight", &s("900"));
        })]),
        sc("object_fit", vec![frame(|b| {
            let values = [
                s("cover"), s(" STRETCH "), s("center"), s("contain"), s("fill"), s("None"),
                s("scale-down"), s("scaledown"), s("bogus"), V::I64(1), V::I64(3), V::I64(9),
                V::I64(-1), V::F64(1.0), V::Bool(true),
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
        }), frame(|b| {
            b.set_raw_prop(2, "resizeMode", &V::Null);
            b.set_raw_prop(3, "resize_mode", &s("contain"));
        })]),
        sc("aria_mapping", vec![frame(|b| {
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
            b.set_raw_prop(5, "accessibility_label", &s("shadowed by the camelCase Null"));
            b.set_raw_prop(6, "accessibility_label", &s("only snake"));
            b.set_children(ROOT, &ids);
        }), frame(|b| {
            b.set_raw_prop(2, "accessibilityLabel", &V::Null);
            b.set_raw_prop(2, "accessibilityHint", &s(""));
            b.set_raw_prop(3, "accessibility_role", &V::Bool(true));
        })]),
        sc("disabled_readonly_secure", vec![frame(|b| {
            let truthy = [
                V::Bool(true), s("yes"), s(" FALSE "), s("0"), s("off"), s("No"), s(""), V::I64(1),
                V::I64(0), V::F64(0.0), V::F64(f64::NAN), V::Null, V::Bytes(vec![1]), s("\u{85}"),
            ];
            let mut ids = Vec::new();
            for (i, v) in truthy.iter().enumerate() {
                let id = 2 + i as u32;
                b.create_node(id, if i % 3 == 0 { K::TextInput } else { K::Pressable }, None);
                b.set_raw_prop(id, "disabled", v);
                b.set_raw_prop(id, ["readOnly", "read_only", "readonly"][i % 3], v);
                b.set_raw_prop(id, ["secureTextEntry", "secure_text_entry"][i % 2], v);
                ids.push(id);
            }
            b.set_children(ROOT, &ids);
        }), frame(|b| {
            b.set_raw_prop(2, "disabled", &V::Bool(false));
            b.set_raw_prop(2, "secureTextEntry", &s("off"));
            b.set_raw_prop(5, "readOnly", &V::Null);
        })]),
        sc("semantic_tags", vec![frame(|b| {
            let ids = nodes(b, K::Text, 2..=9);
            let levels = [V::I64(1), s(" 3 "), V::F64(5.9), V::I64(9), V::I64(0), V::Null, s("99999999999999999999"), s("abc")];
            for (id, lv) in ids.iter().zip(levels) {
                b.set_raw_prop(*id, "accessibilityRole", &s("heading"));
                if lv != V::Null {
                    b.set_raw_prop(*id, ["ariaLevel", "aria-level", "aria_level"][*id as usize % 3], &lv);
                }
                b.set_text(*id, "Heading");
            }
            let roles = ["navigation", " Main ", "article", "complementary", "banner", "contentinfo", "code", "codeblock", "link", "link"];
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
        }), frame(|b| {
            b.set_raw_prop(2, "accessibilityRole", &s("none"));
            b.set_raw_prop(27, "accessibility_role", &s("main"));
            b.set_raw_prop(28, "href", &V::Null);
            b.set_raw_prop(29, "href", &s("/now"));
            b.set_raw_prop(21, "accessibility_role", &s("CODEBLOCK"));
            b.set_text(27, "after");
        })]),
        sc("images", vec![frame(|b| {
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
        }), frame(|b| {
            b.set_raw_prop(2, "uri", &V::Null);
            b.set_raw_prop(3, "src", &V::Null);
        })]),
        sc("inputs", vec![frame(|b| {
            let ids = nodes(b, K::TextInput, 2..=3);
            b.set_text(2, "hello");
            b.set_raw_prop(2, "placeholder", &s("Type…"));
            b.set_raw_prop(2, "maxLength", &V::I64(40));
            b.set_text(3, "");
            b.set_children(ROOT, &ids);
        }), frame(|b| b.set_text(2, "hello world 🌍"))]),
        sc("canvas_draw_lists", vec![frame(|b| {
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
            b.set_layout(2, &LayoutProps { width: Dimension::Points(64.0), height: Dimension::Points(32.0), ..LayoutProps::default() });
            b.set_children(ROOT, &[ids, vec![10, 11]].concat());
        }), frame(|b| {
            b.set_raw_prop(2, "drawList", &V::Null);
            b.set_raw_prop(5, "drawList", &V::Bytes(full_draw_list().finish()));
        })]),
        sc("prototype_and_reserved_keys", vec![frame(|b| {
            for (id, k) in [(2, K::View), (3, K::Image), (4, K::SkiaCanvas), (5, K::SkiaCanvas), (6, K::View)] {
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
            b.set_layout(5, &LayoutProps { width: Dimension::Points(10.0), ..LayoutProps::default() });
            b.set_raw_prop(6, "style", &s("color:red"));
            b.set_raw_prop(6, "Data-NVE-Id", &s("99"));
            b.set_text(6, "x");
            b.set_children(ROOT, &[2, 3, 4, 5, 6]);
        }), frame(|b| {
            b.set_raw_prop(2, "accessibilityRole", &s("__proto__"));
            b.set_raw_prop(6, "STYLE", &s("again"));
            b.set_style(6, &StyleProps { opacity: 0.5, ..StyleProps::default() });
        })]),
        sc("unicode_and_empty_strings", vec![frame(|b| {
            let texts = [
                "héllo wörld", "😀👍🏽👨‍👩‍👧", "مرحبا بالعالم", "שלום \u{200f}עולם", "e\u{301}",
                "日本語テキスト", "", "<b>&amp;</b>", "tab\tnew\nline", "\u{0}\u{7f}",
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
        })]),
    ]
}

fn structure_scenarios() -> Vec<(&'static str, Vec<Vec<u8>>)> {
    vec![
        sc("reorder_insert_remove", vec![
            frame(|b| {
                let ids = nodes(b, K::View, 2..=8);
                b.set_children(ROOT, &ids);
            }),
            frame(|b| b.set_children(ROOT, &[8, 2, 3, 4, 5, 6, 7])),
            frame(|b| b.set_children(ROOT, &[7, 6, 5, 4, 3, 2, 8])),
            frame(|b| b.set_children(ROOT, &[5, 2, 8, 3, 7, 4, 6])),
            frame(|b| {
                b.create_node(9, K::Text, None);
                b.set_text(9, "inserted");
                b.remove_node(4);
                b.set_children(ROOT, &[5, 2, 9, 8, 3, 7, 6]);
            }),
            frame(|b| b.set_children(ROOT, &[])),
            frame(|b| b.set_children(ROOT, &[3, 2])),
        ]),
        sc("reparent", vec![
            frame(|b| {
                nodes(b, K::View, 2..=4);
                b.create_node(5, K::Text, None);
                b.set_text(5, "moving");
                b.set_children(2, &[5]);
                b.set_children(ROOT, &[2, 3, 4]);
            }),
            frame(|b| {
                b.set_children(4, &[5]);
                b.set_children(2, &[]);
            }),
            frame(|b| {
                // Moving a node needs its old parent's SetChildren too: the mirror would otherwise
                // list it under both parents while the DOM can only hold it once.
                b.set_children(3, &[2]);
                b.set_children(ROOT, &[3, 4]);
            }),
        ]),
        sc("replace_and_prune", vec![
            frame(|b| {
                nodes(b, K::View, 2..=4);
                b.create_node(9, K::Text, None); // never attached
                b.set_children(2, &[3, 4]);
                b.set_children(ROOT, &[2]);
            }),
            frame(|b| {
                b.create_node(2, K::Pressable, None); // replace: old subtree becomes unreachable
                b.create_node(5, K::Text, None);
                b.set_text(5, "new child");
                b.set_children(2, &[5]);
                b.set_children(ROOT, &[2]);
            }),
            frame(|b| {
                b.create_node(5, K::Text, None);
                b.set_text(5, "replaced again");
                b.set_children(2, &[5]);
            }),
        ]),
        sc("text_kept_when_children_empty", vec![
            frame(|b| {
                b.create_node(2, K::Text, None);
                b.set_text(2, "a");
                b.set_children(2, &[]);
                b.set_children(ROOT, &[2]);
            }),
            frame(|b| b.set_text(2, "b")),
        ]),
        sc("missing_nodes_and_noop_ops", vec![frame(|b| {
            b.create_node(2, K::View, None);
            b.set_text(99, "ghost");
            b.set_layout(99, &LayoutProps::default());
            b.set_style(99, &StyleProps::default());
            b.remove_node(98);
            b.set_children(97, &[2]);
            b.set_raw_prop(96, "title", &s("x"));
            b.set_event_mask(95, EventMask::PRESS);
            b.dispatch_command(2, "focus", &[1, 2, 3]);
            b.commit(true);
            b.set_children(ROOT, &[2, 404]);
            b.commit(false);
        })]),
        sc("remove_parent_keeps_detached_child", vec![
            frame(|b| {
                nodes(b, K::View, 2..=3);
                b.set_children(2, &[3]);
                b.set_children(ROOT, &[2]);
            }),
            frame(|b| {
                b.remove_node(2);
                b.set_children(ROOT, &[3]);
            }),
        ]),
        sc("generic_attrs", vec![frame(|b| {
            let ids = nodes(b, K::View, 2..=3);
            b.set_raw_prop(2, "href", &s("/plain"));
            b.set_raw_prop(2, "data-testid", &s("card"));
            b.set_raw_prop(2, "title", &V::I64(-42));
            b.set_raw_prop(2, "tabIndex", &V::F64(1.5));
            b.set_raw_prop(2, "hidden", &V::Bool(true));
            b.set_raw_prop(2, "draggable", &V::Bool(false));
            b.set_raw_prop(2, "aria-hidden", &s("true"));
            b.set_raw_prop(2, "bad name", &s("ignored"));
            b.set_raw_prop(2, "blob", &V::Bytes(vec![1, 2, 3]));
            b.set_raw_prop(3, "secureTextEntry", &V::Bool(true));
            b.set_raw_prop(3, "value", &s("not an input"));
            b.set_children(ROOT, &ids);
        }), frame(|b| {
            b.set_raw_prop(2, "data-testid", &V::Null);
            b.set_raw_prop(2, "hidden", &V::Bool(false));
            b.set_raw_prop(2, "title", &s("now text"));
        })]),
        sc("large_frame_and_patch", vec![
            frame(|b| {
                let mut sections = Vec::new();
                let mut id = 2;
                for sec in 0..24u32 {
                    let sid = id;
                    id += 1;
                    b.create_node(sid, K::View, None);
                    b.set_layout(sid, &LayoutProps { flex_direction: FlexDirection::Row, gap: sec as f32 * 0.25, ..LayoutProps::default() });
                    let mut rows = Vec::new();
                    for row in 0..24u32 {
                        let (rid, tid) = (id, id + 1);
                        id += 2;
                        b.create_node(rid, K::Pressable, None);
                        b.create_node(tid, K::Text, None);
                        b.set_text(tid, &format!("cell {sec}×{row} ✓"));
                        b.set_style(rid, &style(ColorRgba::rgba(sec as u8 * 10, row as u8 * 10, 7, 255)));
                        b.set_event_mask(rid, EventMask::PRESS);
                        b.set_raw_prop(tid, "accessibilityLabel", &s(&format!("row {row}")));
                        b.set_children(rid, &[tid]);
                        rows.push(rid);
                    }
                    b.set_children(sid, &rows);
                    sections.push(sid);
                }
                b.set_children(ROOT, &sections);
            }),
            frame(|b| {
                for rid in (3..1200).step_by(12) {
                    b.set_style(rid, &style(ColorRgba::rgba(1, 2, 3, 64)));
                }
                let first = 2;
                let stride = 1 + 24 * 2;
                let mut sections: Vec<u32> = (0..24).map(|i| first + i * stride).collect();
                sections.reverse();
                for gone in sections.drain(3..6).collect::<Vec<_>>() {
                    b.remove_node(gone);
                }
                b.set_children(ROOT, &sections);
            }),
        ]),
    ]
}
