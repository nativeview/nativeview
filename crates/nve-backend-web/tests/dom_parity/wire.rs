//! Wire-level fixtures: corrupt/truncated/fuzzed CommandBuffers with the Rust decoder's verdict, and
//! EventRing bytes (`encode_events`) for DOM-driven and host-sent events.

use nve_abi::events::encode_keydown_bytes;
use nve_abi::{
    encode_events, ColorRgba, Command, CommandBufferBuilder, CommandDecoder, ComponentKind as K,
    Dimension, EventMask, EventPayload, FlexDirection, LayoutProps, NativeEvent, NativeEventKind,
    RawPropValue as V, StyleProps, ROOT_NODE_ID as ROOT,
};
use nve_engine::RenderBackend;

use crate::json::J;
use crate::{frame, mounted_backend, node_ids};

/// One frame using every opcode and every raw-prop value tag.
pub fn rich_frame() -> Vec<u8> {
    frame(|b| {
        b.create_node(2, K::View, None);
        b.create_node(3, K::Custom, Some("Wïdget"));
        b.create_node(4, K::TextInput, None);
        b.set_children(ROOT, &[2, 3, 4]);
        b.set_text(4, "txt ✓");
        b.set_layout(
            2,
            &LayoutProps {
                flex_direction: FlexDirection::Row,
                width: Dimension::Points(10.0),
                ..LayoutProps::default()
            },
        );
        b.set_style(
            2,
            &StyleProps {
                background: ColorRgba::rgb(1, 2, 3),
                ..StyleProps::default()
            },
        );
        b.set_raw_prop(2, "a", &V::Null);
        b.set_raw_prop(2, "b", &V::Bool(true));
        b.set_raw_prop(2, "c", &V::I64(-7));
        b.set_raw_prop(2, "d", &V::F64(2.5));
        b.set_raw_prop(2, "e", &V::String("ü".into()));
        b.set_raw_prop(2, "f", &V::Bytes(vec![9, 8]));
        b.set_event_mask(2, EventMask::PRESS);
        b.dispatch_command(2, "cmd", &[1, 2]);
        b.commit(true);
        b.remove_node(3);
    })
}

fn decodes(bytes: &[u8]) -> Result<Vec<Command>, nve_abi::DecodeError> {
    CommandDecoder::new(bytes)?
        .decode_all()
        .map(|(_, cmds)| cmds)
}

/// Single-op frame with `patch(bytes)` applied (opcode at 24, record from 25).
fn patched(
    build: impl FnOnce(&mut CommandBufferBuilder),
    patch: impl FnOnce(&mut Vec<u8>),
) -> Vec<u8> {
    let mut bytes = frame(build);
    patch(&mut bytes);
    bytes
}

