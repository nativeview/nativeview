//! Native-view safety-policy verdicts (URL, attribute, tag) and `NVNP`/`NVNC` decoder fuzz
//! verdicts, computed by the backend for the JS suite.

use nve_backend_web::native_view::{
    is_safe_web_attr, is_safe_web_url, validate_web_element_tag, NativeCommandDecoder,
    NativePropDecoder,
};
use nve_backend_web::NativeValueRef as N;

use crate::json::J;
use crate::native::{attr_bytes, blur, element, nvnc, nvnp, video};

/// Safety-policy verdicts of the backend for the JS ports.
pub fn policy() -> J {
    let long = |n: usize| "a".repeat(n);
    let urls = [
        "https://a",
        "HTTP://A",
        " javascript:alert(1)",
        "java\tscript:x",
        "JaVaScRiPt:x",
        "data:text/html,x",
        "vbscript:x",
        "about:blank",
        "about:srcdoc",
        "/rel/path",
        "rel?x:y",
        "#frag:x",
        "mailto:x",
        "",
        "   ",
        "\u{0}javascript:x",
        "\u{a0}https://x\u{a0}",
        "//cdn/x",
        "x:y/z",
        "ftp://x",
        "blob:https://x",
        "j\u{7f}avascript:x",
        "\u{2028}data:x",
        "page.html",
        "https:x",
        "ht\ttps://x",
        "about:\nblank",
        "HT\u{0}TP://x/y",
    ];
    let attrs = [
        ("title", "x"),
        ("onClick", "x"),
        ("ONLOAD", "x"),
        ("srcdoc", "x"),
        ("data-nve-id", "1"),
        ("Data-Nve-Id", "1"),
        ("src", "javascript:x"),
        ("SRC", "https://x"),
        ("xlink:href", "javascript:x"),
        ("1abc", "x"),
        ("a b", "x"),
        ("", ""),
        ("aria-label", "x"),
        ("data-x", "y"),
        ("é", "x"),
        ("poster", "data:x"),
        ("formaction", "/ok"),
        ("o", "x"),
        ("on", "x"),
        ("x_y:z-1", "v"),
        ("href", " "),
        ("action", "rel"),
    ];
    let tags = [
        "video",
        "svg",
        "my-el",
        "my-",
        "-ab",
        "ab",
        "a-b",
        "a--b",
        "my.el-1",
        "My-el",
        "my_el-",
        "font-face",
        "x-ü",
        "my-el ",
        "annotation-xml",
        "div",
        "script",
        "object",
        "a.b",
        "x-",
        "a-1",
        "z_-_",
    ];
    let long_tag_ok = format!("a-{}", long(62));
    let long_tag_bad = format!("a-{}", long(63));
    let long_name = [long(64), long(65)];
    J::obj([
        (
            "urls",
            J::Arr(
                urls.iter()
                    .map(|u| J::Arr(vec![J::s(*u), J::Bool(is_safe_web_url(u))]))
                    .collect(),
            ),
        ),
        (
            "attrs",
            J::Arr(
                attrs
                    .iter()
                    .map(|&(k, v)| (k, v))
                    .chain(long_name.iter().map(|k| (k.as_str(), "x")))
                    .map(|(k, v)| J::Arr(vec![J::s(k), J::s(v), J::Bool(is_safe_web_attr(k, v))]))
                    .collect(),
            ),
        ),
        (
            "tags",
            J::Arr(
                tags.iter()
                    .copied()
                    .chain([long_tag_ok.as_str(), long_tag_bad.as_str()])
                    .map(|t| {
                        J::Arr(vec![
                            J::s(t),
                            validate_web_element_tag(t).map_or(J::Null, |(tag, _)| J::s(&tag)),
                        ])
                    })
                    .collect(),
            ),
        ),
    ])
}

/// Byte-level decoder verdicts: every prefix of valid buffers, then seeded mutations.
pub fn decoder_fuzz() -> J {
    let raw = attr_bytes(&[("a", "b")]);
    let props = [
        element("my-el", &[("a", "b"), ("c", "d")]),
        video("https://v", [true, false, true, false]),
        blur(2, 0.5, Some(7)),
        nvnp(&[
            (9, N::I64(-5)),
            (9, N::U64(u64::MAX)),
            (4, N::F64(1.5)),
            (5, N::Bytes(&raw)),
            (6, N::Bool(false)),
        ]),
    ];
    let cmds = [
        nvnc(1, &[N::Str("https://x")]),
        nvnc(3, &[N::U64(7)]),
        nvnc(4, &[N::F32(0.5), N::Null]),
        nvnc(2, &[]),
    ];
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let mut cases = |bases: &[Vec<u8>], verdict: &dyn Fn(&[u8]) -> J| {
        let mut out = Vec::new();
        for base in bases {
            for len in 0..=base.len() {
                out.push(J::Arr(vec![J::hex(&base[..len]), verdict(&base[..len])]));
            }
            for _ in 0..60 {
                let mut b = base.clone();
                for _ in 0..1 + next() % 3 {
                    let i = (next() % b.len() as u64) as usize;
                    b[i] = match next() % 4 {
                        0 => 0xff,
                        1 => 0,
                        2 => b[i].wrapping_add(1),
                        _ => next() as u8,
                    };
                }
                out.push(J::Arr(vec![J::hex(&b), verdict(&b)]));
            }
        }
        J::Arr(out)
    };
    let props_cases = cases(&props, &|b| {
        NativePropDecoder::decode(b).map_or(J::Null, |_| J::Bool(true))
    });
    let cmd_cases = cases(&cmds, &|b| {
        NativeCommandDecoder::decode(b).map_or(J::Null, |d| J::n(d.opcode()))
    });
    for p in &props {
        assert!(NativePropDecoder::decode(p).is_ok());
        assert!((0..p.len()).all(|l| NativePropDecoder::decode(&p[..l]).is_err()));
    }
    J::obj([("props", props_cases), ("commands", cmd_cases)])
}
