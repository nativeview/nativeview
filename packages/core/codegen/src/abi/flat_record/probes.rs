//! Boundary probe inputs (UTF-8 strings, URI policies, float/word edge probes) shared by
//! `flat_record::vectors`.

use nativeview_codec::{FlatOpFieldType, FlatRecordField, FlatStrPolicy};

/// Strings every UTF-8 reader and every policy must agree on.
pub(super) fn texts(max: usize, policy: Option<FlatStrPolicy>) -> Vec<(String, Vec<u8>)> {
    let mut out: Vec<(String, Vec<u8>)> = Vec::new();
    let mut add = |name: &str, bytes: &[u8]| out.push((name.to_owned(), bytes.to_vec()));
    for (i, s) in ["", "a", "ab", "abc", "abcd", "/masks/ümläut-🦀.png"]
        .iter()
        .enumerate()
    {
        add(&format!("text {i}"), s.as_bytes());
    }
    add("text of max length", &vec![b'a'; max]);
    add("text over max length", &vec![b'a'; max + 1]);
    for (name, bytes) in [
        ("lone continuation", &[b'a', 0x80][..]),
        ("overlong 2-byte", &[0xC0, 0xAF]),
        ("overlong 3-byte", &[0xE0, 0x80, 0x80]),
        ("overlong 4-byte", &[0xF0, 0x80, 0x80, 0x80]),
        ("surrogate", &[0xED, 0xA0, 0x80]),
        ("above U+10FFFF", &[0xF4, 0x90, 0x80, 0x80]),
        ("lead byte F5", &[0xF5, 0x80, 0x80, 0x80]),
        ("cut 2-byte", &[b'a', 0xC3]),
        ("cut 3-byte", &[b'a', 0xE2, 0x82]),
        ("cut 4-byte", &[0xF0, 0x9F, 0xA6]),
        ("U+D7FF", "\u{D7FF}".as_bytes()),
        ("U+E000", "\u{E000}".as_bytes()),
        ("U+10FFFF", "\u{10FFFF}".as_bytes()),
    ] {
        add(&format!("utf8 {name}"), bytes);
    }
    if policy == Some(FlatStrPolicy::ResourceUri) {
        for (name, uri) in [
            ("https", "https://example.com/a.png?x=1&y=2#f"),
            ("relative", "../a b.png"),
            ("data image", "data:image/svg+xml;base64,PHN2Zz4="),
            ("data with spaces", "data:  image/png;base64,AA=="),
            ("leading spaces", "  /a.png"),
            ("less-than alone", "a<b"),
            ("less-than last", "a<"),
            ("scheme later", "/x?javascript:1"),
            ("scheme prefix only", "javascrip"),
            ("scheme without colon", "javascript"),
            ("bom inside", "a\u{FEFF}b"),
            ("nbsp inside", "a\u{A0}b"),
            ("U+200B first", "\u{200B}a"),
            ("U+200B neighbour", "\u{200E}a"),
            ("only spaces", "   "),
            ("nul", "a\0b"),
            ("tab", "\ta"),
            ("newline", "a\nb"),
            ("unit separator", "a\u{1F}b"),
            ("delete", "a\u{7F}b"),
            ("close paren", "a)b"),
            ("double quote", "a\"b"),
            ("single quote", "a'b"),
            ("backslash", "a\\b"),
            ("close tag", "a</b"),
            ("javascript", "javascript:alert(1"),
            ("javascript any case", " JaVaScRiPt:1"),
            ("vbscript", "vbscript:x"),
            ("vbscript any case", "VBScript:x"),
            ("data html", "data:text/html,x"),
            ("data html any case", "  DATA:  Text/HTML;base64,AA=="),
            ("data xhtml", "data:application/xhtml+xml,x"),
            ("bom first", "\u{FEFF}/a.png"),
            ("bom after spaces", "  \u{FEFF}/a.png"),
            ("U+0085 first", "\u{85}a"),
            ("nbsp first", "\u{A0}javascript:1"),
            ("U+1680 first", "\u{1680}a"),
            ("U+2000 first", "\u{2000}a"),
            ("U+200A first", "\u{200A}a"),
            ("U+2028 first", "\u{2028}a"),
            ("U+2029 first", "\u{2029}a"),
            ("U+202F first", "\u{202F}a"),
            ("U+205F first", "\u{205F}a"),
            ("U+3000 first", " \u{3000}a"),
        ] {
            add(&format!("uri {name}"), uri.as_bytes());
        }
    }
    out
}

/// Words on, around and far outside every bound of `f`.
pub(super) fn probes(f: &FlatRecordField) -> Vec<(String, u32)> {
    let mut out = Vec::new();
    match f.ty {
        FlatOpFieldType::F32(_) => {
            for (name, v) in [
                ("nan", f32::NAN),
                ("inf", f32::INFINITY),
                ("-inf", f32::NEG_INFINITY),
                ("max", f32::MAX),
                ("min", f32::MIN),
                ("0", 0.0),
                ("-0", -0.0),
                ("smallest", f32::from_bits(1)),
                ("-smallest", -f32::from_bits(1)),
            ] {
                out.push((name.to_owned(), v.to_bits()));
            }
            if let Some(r) = f.range {
                for (name, bound) in [("lower bound", r.min as f32), ("upper bound", r.max as f32)]
                {
                    out.push((name.to_owned(), bound.to_bits()));
                    out.push((format!("below {name}"), bound.next_down().to_bits()));
                    out.push((format!("above {name}"), bound.next_up().to_bits()));
                }
            }
        }
        _ => {
            out.extend([
                ("0".to_owned(), 0),
                ("2^31".to_owned(), 1 << 31),
                ("2^32-1".to_owned(), u32::MAX),
            ]);
            if let Some(r) = f.range {
                let (min, max) = (r.min as u32, r.max as u32);
                out.extend([
                    ("lower bound".to_owned(), min),
                    ("upper bound".to_owned(), max),
                    ("above upper bound".to_owned(), max + 1),
                ]);
                if min > 0 {
                    out.push(("below lower bound".to_owned(), min - 1));
                }
            }
        }
    }
    out
}

/// A valid word for `f`, different for each `seed` where the field allows it.
pub(super) fn typical(f: &FlatRecordField, seed: u32) -> u32 {
    match (f.ty, f.range) {
        (FlatOpFieldType::F32(_), Some(r))
            if f.accepts(((r.min + (r.max - r.min) / 4.0) as f32).to_bits()) =>
        {
            ((r.min + (r.max - r.min) / 256.0 * f64::from(seed % 128 + 1)) as f32).to_bits()
        }
        (FlatOpFieldType::F32(_), _) => (0.75 + seed as f32).to_bits(),
        (FlatOpFieldType::ColorRgba, _) => 0x8040_2010u32.wrapping_add(seed),
        (_, Some(r)) => r.min as u32 + seed % ((r.max - r.min) as u32 + 1),
        _ => 0x0102_0304 + seed,
    }
}
