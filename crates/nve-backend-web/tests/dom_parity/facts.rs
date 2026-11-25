//! Rust-side ground truth for `nve_dom_abi.generated.js`: record offsets (decoded from bytes the
//! `nve-abi` encoders produce), enum discriminants, and the CSS/HTML keyword tables
//! (`nve-backend-web` translation). The JS suite asserts every generated table against these.

use nve_abi::events::encode_keydown_bytes;
use nve_abi::{
    encode_events, ColorRgba, CommandBufferBuilder, CommandDecoder, ComponentKind, Dimension,
    EdgeInsets, EventMask, EventPayload, FlexAlign, FlexDirection, FlexJustify, LayoutProps,
    NativeEvent, NativeEventKind, RawPropValue, StyleProps, KEYDOWN_WIRE_MAGIC, NVE_ABI_MAGIC,
    NVE_ABI_VERSION, ROOT_NODE_ID,
};
use nve_backend_web::{component_to_html_tag, layout_to_css, raw_prop_to_object_fit, ImeCompositionGuard};
use nve_components::canvas_ir::{
    DrawListBuilder, ImageResizeMode, DRAW_LIST_ATTR_PREFIX, MAX_DRAW_OPS, MAX_POLYLINE_POINTS,
    NVE_DRAW_MAGIC, NVE_DRAW_VERSION,
};

use crate::json::J;

/// `ColumnReverse` -> `COLUMN_REVERSE` (generated const suffix).
fn upper_snake(debug: &str) -> String {
    let mut out = String::new();
    for (i, c) in debug.chars().enumerate() {
        if c.is_ascii_uppercase() && i != 0 {
            out.push('_');
        }
        out.push(c.to_ascii_uppercase());
    }
    out
}

/// One record fact: the record bytes plus the expected value of every (flattened) field.
fn rec(name: &str, bytes: &[u8], values: Vec<(&str, J)>) -> J {
    J::obj([
        ("record", J::s(name)),
        ("hex", J::hex(bytes)),
        ("values", J::Obj(values.into_iter().map(|(k, v)| (k.to_owned(), v)).collect())),
    ])
}

fn color(prefix: &str, c: ColorRgba) -> Vec<(String, J)> {
    [("r", c.r), ("g", c.g), ("b", c.b), ("a", c.a)]
        .into_iter()
        .map(|(k, v)| (format!("{prefix}.{k}"), J::n(v)))
        .collect()
}

/// Bytes of the single op in `build` after its opcode.
fn op(build: impl FnOnce(&mut CommandBufferBuilder)) -> Vec<u8> {
    let mut b = CommandBufferBuilder::new(1, 1);
    build(&mut b);
    b.into_bytes()[25..].to_vec()
}