fn corrupt_cases() -> Vec<(&'static str, Vec<u8>)> {
    let rich = rich_frame();
    let with = |f: fn(&mut Vec<u8>)| {
        let mut b = rich.clone();
        f(&mut b);
        b
    };
    let text = |t: &'static str| move |b: &mut CommandBufferBuilder| b.set_text(2, t);
    vec![
        ("empty", Vec::new()),
        ("short_header", rich[..23].to_vec()),
        ("bad_magic", with(|b| b[0] ^= 0xff)),
        ("bad_version", with(|b| b[4] = 2)),
        ("op_count_plus_one", with(|b| b[20] += 1)),
        ("op_count_minus_one", with(|b| b[20] -= 1)),
        ("trailing_byte", with(|b| b.push(0))),
        ("opcode_zero", patched(|b| b.remove_node(2), |b| b[24] = 0)),
        (
            "opcode_eleven",
            patched(|b| b.remove_node(2), |b| b[24] = 11),
        ),
        (
            "component_kind_8",
            patched(|b| b.create_node(2, K::View, None), |b| b[29] = 8),
        ),
        (
            "dimension_tag_3",
            patched(|b| b.set_layout(2, &LayoutProps::default()), |b| b[29] = 3),
        ),
        (
            "max_height_tag_9",
            patched(|b| b.set_layout(2, &LayoutProps::default()), |b| b[54] = 9),
        ),
        (
            "flex_direction_4",
            patched(|b| b.set_layout(2, &LayoutProps::default()), |b| b[59] = 4),
        ),
        (
            "flex_justify_6",
            patched(|b| b.set_layout(2, &LayoutProps::default()), |b| b[60] = 6),
        ),
        (
            "flex_align_5",
            patched(|b| b.set_layout(2, &LayoutProps::default()), |b| b[61] = 5),
        ),
        (
            "raw_prop_tag_6",
            patched(|b| b.set_raw_prop(2, "k", &V::Null), |b| b[32] = 6),
        ),
        ("text_invalid_utf8", patched(text("ab"), |b| b[33] = 0xff)),
        (
            "text_overlong_utf8",
            patched(text("ab"), |b| b[33..35].copy_from_slice(&[0xc0, 0x80])),
        ),
        (
            "text_surrogate_utf8",
            patched(text("abc"), |b| {
                b[33..36].copy_from_slice(&[0xed, 0xa0, 0x80])
            }),
        ),
        (
            "text_truncated_utf8",
            patched(text("é"), |b| b.truncate(b.len() - 1)),
        ),
        (
            "key_invalid_utf8",
            patched(|b| b.set_raw_prop(2, "kk", &V::Null), |b| b[31] = 0xfe),
        ),
        (
            "string_value_invalid_utf8",
            patched(
                |b| b.set_raw_prop(2, "k", &V::String("vv".into())),
                |b| b[37] = 0x80,
            ),
        ),
        (
            "custom_name_invalid_utf8",
            patched(
                |b| b.create_node(2, K::Custom, Some("nm")),
                |b| b[33] = 0xff,
            ),
        ),
        (
            "command_name_invalid_utf8",
            patched(|b| b.dispatch_command(2, "nm", &[]), |b| b[31] = 0xff),
        ),
        (
            "children_count_huge",
            patched(
                |b| b.set_children(ROOT, &[2]),
                |b| b[29..33].copy_from_slice(&u32::MAX.to_le_bytes()),
            ),
        ),
        (
            "text_len_huge",
            patched(text("ab"), |b| {
                b[29..33].copy_from_slice(&0x7fff_ffffu32.to_le_bytes())
            }),
        ),
        (
            "bytes_len_past_end",
            patched(
                |b| b.set_raw_prop(2, "k", &V::Bytes(vec![1])),
                |b| b[33] = 2,
            ),
        ),
        (
            "dispatch_payload_past_end",
            patched(|b| b.dispatch_command(2, "n", &[1]), |b| b[32] = 9),
        ),
        (
            "bool_missing_byte",
            patched(
                |b| b.set_raw_prop(2, "k", &V::Bool(true)),
                |b| b.truncate(b.len() - 1),
            ),
        ),
        (
            "commit_missing_byte",
            patched(|b| b.commit(true), |b| b.truncate(b.len() - 1)),
        ),
    ]
}

/// The shared prefix frame applied before every corrupt/truncated frame.
fn base_frame() -> Vec<u8> {
    frame(|b| {
        b.create_node(2, K::Text, None);
        b.set_text(2, "before");
        b.set_children(ROOT, &[2]);
    })
}

/// xorshift64* (deterministic fuzz input).
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

/// Decoder-level summary both sides can produce: [opcode, node id, detail].
fn summary(cmds: &[Command]) -> J {
    J::Arr(
        cmds.iter()
            .filter_map(|c| {
                let (op, id, detail) = match c {
                    Command::CreateNode { node_id, kind, .. } => (1, node_id, J::n(*kind as u16)),
                    Command::RemoveNode { node_id } => (2, node_id, J::Null),
                    Command::SetChildren {
                        parent_id,
                        children,
                    } => (3, parent_id, J::n(children.len())),
                    Command::SetText { node_id, text } => (4, node_id, J::s(text.as_str())),
                    Command::SetLayout { node_id, .. } => (5, node_id, J::Null),
                    Command::SetStyle { node_id, .. } => (6, node_id, J::Null),
                    Command::SetRawProp { node_id, key, .. } => (7, node_id, J::s(key.as_str())),
                    Command::SetEventMask { node_id, .. } => (8, node_id, J::Null),
                    Command::DispatchCommand {
                        node_id,
                        command_name,
                        ..
                    } => (9, node_id, J::s(command_name.as_str())),
                    Command::Commit { .. } => return None,
                };
                Some(J::Arr(vec![J::n(op), J::n(*id), detail]))
            })
            .collect(),
    )
}

