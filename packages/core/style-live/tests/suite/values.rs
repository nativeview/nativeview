//! Values of elements: what a program calculates, as the type that an input takes.

use nativeview_codec::{NvDecode, NvEncode};
use nativeview_style::__macro_support::{ColorRgba, Display, Length, MediaQuery};
use nativeview_style_live::{
    Code, Edit, Expr, LiveTemplate, Part, TemplateCheckError, TemplateOp, class_program,
    value_program,
};
use nativeview_tables::tables::{AnchorPlacement, AnchorSizeMatch};

fn value<T: 'static>(source: &str) -> Result<T, String> {
    value_program(source)
        .expect(source)
        .value::<T>()
        .map_err(|e| e.to_string())
}

#[test]
fn a_value_has_the_type_of_the_input() {
    assert_eq!(value("0.5"), Ok(0.5f32));
    assert_eq!(value("-0.5"), Ok(-0.5f32));
    assert_eq!(value("true"), Ok(true));
    assert_eq!(value("\"a \\\"b\\\"\""), Ok("a \"b\"".to_owned()));
    assert_eq!(value("Length::percent(50.0)"), Ok(Length::percent(50.0)));
    assert_eq!(value("Length::AUTO"), Ok(Length::AUTO));
    assert_eq!(
        value("ColorRgba::rgb(1, 2, 3)"),
        Ok(ColorRgba::rgb(1, 2, 3))
    );
    assert_eq!(value("nativeview::Display::Grid"), Ok(Display::Grid));
    assert_eq!(
        value("AnchorPlacement::BottomStart"),
        Ok(AnchorPlacement::BottomStart)
    );
    assert_eq!(value("AnchorSizeMatch::Width"), Ok(AnchorSizeMatch::Width));
}

/// An input that can be left out takes the value itself, or an `Option`.
#[test]
fn a_value_can_be_left_out() {
    for (source, expected) in [
        ("-3", Some(-3)),
        ("Some(4)", Some(4)),
        ("None", None),
        ("Option::None", None),
    ] {
        assert_eq!(value(source), Ok(expected), "{source}");
    }
    assert_eq!(value("\"id\""), Ok(Some("id".to_owned())));
    assert_eq!(value::<Option<String>>("None"), Ok(None));
    let wide = MediaQuery::min_width(700).and_max_width(900);
    assert_eq!(
        value("MediaQuery::min_width(700).and_max_width(900)"),
        Ok(Some(wide))
    );
}

#[test]
fn a_value_of_another_type_is_an_error() {
    // The compiler would not take it either.
    assert!(value::<f32>("1").is_err());
    assert!(value::<f32>("\"1.0\"").is_err());
    assert!(value::<Length>("12.0").is_err());
    assert!(value::<bool>("None").is_err());
    assert!(value::<String>("true").is_err());
    // Too large for the type, or negative.
    assert!(value::<u8>("300").is_err());
    assert!(value::<u32>("-1").is_err());
    assert!(value::<i32>("3000000000").is_err());
    // A type that no program knows.
    assert!(value::<Vec<Length>>("12.0").is_err());
}

#[test]
fn a_code_says_whether_it_can_be_carried_out() {
    let value = |source| Code::Value(value_program(source).unwrap());
    assert_eq!(value("Length::percent(50.0)").check(), Ok(()));
    assert_eq!(value("None").check(), Ok(()));
    assert_eq!(Code::Text(vec![Part::Hole(9)]).check(), Ok(()));
    for source in [
        "theme::GAP",
        "Length::parsec(1.0)",
        "Length::percent(\"a\")",
        "Transform2D::IDENTITY",
    ] {
        assert!(value(source).check().is_err(), "{source}");
    }
    // Neither the style nor the theme is there for a value.
    assert!(Code::Value(Expr::Var("__nv_style".into())).check().is_err());
}