fn command_records() -> Vec<J> {
    let mut b = CommandBufferBuilder::new(0xa1b2_c3d4, 0x0001_0203_0405_0607);
    b.commit(false);
    let header = b.into_bytes();
    let hdr = CommandDecoder::new(&header).unwrap().header();
    let layout = LayoutProps {
        width: Dimension::Points(1.5),
        height: Dimension::Percent(2.5),
        min_width: Dimension::Auto,
        min_height: Dimension::Points(3.5),
        max_width: Dimension::Percent(4.5),
        max_height: Dimension::Points(5.5),
        flex_direction: FlexDirection::RowReverse,
        justify_content: FlexJustify::SpaceEvenly,
        align_items: FlexAlign::Baseline,
        flex_grow: 6.5,
        flex_shrink: 7.5,
        gap: 8.5,
        padding: EdgeInsets { top: 9.5, right: 10.5, bottom: 11.5, left: 12.5 },
        margin: EdgeInsets { top: 13.5, right: 14.5, bottom: 15.5, left: 16.5 },
    };
    let mut lv: Vec<(String, J)> = vec![("node_id".into(), J::n(0x0a0b_0c0d_u32))];
    for (name, tag, v) in [
        ("width", 1, 1.5), ("height", 2, 2.5), ("min_width", 0, 0.0), ("min_height", 1, 3.5),
        ("max_width", 2, 4.5), ("max_height", 1, 5.5),
    ] {
        lv.push((format!("{name}.tag"), J::n(tag)));
        lv.push((format!("{name}.value"), J::n(v)));
    }
    lv.extend([
        ("flex_direction".into(), J::n(3)), ("justify_content".into(), J::n(5)), ("align_items".into(), J::n(4)),
        ("flex_grow".into(), J::n(6.5)), ("flex_shrink".into(), J::n(7.5)), ("gap".into(), J::n(8.5)),
    ]);
    for (edge, base) in [("padding", 9.5), ("margin", 13.5)] {
        for (i, side) in ["top", "right", "bottom", "left"].iter().enumerate() {
            lv.push((format!("{edge}.{side}"), J::n(base + i as f32)));
        }
    }
    let style = StyleProps {
        background: ColorRgba::rgba(1, 2, 3, 4),
        text_color: ColorRgba::rgba(5, 6, 7, 8),
        border_color: ColorRgba::rgba(9, 10, 11, 12),
        border_width: 13.5,
        border_radius: 14.5,
        opacity: 0.25,
        font_size: 15.5,
        z_index: -16,
    };
    let mut sv: Vec<(String, J)> = vec![("node_id".into(), J::n(77))];
    sv.extend(color("background", style.background));
    sv.extend(color("text_color", style.text_color));
    sv.extend(color("border_color", style.border_color));
    sv.extend([
        ("border_width".into(), J::n(13.5)), ("border_radius".into(), J::n(14.5)), ("opacity".into(), J::n(0.25)),
        ("font_size".into(), J::n(15.5)), ("z_index".into(), J::n(-16)),
    ]);
    let owned = |name: &str, bytes: &[u8], v: Vec<(String, J)>| {
        J::obj([
            ("record", J::s(name)),
            ("hex", J::hex(bytes)),
            ("values", J::Obj(v)),
        ])
    };
    vec![
        rec("NveRecHeader", &header[..24], vec![
            ("magic", J::n(hdr.magic)), ("version", J::n(hdr.version)), ("flags", J::n(hdr.flags)),
            ("surface_id", J::n(hdr.surface_id)), ("frame_id", J::s(hdr.frame_id.to_string())), ("op_count", J::n(hdr.op_count)),
        ]),
        rec("NveRecCreateNode", &op(|b| b.create_node(0x0102_0304, ComponentKind::Image, Some("abc")))[..8], vec![
            ("node_id", J::n(0x0102_0304_u32)), ("kind", J::n(4)), ("name_len", J::n(3)),
        ]),
        rec("NveRecRemoveNode", &op(|b| b.remove_node(99)), vec![("node_id", J::n(99))]),
        rec("NveRecSetChildren", &op(|b| b.set_children(5, &[6, 7, 8]))[..8], vec![("parent_id", J::n(5)), ("child_count", J::n(3))]),
        rec("NveRecSetText", &op(|b| b.set_text(6, "héllo"))[..8], vec![("node_id", J::n(6)), ("text_len", J::n(6))]),
        owned("NveRecSetLayout", &op(|b| b.set_layout(0x0a0b_0c0d, &layout)), lv),
        owned("NveRecSetStyle", &op(|b| b.set_style(77, &style)), sv),
        rec("NveRecSetRawProp", &op(|b| b.set_raw_prop(8, "keyé", &RawPropValue::Null))[..6], vec![("node_id", J::n(8)), ("key_len", J::n(5))]),
        rec("NveRecSetEventMask", &op(|b| b.set_event_mask(9, 0x0102_0304_0506_0708)), vec![
            ("node_id", J::n(9)), ("mask", J::s(0x0102_0304_0506_0708_u64.to_string())),
        ]),
        rec("NveRecDispatchCommand", &op(|b| b.dispatch_command(10, "go", &[1]))[..6], vec![("node_id", J::n(10)), ("name_len", J::n(2))]),
        rec("NveRecCommit", &op(|b| b.commit(true)), vec![("sync_mount", J::n(1))]),
    ]
}

