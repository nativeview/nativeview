use super::*;
use std::sync::Mutex;

struct MockTransport {
    written: Mutex<Vec<Vec<u8>>>,
    next_reply: Mutex<Option<String>>,
    write_err: Mutex<Option<NvModStatus>>,
}

impl MockTransport {
    fn new(reply: Option<&str>) -> Self {
        Self {
            written: Mutex::new(Vec::new()),
            next_reply: Mutex::new(reply.map(str::to_owned)),
            write_err: Mutex::new(None),
        }
    }

    fn take_written(&self) -> Vec<Vec<u8>> {
        std::mem::take(&mut *self.written.lock().unwrap())
    }
}

impl Osc52Transport for MockTransport {
    fn write_sequence(&self, seq: &[u8]) -> Result<(), NvModStatus> {
        self.written.lock().unwrap().push(seq.to_vec());
        if let Some(err) = *self.write_err.lock().unwrap() {
            return Err(err);
        }
        Ok(())
    }

    fn query_sequence(
        &self,
        query: &[u8],
        _timeout: Duration,
    ) -> Result<Option<String>, NvModStatus> {
        self.written.lock().unwrap().push(query.to_vec());
        Ok(self.next_reply.lock().unwrap().take())
    }
}

#[test]
fn encodes_and_decodes_standard_st_terminated_osc52() {
    let seq = encode_write("hello 世界", Osc52Target::Clipboard, Osc52Passthrough::None, 1024)
        .expect("encode");
    assert!(seq.starts_with(b"\x1b]52;c;"));
    assert!(seq.ends_with(b"\x1b\\"));
    let b64 = std::str::from_utf8(&seq[7..seq.len() - 2]).unwrap();
    assert_eq!(decode_payload(b64, 1024).unwrap().as_deref(), Some("hello 世界"));

    // Tolerates unpadded base64 and embedded line wraps.
    assert_eq!(decode_payload("aGVsbG8", 1024).unwrap().as_deref(), Some("hello"));
    assert_eq!(decode_payload("aGVs\r\nbG8=", 1024).unwrap().as_deref(), Some("hello"));
    assert_eq!(decode_payload("", 1024).unwrap(), None);
}

#[test]
fn wraps_tmux_and_screen_dcs_passthrough() {
    let tmux = encode_write("hi", Osc52Target::Clipboard, Osc52Passthrough::Tmux, 64).unwrap();
    assert_eq!(tmux, b"\x1bPtmux;\x1b\x1b]52;c;aGk=\x1b\x1b\\\x1b\\");

    // GNU screen must terminate the inner OSC 52 with BEL (\x07), never ST (\x1b\\), so the
    // outer DCS passthrough envelope is not closed prematurely.
    let screen_small =
        encode_write("hi", Osc52Target::Primary, Osc52Passthrough::Screen, 64).unwrap();
    assert_eq!(screen_small, b"\x1bP\x1b]52;p;aGk=\x07\x1b\\");
    assert_eq!(
        encode_clear(Osc52Target::Clipboard, Osc52Passthrough::Screen),
        b"\x1bP\x1b]52;c;\x07\x1b\\"
    );
    assert_eq!(
        encode_query(Osc52Target::Clipboard, Osc52Passthrough::Screen),
        b"\x1bP\x1b]52;c;?\x07\x1b\\"
    );
    // Direct wrap_osc with ST under Screen sanitizes inner ST -> BEL.
    assert_eq!(
        Osc52Passthrough::Screen.wrap_osc(b"\x1b]52;c;aGk=\x1b\\"),
        b"\x1bP\x1b]52;c;aGk=\x07\x1b\\"
    );

    // Payloads > SCREEN_DCS_CHUNK_BYTES split across multiple GNU screen DCS envelopes, each
    // strictly below screen's 768-byte MAXSTR and containing zero inner `\x1b\\`.
    let long = "a".repeat(700);
    let screen_large =
        encode_write(&long, Osc52Target::Clipboard, Osc52Passthrough::Screen, 2048).unwrap();
    let mut cursor = screen_large.as_slice();
    let mut chunk_count = 0usize;
    let mut unwrapped = Vec::new();
    while !cursor.is_empty() {
        assert!(cursor.starts_with(b"\x1bP"), "chunk must start with DCS");
        let rest = &cursor[2..];
        let end = rest
            .windows(2)
            .position(|w| w == b"\x1b\\")
            .expect("chunk must end with ST");
        let chunk_payload = &rest[..end];
        assert!(
            chunk_payload.len() <= SCREEN_DCS_CHUNK_BYTES && chunk_payload.len() + 4 <= 768,
            "screen DCS chunk exceeded MAXSTR: payload={}",
            chunk_payload.len()
        );
        assert!(
            !chunk_payload.windows(2).any(|w| w == b"\x1b\\"),
            "inner ST must never appear inside GNU screen DCS payload"
        );
        unwrapped.extend_from_slice(chunk_payload);
        cursor = &rest[end + 2..];
        chunk_count += 1;
    }
    assert!(chunk_count >= 2, "expected multi-chunk screen DCS framing");
    assert!(unwrapped.starts_with(b"\x1b]52;c;"));
    assert!(unwrapped.ends_with(b"\x07"));
}