#[test]
fn every_kind_of_code_can_be_sent() {
    let edit = |code| Edit {
        file: "src/page.rs".into(),
        line: 12,
        column: 9,
        code,
    };
    let edits = vec![
        edit(Code::Style(Expr::Block(Vec::new()))),
        edit(Code::Value(
            value_program("Some(Length::percent(-1.5))").unwrap(),
        )),
        edit(Code::Text(vec![
            Part::Str("{ä}".into()),
            Part::Hole(1),
            Part::Str(String::new()),
        ])),
        edit(Code::Template(LiveTemplate {
            built_hash: 0xDEAD_BEEF_CAFE_BABE,
            ops: vec![
                TemplateOp::OpenNode {
                    style: Some(0),
                    props_start: 0,
                    props_len: 1,
                    line: 12,
                    col: 9,
                },
                TemplateOp::Keep(0),
                TemplateOp::OpenSlotNode(0),
                TemplateOp::Text {
                    text: 0,
                    style: None,
                    props_start: 1,
                    props_len: 0,
                    line: 14,
                    col: 13,
                },
                TemplateOp::CloseNode,
                TemplateOp::Leaf {
                    style: None,
                    props_start: 0,
                    props_len: 0,
                    line: 15,
                    col: 13,
                },
                TemplateOp::Slot(1),
                TemplateOp::NewComponent {
                    name: "Card".into(),
                    props_start: 0,
                    props_len: 1,
                    has_children: true,
                    line: 16,
                    col: 13,
                },
                TemplateOp::NewComponent {
                    name: "Badge".into(),
                    props_start: 0,
                    props_len: 0,
                    has_children: false,
                    line: 17,
                    col: 17,
                },
                TemplateOp::CloseComponent,
                TemplateOp::CloseNode,
            ],
            styles: vec![class_program("p-4 gap-2").unwrap()],
            props: vec![("opacity".into(), value_program("0.75").unwrap())],
            texts: vec!["Hello".into()],
        })),
    ];
    let sent = edits.encode_to_vec().unwrap();
    assert_eq!(Vec::<Edit>::decode_exact(&sent).unwrap(), edits);
    for end in 0..sent.len() {
        assert!(
            Vec::<Edit>::decode_exact(&sent[..end]).is_err(),
            "cut off at {end}"
        );
    }
    let Code::Template(ref tpl) = edits[3].code else {
        panic!("expected template");
    };
    assert_eq!(tpl.check_structure(), Ok(()));
    assert_eq!(tpl.check_against_built(0xDEAD_BEEF_CAFE_BABE, 2, 1), Ok(()));
    assert_eq!(edits[3].code.check(), Ok(()));
}