fn fuzz_cases() -> J {
    let rich = rich_frame();
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    let mut cases = Vec::new();
    let (mut accepted, mut rejected) = (0, 0);
    for i in 0..800 {
        let mut b = rich.clone();
        match i % 4 {
            // Bias mutations past the header so most cases reach the op decoder.
            0 => b.truncate(24 + rng.below(b.len() - 24)),
            _ => {
                for _ in 0..1 + rng.below(3) {
                    let at = 24 + rng.below(b.len() - 24);
                    b[at] = if rng.below(2) == 0 {
                        rng.next() as u8
                    } else {
                        b[at] ^ (1 << rng.below(8))
                    };
                }
            }
        }
        let verdict = decodes(&b);
        match &verdict {
            Ok(_) => accepted += 1,
            Err(_) => rejected += 1,
        }
        cases.push(J::obj([
            ("bytes", J::hex(&b)),
            ("ops", verdict.map(|c| summary(&c)).unwrap_or(J::Null)),
        ]));
    }
    assert!(
        accepted > 50 && rejected > 300,
        "fuzz mix: {accepted} accepted / {rejected} rejected"
    );
    J::Arr(cases)
}

pub const TS_US: u64 = 1_500_250; // performance.now() = 1500.25 ms in the JS harness
pub const BIG_TS_US: u64 = 5_000_000_500; // > 2^32 µs

fn ev(
    surface: u32,
    node: u32,
    ts: u64,
    kind: NativeEventKind,
    payload: EventPayload,
) -> NativeEvent {
    NativeEvent {
        surface_id: surface,
        node_id: node,
        timestamp_us: ts,
        kind,
        payload,
    }
}

fn describe(e: &NativeEvent) -> J {
    let (tag, p) = match &e.payload {
        EventPayload::Empty => (0, vec![]),
        EventPayload::Point { x, y } => (1, vec![J::n(x), J::n(y)]),
        EventPayload::Scroll {
            x,
            y,
            content_width,
            content_height,
        } => (
            2,
            vec![J::n(x), J::n(y), J::n(content_width), J::n(content_height)],
        ),
        EventPayload::Text(t) => (3, vec![J::s(t.as_str())]),
        EventPayload::Layout {
            x,
            y,
            width,
            height,
        } => (4, vec![J::n(x), J::n(y), J::n(width), J::n(height)]),
        EventPayload::Custom { name, data } => (5, vec![J::s(name.as_str()), J::hex(data)]),
    };
    J::obj([
        ("node", J::n(e.node_id)),
        ("kind", J::n(e.kind as u8)),
        ("tag", J::n(tag)),
        ("payload", J::Arr(p)),
    ])
}

