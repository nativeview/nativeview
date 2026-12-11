use std::borrow::Cow;

use super::{push_escaped, push_string, JsonErrorKind, JsonLimits, JsonScanner, JsonValueKind};

fn scanner(src: &str) -> JsonScanner<'_> {
    JsonScanner::new(src).expect("within limits")
}

fn str_of(src: &str) -> Result<Cow<'_, str>, JsonErrorKind> {
    scanner(src).parse_str().map_err(|e| e.kind)
}

fn validate(src: &str) -> Result<(), JsonErrorKind> {
    validate_with(src, JsonLimits::DEFAULT)
}

fn validate_with(src: &str, limits: JsonLimits) -> Result<(), JsonErrorKind> {
    let mut s = JsonScanner::with_limits(src, limits).map_err(|e| e.kind)?;
    s.skip_value().map_err(|e| e.kind)?;
    s.finish().map_err(|e| e.kind)
}

#[test]
fn simple_escapes_decode() {
    assert_eq!(
        str_of(r#""a\"b\\c\/d\be\ff\ng\rh\ti""#).unwrap(),
        "a\"b\\c/d\u{8}e\u{c}f\ng\rh\ti"
    );
}

#[test]
fn unescaped_strings_borrow_and_escaped_strings_own() {
    assert!(matches!(str_of(r#""plain héllo 🌍""#).unwrap(), Cow::Borrowed("plain héllo 🌍")));
    assert!(matches!(str_of(r#""x\n""#).unwrap(), Cow::Owned(ref s) if s == "x\n"));
    assert!(matches!(str_of(r#""""#).unwrap(), Cow::Borrowed("")));
}

#[test]
fn unicode_escapes_and_surrogate_pairs() {
    assert_eq!(str_of(r#""\u0041\u00e9\u4e2D""#).unwrap(), "Aé中");
    assert_eq!(str_of(r#""\ud83c\udf0d""#).unwrap(), "🌍");
    assert_eq!(str_of(r#""\uD83D\uDE00!""#).unwrap(), "😀!");
    assert_eq!(str_of(r#""\u0000""#).unwrap(), "\0");
}

#[test]
fn lone_surrogates_decode_to_replacement_char() {
    // High surrogate at end, followed by text, followed by a non-low escape, and lone low.
    assert_eq!(str_of(r#""\ud800""#).unwrap(), "\u{FFFD}");
    assert_eq!(str_of(r#""\ud800x""#).unwrap(), "\u{FFFD}x");
    assert_eq!(str_of(r#""\ud800\u0041""#).unwrap(), "\u{FFFD}A");
    assert_eq!(str_of(r#""\ud800\ud800\udc00""#).unwrap(), "\u{FFFD}𐀀");
    assert_eq!(str_of(r#""\udc00""#).unwrap(), "\u{FFFD}");
}

#[test]
fn malformed_strings_are_rejected() {
    assert_eq!(str_of(r#""\x""#), Err(JsonErrorKind::InvalidEscape));
    assert_eq!(str_of(r#""\u12g4""#), Err(JsonErrorKind::InvalidEscape));
    assert_eq!(str_of(r#""\u12"#), Err(JsonErrorKind::UnexpectedEof));
    assert_eq!(str_of(r#""\ud800\u12""#), Err(JsonErrorKind::InvalidEscape));
    assert_eq!(str_of(r#""\ud800\u12"#), Err(JsonErrorKind::UnexpectedEof));
    assert_eq!(str_of(r#""\ud800\u"#), Err(JsonErrorKind::UnexpectedEof));
    assert_eq!(str_of("\"a\nb\""), Err(JsonErrorKind::ControlCharInString));
    assert_eq!(str_of("\"a\\n\u{1f}\""), Err(JsonErrorKind::ControlCharInString));
    assert_eq!(str_of(r#""open"#), Err(JsonErrorKind::UnexpectedEof));
    assert_eq!(str_of(r#""ends\"#), Err(JsonErrorKind::UnexpectedEof));
    assert_eq!(str_of("'single'"), Err(JsonErrorKind::UnexpectedByte(b'\'')));
    assert_eq!(validate("\"tab\there\""), Err(JsonErrorKind::ControlCharInString));
}

#[test]
fn parse_string_into_reuses_and_clears_buffer() {
    let mut buf = String::from("stale");
    let mut s = scanner(r#"["a\u00e9", "b"]"#);
    s.begin_array().unwrap();
    assert!(s.next_element().unwrap());
    s.parse_string_into(&mut buf).unwrap();
    assert_eq!(buf, "aé");
    assert!(s.next_element().unwrap());
    s.parse_string_into(&mut buf).unwrap();
    assert_eq!(buf, "b");
    assert!(!s.next_element().unwrap());
    s.finish().unwrap();
}

#[test]
fn numbers_follow_rfc8259_grammar() {
    for ok in ["0", "-0", "12", "-12", "1.5", "0.25", "1e9", "1E+9", "-2.5e-3", "1e010"] {
        assert_eq!(scanner(ok).scan_number().unwrap(), ok, "{ok}");
        validate(ok).unwrap_or_else(|e| panic!("{ok}: {e:?}"));
    }
    for (bad, kind) in [
        ("01", JsonErrorKind::InvalidNumber),
        ("-01", JsonErrorKind::InvalidNumber),
        ("00", JsonErrorKind::InvalidNumber),
        ("+1", JsonErrorKind::UnexpectedByte(b'+')),
        (".5", JsonErrorKind::UnexpectedByte(b'.')),
        ("1.", JsonErrorKind::UnexpectedEof),
        ("1.e3", JsonErrorKind::InvalidNumber),
        ("1e", JsonErrorKind::UnexpectedEof),
        ("1e+", JsonErrorKind::UnexpectedEof),
        ("-", JsonErrorKind::UnexpectedEof),
        ("-a", JsonErrorKind::InvalidNumber),
        ("NaN", JsonErrorKind::UnexpectedByte(b'N')),
        ("Infinity", JsonErrorKind::UnexpectedByte(b'I')),
    ] {
        assert_eq!(validate(bad), Err(kind), "{bad}");
    }
    for (bad, kind) in [
        ("01", JsonErrorKind::InvalidNumber),
        ("-01", JsonErrorKind::InvalidNumber),
        ("00", JsonErrorKind::InvalidNumber),
    ] {
        assert_eq!(
            scanner(bad).scan_number().unwrap_err().kind,
            kind,
            "standalone {bad}"
        );
    }
}

#[test]
fn utf8_bom_is_rejected() {
    assert_eq!(validate("\u{FEFF}{}"), Err(JsonErrorKind::UnexpectedByte(0xEF)));
    let mut s = JsonScanner::from_bytes(b"\xEF\xBB\xBF{}", JsonLimits::DEFAULT).unwrap();
    let err = s.skip_value().unwrap_err();
    assert_eq!((err.kind, err.pos), (JsonErrorKind::UnexpectedByte(0xEF), 0));
}

#[test]
fn typed_number_parsing_checks_range() {
    assert_eq!(scanner(" 18446744073709551615").parse_u64(), Ok(u64::MAX));
    assert_eq!(
        scanner("18446744073709551616").parse_u64().unwrap_err().kind,
        JsonErrorKind::NumberOutOfRange
    );
    assert_eq!(scanner("-1").parse_u64().unwrap_err().kind, JsonErrorKind::NumberOutOfRange);
    assert_eq!(scanner("1.0").parse_u64().unwrap_err().kind, JsonErrorKind::NumberOutOfRange);
    assert_eq!(scanner("1e3").parse_u64().unwrap_err().kind, JsonErrorKind::NumberOutOfRange);
    assert_eq!(scanner("-9223372036854775808").parse_i64(), Ok(i64::MIN));
    assert_eq!(scanner("-2.5e-3").parse_f64(), Ok(-0.0025));
    let overflow = scanner("1e999").parse_f64().unwrap_err();
    assert_eq!((overflow.kind, overflow.pos), (JsonErrorKind::NumberOutOfRange, 0));
}

#[test]
fn literals_parse_and_reject_prefixes() {
    assert_eq!(scanner(" true").parse_bool(), Ok(true));
    assert_eq!(scanner("false").parse_bool(), Ok(false));
    assert_eq!(scanner("null").parse_null(), Ok(()));
    assert_eq!(scanner("tru").parse_bool().unwrap_err().kind, JsonErrorKind::UnexpectedByte(b't'));
    assert_eq!(scanner("nul").parse_null().unwrap_err().kind, JsonErrorKind::UnexpectedByte(b'n'));
    assert_eq!(validate("truex"), Err(JsonErrorKind::TrailingData));
    assert_eq!(validate("[nullx]"), Err(JsonErrorKind::UnexpectedByte(b'x')));
}

#[test]
fn objects_and_arrays_pull_members_in_order() {
    let mut s = scanner(r#" { "a" : [ 1 , { "b" : null } ] , "c\u0021" : true , "d" : {} , "e" : [] } "#);
    s.begin_object().unwrap();
    assert_eq!(s.next_key().unwrap().as_deref(), Some("a"));
    s.begin_array().unwrap();
    assert!(s.next_element().unwrap());
    assert_eq!(s.parse_u64(), Ok(1));
    assert!(s.next_element().unwrap());
    assert_eq!(s.peek_kind(), Ok(JsonValueKind::Object));
    s.begin_object().unwrap();
    assert_eq!(s.depth(), 3);
    assert_eq!(s.next_key().unwrap().as_deref(), Some("b"));
    s.parse_null().unwrap();
    assert_eq!(s.next_key().unwrap(), None);
    assert!(!s.next_element().unwrap());
    assert_eq!(s.next_key().unwrap().as_deref(), Some("c!"));
    assert_eq!(s.parse_bool(), Ok(true));
    assert_eq!(s.next_key().unwrap().as_deref(), Some("d"));
    s.begin_object().unwrap();
    assert_eq!(s.next_key().unwrap(), None);
    assert_eq!(s.next_key().unwrap().as_deref(), Some("e"));
    s.begin_array().unwrap();
    assert!(!s.next_element().unwrap());
    assert_eq!(s.next_key().unwrap(), None);
    assert_eq!(s.depth(), 0);
    s.finish().unwrap();
}

#[test]
fn peek_kind_classifies_every_value() {
    for (src, kind) in [
        ("{}", JsonValueKind::Object),
        (" []", JsonValueKind::Array),
        ("\"\"", JsonValueKind::String),
        ("-1", JsonValueKind::Number),
        ("7", JsonValueKind::Number),
        ("true", JsonValueKind::Bool),
        ("false", JsonValueKind::Bool),
        ("null", JsonValueKind::Null),
    ] {
        assert_eq!(scanner(src).peek_kind(), Ok(kind), "{src}");
    }
    assert_eq!(scanner("").peek_kind().unwrap_err().kind, JsonErrorKind::UnexpectedEof);
    assert_eq!(scanner("x").peek_kind().unwrap_err().kind, JsonErrorKind::UnexpectedByte(b'x'));
}

#[test]
fn malformed_structures_are_rejected() {
    for (bad, kind) in [
        ("", JsonErrorKind::UnexpectedEof),
        ("{", JsonErrorKind::UnexpectedEof),
        ("[1,]", JsonErrorKind::UnexpectedByte(b']')),
        ("[,1]", JsonErrorKind::UnexpectedByte(b',')),
        ("[1 2]", JsonErrorKind::UnexpectedByte(b'2')),
        ("{\"a\":1,}", JsonErrorKind::UnexpectedByte(b'}')),
        ("{\"a\" 1}", JsonErrorKind::UnexpectedByte(b'1')),
        ("{\"a\":}", JsonErrorKind::UnexpectedByte(b'}')),
        ("{a:1}", JsonErrorKind::UnexpectedByte(b'a')),
        ("{1:1}", JsonErrorKind::UnexpectedByte(b'1')),
        ("{\"a\":1]", JsonErrorKind::UnexpectedByte(b']')),
        ("[1}", JsonErrorKind::UnexpectedByte(b'}')),
        ("{} {}", JsonErrorKind::TrailingData),
        ("[1] x", JsonErrorKind::TrailingData),
        ("[\"a\" \"b\"]", JsonErrorKind::UnexpectedByte(b'"')),
    ] {
        assert_eq!(validate(bad), Err(kind), "{bad:?}");
    }
    validate(" \t\r\n{\"a\":[1,2,{\"b\":\"c\"}],\"d\":-0.5e+2} \n").unwrap();
}

#[test]
fn finish_rejects_unclosed_containers() {
    let mut s = scanner("[1");
    s.begin_array().unwrap();
    assert!(s.next_element().unwrap());
    s.parse_u64().unwrap();
    assert_eq!(s.finish().unwrap_err().kind, JsonErrorKind::UnexpectedEof);
}

#[test]
fn depth_limit_applies_to_skip_and_pull() {
    let limits = JsonLimits {
        max_depth: 3,
        max_bytes: 1024,
        max_members: usize::MAX,
    };
    validate_with("[[[1]]]", limits).unwrap();
    validate_with("{\"a\":{\"b\":[]}}", limits).unwrap();
    let err = JsonScanner::with_limits("[[[[1]]]]", limits)
        .unwrap()
        .skip_value()
        .unwrap_err();
    assert_eq!((err.kind, err.pos), (JsonErrorKind::DepthExceeded { max: 3 }, 3));

    let mut s = JsonScanner::with_limits("[[[[", limits).unwrap();
    for _ in 0..3 {
        s.begin_array().unwrap();
        assert!(s.next_element().unwrap());
    }
    assert_eq!(s.begin_array().unwrap_err().kind, JsonErrorKind::DepthExceeded { max: 3 });
}

#[test]
fn deeply_nested_hostile_input_fails_without_overflowing_the_stack() {
    let hostile = "[".repeat(1_000_000);
    assert_eq!(validate(&hostile), Err(JsonErrorKind::DepthExceeded { max: 32 }));
    let objects = "{\"a\":".repeat(100_000);
    assert_eq!(validate(&objects), Err(JsonErrorKind::DepthExceeded { max: 32 }));
}

#[test]
fn byte_limit_and_utf8_are_checked_up_front() {
    let limits = JsonLimits {
        max_depth: 4,
        max_bytes: 4,
        max_members: usize::MAX,
    };
    assert_eq!(validate_with("[1,2]", limits), Err(JsonErrorKind::TooLarge { len: 5, max: 4 }));
    validate_with("[12]", limits).unwrap();
    let err = JsonScanner::from_bytes(b"[1,2]", limits).unwrap_err();
    assert_eq!(err.kind, JsonErrorKind::TooLarge { len: 5, max: 4 });
    let err = JsonScanner::from_bytes(b"\"a\xff\"", JsonLimits::DEFAULT).unwrap_err();
    assert_eq!((err.kind, err.pos), (JsonErrorKind::InvalidUtf8, 2));
    let mut s = JsonScanner::from_bytes("\"é\"".as_bytes(), JsonLimits::DEFAULT).unwrap();
    assert_eq!(s.parse_str().unwrap(), "é");
}

#[test]
fn errors_report_byte_offsets() {
    let mut s = scanner("{\"a\": 1, \"b\": tru}");
    s.begin_object().unwrap();
    s.next_key().unwrap();
    s.skip_value().unwrap();
    s.next_key().unwrap();
    let err = s.skip_value().unwrap_err();
    assert_eq!(err.pos, 14);
    assert_eq!(err.to_string(), "unexpected byte 't' in JSON at byte 14");
}

#[test]
fn escaper_round_trips_every_control_char_and_unicode() {
    let mut original = String::new();
    for c in 0u32..0x80 {
        original.push(char::from_u32(c).unwrap());
    }
    original.push_str("é中🌍\u{2028}");
    let mut encoded = String::new();
    push_string(&mut encoded, &original);
    assert!(encoded.bytes().skip(1).take(encoded.len() - 2).all(|b| b >= 0x20));
    let mut s = scanner(&encoded);
    assert_eq!(s.parse_str().unwrap(), original);
    s.finish().unwrap();
}

#[test]
fn escaper_uses_short_forms_and_lowercase_hex() {
    let mut out = String::from("prefix:");
    push_escaped(&mut out, "a\"b\\c\nd\re\tf\u{08}g\u{0C}h\u{00}\u{1F}\u{7f}é");
    assert_eq!(out, "prefix:a\\\"b\\\\c\\nd\\re\\tf\\bg\\fh\\u0000\\u001f\u{7f}é");
    let mut empty = String::new();
    push_string(&mut empty, "");
    assert_eq!(empty, "\"\"");
}

#[test]
fn max_members_limit_applies_to_pull_and_skipped_subtrees() {
    let limits = JsonLimits::DEFAULT.with_max_members(4);
    validate_with("{}", JsonLimits::DEFAULT.with_max_members(0)).unwrap();
    validate_with("[]", JsonLimits::DEFAULT.with_max_members(0)).unwrap();
    assert_eq!(
        validate_with("[1]", JsonLimits::DEFAULT.with_max_members(0)),
        Err(JsonErrorKind::MembersExceeded { max: 0 })
    );

    let doc = r#"{"a": 1, "skip": {"nested": [10, 20]}}"#;
    // Members: "a" (1), "skip" (2), "nested" (3), 10 (4), 20 (5) -> exceeds 4 inside skipped subtree.
    let mut s = JsonScanner::with_limits(doc, limits).unwrap();
    s.begin_object().unwrap();
    assert_eq!(s.next_key().unwrap().as_deref(), Some("a"));
    assert_eq!(s.parse_u64(), Ok(1));
    assert_eq!(s.next_key().unwrap().as_deref(), Some("skip"));
    let err = s.skip_value().unwrap_err();
    assert_eq!(err.kind, JsonErrorKind::MembersExceeded { max: 4 });
    assert_eq!(s.members(), 4);

    validate_with(doc, JsonLimits::DEFAULT.with_max_members(5)).unwrap();

    let mut s =
        JsonScanner::with_limits("[1, 2, 3]", JsonLimits::DEFAULT.with_max_members(2)).unwrap();
    s.begin_array().unwrap();
    assert!(s.next_element().unwrap());
    assert_eq!(s.parse_u64(), Ok(1));
    assert!(s.next_element().unwrap());
    assert_eq!(s.parse_u64(), Ok(2));
    assert_eq!(
        s.next_element().unwrap_err().kind,
        JsonErrorKind::MembersExceeded { max: 2 }
    );
}
