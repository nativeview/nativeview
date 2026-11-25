//! `NativeView` (`ComponentKind::Custom`) fixtures: an `NVNP`/`NVNC` encoder checked against the
//! backend decoders, the `native_views` render scenario, safety-policy verdicts, decoder fuzz
//! verdicts, a command sequence with the mirror's resulting state, and generated-table facts.

use nve_abi::{CommandBufferBuilder, ComponentKind as K, LayoutProps, RawPropValue as V, ROOT_NODE_ID as ROOT};
use nve_backend_web::native_view::{
    allowlisted_builtin_web_tag, decode_video_player_command, decode_web_view_command, is_safe_web_attr,
    is_safe_web_url, validate_web_element_tag, BlurMaterial, NativeCommandDecoder, NativePropDecoder,
    VideoPlayerCommand, WebViewCommand, KIND_BLUR_ALIAS, KIND_BLUR_SURFACE, KIND_VIDEO_ALIAS, KIND_VIDEO_PLAYER,
    KIND_WEB_VIEW, KIND_WEB_VIEW_ALIAS, MAX_NATIVE_CMD_ARGS, MAX_NATIVE_PROP_FIELDS, NATIVE_CMD_MAGIC,
    NATIVE_CMD_VERSION, NATIVE_PROPS_MAGIC, NATIVE_PROPS_VERSION, NATIVE_VIEW_KIND_PROP_ALIAS,
    NATIVE_VIEW_KIND_PROP_KEY, NATIVE_VIEW_PROPS_PROP_ALIAS, NATIVE_VIEW_PROPS_PROP_KEY,
};
use nve_backend_web::NativeValueRef as N;
use nve_engine::RenderBackend;

use crate::json::J;
use crate::{frame, mounted_backend};

/// Value tags in `NveNativeValueTag` order; `encode_value` writes them, `value_tag_facts` proves
/// the backend decoder reads every one back as the same variant.
const VALUE_TAGS: [&str; 9] = ["NULL", "BOOL", "U32", "I64", "U64", "F32", "F64", "STR", "BYTES"];

fn encode_value(out: &mut Vec<u8>, v: &N<'_>) {
    let (tag, body): (u8, Vec<u8>) = match *v {
        N::Null => (0, vec![]),
        N::Bool(b) => (1, vec![b as u8]),
        N::U32(x) => (2, x.to_le_bytes().to_vec()),
        N::I64(x) => (3, x.to_le_bytes().to_vec()),
        N::U64(x) => (4, x.to_le_bytes().to_vec()),
        N::F32(x) => (5, x.to_le_bytes().to_vec()),
        N::F64(x) => (6, x.to_le_bytes().to_vec()),
        N::Str(s) => (7, [&(s.len() as u32).to_le_bytes()[..], s.as_bytes()].concat()),
        N::Bytes(b) => (8, [&(b.len() as u32).to_le_bytes()[..], b].concat()),
    };
    out.push(tag);
    out.extend(body);
}