fn event_cases() -> J {
    use EventPayload as P;
    use NativeEventKind as E;
    let custom = |name: &str, data: Vec<u8>| P::Custom {
        name: name.into(),
        data,
    };
    let key = |k: &str, meta, ctrl, shift, alt| {
        custom("keydown", encode_keydown_bytes(k, meta, ctrl, shift, alt))
    };
    let one = |node, kind, payload| vec![ev(1, node, TS_US, kind, payload)];
    let cases: Vec<(&str, Vec<NativeEvent>)> = vec![
        // web-sys `client_x()`/`scroll_top()` are i32: the JS side fires fractional coordinates.
        (
            "click_nested",
            one(6, E::Press, P::Point { x: 10.5, y: 20.25 }),
        ),
        (
            "click_ancestor",
            one(2, E::Press, P::Point { x: 1.9, y: 2.99 }),
        ),
        (
            "input_text",
            one(5, E::TextChange, P::Text("héllo 🌍".into())),
        ),
        (
            "ime_commit",
            one(5, E::TextChange, P::Text("日本語".into())),
        ),
        (
            "submit",
            one(
                ROOT,
                E::Custom,
                custom("submit", "typed ✓".as_bytes().to_vec()),
            ),
        ),
        (
            "keydown_cmd_k",
            one(ROOT, E::Custom, key("k", true, false, false, false)),
        ),
        (
            "keydown_ctrl_shift_upper_k",
            one(ROOT, E::Custom, key("K", false, true, true, false)),
        ),
        (
            "keydown_arrow_alt_shift",
            one(ROOT, E::Custom, key("ArrowDown", false, false, true, true)),
        ),
        (
            "keydown_escape",
            one(ROOT, E::Custom, key("Escape", false, false, false, false)),
        ),
        (
            "keydown_enter_global",
            one(ROOT, E::Custom, key("Enter", false, false, false, false)),
        ),
        ("focus_input", one(5, E::Focus, P::Empty)),
        ("blur_input", one(5, E::Blur, P::Empty)),
        ("focus_ancestor", one(2, E::Focus, P::Empty)),
        ("blur_masked_view", one(10, E::Blur, P::Empty)),
        (
            "scroll",
            one(
                4,
                E::Scroll,
                P::Scroll {
                    x: 0.0,
                    y: 120.5,
                    content_width: 300.0,
                    content_height: 900.0,
                },
            ),
        ),
        ("blur_during_apply", one(5, E::Blur, P::Empty)),
        (
            "big_timestamp",
            vec![ev(1, 5, BIG_TS_US, E::Focus, P::Empty)],
        ),
        (
            "send_all_payloads",
            vec![
                ev(7, 3, TS_US, E::Focus, P::Empty),
                ev(7, 4, TS_US, E::LongPress, P::Point { x: -1.5, y: 1e-3 }),
                ev(
                    7,
                    5,
                    TS_US,
                    E::Scroll,
                    P::Scroll {
                        x: 1.0,
                        y: 2.0,
                        content_width: 3.0,
                        content_height: 4.0,
                    },
                ),
                ev(7, 6, TS_US, E::TextChange, P::Text("τ 𝄞 \u{0}".into())),
                ev(
                    7,
                    ROOT,
                    TS_US,
                    E::Layout,
                    P::Layout {
                        x: 0.0,
                        y: 0.0,
                        width: 1280.5,
                        height: 720.0,
                    },
                ),
                ev(7, 8, TS_US, E::Custom, custom("name✓", vec![0, 255, 7])),
                ev(7, 9, TS_US, E::Custom, custom("", vec![])),
                ev(7, 10, TS_US, E::TextChange, P::Text(String::new())),
            ],
        ),
    ];
    J::Arr(
        cases
            .into_iter()
            .map(|(name, evs)| {
                J::obj([
                    ("name", J::s(name)),
                    ("hex", J::hex(&encode_events(&evs))),
                    ("events", J::Arr(evs.iter().map(describe).collect())),
                ])
            })
            .collect(),
    )
}

/// Frame the event scenarios run against.
fn events_frame() -> Vec<u8> {
    frame(|b| {
        b.create_node(2, K::View, None);
        b.create_node(4, K::ScrollView, None);
        b.create_node(5, K::TextInput, None);
        b.create_node(6, K::Pressable, None);
        b.create_node(7, K::Text, None);
        b.create_node(8, K::Pressable, None);
        b.create_node(9, K::View, None);
        b.create_node(10, K::View, None);
        b.set_text(7, "Go");
        b.set_event_mask(2, EventMask::PRESS | EventMask::FOCUS);
        b.set_event_mask(5, EventMask::TEXT_CHANGE);
        b.set_event_mask(6, EventMask::PRESS);
        b.set_event_mask(8, EventMask::PRESS);
        b.set_event_mask(10, EventMask::BLUR);
        b.set_raw_prop(8, "disabled", &V::Bool(true));
        b.set_children(6, &[7]);
        b.set_children(2, &[6, 5, 4, 8, 9, 10]);
        b.set_children(ROOT, &[2]);
    })
}

