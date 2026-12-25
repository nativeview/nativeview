//! Values of elements: what a program calculates, as the type that an input takes.

use nativeview_codec::{NvDecode, NvEncode};
use nativeview_style::__macro_support::{ColorRgba, Display, Length, MediaQuery};
use nativeview_style_live::{value_program, Code, Edit, Expr, Part};
use nativeview_tables::tables::{AnchorPlacement, AnchorSizeMatch};

fn value<T: 'static>(source: &str) -> Result<T, String> {
    value_program(source).unwrap().value::<T>().map_err(|e| e.to_string())
}

#[test]
fn a_value_has_the_type_of_the_input() {
    assert_eq!(value("0.5"), Ok(0.5f32));
    assert_eq!(value("-0.5"), Ok(-0.5f32));
    assert_eq!(value("true"), Ok(true));
    assert_eq!(value("\"a \\\"b\\\"\""), Ok("a \"b\"".to_owned()));
    assert_eq!(value("Length::percent(50.0)"), Ok(Length::percent(50.0)));
    assert_eq!(value("Length::AUTO"), Ok(Length::AUTO));
    assert_eq!(value("ColorRgba::rgb(1, 2, 3)"), Ok(ColorRgba::rgb(1, 2, 3)));
    assert_eq!(value("nativeview::Display::Grid"), Ok(Display::Grid));
    assert_eq!(value("AnchorPlacement::BottomStart"), Ok(AnchorPlacement::BottomStart));
    assert_eq!(value("AnchorSizeMatch::Width"), Ok(AnchorSizeMatch::Width));
}

/// An input that can be left out takes the value itself, or an `Option`.
#[test]
fn a_value_can_be_left_out() {
    for (source, expected) in [("-3", Some(-3)), ("Some(4)", Some(4)), ("None", None), ("Option::None", None)] {
        assert_eq!(value(source), Ok(expected), "{source}");
    }
    assert_eq!(value("\"id\""), Ok(Some("id".to_owned())));
    assert_eq!(value::<Option<String>>("None"), Ok(None));
    let wide = MediaQuery::min_width(700).and_max_width(900);
    assert_eq!(value("MediaQuery::min_width(700).and_max_width(900)"), Ok(Some(wide)));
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
    for source in ["theme::GAP", "Length::parsec(1.0)", "Length::percent(\"a\")", "Transform2D::IDENTITY"] {
        assert!(value(source).check().is_err(), "{source}");
    }
    // Neither the style nor the theme is there for a value.
    assert!(Code::Value(Expr::Var("__nv_style".into())).check().is_err());
}

#[test]
fn every_kind_of_code_can_be_sent() {
    let edit = |code| Edit { file: "src/page.rs".into(), line: 12, column: 9, code };
    let edits = vec![
        edit(Code::Style(Expr::Block(Vec::new()))),
        edit(Code::Value(value_program("Some(Length::percent(-1.5))").unwrap())),
        edit(Code::Text(vec![Part::Str("{ä}".into()), Part::Hole(1), Part::Str(String::new())])),
    ];
    let sent = edits.encode_to_vec().unwrap();
    assert_eq!(Vec::<Edit>::decode_exact(&sent).unwrap(), edits);
    for end in 0..sent.len() {
        assert!(Vec::<Edit>::decode_exact(&sent[..end]).is_err(), "cut off at {end}");
    }
}