fn event_records() -> Vec<J> {
    let one = |payload| {
        encode_events(&[NativeEvent {
            surface_id: 0x0102_0304,
            node_id: 0x0506_0708,
            timestamp_us: 0x0011_2233_4455_6677,
            kind: NativeEventKind::Custom,
            payload,
        }])
    };
    let custom = one(EventPayload::Custom { name: "nm✓".into(), data: vec![1] });
    let text = one(EventPayload::Text("tëxt".into()));
    let point = one(EventPayload::Point { x: 1.5, y: 2.5 });
    let scroll = one(EventPayload::Scroll { x: 1.5, y: 2.5, content_width: 3.5, content_height: 4.5 });
    let layout = one(EventPayload::Layout { x: 5.5, y: 6.5, width: 7.5, height: 8.5 });
    let keydown = encode_keydown_bytes("Enter", true, false, true, false);
    vec![
        rec("NveRecEventRing", &custom[..4], vec![("count", J::n(1))]),
        rec("NveRecEvent", &custom[4..22], vec![
            ("surface_id", J::n(0x0102_0304_u32)), ("node_id", J::n(0x0506_0708_u32)),
            ("timestamp_us", J::s(0x0011_2233_4455_6677_u64.to_string())), ("kind", J::n(8)), ("payload_tag", J::n(5)),
        ]),
        rec("NveRecCustomPayload", &custom[22..24], vec![("name_len", J::n(5))]),
        rec("NveRecTextPayload", &text[22..26], vec![("len", J::n(5))]),
        rec("NveRecPoint", &point[22..], vec![("x", J::n(1.5)), ("y", J::n(2.5))]),
        rec("NveRecScrollPayload", &scroll[22..], vec![("x", J::n(1.5)), ("y", J::n(2.5)), ("content_width", J::n(3.5)), ("content_height", J::n(4.5))]),
        rec("NveRecLayoutPayload", &layout[22..], vec![("x", J::n(5.5)), ("y", J::n(6.5)), ("width", J::n(7.5)), ("height", J::n(8.5))]),
        rec("NveRecKeydown", &keydown[..4], vec![("magic", J::hex(&KEYDOWN_WIRE_MAGIC)), ("flags", J::n(1 | 4))]),
    ]
}

fn draw_records() -> Vec<J> {
    let c = ColorRgba::rgba(1, 2, 3, 4);
    let mut b = DrawListBuilder::new();
    b.clear(c)
        .fill_rect(1.5, 2.5, 3.5, 4.5, c)
        .fill_rounded_rect(1.5, 2.5, 3.5, 4.5, 5.5, c)
        .fill_circle(1.5, 2.5, 3.5, c)
        .stroke_line(1.5, 2.5, 3.5, 4.5, 5.5, c)
        .stroke_polyline(&[(7.5, 8.5)], 1.5, c)
        .clip_rect(1.5, 2.5, 3.5, 4.5);
    let d = b.finish();
    let f = |names: &[&'static str]| -> Vec<(String, J)> {
        let mut v: Vec<(String, J)> = names.iter().enumerate().map(|(i, n)| ((*n).to_owned(), J::n(1.5 + i as f32))).collect();
        v.extend(color("color", c));
        v
    };
    let owned = |name: &str, bytes: &[u8], v: Vec<(String, J)>| J::obj([("record", J::s(name)), ("hex", J::hex(bytes)), ("values", J::Obj(v))]);
    // Records follow their 1-byte tag: header 15, clear 16.., fill_rect 21.., ...
    let mut stroke_poly = vec![("width".to_owned(), J::n(1.5)), ("point_count".to_owned(), J::n(1))];
    stroke_poly.extend(color("color", c));
    let clip: Vec<(String, J)> = ["x", "y", "w", "h"].iter().enumerate().map(|(i, n)| ((*n).to_owned(), J::n(1.5 + i as f32))).collect();
    vec![
        rec("NveRecDrawHeader", &d[..15], vec![("magic", J::hex(&NVE_DRAW_MAGIC)), ("version", J::n(1)), ("op_count", J::n(7))]),
        owned("NveRecDrawClear", &d[16..20], color("color", c)),
        owned("NveRecDrawFillRect", &d[21..41], f(&["x", "y", "w", "h"])),
        owned("NveRecDrawFillRoundedRect", &d[42..66], f(&["x", "y", "w", "h", "radius"])),
        owned("NveRecDrawFillCircle", &d[67..83], f(&["cx", "cy", "radius"])),
        owned("NveRecDrawStrokeLine", &d[84..108], f(&["x0", "y0", "x1", "y1", "width"])),
        owned("NveRecDrawStrokePolyline", &d[109..121], stroke_poly),
        rec("NveRecPoint", &d[121..129], vec![("x", J::n(7.5)), ("y", J::n(8.5))]),
        owned("NveRecDrawClipRect", &d[130..146], clip),
    ]
}

