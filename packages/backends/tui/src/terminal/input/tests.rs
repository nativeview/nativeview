//! Unit tests for the sans-I/O `vtparse` VT input decoder.

use super::*;
use nativeview_abi::ColorScheme;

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
fn decodes_kitty_empty_subparams_without_misdecoding_release_as_alt() {
    let mut dec = VtInputDecoder::new();
    // ArrowUp release with omitted modifiers (`1;:3A`) -> KeyMods::NONE + Release (NOT Alt Press!)
    dec.feed(b"\x1b[1;:3A");
    // 'a' release with omitted modifiers (`97;:3u`) -> KeyMods::NONE + Release
    dec.feed(b"\x1b[97;:3u");
    // 'a' with empty shifted slot and explicit base key (`97::97;5u`) -> Ctrl+'a' Press
    dec.feed(b"\x1b[97::97;5u");
    let evs = dec.drain();
    assert_eq!(
        evs,
        vec![
            TerminalInput::Key {
                key: "ArrowUp".into(),
                code: "ArrowUp".into(),
                mods: KeyMods::NONE,
                phase: KeyPhase::Release,
            },
            TerminalInput::Key {
                key: "a".into(),
                code: "KeyA".into(),
                mods: KeyMods::NONE,
                phase: KeyPhase::Release,
            },
            TerminalInput::Key {
                key: "a".into(),
                code: "KeyA".into(),
                mods: KeyMods::CTRL,
                phase: KeyPhase::Press,
            },
        ]
    );
}

#[test]
fn decodes_unix_del_0x7f_as_backspace_and_drops_it_in_paste() {
    let mut dec = VtInputDecoder::new();
    dec.feed(b"\x7f");
    dec.feed(b"\x1b[200~ab\x7fcd\x1b[201~");
    let evs = dec.drain();
    assert_eq!(
        evs,
        vec![
            TerminalInput::Key {
                key: "Backspace".into(),
                code: "Backspace".into(),
                mods: KeyMods::NONE,
                phase: KeyPhase::Press,
            },
            TerminalInput::Paste("abcd".into()),
        ]
    );
}

#[test]
fn decodes_ss3_alt_chords_esc_esc_split_st_and_bel_osc() {
    let mut dec = VtInputDecoder::new();
    // SS3 keys: F1..F4, ArrowUp, Home, End
    dec.feed(b"\x1bOP\x1bOQ\x1bOR\x1bOS\x1bOA\x1bOH\x1bOF");
    // Alt chords that previously wedged vtparse: Alt+BS, Alt+Enter, Alt+Tab, Alt+Space, Alt+/, Alt+-
    dec.feed(b"\x1b\x7f\x1b\r\x1b\t\x1b \x1b/\x1b-");
    // ESC ESC resolves cleanly without wedging
    dec.feed(b"\x1b\x1b");
    assert!(!dec.has_pending_esc());
    // Split ST across two reads: must NOT arm pending_esc or emit Alt+\
    dec.feed(b"\x1b]11;rgb:1010/2020/3030\x1b");
    assert!(!dec.has_pending_esc(), "ST ESC must not arm pending_esc");
    dec.feed(b"\\");
    // BEL-terminated OSC followed by genuine Alt+\
    dec.feed(b"\x1b]11;rgb:4040/5050/6060\x07\x1b\\");

    let evs = dec.drain();
    assert_eq!(
        evs,
        vec![
            TerminalInput::Key { key: "F1".into(), code: "F1".into(), mods: KeyMods::NONE, phase: KeyPhase::Press },
            TerminalInput::Key { key: "F2".into(), code: "F2".into(), mods: KeyMods::NONE, phase: KeyPhase::Press },
            TerminalInput::Key { key: "F3".into(), code: "F3".into(), mods: KeyMods::NONE, phase: KeyPhase::Press },
            TerminalInput::Key { key: "F4".into(), code: "F4".into(), mods: KeyMods::NONE, phase: KeyPhase::Press },
            TerminalInput::Key { key: "ArrowUp".into(), code: "ArrowUp".into(), mods: KeyMods::NONE, phase: KeyPhase::Press },
            TerminalInput::Key { key: "Home".into(), code: "Home".into(), mods: KeyMods::NONE, phase: KeyPhase::Press },
            TerminalInput::Key { key: "End".into(), code: "End".into(), mods: KeyMods::NONE, phase: KeyPhase::Press },
            TerminalInput::Key { key: "Backspace".into(), code: "Backspace".into(), mods: KeyMods::ALT, phase: KeyPhase::Press },
            TerminalInput::Key { key: "Enter".into(), code: "Enter".into(), mods: KeyMods::ALT, phase: KeyPhase::Press },
            TerminalInput::Key { key: "Tab".into(), code: "Tab".into(), mods: KeyMods::ALT, phase: KeyPhase::Press },
            TerminalInput::Key { key: " ".into(), code: "Space".into(), mods: KeyMods::ALT, phase: KeyPhase::Press },
            TerminalInput::Key { key: "/".into(), code: "Slash".into(), mods: KeyMods::ALT, phase: KeyPhase::Press },
            TerminalInput::Key { key: "-".into(), code: "Minus".into(), mods: KeyMods::ALT, phase: KeyPhase::Press },
            TerminalInput::Key { key: CLOSE_KEY_ESCAPE.into(), code: CLOSE_KEY_ESCAPE.into(), mods: KeyMods::NONE, phase: KeyPhase::Press },
            TerminalInput::Probe(ProbeReply::OscColor { index: 11, r: 0x10, g: 0x20, b: 0x30 }),
            TerminalInput::Probe(ProbeReply::OscColor { index: 11, r: 0x40, g: 0x50, b: 0x60 }),
            TerminalInput::Key { key: "\\".into(), code: "Backslash".into(), mods: KeyMods::ALT, phase: KeyPhase::Press },
        ]
    );
}

