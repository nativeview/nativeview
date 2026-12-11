//! Unit tests for the sans-I/O `vtparse` VT input decoder.

use super::*;

#[test]
fn decodes_kitty_keyboard_protocol_press_repeat_release_and_shifted() {
    let mut dec = VtInputDecoder::new();
    // 'a' with Shift+Ctrl, shifted 'A', Release event: CSI 97:65;6:3u
    dec.feed(b"\x1b[97:65;6:3u");
    // Escape press via kitty protocol: CSI 27u
    dec.feed(b"\x1b[27u");
    let evs = dec.drain();
    assert_eq!(
        evs,
        vec![
            TerminalInput::Key {
                key: "A".into(),
                code: "KeyA".into(),
                mods: KeyMods::SHIFT.union(KeyMods::CTRL),
                phase: KeyPhase::Release,
            },
            TerminalInput::Key {
                key: CLOSE_KEY_ESCAPE.into(),
                code: CLOSE_KEY_ESCAPE.into(),
                mods: KeyMods::NONE,
                phase: KeyPhase::Press,
            },
        ]
    );
}

#[test]
fn handles_split_sequences_and_split_utf8_across_reads() {
    let mut dec = VtInputDecoder::new();
    // Split arrow key + split 3-byte CJK UTF-8 ("界" = E7 95 8C) across 1-byte reads.
    for &b in b"\x1b[1;5A\xe7\x95\x8c" {
        dec.feed(&[b]);
    }
    let evs = dec.drain();
    assert_eq!(
        evs,
        vec![
            TerminalInput::Key {
                key: "ArrowUp".into(),
                code: "ArrowUp".into(),
                mods: KeyMods::CTRL,
                phase: KeyPhase::Press,
            },
            TerminalInput::Key {
                key: "界".into(),
                code: String::new(),
                mods: KeyMods::NONE,
                phase: KeyPhase::Press,
            },
        ]
    );
}

#[test]
fn resolves_esc_ambiguity_via_timeout_flush_without_breaking_csi() {
    let mut dec = VtInputDecoder::new();
    dec.feed(b"\x1b");
    assert!(dec.has_pending_esc());
    assert!(dec.drain().is_empty());

    // Timeout fires: flushes bare Escape press.
    dec.flush_pending_esc();
    assert!(!dec.has_pending_esc());
    assert_eq!(
        dec.drain(),
        vec![TerminalInput::Key {
            key: CLOSE_KEY_ESCAPE.into(),
            code: CLOSE_KEY_ESCAPE.into(),
            mods: KeyMods::NONE,
            phase: KeyPhase::Press,
        }]
    );

    // Split CSI: ESC arrives first, then "[B" arrives before timeout.
    dec.feed(b"\x1b");
    assert!(dec.has_pending_esc());
    dec.feed(b"[B");
    assert!(!dec.has_pending_esc());
    assert_eq!(
        dec.drain(),
        vec![TerminalInput::Key {
            key: "ArrowDown".into(),
            code: "ArrowDown".into(),
            mods: KeyMods::NONE,
            phase: KeyPhase::Press,
        }]
    );
}

#[test]
fn decodes_sgr_mouse_focus_paste_and_swallows_apc_and_unknown_csi() {
    let mut dec = VtInputDecoder::new();
    dec.feed(b"\x1b[<0;10;5M\x1b[<0;10;5m\x1b[<35;12;6M\x1b[<65;10;5M");
    dec.feed(b"\x1b[I\x1b[O");
    dec.feed(b"\x1b[200~hello\rworld\x1b[201~");
    // Kitty graphics APC reply MUST be swallowed (zero leaked key events)
    dec.feed(b"\x1b_Gi=31;OK\x1b\\");
    // Unknown CSI must be ignored safely
    dec.feed(b"\x1b[99;1;2z");
    // Genuine user Alt+\ still decodes cleanly
    dec.feed(b"\x1b\\");

    let evs = dec.drain();
    assert_eq!(
        evs,
        vec![
            TerminalInput::Mouse {
                col: 9,
                row: 4,
                button: 0,
                kind: MouseKind::Down,
                mods: KeyMods::NONE,
            },
            TerminalInput::Mouse {
                col: 9,
                row: 4,
                button: 0,
                kind: MouseKind::Up,
                mods: KeyMods::NONE,
            },
            TerminalInput::Mouse {
                col: 11,
                row: 5,
                button: 0,
                kind: MouseKind::Move,
                mods: KeyMods::NONE,
            },
            TerminalInput::Mouse {
                col: 9,
                row: 4,
                button: 1,
                kind: MouseKind::ScrollDown,
                mods: KeyMods::NONE,
            },
            TerminalInput::Focus(true),
            TerminalInput::Focus(false),
            TerminalInput::Paste("hello\nworld".into()),
            TerminalInput::Key {
                key: "\\".into(),
                code: "Backslash".into(),
                mods: KeyMods::ALT,
                phase: KeyPhase::Press,
            },
        ]
    );
}

#[test]
fn decodes_all_probe_replies_including_da1_da2_xtversion_decrqm_16t_osc11() {
    let mut dec = VtInputDecoder::new();
    dec.feed(b"\x1b[?2026;2$y");
    dec.feed(b"\x1b[?2027;1$y");
    dec.feed(b"\x1b[?1u");
    dec.feed(b"\x1bP>|kitty(0.39.0)\x1b\\");
    dec.feed(b"\x1b[6;18;9t");
    dec.feed(b"\x1b]11;rgb:1e1e/2222/2a2a\x1b\\");
    dec.feed(b"\x1b[>1;4000;0c");
    dec.feed(b"\x1b[?62;4;22c");

    let evs = dec.drain();
    assert_eq!(
        evs,
        vec![
            TerminalInput::Probe(ProbeReply::Decrqm { mode: 2026, status: 2 }),
            TerminalInput::Probe(ProbeReply::Decrqm { mode: 2027, status: 1 }),
            TerminalInput::Probe(ProbeReply::KittyKeyboardFlags(1)),
            TerminalInput::Probe(ProbeReply::XtVersion("kitty(0.39.0)".into())),
            TerminalInput::Probe(ProbeReply::CellPixels { height: 18, width: 9 }),
            TerminalInput::Probe(ProbeReply::OscColor {
                index: 11,
                r: 0x1e,
                g: 0x22,
                b: 0x2a,
            }),
            TerminalInput::Probe(ProbeReply::Da2 {
                p1: 1,
                p2: 4000,
                p3: 0,
            }),
            TerminalInput::Probe(ProbeReply::Da1(vec![62, 4, 22])),
        ]
    );
}