/// `[[CONST_SUFFIX, value, keyword], ...]` for a css-table enum, keyword from `layout_to_css`.
fn css_enum<T: Copy + core::fmt::Debug>(
    variants: &[T],
    value: impl Fn(T) -> u8,
    apply: impl Fn(T) -> LayoutProps,
    prop: &str,
) -> J {
    J::Arr(
        variants
            .iter()
            .map(|&v| {
                let css = layout_to_css(&apply(v));
                let at = css.find(&format!("{prop}:")).unwrap() + prop.len() + 1;
                let keyword = &css[at..at + css[at..].find(';').unwrap()];
                J::Arr(vec![J::s(upper_snake(&format!("{v:?}"))), J::n(value(v)), J::s(keyword)])
            })
            .collect(),
    )
}

fn enums() -> J {
    use ComponentKind as C;
    use FlexAlign as Al;
    use FlexDirection as D;
    use FlexJustify as Ju;
    let kinds = [C::Root, C::View, C::Text, C::ScrollView, C::Image, C::TextInput, C::Pressable, C::SkiaCanvas, C::Custom];
    let opcodes = op_tags();
    let value_tags = [
        ("NULL", RawPropValue::Null), ("BOOL", RawPropValue::Bool(true)), ("I64", RawPropValue::I64(1)),
        ("F64", RawPropValue::F64(1.0)), ("STR", RawPropValue::String("s".into())), ("BYTES", RawPropValue::Bytes(vec![1])),
    ];
    let pair = |n: &str, v: u64| J::Arr(vec![J::s(n), J::n(v)]);
    let resize = (0u8..=3).map(|v| {
        let mode = ImageResizeMode::from_u8(v).unwrap();
        let css = raw_prop_to_object_fit(&RawPropValue::String(mode.as_str().into())).unwrap();
        assert_eq!(raw_prop_to_object_fit(&RawPropValue::I64(v as i64)), Some(css));
        J::Arr(vec![J::s(upper_snake(&format!("{mode:?}"))), J::n(v), J::s(mode.as_str()), J::s(css)])
    });
    let event_kinds = [
        NativeEventKind::Press, NativeEventKind::LongPress, NativeEventKind::Scroll, NativeEventKind::TextChange,
        NativeEventKind::Focus, NativeEventKind::Blur, NativeEventKind::Layout, NativeEventKind::Custom,
    ];
    let payloads = [
        ("EMPTY", EventPayload::Empty), ("POINT", EventPayload::Point { x: 0.0, y: 0.0 }),
        ("SCROLL", EventPayload::Scroll { x: 0.0, y: 0.0, content_width: 0.0, content_height: 0.0 }),
        ("TEXT", EventPayload::Text(String::new())),
        ("LAYOUT", EventPayload::Layout { x: 0.0, y: 0.0, width: 0.0, height: 0.0 }),
        ("CUSTOM", EventPayload::Custom { name: String::new(), data: vec![] }),
    ];
    let dims = [("AUTO", Dimension::Auto, ""), ("POINTS", Dimension::Points(12.0), "px"), ("PERCENT", Dimension::Percent(12.0), "%")];
    J::obj([
        ("NVE_FLEX_DIRECTION", css_enum(&[D::Column, D::Row, D::ColumnReverse, D::RowReverse], |v| v as u8,
            |v| LayoutProps { flex_direction: v, ..LayoutProps::default() }, "flex-direction")),
        ("NVE_FLEX_JUSTIFY", css_enum(&[Ju::FlexStart, Ju::Center, Ju::FlexEnd, Ju::SpaceBetween, Ju::SpaceAround, Ju::SpaceEvenly], |v| v as u8,
            |v| LayoutProps { justify_content: v, ..LayoutProps::default() }, "justify-content")),
        ("NVE_FLEX_ALIGN", css_enum(&[Al::Stretch, Al::FlexStart, Al::Center, Al::FlexEnd, Al::Baseline], |v| v as u8,
            |v| LayoutProps { align_items: v, ..LayoutProps::default() }, "align-items")),
        ("NVE_COMP", J::Arr(kinds.iter().map(|&k| {
            let wire = op(|b| b.create_node(2, k, None));
            J::Arr(vec![J::s(upper_snake(&format!("{k:?}"))), J::n(u16::from_le_bytes([wire[4], wire[5]])), J::s(component_to_html_tag(k))])
        }).collect())),
        ("NVE_DIM", J::Arr(dims.iter().map(|(n, d, unit)| {
            let wire = op(|b| b.set_layout(2, &LayoutProps { width: *d, ..LayoutProps::default() }));
            let css = layout_to_css(&LayoutProps { width: *d, ..LayoutProps::default() });
            assert!(unit.is_empty() || css.contains(&format!("width:12{unit};")), "{css}");
            J::Arr(vec![J::s(*n), J::n(wire[4]), J::s(*unit)])
        }).collect())),
        ("NVE_OP", J::Arr(opcodes)),
        ("NVE_VAL", J::Arr(value_tags.iter().map(|(n, v)| {
            let wire = op(|b| b.set_raw_prop(2, "k", v));
            pair(n, wire[7] as u64)
        }).collect())),
        ("NVE_EVENT", J::Arr(event_kinds.iter().map(|&k| pair(&upper_snake(&format!("{k:?}")), k as u8 as u64)).collect())),
        ("NVE_EVENT_PAYLOAD", J::Arr(payloads.into_iter().map(|(n, p)| {
            let bytes = encode_events(&[NativeEvent { surface_id: 1, node_id: 1, timestamp_us: 0, kind: NativeEventKind::Custom, payload: p }]);
            pair(n, bytes[21] as u64)
        }).collect())),
        ("NVE_MASK", J::Arr([
            ("PRESS", EventMask::PRESS), ("LONG_PRESS", EventMask::LONG_PRESS), ("SCROLL", EventMask::SCROLL),
            ("TEXT_CHANGE", EventMask::TEXT_CHANGE), ("FOCUS", EventMask::FOCUS), ("BLUR", EventMask::BLUR),
            ("LAYOUT", EventMask::LAYOUT), ("CUSTOM", EventMask::CUSTOM),
        ].iter().map(|(n, v)| pair(n, *v)).collect())),
        ("NVE_KEYDOWN", J::Arr([("META", 0), ("CTRL", 1), ("SHIFT", 2), ("ALT", 3)].iter().map(|(n, i)| {
            let flags = [*i == 0, *i == 1, *i == 2, *i == 3];
            pair(n, encode_keydown_bytes("k", flags[0], flags[1], flags[2], flags[3])[3] as u64)
        }).collect())),
        ("NVE_DRAW_OP", J::Arr(draw_tags())),
        ("NVE_RESIZE", J::Arr(resize.collect())),
    ])
}