#[test]
fn live_template_validation_rejects_every_structural_and_built_violation() {
    let base = || LiveTemplate {
        built_hash: 0x1234,
        ops: Vec::new(),
        styles: vec![class_program("p-2").unwrap()],
        props: vec![("opacity".into(), value_program("0.5").unwrap())],
        texts: vec!["ok".into()],
    };

    // Unclosed OpenNode.
    let mut t = base();
    t.ops = vec![TemplateOp::OpenNode {
        style: None,
        props_start: 0,
        props_len: 0,
        line: 1,
        col: 1,
    }];
    assert_eq!(
        t.check_structure(),
        Err(TemplateCheckError::UnclosedFrame { depth: 1 })
    );

    // Unexpected CloseNode / CloseComponent.
    let mut t = base();
    t.ops = vec![TemplateOp::CloseNode];
    assert_eq!(
        t.check_structure(),
        Err(TemplateCheckError::UnexpectedCloseNode { op_index: 0 })
    );

    let mut t = base();
    t.ops = vec![TemplateOp::CloseComponent];
    assert_eq!(
        t.check_structure(),
        Err(TemplateCheckError::UnexpectedCloseComponent { op_index: 0 })
    );

    // Mismatched CloseNode vs CloseComponent in both directions.
    let mut t = base();
    t.ops = vec![
        TemplateOp::NewComponent {
            name: "Box".into(),
            props_start: 0,
            props_len: 0,
            has_children: true,
            line: 1,
            col: 1,
        },
        TemplateOp::CloseNode,
    ];
    assert_eq!(
        t.check_structure(),
        Err(TemplateCheckError::MismatchedClose {
            op_index: 1,
            expected: "CloseComponent",
            found: "CloseNode",
        })
    );

    let mut t = base();
    t.ops = vec![
        TemplateOp::OpenNode {
            style: None,
            props_start: 0,
            props_len: 0,
            line: 1,
            col: 1,
        },
        TemplateOp::CloseComponent,
    ];
    assert_eq!(
        t.check_structure(),
        Err(TemplateCheckError::MismatchedClose {
            op_index: 1,
            expected: "CloseNode",
            found: "CloseComponent",
        })
    );

    // NewComponent with has_children: false MUST NOT push a frame.
    let mut t = base();
    t.ops = vec![
        TemplateOp::NewComponent {
            name: "Icon".into(),
            props_start: 0,
            props_len: 0,
            has_children: false,
            line: 1,
            col: 1,
        },
        TemplateOp::CloseComponent,
    ];
    assert_eq!(
        t.check_structure(),
        Err(TemplateCheckError::UnexpectedCloseComponent { op_index: 1 })
    );

    // Duplicate Slot, duplicate OpenSlotNode colliding with Slot, duplicate Keep.
    let mut t = base();
    t.ops = vec![TemplateOp::Slot(0), TemplateOp::Slot(0)];
    assert_eq!(
        t.check_structure(),
        Err(TemplateCheckError::DuplicateSlot {
            op_index: 1,
            slot: 0
        })
    );

    let mut t = base();
    t.ops = vec![
        TemplateOp::Slot(2),
        TemplateOp::OpenSlotNode(2),
        TemplateOp::CloseNode,
    ];
    assert_eq!(
        t.check_structure(),
        Err(TemplateCheckError::DuplicateSlot {
            op_index: 1,
            slot: 2
        })
    );

    let mut t = base();
    t.ops = vec![TemplateOp::Keep(1), TemplateOp::Keep(1)];
    assert_eq!(
        t.check_structure(),
        Err(TemplateCheckError::DuplicateKeep {
            op_index: 1,
            static_idx: 1,
        })
    );

    // Out-of-bounds style / props / text / empty component name.
    let mut t = base();
    t.ops = vec![TemplateOp::Leaf {
        style: Some(1),
        props_start: 0,
        props_len: 0,
        line: 1,
        col: 1,
    }];
    assert_eq!(
        t.check_structure(),
        Err(TemplateCheckError::StyleOutOfBounds {
            op_index: 0,
            index: 1,
            len: 1,
        })
    );

    let mut t = base();
    t.ops = vec![TemplateOp::Leaf {
        style: None,
        props_start: 1,
        props_len: 1,
        line: 1,
        col: 1,
    }];
    assert_eq!(
        t.check_structure(),
        Err(TemplateCheckError::PropsOutOfBounds {
            op_index: 0,
            start: 1,
            len: 1,
            total: 1,
        })
    );

    let mut t = base();
    t.ops = vec![TemplateOp::Text {
        text: 1,
        style: None,
        props_start: 0,
        props_len: 0,
        line: 1,
        col: 1,
    }];
    assert_eq!(
        t.check_structure(),
        Err(TemplateCheckError::TextOutOfBounds {
            op_index: 0,
            index: 1,
            len: 1,
        })
    );

    let mut t = base();
    t.ops = vec![TemplateOp::NewComponent {
        name: String::new(),
        props_start: 0,
        props_len: 0,
        has_children: false,
        line: 1,
        col: 1,
    }];
    assert_eq!(
        t.check_structure(),
        Err(TemplateCheckError::EmptyComponentName { op_index: 0 })
    );

    // check_against_built: wrong hash, slot out of bounds, keep out of bounds.
    let mut t = base();
    t.ops = vec![TemplateOp::Slot(1), TemplateOp::Keep(0)];
    assert_eq!(
        t.check_against_built(0x9999, 2, 1),
        Err(TemplateCheckError::BuiltHashMismatch {
            expected: 0x9999,
            found: 0x1234,
        })
    );
    assert_eq!(
        t.check_against_built(0x1234, 1, 1),
        Err(TemplateCheckError::SlotOutOfBounds {
            op_index: 0,
            slot: 1,
            count: 1,
        })
    );
    assert_eq!(
        t.check_against_built(0x1234, 2, 0),
        Err(TemplateCheckError::StaticOutOfBounds {
            op_index: 1,
            static_idx: 0,
            count: 0,
        })
    );

    // Code::check rejects unsupported prop Expr inside a structurally valid template.
    let mut t = base();
    t.props.push(("gap".into(), Expr::Var("theme_gap".into())));
    assert!(Code::Template(t).check().is_err());
}
