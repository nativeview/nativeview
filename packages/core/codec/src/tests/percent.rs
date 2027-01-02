use core::ops::ControlFlow;
use std::borrow::Cow;

use crate::percent::{
    decode_bytes_lossy, decode_form_utf8, decode_form_utf8_lossy, decode_utf8, decode_utf8_into,
    decode_utf8_lossy, decode_utf8_no_nul, decode_utf8_with, visit_strict_bytes,
    PercentDecodeError, PercentDecodeOptions,
};

#[test]
fn strict_rfc3986_borrows_plain_decodes_utf8_and_reports_typed_errors() {
    assert!(matches!(decode_utf8(""), Ok(Cow::Borrowed(""))));
    assert!(matches!(
        decode_utf8("plain+value/123"),
        Ok(Cow::Borrowed("plain+value/123"))
    ));
    assert_eq!(decode_utf8("caf%C3%A9%20100%25").as_deref(), Ok("caf\u{e9} 100%"));
    assert_eq!(decode_utf8("a%00b").as_deref(), Ok("a\0b"));
    assert_eq!(decode_utf8("a\0b"), Ok(Cow::Borrowed("a\0b")));
    assert_eq!(decode_utf8("%"), Err(PercentDecodeError::TruncatedEscape(0)));
    assert_eq!(decode_utf8("bad%2"), Err(PercentDecodeError::TruncatedEscape(3)));
    assert_eq!(
        decode_utf8("bad%G2"),
        Err(PercentDecodeError::InvalidHex { offset: 4, is_low: false })
    );
    assert_eq!(
        decode_utf8("bad%2G"),
        Err(PercentDecodeError::InvalidHex { offset: 5, is_low: true })
    );
    assert_eq!(decode_utf8("%FF%FE"), Err(PercentDecodeError::InvalidUtf8));
    assert_eq!(
        PercentDecodeError::TruncatedEscape(3).to_string(),
        "truncated percent-escape at byte offset 3"
    );
    assert_eq!(
        PercentDecodeError::InvalidHex { offset: 5, is_low: true }.to_string(),
        "invalid hex digit in percent-escape at byte 5"
    );
    assert_eq!(
        PercentDecodeError::NulByte { offset: 2, escaped: true }.to_string(),
        "percent-decoded input contains NUL byte at byte offset 2"
    );
    assert_eq!(
        PercentDecodeError::InvalidUtf8.to_string(),
        "percent-decoded bytes are not valid UTF-8"
    );
}

#[test]
fn strict_no_nul_rejects_raw_and_escaped_nul_with_left_to_right_precedence() {
    assert!(matches!(
        decode_utf8_no_nul("icons/logo.png"),
        Ok(Cow::Borrowed("icons/logo.png"))
    ));
    assert_eq!(decode_utf8_no_nul("a%20b%2Fc").as_deref(), Ok("a b/c"));
    assert_eq!(
        decode_utf8_no_nul("nul%00"),
        Err(PercentDecodeError::NulByte { offset: 3, escaped: true })
    );
    assert_eq!(
        decode_utf8_no_nul("nul\0raw"),
        Err(PercentDecodeError::NulByte { offset: 3, escaped: false })
    );
    assert_eq!(
        decode_utf8_no_nul("%00%ZZ"),
        Err(PercentDecodeError::NulByte { offset: 0, escaped: true })
    );
    assert_eq!(
        decode_utf8_no_nul("%ZZ%00"),
        Err(PercentDecodeError::InvalidHex { offset: 1, is_low: false })
    );
    assert_eq!(
        decode_utf8_no_nul("%FF%00"),
        Err(PercentDecodeError::NulByte { offset: 3, escaped: true })
    );
    assert_eq!(decode_utf8_no_nul("bad%FF"), Err(PercentDecodeError::InvalidUtf8));
}

#[test]
fn form_strict_and_lossy_match_urlencoded_rules() {
    assert!(matches!(decode_form_utf8("plain"), Ok(Cow::Borrowed("plain"))));
    assert_eq!(decode_form_utf8("hello+world").as_deref(), Ok("hello world"));
    assert_eq!(decode_form_utf8("a%2Bb+c").as_deref(), Ok("a+b c"));
    assert_eq!(decode_form_utf8("a%00b").as_deref(), Ok("a\0b"));
    assert_eq!(
        decode_form_utf8("%+1"),
        Err(PercentDecodeError::InvalidHex { offset: 1, is_low: false })
    );
    assert_eq!(decode_form_utf8("100%"), Err(PercentDecodeError::TruncatedEscape(3)));
    assert_eq!(decode_form_utf8("%FF"), Err(PercentDecodeError::InvalidUtf8));

    assert!(matches!(decode_form_utf8_lossy("plain"), Cow::Borrowed("plain")));
    assert!(matches!(decode_form_utf8_lossy("100%"), Cow::Borrowed("100%")));
    assert!(matches!(decode_form_utf8_lossy("bad%zz"), Cow::Borrowed("bad%zz")));
    assert_eq!(decode_form_utf8_lossy("a+b%2Bc"), "a b+c");
    assert_eq!(decode_form_utf8_lossy("%+1"), "% 1");
    assert_eq!(decode_form_utf8_lossy("x%ff"), "x\u{FFFD}");

    assert!(matches!(decode_utf8_lossy("plain+ok"), Cow::Borrowed("plain+ok")));
    assert!(matches!(decode_utf8_lossy("100%"), Cow::Borrowed("100%")));
    assert_eq!(decode_utf8_lossy("caf%C3%A9+100%"), "caf\u{e9}+100%");
    assert_eq!(decode_utf8_lossy("x%FFy"), "x\u{FFFD}y");

    assert!(matches!(decode_bytes_lossy("plain+ok"), Cow::Borrowed(b"plain+ok")));
    assert!(matches!(decode_bytes_lossy("bad%ZZ"), Cow::Borrowed(b"bad%ZZ")));
    assert_eq!(decode_bytes_lossy("a%2Fb%FF").as_ref(), b"a/b\xFF");
}