type OpCase = (&'static str, fn(&mut CommandBufferBuilder));
type DrawCase = (&'static str, fn(&mut DrawListBuilder, ColorRgba));

fn op_tags() -> Vec<J> {
    let ops: [OpCase; 10] = [
        ("CREATE_NODE", |b| b.create_node(2, ComponentKind::View, None)),
        ("REMOVE_NODE", |b| b.remove_node(2)),
        ("SET_CHILDREN", |b| b.set_children(2, &[])),
        ("SET_TEXT", |b| b.set_text(2, "")),
        ("SET_LAYOUT", |b| b.set_layout(2, &LayoutProps::default())),
        ("SET_STYLE", |b| b.set_style(2, &StyleProps::default())),
        ("SET_RAW_PROP", |b| b.set_raw_prop(2, "k", &RawPropValue::Null)),
        ("SET_EVENT_MASK", |b| b.set_event_mask(2, 0)),
        ("DISPATCH_COMMAND", |b| b.dispatch_command(2, "", &[])),
        ("COMMIT", |b| b.commit(false)),
    ];
    ops.iter()
        .map(|(n, build)| {
            let mut b = CommandBufferBuilder::new(1, 1);
            build(&mut b);
            J::Arr(vec![J::s(*n), J::n(b.into_bytes()[24])])
        })
        .collect()
}

fn draw_tags() -> Vec<J> {
    let c = ColorRgba::BLACK;
    let ops: [DrawCase; 8] = [
        ("CLEAR", |b, c| { b.clear(c); }),
        ("FILL_RECT", |b, c| { b.fill_rect(0.0, 0.0, 1.0, 1.0, c); }),
        ("FILL_ROUNDED_RECT", |b, c| { b.fill_rounded_rect(0.0, 0.0, 1.0, 1.0, 1.0, c); }),
        ("FILL_CIRCLE", |b, c| { b.fill_circle(0.0, 0.0, 1.0, c); }),
        ("STROKE_LINE", |b, c| { b.stroke_line(0.0, 0.0, 1.0, 1.0, 1.0, c); }),
        ("STROKE_POLYLINE", |b, c| { b.stroke_polyline(&[], 1.0, c); }),
        ("CLIP_RECT", |b, _| { b.clip_rect(0.0, 0.0, 1.0, 1.0); }),
        ("RESTORE_CLIP", |b, _| { b.restore_clip(); }),
    ];
    ops.iter()
        .map(|(n, build)| {
            let mut b = DrawListBuilder::new();
            build(&mut b, c);
            J::Arr(vec![J::s(*n), J::n(b.finish()[15])])
        })
        .collect()
}

pub fn all() -> J {
    let ime_code = (0..1024u32).find(|&k| ImeCompositionGuard::new().should_suppress_keydown(false, k)).unwrap();
    let mut records = command_records();
    records.extend(event_records());
    records.extend(draw_records());
    let (native_records, native_consts, native_enums) = crate::native::facts();
    records.extend(native_records);
    let J::Obj(mut enums) = enums() else { unreachable!() };
    enums.extend(native_enums.into_iter().map(|(k, v)| (k.to_owned(), v)));
    let J::Obj(mut consts) = J::obj([
            ("NVE_ABI_MAGIC", J::n(NVE_ABI_MAGIC)),
            ("NVE_ABI_VERSION", J::n(NVE_ABI_VERSION)),
            ("NVE_ROOT_NODE_ID", J::n(ROOT_NODE_ID)),
            ("NVE_DRAW_VERSION", J::n(NVE_DRAW_VERSION)),
            ("NVE_DRAW_MAX_OPS", J::n(MAX_DRAW_OPS)),
            ("NVE_DRAW_MAX_POLYLINE_POINTS", J::n(MAX_POLYLINE_POINTS)),
            ("NVE_IME_PROCESS_KEY_CODE", J::n(ime_code)),
            ("NVE_DRAW_MAGIC", J::s(core::str::from_utf8(&NVE_DRAW_MAGIC).unwrap())),
            ("NVE_DRAW_ATTR_PREFIX", J::s(DRAW_LIST_ATTR_PREFIX)),
            ("NVE_KEYDOWN_MAGIC", J::s(core::str::from_utf8(&KEYDOWN_WIRE_MAGIC).unwrap())),
    ]) else { unreachable!() };
    consts.extend(native_consts.into_iter().map(|(k, v)| (k.to_owned(), v)));
    J::obj([("records", J::Arr(records)), ("enums", J::Obj(enums)), ("consts", J::Obj(consts))])
}