pub fn nvnp(fields: &[(u16, N<'_>)]) -> Vec<u8> {
    let mut out = NATIVE_PROPS_MAGIC.to_vec();
    out.push(NATIVE_PROPS_VERSION);
    out.extend((fields.len() as u16).to_le_bytes());
    for (id, v) in fields {
        out.extend(id.to_le_bytes());
        encode_value(&mut out, v);
    }
    out
}

pub fn nvnc(opcode: u16, args: &[N<'_>]) -> Vec<u8> {
    let mut out = NATIVE_CMD_MAGIC.to_vec();
    out.push(NATIVE_CMD_VERSION);
    out.extend(opcode.to_le_bytes());
    out.push(args.len() as u8);
    for v in args {
        encode_value(&mut out, v);
    }
    out
}

/// `WebElement` attribute bytes: u32-length-prefixed name/value pairs.
fn attr_bytes(pairs: &[(&str, &str)]) -> Vec<u8> {
    let mut out = Vec::new();
    for s in pairs.iter().flat_map(|(k, v)| [k, v]) {
        out.extend((s.len() as u32).to_le_bytes());
        out.extend(s.as_bytes());
    }
    out
}

fn blur(material: u32, intensity: f32, tint: Option<u32>) -> Vec<u8> {
    nvnp(&[(1, N::U32(material)), (2, N::F32(intensity)), (3, tint.map_or(N::Null, N::U32))])
}
fn web(url: &str, back_forward: bool) -> Vec<u8> {
    nvnp(&[(1, N::Str(url)), (2, N::Bool(back_forward))])
}
fn video(src: &str, flags: [bool; 4]) -> Vec<u8> {
    let [a, m, l, c] = flags.map(N::Bool);
    nvnp(&[(1, N::Str(src)), (2, a), (3, m), (4, l), (5, c)])
}
fn element(tag: &str, attrs: &[(&str, &str)]) -> Vec<u8> {
    let raw = attr_bytes(attrs);
    nvnp(&[(1, N::Str(tag)), (2, N::U32(attrs.len() as u32)), (3, N::Bytes(&raw))])
}

fn s(v: &str) -> V {
    V::String(v.into())
}
const PROPS: &str = NATIVE_VIEW_PROPS_PROP_KEY;
const KIND: &str = NATIVE_VIEW_KIND_PROP_KEY;

fn custom(b: &mut CommandBufferBuilder, id: u32, name: &str, props: Option<Vec<u8>>) {
    b.create_node(id, K::Custom, Some(name));
    if let Some(p) = props {
        b.set_raw_prop(id, PROPS, &V::Bytes(p));
    }
}

/// Every native view kind, default, decode failure, safety filter and kind/props update path that
/// `render_html()` shows.
pub fn scenarios() -> Vec<(&'static str, Vec<Vec<u8>>)> {
    let frames = vec![
        frame(|b| {
            custom(b, 2, "Chart📈", None);
            custom(b, 3, KIND_BLUR_SURFACE, None);
            custom(b, 4, KIND_WEB_VIEW_ALIAS, None);
            custom(b, 5, KIND_VIDEO_ALIAS, Some(video("https://cdn.example/v.mp4", [true, false, true, true])));
            let attrs = [("value", "3"), ("max", "10"), ("onclick", "x"), ("href", "javascript:alert(1)"), ("title", "a\"b<c>&")];
            custom(b, 6, "web.progress", Some(element("progress", &attrs)));
            b.create_node(7, K::Custom, None);
            b.set_raw_prop(7, KIND, &s(KIND_BLUR_ALIAS));
            b.set_raw_prop(7, PROPS, &V::Bytes(blur(BlurMaterial::Thick as u32, 0.5, Some(0x1122_3380))));
            custom(b, 8, KIND_WEB_VIEW, Some(web("https://example.com/?q=1&x=2", false)));
            for (id, name) in [(9, "web.svg"), (10, "web.font-face"), (11, "web.x"), (12, "web.My-el"), (13, "web.my-el")] {
                custom(b, id, name, None);
            }
            b.create_node(14, K::View, None);
            b.set_raw_prop(14, KIND, &s(KIND_VIDEO_PLAYER)); // not Custom: ignored
            custom(b, 15, KIND_WEB_VIEW_ALIAS, Some(web(" javascript:alert(1)", true)));
            custom(b, 16, KIND_BLUR_ALIAS, Some(b"NVNX\x01\x00\x00".to_vec()));
            custom(b, 17, KIND_BLUR_ALIAS, Some(blur(9, 1.0, None)));
            custom(b, 18, KIND_BLUR_ALIAS, Some(blur(BlurMaterial::UltraThin as u32, 2.0, None)));
            custom(b, 19, KIND_BLUR_ALIAS, Some(blur(BlurMaterial::Thin as u32, -1.0, Some(0xff00_00ff))));
            custom(b, 20, KIND_BLUR_ALIAS, Some(blur(BlurMaterial::Chrome as u32, 0.333, Some(0))));
            custom(b, 21, KIND_BLUR_ALIAS, Some(blur(BlurMaterial::SystemMaterial as u32, 0.1234, None)));
            custom(b, 22, KIND_VIDEO_PLAYER, Some(video("data:video/mp4;base64,AA", [false, true, false, false])));
            custom(b, 23, KIND_VIDEO_PLAYER, Some(nvnp(&[(1, N::Str("https://v")), (2, N::U32(1))])));
            b.create_node(24, K::Custom, Some(KIND_WEB_VIEW));
            b.set_raw_prop(24, NATIVE_VIEW_PROPS_PROP_ALIAS, &V::Bytes(web("/relative/page", true)));
            b.create_node(25, K::Custom, None);
            b.set_raw_prop(25, NATIVE_VIEW_KIND_PROP_ALIAS, &s("web.details"));
            // Duplicate field ids: the first occurrence wins.
            let dup = nvnp(&[(1, N::Str("https://first.example/")), (1, N::Str("https://second.example/")), (2, N::Bool(true))]);
            custom(b, 26, KIND_WEB_VIEW, Some(dup));
            custom(b, 27, KIND_BLUR_ALIAS, Some(blur(BlurMaterial::Thin as u32, 0.00125, None))); // f32: 0.02px, f64: 0.01px
            b.set_layout(3, &LayoutProps { flex_grow: 2.0, ..LayoutProps::default() });
            b.set_children(ROOT, &(2..=27).collect::<Vec<_>>());
        }),
        frame(|b| {
            b.set_raw_prop(7, PROPS, &V::Bytes(blur(BlurMaterial::UltraThin as u32, f32::NAN, None)));
            b.set_raw_prop(6, KIND, &s("web.meter")); // kind defaults to <meter>, the props re-apply <progress>
            b.set_raw_prop(5, PROPS, &V::Bytes(video("data:video/mp4", [false, true, false, false])));
            b.set_raw_prop(2, KIND, &s(KIND_VIDEO_PLAYER));
            b.dispatch_command(8, "navigate", &nvnc(1, &[N::Str("https://other.example/path")]));
            b.dispatch_command(8, "navigate", &nvnc(1, &[N::Str("javascript:x")]));
            b.set_raw_prop(3, "accessibilityRole", &s("navigation")); // native tag wins over semantics
            b.set_raw_prop(13, PROPS, &V::Bytes(element("my-el", &[("data-x", "1")])));
            b.set_raw_prop(9, PROPS, &V::Bytes(element("Bad Tag", &[])));
            b.set_raw_prop(25, KIND, &V::I64(1)); // non-string kind: unchanged
        }),
        frame(|b| {
            b.set_raw_prop(13, PROPS, &V::Bytes(element("my-el", &[("data-y", "2")])));
            b.create_node(7, K::Custom, None); // replaced: plain <div>, native state dropped
            b.remove_node(5);
            b.set_children(ROOT, &[2, 3, 4, 6, 7, 8, 9, 13, 24, 25]);
        }),
    ];
    vec![("native_views", frames)]
}

/// Native commands against two web views (back/forward blocked on 30) and a video, with the
/// mirror's `NativeViewNodeState` after each frame.
fn commands() -> J {
    let frames = [
        frame(|b| {
            custom(b, 30, KIND_WEB_VIEW, Some(web("https://a.example/", false)));
            custom(b, 31, KIND_WEB_VIEW, None);
            custom(b, 32, KIND_VIDEO_PLAYER, Some(video("https://v.example/a.mp4", [false; 4])));
            b.set_children(ROOT, &[30, 31, 32]);
        }),
        frame(|b| {
            let cmds: [(u32, Vec<u8>); 19] = [
                (30, nvnc(2, &[])),
                (30, nvnc(3, &[])),
                (30, nvnc(4, &[])),
                (31, nvnc(3, &[])),
                (31, nvnc(4, &[])),
                (31, nvnc(4, &[])),
                (31, nvnc(1, &[N::Str("https://b.example/")])),
                (30, nvnc(5, &[N::Str("alert(1)")])),
                (32, nvnc(1, &[])),
                (32, nvnc(3, &[N::U64(1500)])),
                (32, nvnc(4, &[N::F32(1.5)])),
                (32, nvnc(4, &[N::F32(f32::NAN)])),
                (32, nvnc(9, &[])),
                (32, nvnc(1, &[N::Null])),
                (30, nvnc(1, &[N::U32(1)])),
                (30, nvnc(2, &[])[..7].to_vec()),
                (30, nvnc(1, &[N::Str("javascript:x")])),
                (32, nvnc(3, &[N::U32(5)])),
                (2, nvnc(2, &[])), // unknown node
            ];
            for (id, p) in &cmds {
                b.dispatch_command(*id, "cmd", p);
            }
        }),
        frame(|b| {
            b.dispatch_command(32, "pause", &nvnc(2, &[]));
            b.dispatch_command(30, "reload", &nvnc(2, &[]));
        }),
    ];
    let mut backend = mounted_backend();
    let states = frames
        .iter()
        .map(|f| {
            backend.submit_frame(f).unwrap();
            J::Obj(
                [30, 31, 32]
                    .map(|id| {
                        let nv = backend.native_view(id).unwrap();
                        let state = J::obj([
                            ("url", nv.current_url.as_deref().map_or(J::Null, J::s)),
                            ("reload", J::n(nv.reload_count)),
                            ("back", J::n(nv.go_back_count)),
                            ("forward", J::n(nv.go_forward_count)),
                            ("playing", J::Bool(nv.playing)),
                            ("position", J::n(nv.position_ms)),
                            ("volume", J::n(nv.volume)),
                        ]);
                        (id.to_string(), state)
                    })
                    .into_iter()
                    .collect(),
            )
        })
        .collect();
    J::obj([("frames", J::Arr(frames.iter().map(|f| J::hex(f)).collect())), ("states", J::Arr(states))])
}

/// Safety-policy verdicts of the backend for the JS ports.
fn policy() -> J {
    let long = |n: usize| "a".repeat(n);
    let urls = [
        "https://a", "HTTP://A", " javascript:alert(1)", "java\tscript:x", "JaVaScRiPt:x", "data:text/html,x",
        "vbscript:x", "about:blank", "about:srcdoc", "/rel/path", "rel?x:y", "#frag:x", "mailto:x", "", "   ",
        "\u{0}javascript:x", "\u{a0}https://x\u{a0}", "//cdn/x", "x:y/z", "ftp://x", "blob:https://x", "j\u{7f}avascript:x",
        "\u{2028}data:x", "page.html", "https:x", "ht\ttps://x", "about:\nblank", "HT\u{0}TP://x/y",
    ];
    let attrs = [
        ("title", "x"), ("onClick", "x"), ("ONLOAD", "x"), ("srcdoc", "x"), ("data-nve-id", "1"), ("Data-Nve-Id", "1"),
        ("src", "javascript:x"), ("SRC", "https://x"), ("xlink:href", "javascript:x"), ("1abc", "x"), ("a b", "x"),
        ("", ""), ("aria-label", "x"), ("data-x", "y"), ("é", "x"), ("poster", "data:x"), ("formaction", "/ok"),
        ("o", "x"), ("on", "x"), ("x_y:z-1", "v"), ("href", " "), ("action", "rel"),
    ];
    let tags = [
        "video", "svg", "my-el", "my-", "-ab", "ab", "a-b", "a--b", "my.el-1", "My-el", "my_el-", "font-face", "x-ü",
        "my-el ", "annotation-xml", "div", "script", "object", "a.b", "x-", "a-1", "z_-_",
    ];
    let long_tag_ok = format!("a-{}", long(62));
    let long_tag_bad = format!("a-{}", long(63));
    let long_name = [long(64), long(65)];
    J::obj([
        ("urls", J::Arr(urls.iter().map(|u| J::Arr(vec![J::s(*u), J::Bool(is_safe_web_url(u))])).collect())),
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
                    .map(|t| J::Arr(vec![J::s(t), validate_web_element_tag(t).map_or(J::Null, |(tag, _)| J::s(&tag))]))
                    .collect(),
            ),
        ),
    ])
}

/// Byte-level decoder verdicts: every prefix of valid buffers, then seeded mutations.
fn decoder_fuzz() -> J {
    let raw = attr_bytes(&[("a", "b")]);
    let props = [
        element("my-el", &[("a", "b"), ("c", "d")]),
        video("https://v", [true, false, true, false]),
        blur(2, 0.5, Some(7)),
        nvnp(&[(9, N::I64(-5)), (9, N::U64(u64::MAX)), (4, N::F64(1.5)), (5, N::Bytes(&raw)), (6, N::Bool(false))]),
    ];
    let cmds = [nvnc(1, &[N::Str("https://x")]), nvnc(3, &[N::U64(7)]), nvnc(4, &[N::F32(0.5), N::Null]), nvnc(2, &[])];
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
    let props_cases = cases(&props, &|b| NativePropDecoder::decode(b).map_or(J::Null, |_| J::Bool(true)));
    let cmd_cases = cases(&cmds, &|b| {
        NativeCommandDecoder::decode(b).map_or(J::Null, |d| J::n(d.opcode()))
    });
    for p in &props {
        assert!(NativePropDecoder::decode(p).is_ok());
        assert!((0..p.len()).all(|l| NativePropDecoder::decode(&p[..l]).is_err()));
    }
    J::obj([("props", props_cases), ("commands", cmd_cases)])
}

/// Generated-table facts: consts from `nve_backend_web::native_view`, header records encoded
/// above, and enum rows each proven against the backend's own decoders / policy functions.
type Named = Vec<(&'static str, J)>;

pub fn facts() -> (Vec<J>, Named, Named) {
    let rec = |name: &str, bytes: &[u8], values: Vec<(&str, J)>| {
        J::obj([
            ("record", J::s(name)),
            ("hex", J::hex(bytes)),
            ("values", J::Obj(values.into_iter().map(|(k, v)| (k.to_owned(), v)).collect())),
        ])
    };
    let records = vec![
        rec("NveRecNativeProps", &nvnp(&[(1, N::Null), (2, N::Null)])[..7], vec![
            ("magic", J::hex(&NATIVE_PROPS_MAGIC)), ("version", J::n(NATIVE_PROPS_VERSION)), ("field_count", J::n(2)),
        ]),
        rec("NveRecNativeCommand", &nvnc(0x0102, &[N::Null; 3])[..8], vec![
            ("magic", J::hex(&NATIVE_CMD_MAGIC)), ("version", J::n(NATIVE_CMD_VERSION)), ("opcode", J::n(0x0102)), ("arg_count", J::n(3)),
        ]),
    ];
    let utf8 = |b: &[u8]| J::s(core::str::from_utf8(b).unwrap());
    let consts = vec![
        ("NVE_NV_PROPS_MAGIC", utf8(&NATIVE_PROPS_MAGIC)),
        ("NVE_NV_PROPS_VERSION", J::n(NATIVE_PROPS_VERSION)),
        ("NVE_NV_MAX_PROP_FIELDS", J::n(MAX_NATIVE_PROP_FIELDS)),
        ("NVE_NV_CMD_MAGIC", utf8(&NATIVE_CMD_MAGIC)),
        ("NVE_NV_CMD_VERSION", J::n(NATIVE_CMD_VERSION)),
        ("NVE_NV_MAX_CMD_ARGS", J::n(MAX_NATIVE_CMD_ARGS)),
        ("NVE_NV_KIND_KEY", J::s(NATIVE_VIEW_KIND_PROP_KEY)),
        ("NVE_NV_KIND_KEY_ALIAS", J::s(NATIVE_VIEW_KIND_PROP_ALIAS)),
        ("NVE_NV_PROPS_KEY", J::s(NATIVE_VIEW_PROPS_PROP_KEY)),
        ("NVE_NV_PROPS_KEY_ALIAS", J::s(NATIVE_VIEW_PROPS_PROP_ALIAS)),
        ("NVE_NV_KIND_BLUR", J::s(KIND_BLUR_SURFACE)),
        ("NVE_NV_KIND_BLUR_ALIAS", J::s(KIND_BLUR_ALIAS)),
        ("NVE_NV_KIND_WEB_VIEW", J::s(KIND_WEB_VIEW)),
        ("NVE_NV_KIND_WEB_VIEW_ALIAS", J::s(KIND_WEB_VIEW_ALIAS)),
        ("NVE_NV_KIND_VIDEO", J::s(KIND_VIDEO_PLAYER)),
        ("NVE_NV_KIND_VIDEO_ALIAS", J::s(KIND_VIDEO_ALIAS)),
    ];
    (records, consts, enum_facts())
}

fn rows(items: impl IntoIterator<Item = (String, u32, J)>) -> J {
    J::Arr(items.into_iter().map(|(name, v, extra)| J::Arr(vec![J::s(&name), J::n(v), extra])).collect())
}
fn upper(name: &str) -> String {
    name.replace([':', '-'], "_").to_ascii_uppercase()
}

fn enum_facts() -> Named {
    // Value tags: the backend decodes each encoded sample back to the same variant.
    let samples = [N::Null, N::Bool(true), N::U32(7), N::I64(-7), N::U64(7), N::F32(0.5), N::F64(0.25), N::Str("s"), N::Bytes(b"b")];
    for v in samples {
        assert_eq!(NativePropDecoder::decode(&nvnp(&[(1, v)])).unwrap().get(1), Some(v));
    }
    let materials = ["ULTRA_THIN", "THIN", "REGULAR", "THICK", "CHROME", "SYSTEM_MATERIAL"];
    assert!(BlurMaterial::from_u32(materials.len() as u32).is_err());
    let web_cmds = [
        ("NAVIGATE", 1, WebViewCommand::Navigate("u".into()), vec![N::Str("u")]),
        ("RELOAD", 2, WebViewCommand::Reload, vec![]),
        ("GO_BACK", 3, WebViewCommand::GoBack, vec![]),
        ("GO_FORWARD", 4, WebViewCommand::GoForward, vec![]),
        ("EVALUATE_SCRIPT", 5, WebViewCommand::EvaluateScript("u".into()), vec![N::Str("u")]),
    ];
    for (_, op, cmd, args) in &web_cmds {
        assert_eq!(decode_web_view_command(&nvnc(*op, args)).unwrap(), *cmd);
    }
    let video_cmds = [
        ("PLAY", 1, VideoPlayerCommand::Play, vec![]),
        ("PAUSE", 2, VideoPlayerCommand::Pause, vec![]),
        ("SEEK_MS", 3, VideoPlayerCommand::SeekMs(9), vec![N::U64(9)]),
        ("SET_VOLUME", 4, VideoPlayerCommand::SetVolume(0.5), vec![N::F32(0.5)]),
    ];
    for (_, op, cmd, args) in &video_cmds {
        assert_eq!(decode_video_player_command(&nvnc(*op, args)).unwrap(), *cmd);
    }
    let builtin = ["video", "audio", "svg", "iframe", "canvas", "input", "select", "textarea", "progress", "meter", "details", "summary"];
    let reserved = ["annotation-xml", "color-profile", "font-face", "font-face-src", "font-face-uri", "font-face-format", "font-face-name", "missing-glyph"];
    let url_attrs = ["src", "href", "xlink:href", "action", "formaction", "poster", "data"];
    let schemes = ["javascript:", "vbscript:", "data:"];
    for t in builtin {
        assert_eq!(allowlisted_builtin_web_tag(t), Some(t));
    }
    for t in reserved {
        assert!(validate_web_element_tag(t).is_none() && validate_web_element_tag(&format!("{t}x")).is_some());
    }
    for a in url_attrs {
        assert!(!is_safe_web_attr(a, "javascript:x") && is_safe_web_attr(a, "https://x"));
    }
    for sc in schemes {
        assert!(!is_safe_web_url(&format!("{sc}x")) && is_safe_web_url(&format!("./{sc}x")));
    }
    let named = |names: &[&str]| rows(names.iter().enumerate().map(|(i, n)| (upper(n), i as u32, J::s(*n))));
    vec![
        ("NVE_NV_VAL", rows(VALUE_TAGS.iter().enumerate().map(|(i, n)| (n.to_string(), i as u32, J::Null)))),
        ("NVE_BLUR", rows(materials.iter().enumerate().map(|(i, n)| (n.to_string(), i as u32, J::Null)))),
        ("NVE_WEBVIEW_CMD", rows(web_cmds.iter().map(|(n, op, ..)| (n.to_string(), u32::from(*op), J::Null)))),
        ("NVE_VIDEO_CMD", rows(video_cmds.iter().map(|(n, op, ..)| (n.to_string(), u32::from(*op), J::Null)))),
        ("NVE_WEB_TAG", named(&builtin)),
        ("NVE_RESERVED_TAG", named(&reserved)),
        ("NVE_URL_ATTR", named(&url_attrs)),
        ("NVE_UNSAFE_SCHEME", rows(schemes.iter().enumerate().map(|(i, n)| (upper(n.trim_end_matches(':')), i as u32, J::s(*n))))),
    ]
}

pub fn fixtures() -> J {
    J::obj([("policy", policy()), ("fuzz", decoder_fuzz()), ("commands", commands())])
}