#[test]
fn decode_into_and_visit_strict_bytes_cover_stack_buffers_and_escaped_flags() {
    let mut buf = [0u8; 16];
    assert_eq!(
        decode_utf8_into("a%20b", PercentDecodeOptions::NO_NUL, &mut buf),
        Ok(Some("a b"))
    );
    let mut tiny = [0u8; 2];
    assert_eq!(
        decode_utf8_into("abc", PercentDecodeOptions::RFC3986, &mut tiny),
        Ok(None)
    );
    assert_eq!(
        decode_utf8_into("%FF", PercentDecodeOptions::RFC3986, &mut buf),
        Err(PercentDecodeError::InvalidUtf8)
    );

    let mut seen = Vec::new();
    let flow = visit_strict_bytes("a%2Fb", PercentDecodeOptions::RFC3986, |off, byte, esc| {
        seen.push((off, byte, esc));
        ControlFlow::<()>::Continue(())
    });
    assert_eq!(flow, Ok(ControlFlow::Continue(())));
    assert_eq!(seen, vec![(0, b'a', false), (1, b'/', true), (4, b'b', false)]);

    let stopped = visit_strict_bytes("a%2Fb", PercentDecodeOptions::RFC3986, |_, byte, esc| {
        if esc && byte == b'/' {
            ControlFlow::Break("encoded-slash")
        } else {
            ControlFlow::Continue(())
        }
    });
    assert_eq!(stopped, Ok(ControlFlow::Break("encoded-slash")));
    assert_eq!(
        decode_utf8_with(
            "a+b%00",
            PercentDecodeOptions { plus_as_space: true, reject_nul: true }
        ),
        Err(PercentDecodeError::NulByte { offset: 3, escaped: true })
    );
}

#[test]
fn multibyte_utf8_offsets_and_overlong_or_surrogate_sequences_are_handled_strictly() {
    assert_eq!(decode_utf8("caf\u{e9}%20\u{1f680}").as_deref(), Ok("caf\u{e9} \u{1f680}"));
    // "café" is 5 UTF-8 bytes; `%` is at 5, `2` at 6, `G` at 7.
    assert_eq!(
        decode_utf8("caf\u{e9}%2G"),
        Err(PercentDecodeError::InvalidHex { offset: 7, is_low: true })
    );
    // Non-ASCII bytes immediately following `%` report InvalidHex without panicking on boundaries.
    assert_eq!(
        decode_utf8("%\u{e9}"),
        Err(PercentDecodeError::InvalidHex { offset: 1, is_low: false })
    );
    assert_eq!(
        decode_utf8("%2\u{e9}"),
        Err(PercentDecodeError::InvalidHex { offset: 2, is_low: true })
    );
    assert!(matches!(decode_utf8_lossy("a%2\u{e9}"), Cow::Borrowed("a%2\u{e9}")));
    // Overlong UTF-8 and UTF-16 surrogate code points are rejected as InvalidUtf8.
    assert_eq!(decode_utf8("%C0%AF"), Err(PercentDecodeError::InvalidUtf8));
    assert_eq!(decode_utf8("%ED%A0%80"), Err(PercentDecodeError::InvalidUtf8));
    // Byte offsets remain relative to the full input after an earlier `+` or `%XX`.
    assert_eq!(decode_form_utf8("a+b%2"), Err(PercentDecodeError::TruncatedEscape(3)));
    assert_eq!(
        decode_utf8_no_nul("%20\0"),
        Err(PercentDecodeError::NulByte { offset: 3, escaped: false })
    );
    assert_eq!(
        decode_utf8_no_nul("a%20b%00"),
        Err(PercentDecodeError::NulByte { offset: 5, escaped: true })
    );
    assert_eq!(
        decode_utf8("a%20%G2"),
        Err(PercentDecodeError::InvalidHex { offset: 5, is_low: false })
    );
    assert_eq!(
        decode_utf8("a%20%2G"),
        Err(PercentDecodeError::InvalidHex { offset: 6, is_low: true })
    );
}
