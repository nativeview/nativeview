//! Enum discriminants and CSS/HTML keyword tables, from the Rust enums and the
//! `nve-backend-web` translation.

use nve_abi::events::encode_keydown_bytes;
use nve_abi::{
    encode_events, ComponentKind, Dimension, EventMask, EventPayload, FlexAlign, FlexDirection,
    FlexJustify, LayoutProps, NativeEvent, NativeEventKind, RawPropValue,
};
use nve_backend_web::{component_to_html_tag, layout_to_css, raw_prop_to_object_fit};
use nve_components::canvas_ir::ImageResizeMode;

use crate::facts::{draw_tags, op, op_tags, upper_snake};
use crate::json::J;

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
                J::Arr(vec![
                    J::s(upper_snake(&format!("{v:?}"))),
                    J::n(value(v)),
                    J::s(keyword),
                ])
            })
            .collect(),
    )
}

pub fn enums() -> J {
    use ComponentKind as C;
    use FlexAlign as Al;
    use FlexDirection as D;
    use FlexJustify as Ju;
    let kinds = [
        C::Root,
        C::View,
        C::Text,
        C::ScrollView,
        C::Image,
        C::TextInput,
        C::Pressable,
        C::SkiaCanvas,
        C::Custom,
    ];
    let opcodes = op_tags();
    let value_tags = [
        ("NULL", RawPropValue::Null),
        ("BOOL", RawPropValue::Bool(true)),
        ("I64", RawPropValue::I64(1)),
        ("F64", RawPropValue::F64(1.0)),
        ("STR", RawPropValue::String("s".into())),
        ("BYTES", RawPropValue::Bytes(vec![1])),
    ];
    let pair = |n: &str, v: u64| J::Arr(vec![J::s(n), J::n(v)]);
    let resize = (0u8..=3).map(|v| {
        let mode = ImageResizeMode::from_u8(v).unwrap();
        let css = raw_prop_to_object_fit(&RawPropValue::String(mode.as_str().into())).unwrap();
        assert_eq!(
            raw_prop_to_object_fit(&RawPropValue::I64(v as i64)),
            Some(css)
        );
        J::Arr(vec![
            J::s(upper_snake(&format!("{mode:?}"))),
            J::n(v),
            J::s(mode.as_str()),
            J::s(css),
        ])
    });
    let event_kinds = [
        NativeEventKind::Press,
        NativeEventKind::LongPress,
        NativeEventKind::Scroll,
        NativeEventKind::TextChange,
        NativeEventKind::Focus,
        NativeEventKind::Blur,
        NativeEventKind::Layout,
        NativeEventKind::Custom,
    ];
    let payloads = [
        ("EMPTY", EventPayload::Empty),
        ("POINT", EventPayload::Point { x: 0.0, y: 0.0 }),
        (
            "SCROLL",
            EventPayload::Scroll {
                x: 0.0,
                y: 0.0,
                content_width: 0.0,
                content_height: 0.0,
            },
        ),
        ("TEXT", EventPayload::Text(String::new())),
        (
            "LAYOUT",
            EventPayload::Layout {
                x: 0.0,
                y: 0.0,
                width: 0.0,
                height: 0.0,
            },
        ),
        (
            "CUSTOM",
            EventPayload::Custom {
                name: String::new(),
                data: vec![],
            },
        ),
    ];
    let dims = [
        ("AUTO", Dimension::Auto, ""),
        ("POINTS", Dimension::Points(12.0), "px"),
        ("PERCENT", Dimension::Percent(12.0), "%"),
    ];
    J::obj([
        (
            "NVE_FLEX_DIRECTION",
            css_enum(
                &[D::Column, D::Row, D::ColumnReverse, D::RowReverse],
                |v| v as u8,
                |v| LayoutProps {
                    flex_direction: v,
                    ..LayoutProps::default()
                },
                "flex-direction",
            ),
        ),
        (
            "NVE_FLEX_JUSTIFY",
            css_enum(
                &[
                    Ju::FlexStart,
                    Ju::Center,
                    Ju::FlexEnd,
                    Ju::SpaceBetween,
                    Ju::SpaceAround,
                    Ju::SpaceEvenly,
                ],
                |v| v as u8,
                |v| LayoutProps {
                    justify_content: v,
                    ..LayoutProps::default()
                },
                "justify-content",
            ),
        ),
        (
            "NVE_FLEX_ALIGN",
            css_enum(
                &[
                    Al::Stretch,
                    Al::FlexStart,
                    Al::Center,
                    Al::FlexEnd,
                    Al::Baseline,
                ],
                |v| v as u8,
                |v| LayoutProps {
                    align_items: v,
                    ..LayoutProps::default()
                },
                "align-items",
            ),
        ),
        (
            "NVE_COMP",
            J::Arr(
                kinds
                    .iter()
                    .map(|&k| {
                        let wire = op(|b| b.create_node(2, k, None));
                        J::Arr(vec![
                            J::s(upper_snake(&format!("{k:?}"))),
                            J::n(u16::from_le_bytes([wire[4], wire[5]])),
                            J::s(component_to_html_tag(k)),
                        ])
                    })
                    .collect(),
            ),
        ),
        (
            "NVE_DIM",
            J::Arr(
                dims.iter()
                    .map(|(n, d, unit)| {
                        let wire = op(|b| {
                            b.set_layout(
                                2,
                                &LayoutProps {
                                    width: *d,
                                    ..LayoutProps::default()
                                },
                            )
                        });
                        let css = layout_to_css(&LayoutProps {
                            width: *d,
                            ..LayoutProps::default()
                        });
                        assert!(
                            unit.is_empty() || css.contains(&format!("width:12{unit};")),
                            "{css}"
                        );
                        J::Arr(vec![J::s(*n), J::n(wire[4]), J::s(*unit)])
                    })
                    .collect(),
            ),
        ),
        ("NVE_OP", J::Arr(opcodes)),
        (
            "NVE_VAL",
            J::Arr(
                value_tags
                    .iter()
                    .map(|(n, v)| {
                        let wire = op(|b| b.set_raw_prop(2, "k", v));
                        pair(n, wire[7] as u64)
                    })
                    .collect(),
            ),
        ),
        (
            "NVE_EVENT",
            J::Arr(
                event_kinds
                    .iter()
                    .map(|&k| pair(&upper_snake(&format!("{k:?}")), k as u8 as u64))
                    .collect(),
            ),
        ),
        (
            "NVE_EVENT_PAYLOAD",
            J::Arr(
                payloads
                    .into_iter()
                    .map(|(n, p)| {
                        let bytes = encode_events(&[NativeEvent {
                            surface_id: 1,
                            node_id: 1,
                            timestamp_us: 0,
                            kind: NativeEventKind::Custom,
                            payload: p,
                        }]);
                        pair(n, bytes[21] as u64)
                    })
                    .collect(),
            ),
        ),
        (
            "NVE_MASK",
            J::Arr(
                [
                    ("PRESS", EventMask::PRESS),
                    ("LONG_PRESS", EventMask::LONG_PRESS),
                    ("SCROLL", EventMask::SCROLL),
                    ("TEXT_CHANGE", EventMask::TEXT_CHANGE),
                    ("FOCUS", EventMask::FOCUS),
                    ("BLUR", EventMask::BLUR),
                    ("LAYOUT", EventMask::LAYOUT),
                    ("CUSTOM", EventMask::CUSTOM),
                ]
                .iter()
                .map(|(n, v)| pair(n, *v))
                .collect(),
            ),
        ),
        (
            "NVE_KEYDOWN",
            J::Arr(
                [("META", 0), ("CTRL", 1), ("SHIFT", 2), ("ALT", 3)]
                    .iter()
                    .map(|(n, i)| {
                        let flags = [*i == 0, *i == 1, *i == 2, *i == 3];
                        pair(
                            n,
                            encode_keydown_bytes("k", flags[0], flags[1], flags[2], flags[3])[3]
                                as u64,
                        )
                    })
                    .collect(),
            ),
        ),
        ("NVE_DRAW_OP", J::Arr(draw_tags())),
        ("NVE_RESIZE", J::Arr(resize.collect())),
    ])
}