/// Node-lifecycle frames whose DOM has no `render_html()` oracle (a node listed by two parents is
/// printed twice by the mirror) with the mirror's live node ids after each frame.
fn lifecycle() -> J {
    let frames = [
        frame(|b| {
            for id in 2..=4 {
                b.create_node(id, K::View, None);
            }
            b.set_children(ROOT, &[2, 3]);
            b.set_children(2, &[4]);
            b.set_children(3, &[4]);
        }),
        // RemoveNode drops 4 from both parents' lists, so the recycled 4 is unreachable once the
        // replaced 3 triggers the prune.
        frame(|b| {
            b.remove_node(4);
            b.create_node(4, K::View, None);
            b.create_node(3, K::View, None);
        }),
        frame(|b| {
            b.create_node(5, K::Text, None);
            b.set_children(ROOT, &[2, 3, 2, 5]);
            b.set_children(2, &[3]);
        }),
    ];
    let mut backend = mounted_backend();
    let ids = frames
        .iter()
        .map(|f| {
            backend.submit_frame(f).unwrap();
            node_ids(&backend)
        })
        .collect();
    J::obj([
        ("frames", J::Arr(frames.iter().map(|f| J::hex(f)).collect())),
        ("ids", J::Arr(ids)),
    ])
}

/// Generic attributes named like derived ones: `sync_dom_raw_prop` touches only the changed key's
/// attributes, so both coexist (asserted by hand in parity.test.mjs).
fn collision_frames() -> J {
    let s = |v: &str| V::String(v.into());
    J::Arr(
        [
            frame(|b| {
                b.create_node(2, K::View, None);
                b.create_node(3, K::TextInput, None);
                b.set_raw_prop(2, "aria-label", &s("Close"));
                b.set_raw_prop(2, "role", &s("dialog"));
                b.set_raw_prop(2, "title", &s("t"));
                b.set_raw_prop(3, "type", &s("email"));
                b.set_children(ROOT, &[2, 3]);
            }),
            frame(|b| {
                b.set_raw_prop(2, "disabled", &V::Bool(true));
                b.set_raw_prop(2, "accessibilityHint", &s("h"));
                b.set_raw_prop(3, "accessibilityLabel", &s("Email"));
            }),
            frame(|b| {
                b.set_raw_prop(2, "disabled", &V::Bool(false));
                b.set_raw_prop(3, "secureTextEntry", &V::Bool(true));
                b.set_raw_prop(2, "accessibility_role", &s("main"));
            }),
        ]
        .iter()
        .map(|f| J::hex(f))
        .collect(),
    )
}

pub fn fixtures() -> J {
    let rich = rich_frame();
    let base = base_frame();
    // Every strict prefix of the rich frame must be rejected, and a rejected frame never mutates.
    for len in 0..rich.len() {
        assert!(decodes(&rich[..len]).is_err(), "prefix {len} decoded");
    }
    let mut backend = mounted_backend();
    backend.submit_frame(&base).unwrap();
    let before = backend.render_html();
    let corrupt = corrupt_cases();
    for (name, bytes) in &corrupt {
        assert!(decodes(bytes).is_err(), "corrupt case {name} decoded");
        assert!(
            backend.submit_frame(bytes).is_err(),
            "corrupt case {name} applied"
        );
        assert_eq!(
            backend.render_html(),
            before,
            "corrupt case {name} mutated the mirror"
        );
    }
    J::obj([
        ("base", J::hex(&base)),
        ("rich", J::hex(&rich)),
        (
            "corrupt",
            J::Arr(
                corrupt
                    .iter()
                    .map(|(n, b)| J::obj([("name", J::s(*n)), ("bytes", J::hex(b))]))
                    .collect(),
            ),
        ),
        ("fuzz", fuzz_cases()),
        ("events_frame", J::hex(&events_frame())),
        // Removes the (focused) input, then mutates a later node: blur must arrive after the frame.
        (
            "remove_input_frame",
            J::hex(&frame(|b| {
                b.remove_node(5);
                b.set_children(2, &[6, 4, 8, 9, 10]);
                b.set_text(7, "after");
            })),
        ),
        (
            "surface7_frame",
            J::hex(&CommandBufferBuilder::new(7, 2).into_bytes()),
        ),
        ("events", event_cases()),
        ("lifecycle", lifecycle()),
        ("collisions", collision_frames()),
    ])
}
