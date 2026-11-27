//! Literal evaluator: every compiling RSX literal form and every rejection class.

use super::super::eval::{EvalError as E, TypedAttrValue as V};
use super::eval_src;

fn ok(src: &str, expected: V) {
    assert_eq!(eval_src(src), Ok(expected), "{src}");
}

fn err(src: &str, expected: E) {
    assert_eq!(eval_src(src), Err(expected), "{src}");
}

#[test]
fn integer_literals_radixes_suffixes_and_ranges() {
    ok("12", V::Int(12));
    ok("1_000", V::Int(1000));
    ok("1__", V::Int(1));
    ok("-5", V::Int(-5));
    ok("0xff", V::Int(255));
    ok("0xF_F", V::Int(255));
    ok("0xFF_00_00_FF", V::Int(0xFF00_00FF));
    ok("0b101", V::Int(5));
    ok("0o17", V::Int(15));
    ok("12u8", V::Int(12));
    ok("-128i8", V::Int(-128));
    ok("0xffu8", V::Int(255));
    ok("9223372036854775807", V::Int(i64::MAX));
    ok("-9223372036854775808", V::Int(i64::MIN));
    err("9223372036854775808", E::IntOverflow);
    err("99999999999999999999999999999999999999999", E::IntOverflow);
    err("256u8", E::IntOverflow);
    err("-1u8", E::IntOverflow);
    err("-129i8", E::IntOverflow);
    err("12q", E::InvalidNumber);
    err("0x", E::InvalidNumber);
    err("0b102", E::InvalidNumber);
    // `0xfe-1` lexes as `0xfe`, `-`, `1`: not one literal.
    err("0xfe-1", E::TrailingTokens);
}

#[test]
fn float_literals_are_finite_in_f32() {
    ok("8.0", V::Float(8.0));
    ok("-8.0", V::Float(-8.0));
    ok("1_000.5", V::Float(1000.5));
    ok("1e3", V::Float(1000.0));
    ok("2.5e-1", V::Float(0.25));
    ok("1E+2", V::Float(100.0));
    ok("8.0f32", V::Float(8.0));
    ok("8.0_f32", V::Float(8.0));
    ok("8f64", V::Float(8.0));
    ok("1.", V::Float(1.0));
    ok("3.4e38", V::Float(3.4e38));
    err("1e39", E::NonFinite);
    err("-1e39", E::NonFinite);
    err("1e400", E::NonFinite);
    err("8.0u8", E::InvalidNumber);
    err("1e", E::InvalidNumber);
}

#[test]
fn strings_and_signs() {
    ok("\"8px\"", V::String("8px".into()));
    ok("r#\"a \"quoted\" b\"#", V::String("a \"quoted\" b".into()));
    ok(
        "\"tab\\there\\x41\\u{1F600}\"",
        V::String("tab\there\u{41}\u{1F600}".into()),
    );
    ok("\"{{literal}}\"", V::String("{literal}".into()));
    ok("\"\"", V::String(String::new()));
    err("\"{x}px\"", E::Interpolated);
    err("\"a\" \"b\"", E::TrailingTokens);
    for bad in [
        "\"\\u{zz}\"",
        "\"\\u{D800}\"",
        "\"\\q\"",
        "\"\\x80\"",
        "\"\\xé0\"",
        "\"\\x4\"",
    ] {
        err(bad, E::InvalidString);
    }
    err("+8.0", E::UnaryPlus);
    err("--8", E::UnsupportedNegation);
    err("-x", E::UnsupportedNegation);
    err("-\"a\"", E::UnsupportedNegation);
}

/// Typed constructors, keywords and theme tokens do not implement `IntoAttributeValue`, so they
/// never appear in compiling RSX attribute values today.
#[test]
fn non_literals_are_rejected() {
    for src in [
        "true",
        "false",
        "x",
        "s.m.card_pad",
        "None",
        "Some(8.0)",
        "Length::points(8.0)",
        "Length::AUTO",
        "Rgba::rgb(1, 2, 3)",
        "ColorRgba::WHITE",
        "FlexDirection::Row",
        "Display::None",
        "theme.surface.base",
        "Theme::LIGHT",
        "compute_px()",
        "{ 8.0 }",
        "(8.0)",
        "'a'",
        "'static",
        "b\"x\"",
        "&x",
        "f32::NAN",
        "if a { 1 } else { 2 }",
    ] {
        err(src, E::NotLiteral);
    }
    for src in [
        "8.0 * 2.0",
        "8.0 as f32",
        "8.0.max(1.0)",
        "\"a\".to_string()",
    ] {
        err(src, E::TrailingTokens);
    }
    err("", E::Empty);
}