#[test]
fn write_rich_propagates_errors_and_read_rich_preserves_cached_html_rtf() {
    let transport = MockTransport::new(None);
    let cb = Osc52Clipboard::with_config(
        transport,
        Osc52Target::Clipboard,
        Osc52Passthrough::None,
        1024,
        Duration::from_millis(10),
    );

    let rich = RichClipboardPayload {
        plain_text: Some("Bold".into()),
        html: Some("<b>Bold</b>".into()),
        rtf: Some("{\\rtf1 Bold}".into()),
    };
    cb.write_rich(rich.clone()).unwrap();

    // Timeout (None reply) preserves cached HTML/RTF.
    assert_eq!(cb.read_rich().unwrap(), Some(rich.clone()));

    // Matching terminal plain-text reply still preserves cached HTML/RTF.
    *cb.transport.next_reply.lock().unwrap() = Some("Qm9sZA==".to_owned());
    assert_eq!(cb.read_rich().unwrap(), Some(rich.clone()));

    // External terminal change replaces with plain-only payload.
    *cb.transport.next_reply.lock().unwrap() = Some("ZXh0ZXJuYWw=".to_owned());
    assert_eq!(
        cb.read_rich().unwrap(),
        Some(RichClipboardPayload {
            plain_text: Some("external".into()),
            html: None,
            rtf: None,
        })
    );

    // write_rich propagates non-Unsupported transport errors (consistent with write_text).
    *cb.transport.write_err.lock().unwrap() = Some(NvModStatus::IoError);
    assert_eq!(cb.write_rich(rich), Err(NvModStatus::IoError));
}

#[test]
fn rejects_invalid_base64_invalid_utf8_nul_and_oversized_payloads() {
    assert_eq!(
        encode_write("abcdef", Osc52Target::Clipboard, Osc52Passthrough::None, 4),
        Err(Osc52Error::TooLarge { len: 6, max: 4 })
    );
    assert_eq!(
        encode_write("a\0b", Osc52Target::Clipboard, Osc52Passthrough::None, 64),
        Err(Osc52Error::EmbeddedNul)
    );
    assert_eq!(decode_payload("!!!not-base64!!!", 64), Err(Osc52Error::InvalidBase64));
    // 0xFF 0xFE is invalid UTF-8 -> base64 "//4="
    assert_eq!(decode_payload("//4=", 64), Err(Osc52Error::InvalidUtf8));
    // "a\0b" -> base64 "YQBi"
    assert_eq!(decode_payload("YQBi", 64), Err(Osc52Error::EmbeddedNul));
    // Oversized base64 rejected against cap (cap 3 bytes -> max 4 b64 chars).
    assert!(matches!(
        decode_payload("YWJjZGVm", 3),
        Err(Osc52Error::TooLarge { .. })
    ));
    // Partial block just above cap must still report len > max (not len == max).
    assert_eq!(
        decode_payload("YWJjZ", 3),
        Err(Osc52Error::TooLarge { len: 4, max: 3 })
    );
}

#[test]
fn osc52_clipboard_reads_terminal_replies_and_falls_back_on_timeout_or_corruption() {
    let transport = MockTransport::new(Some("ZnJvbSB0ZXJtaW5hbA=="));
    let cb = Osc52Clipboard::with_config(
        transport,
        Osc52Target::Clipboard,
        Osc52Passthrough::None,
        1024,
        Duration::from_millis(10),
    );

    // 1. Write emits OSC 52 ST sequence and updates local fallback.
    cb.write_text("local").unwrap();
    assert!(cb.has_text().unwrap());
    assert_eq!(cb.transport.take_written(), vec![b"\x1b]52;c;bG9jYWw=\x1b\\".to_vec()]);

    // 2. Read queries terminal and returns decoded reply, updating local cache.
    assert_eq!(cb.read_text().unwrap().as_deref(), Some("from terminal"));
    assert_eq!(cb.transport.take_written(), vec![b"\x1b]52;c;?\x1b\\".to_vec()]);

    // 3. Subsequent read with no terminal reply (timeout) cleanly falls back to local cache.
    assert_eq!(cb.read_text().unwrap().as_deref(), Some("from terminal"));

    // 4. Corrupt reply falls back safely without failing or overwriting good local cache.
    *cb.transport.next_reply.lock().unwrap() = Some("!!!corrupt!!!".to_owned());
    assert_eq!(cb.read_text().unwrap().as_deref(), Some("from terminal"));

    // 5. Delayed unsolicited reply via `ingest_reply` updates local cache.
    assert_eq!(
        cb.ingest_reply("ZGVsYXllZA==").unwrap().as_deref(),
        Some("delayed")
    );
    assert_eq!(cb.fallback().text().as_deref(), Some("delayed"));

    // 6. Clear emits empty OSC 52 payload and clears local cache.
    cb.clear().unwrap();
    assert!(!cb.has_text().unwrap());
    assert_eq!(cb.fallback().text(), None);
}