#[test]
fn decodes_sgr_extra_mouse_buttons_without_aliasing_primary() {
    let mut dec = VtInputDecoder::new();
    // SGR button 8 (cb=128) and button 9 (cb=129) press + release
    dec.feed(b"\x1b[<128;5;6M\x1b[<128;5;6m\x1b[<129;5;6M");
    let evs = dec.drain();
    assert_eq!(
        evs,
        vec![
            TerminalInput::Mouse { col: 4, row: 5, button: 4, kind: MouseKind::Down, mods: KeyMods::NONE },
            TerminalInput::Mouse { col: 4, row: 5, button: 4, kind: MouseKind::Up, mods: KeyMods::NONE },
            TerminalInput::Mouse { col: 4, row: 5, button: 5, kind: MouseKind::Down, mods: KeyMods::NONE },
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
    // Kitty graphics OK probe (`i=31`) decodes as Probe(KittyGraphicsOk); other ids / APC
    // payloads are swallowed silently without falsely reporting probe confirmation.
    dec.feed(b"\x1b_Gi=31;OK\x1b\\");
    dec.feed(b"\x1b_Gi=99;OK\x1b\\");
    dec.feed(b"\x1b_Gi=99;ENOENT\x1b\\");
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
            TerminalInput::Probe(ProbeReply::KittyGraphicsOk),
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

#[test]
fn decodes_osc52_replies_across_terminators_splits_and_drops_oversized_safely() {
    let mut dec = VtInputDecoder::new();
    // Standard ST-terminated OSC 52 reply split across chunks (including ESC / `\` split).
    dec.feed(b"\x1b]52;c;aGVsbG8=");
    dec.feed(b"\x1b");
    assert!(!dec.has_pending_esc());
    dec.feed(b"\\");
    // BEL-terminated empty payload (clear notification).
    dec.feed(b"\x1b]52;c;\x07");
    // Query echo (`?`) must be ignored.
    dec.feed(b"\x1b]52;c;?\x1b\\");
    // Oversized OSC 52 (> MAX_OSC_BYTES) must be discarded cleanly without leaking trailing bytes.
    dec.feed(b"\x1b]52;c;");
    let chunk = vec![b'A'; 4096];
    for _ in 0..(MAX_OSC_BYTES / 4096 + 2) {
        dec.feed(&chunk);
    }
    dec.feed(b"\x1b\\x");

    let evs = dec.drain();
    assert_eq!(
        evs,
        vec![
            TerminalInput::Osc52 {
                target: "c".into(),
                payload: "aGVsbG8=".into(),
            },
            TerminalInput::Osc52 {
                target: "c".into(),
                payload: String::new(),
            },
            TerminalInput::Key {
                key: "x".into(),
                code: "KeyX".into(),
                mods: KeyMods::NONE,
                phase: KeyPhase::Press,
            },
        ]
    );
}

#[test]
fn decodes_dec_mode_2031_color_scheme_dsr_notifications() {
    let mut dec = VtInputDecoder::new();
    dec.feed(b"\x1b[?997;1n\x1b[?997;2n\x1b[?997;9n\x1b[?5n");
    assert_eq!(
        dec.drain(),
        vec![
            TerminalInput::ColorScheme(ColorScheme::Dark),
            TerminalInput::ColorScheme(ColorScheme::Light),
        ]
    );
}

#[test]
fn can_sub_abort_osc_and_string_cleanly_and_aborted_esc_starts_csi_without_leaking_keys() {
    let mut dec = VtInputDecoder::new();

    // 1. CAN (0x18) inside active OSC resets parser state so following keystrokes decode cleanly.
    dec.feed(b"\x1b]52;c;partial\x18a");
    // 2. SUB (0x1A) inside overflowed OSC resets overflow state instead of swallowing subsequent keys.
    dec.feed(b"\x1b]52;c;");
    let chunk = vec![b'B'; 4096];
    for _ in 0..(MAX_OSC_BYTES / 4096 + 2) {
        dec.feed(&chunk);
    }
    dec.feed(b"\x1ab");
    // 3. CAN/SUB inside DCS/APC resets string state cleanly.
    dec.feed(b"\x1b_Gi=1;partial\x18c\x1bP>|partial\x1ad");
    // 4. OSC aborted by a new CSI sequence (`\x1b]52;c;aGk=\x1b[A`) must decode ArrowUp, NOT '[' + 'A'.
    dec.feed(b"\x1b]52;c;aGk=\x1b[A");
    // 5. APC aborted by a new CSI sequence (`\x1b_Gi=31;OK\x1b[B`) must decode ArrowDown.
    dec.feed(b"\x1b_Gi=31;OK\x1b[B");
    // 6. Oversized APC (> MAX_OSC_BYTES) is capped and recovers cleanly on ST.
    dec.feed(b"\x1b_G");
    for _ in 0..(MAX_OSC_BYTES / 4096 + 2) {
        dec.feed(&chunk);
    }
    dec.feed(b"\x1b\\e");

    let evs = dec.drain();
    assert_eq!(
        evs,
        vec![
            TerminalInput::Key { key: "a".into(), code: "KeyA".into(), mods: KeyMods::NONE, phase: KeyPhase::Press },
            TerminalInput::Key { key: "b".into(), code: "KeyB".into(), mods: KeyMods::NONE, phase: KeyPhase::Press },
            TerminalInput::Key { key: "c".into(), code: "KeyC".into(), mods: KeyMods::NONE, phase: KeyPhase::Press },
            TerminalInput::Key { key: "d".into(), code: "KeyD".into(), mods: KeyMods::NONE, phase: KeyPhase::Press },
            TerminalInput::Osc52 { target: "c".into(), payload: "aGk=".into() },
            TerminalInput::Key { key: "ArrowUp".into(), code: "ArrowUp".into(), mods: KeyMods::NONE, phase: KeyPhase::Press },
            TerminalInput::Probe(ProbeReply::KittyGraphicsOk),
            TerminalInput::Key { key: "ArrowDown".into(), code: "ArrowDown".into(), mods: KeyMods::NONE, phase: KeyPhase::Press },
            TerminalInput::Key { key: "e".into(), code: "KeyE".into(), mods: KeyMods::NONE, phase: KeyPhase::Press },
        ]
    );
}

#[test]
fn parse_osc_rgb_supports_rgba_and_12hex_and_rejects_signs_and_trailing_garbage() {
    use super::keys::parse_osc_rgb;

    assert_eq!(parse_osc_rgb("rgb:1234/5678/9abc"), Some((0x12, 0x56, 0x9a)));
    assert_eq!(parse_osc_rgb("rgb:f/0/a"), Some((0xff, 0x00, 0xaa)));
    assert_eq!(parse_osc_rgb("rgba:1010/2020/3030/ffff"), Some((0x10, 0x20, 0x30)));
    assert_eq!(parse_osc_rgb("#1e293b"), Some((0x1e, 0x29, 0x3b)));
    assert_eq!(parse_osc_rgb("#1e1e29293b3b"), Some((0x1e, 0x29, 0x3b)));

    // Reject `+` signs, trailing `/garbage`, invalid alpha, or malformed hex lengths.
    assert_eq!(parse_osc_rgb("rgb:+ff/00/00"), None);
    assert_eq!(parse_osc_rgb("rgb:ff/00/00/garbage"), None);
    assert_eq!(parse_osc_rgb("rgba:ff/00/00/ff/extra"), None);
    assert_eq!(parse_osc_rgb("rgba:ff/00/00/+ff"), None);
    assert_eq!(parse_osc_rgb("#+12345"), None);
    assert_eq!(parse_osc_rgb("#12345678"), None);
}

#[test]
fn bracketed_paste_is_capped_at_max_paste_bytes() {
    let mut dec = VtInputDecoder::new();
    dec.feed(b"\x1b[200~");
    let chunk = vec![b'x'; 4096];
    for _ in 0..(MAX_PASTE_BYTES / 4096 + 4) {
        dec.feed(&chunk);
    }
    dec.feed(b"\r\n\t\x1b[201~");
    let evs = dec.drain();
    assert_eq!(evs.len(), 1);
    match &evs[0] {
        TerminalInput::Paste(s) => {
            assert_eq!(s.len(), MAX_PASTE_BYTES);
            assert!(s.bytes().all(|b| b == b'x'));
        }
        other => panic!("expected capped Paste event, got {other:?}"),
    }
}

#[test]
fn decodes_csi_14t_window_pixels_and_ignores_other_csi_t_codes() {
    let mut dec = VtInputDecoder::new();
    dec.feed(b"\x1b[4;720;1280t\x1b[6;18;9t\x1b[8;24;80t");
    let evs = dec.drain();
    assert_eq!(
        evs,
        vec![
            TerminalInput::Probe(ProbeReply::WindowPixels {
                height: 720,
                width: 1280,
            }),
            TerminalInput::Probe(ProbeReply::CellPixels {
                height: 18,
                width: 9,
            }),
        ]
    );
}

#[test]
fn is_mid_sequence_tracks_partial_csi_osc_string_ss3_and_st_backslash() {
    let mut dec = VtInputDecoder::new();
    assert!(!dec.is_mid_sequence());

    // Lone ESC arms pending_esc (keyboard Escape ambiguity), NOT mid-sequence.
    dec.feed(b"\x1b");
    assert!(dec.has_pending_esc());
    assert!(!dec.is_mid_sequence());

    // Partial CSI: mid-sequence until final byte.
    dec.feed(b"[6;16;");
    assert!(dec.is_mid_sequence());
    dec.feed(b"8t");
    assert!(!dec.is_mid_sequence());

    // Partial OSC + split ST (`ESC` then `\`).
    dec.feed(b"\x1b]11;rgb:1010/2020/");
    assert!(dec.is_mid_sequence());
    dec.feed(b"3030\x1b");
    assert!(dec.is_mid_sequence(), "trailing backslash of ESC \\ is still mid-sequence");
    dec.feed(b"\\");
    assert!(!dec.is_mid_sequence());

    // Partial DCS/APC string.
    dec.feed(b"\x1bP>|Wez");
    assert!(dec.is_mid_sequence());
    dec.feed(b"Term\x1b\\");
    assert!(!dec.is_mid_sequence());

    // Partial SS3.
    dec.feed(b"\x1bO");
    assert!(dec.is_mid_sequence());
    dec.feed(b"P");
    assert!(!dec.is_mid_sequence());
}

#[test]
fn malformed_csi_clears_in_csi_on_final_byte_and_recovers_cleanly() {
    let mut dec = VtInputDecoder::new();
    // Private prefix `?` after params pushes `vtparse` into `CsiIgnore` (no `csi_dispatch`),
    // yet final byte `m` (0x6D in 0x40..=0x7E) must still clear `in_csi`.
    dec.feed(b"\x1b[1;2?");
    assert!(dec.is_mid_sequence());
    dec.feed(b"m");
    assert!(!dec.is_mid_sequence(), "malformed CSI final byte must clear in_csi");

    // Subsequent malformed CSI in one chunk + plain key must decode cleanly.
    dec.feed(b"\x1b[1:2?3mx");
    assert!(!dec.is_mid_sequence());
    assert_eq!(
        dec.drain(),
        vec![TerminalInput::Key {
            key: "x".into(),
            code: "KeyX".into(),
            mods: KeyMods::NONE,
            phase: KeyPhase::Press,
        }]
    );
}

#[test]
fn discard_pending_esc_clears_bare_esc_without_emitting_escape_key() {
    let mut dec = VtInputDecoder::new();
    dec.feed(b"\x1b");
    assert!(dec.has_pending_esc());

    dec.discard_pending_esc();
    assert!(!dec.has_pending_esc());

    // Flushing after discard must emit nothing (preventing EscapeExit after SIGCONT).
    dec.flush_pending_esc();
    assert!(dec.drain().is_empty());

    // Subsequent plain keys and CSI sequences decode normally.
    dec.feed(b"a\x1b[A");
    assert_eq!(
        dec.drain(),
        vec![
            TerminalInput::Key {
                key: "a".into(),
                code: "KeyA".into(),
                mods: KeyMods::NONE,
                phase: KeyPhase::Press,
            },
            TerminalInput::Key {
                key: "ArrowUp".into(),
                code: "ArrowUp".into(),
                mods: KeyMods::NONE,
                phase: KeyPhase::Press,
            },
        ]
    );
}
