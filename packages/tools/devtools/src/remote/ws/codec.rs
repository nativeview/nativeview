//! Zero-dependency RFC 6455 binary WebSocket framing, OS CSPRNG entropy, and SHA-1/Base64.

use std::io::{self, Read, Write};

pub use super::url::{ParsedWsUrl, client_handshake, server_handshake, validate_upgrade_response};

/// Maximum binary WebSocket payload accepted on the DevTools link (`16 MiB`).
pub const MAX_WS_FRAME_BYTES: usize = 16 * 1024 * 1024;
const MAX_CONTROL_PAYLOAD_BYTES: usize = 125;
const WS_GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";

pub(crate) const OP_CONT: u8 = 0x0;
pub(crate) const OP_TEXT: u8 = 0x1;
/// RFC 6455 binary data frame opcode (`0x2`).
pub const OP_BINARY: u8 = 0x2;
pub(crate) const OP_CLOSE: u8 = 0x8;
pub(crate) const OP_PING: u8 = 0x9;
pub(crate) const OP_PONG: u8 = 0xA;

/// Persistent fragment reassembly buffer preserving partial data frames across interleaved
/// RFC 6455 §5.4 control frames (`Ping`, `Pong`, `Close`).
#[derive(Debug, Default)]
pub struct WsFragmentBuf {
    opcode: Option<u8>,
    data: Vec<u8>,
}

impl WsFragmentBuf {
    /// Resets any in-progress fragmented message state (e.g. on reconnect).
    pub fn clear(&mut self) {
        self.opcode = None;
        self.data.clear();
    }
}

/// Decoded RFC 6455 WebSocket message frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WsFrame {
    /// Complete binary payload (including reassembled continuations).
    Binary(Vec<u8>),
    /// Complete UTF-8 text payload.
    Text(String),
    /// Control ping payload (`<= 125` bytes).
    Ping(Vec<u8>),
    /// Control pong payload (`<= 125` bytes).
    Pong(Vec<u8>),
    /// Connection close frame.
    Close,
}

/// Fills `buf` with cryptographically strong bytes from the operating system CSPRNG.
pub fn fill_os_random(buf: &mut [u8]) -> Result<(), String> {
    if buf.is_empty() {
        return Ok(());
    }
    #[cfg(unix)]
    {
        let mut f = std::fs::File::open("/dev/urandom")
            .map_err(|e| format!("failed to open /dev/urandom: {e}"))?;
        f.read_exact(buf)
            .map_err(|e| format!("failed to read OS entropy: {e}"))
    }
    #[cfg(windows)]
    {
        #[link(name = "bcrypt")]
        unsafe extern "system" {
            fn BCryptGenRandom(
                h_algorithm: *mut core::ffi::c_void,
                pb_buffer: *mut u8,
                cb_buffer: u32,
                dw_flags: u32,
            ) -> i32;
        }
        const BCRYPT_USE_SYSTEM_PREFERRED_RNG: u32 = 0x0000_0002;
        let len = u32::try_from(buf.len()).map_err(|_| "random buffer too large".to_owned())?;
        // SAFETY: `buf.as_mut_ptr()` is valid for `len` writable bytes; `h_algorithm` is NULL
        // as required when `BCRYPT_USE_SYSTEM_PREFERRED_RNG` is set.
        let status = unsafe {
            BCryptGenRandom(
                core::ptr::null_mut(),
                buf.as_mut_ptr(),
                len,
                BCRYPT_USE_SYSTEM_PREFERRED_RNG,
            )
        };
        if status >= 0 {
            Ok(())
        } else {
            Err(format!(
                "BCryptGenRandom failed with NTSTATUS 0x{:08x}",
                status as u32
            ))
        }
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = buf;
        Err("OS CSPRNG unavailable on this target".to_owned())
    }
}

/// Writes one RFC 6455 WebSocket frame (`masked = true` for client → server frames) using OS
/// CSPRNG masking keys and a zero-allocation stack chunk buffer.
pub fn write_ws_frame<W: Write>(
    writer: &mut W,
    opcode: u8,
    payload: &[u8],
    masked: bool,
) -> io::Result<()> {
    if payload.len() > MAX_WS_FRAME_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "WebSocket frame exceeds MAX_WS_FRAME_BYTES",
        ));
    }
    if opcode >= 0x8 && payload.len() > MAX_CONTROL_PAYLOAD_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "WebSocket control frame exceeds 125 bytes",
        ));
    }
    let mut header = [0u8; 14];
    let mut hlen = 2usize;
    header[0] = 0x80 | (opcode & 0x0F);
    let mask_bit = if masked { 0x80 } else { 0x00 };
    let len = payload.len();
    if len <= 125 {
        header[1] = mask_bit | (len as u8);
    } else if len <= u16::MAX as usize {
        header[1] = mask_bit | 126;
        header[2..4].copy_from_slice(&(len as u16).to_be_bytes());
        hlen = 4;
    } else {
        header[1] = mask_bit | 127;
        header[2..10].copy_from_slice(&(len as u64).to_be_bytes());
        hlen = 10;
    }

    if masked {
        let mut mask = [0u8; 4];
        fill_os_random(&mut mask).map_err(io::Error::other)?;
        header[hlen..hlen + 4].copy_from_slice(&mask);
        hlen += 4;
        writer.write_all(&header[..hlen])?;

        let mut chunk_buf = [0u8; 4096];
        let mut offset = 0usize;
        while offset < payload.len() {
            let take = (payload.len() - offset).min(chunk_buf.len());
            for i in 0..take {
                chunk_buf[i] = payload[offset + i] ^ mask[(offset + i) & 3];
            }
            writer.write_all(&chunk_buf[..take])?;
            offset += take;
        }
    } else {
        writer.write_all(&header[..hlen])?;
        writer.write_all(payload)?;
    }
    writer.flush()
}

/// Reads one RFC 6455 WebSocket message (preserving fragmented data state in `frags` across
/// interleaved control frames, enforcing `expect_masked` role symmetry, zero RSV bits, and control
/// frame length/FIN limits).
pub fn read_ws_frame<R: Read>(
    reader: &mut R,
    max_bytes: usize,
    expect_masked: bool,
    frags: &mut WsFragmentBuf,
) -> io::Result<WsFrame> {
    loop {
        let mut head = [0u8; 2];
        reader.read_exact(&mut head)?;
        let fin = (head[0] & 0x80) != 0;
        let rsv = head[0] & 0x70;
        if rsv != 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("non-zero WebSocket RSV bits 0x{rsv:02x}"),
            ));
        }
        let opcode = head[0] & 0x0F;
        let masked = (head[1] & 0x80) != 0;
        if masked != expect_masked {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                if expect_masked {
                    "expected masked client WebSocket frame"
                } else {
                    "unexpected masked server WebSocket frame"
                },
            ));
        }
        let len_code = head[1] & 0x7F;
        let payload_len: usize = match len_code {
            0..=125 => usize::from(len_code),
            126 => {
                let mut ext = [0u8; 2];
                reader.read_exact(&mut ext)?;
                usize::from(u16::from_be_bytes(ext))
            }
            127 => {
                let mut ext = [0u8; 8];
                reader.read_exact(&mut ext)?;
                let raw = u64::from_be_bytes(ext);
                usize::try_from(raw).map_err(|_| {
                    io::Error::new(io::ErrorKind::InvalidData, "frame length overflow")
                })?
            }
            _ => unreachable!(),
        };

        let is_control = opcode >= 0x8;
        if is_control && (!fin || payload_len > MAX_CONTROL_PAYLOAD_BYTES) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid WebSocket control frame (fragmented or > 125 bytes)",
            ));
        }
        if payload_len > max_bytes
            || (!is_control && frags.data.len().saturating_add(payload_len) > max_bytes)
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("WebSocket payload length {payload_len} exceeds cap {max_bytes}"),
            ));
        }

        let mask = if masked {
            let mut m = [0u8; 4];
            reader.read_exact(&mut m)?;
            Some(m)
        } else {
            None
        };

        let mut payload = vec![0u8; payload_len];
        if payload_len > 0 {
            reader.read_exact(&mut payload)?;
        }
        if let Some(m) = mask {
            for (idx, b) in payload.iter_mut().enumerate() {
                *b ^= m[idx & 3];
            }
        }

        match opcode {
            OP_CLOSE => return Ok(WsFrame::Close),
            OP_PING => return Ok(WsFrame::Ping(payload)),
            OP_PONG => return Ok(WsFrame::Pong(payload)),
            OP_BINARY | OP_TEXT => {
                if frags.opcode.is_some() {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "overlapping data frame while fragmented message in progress",
                    ));
                }
                if fin {
                    return finish_data_frame(opcode, payload);
                }
                frags.opcode = Some(opcode);
                frags.data = payload;
            }
            OP_CONT => {
                if frags.opcode.is_none() {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "unexpected continuation frame without initial data frame",
                    ));
                }
                frags.data.extend_from_slice(&payload);
                if fin {
                    let op = frags.opcode.take().unwrap_or(OP_BINARY);
                    let data = core::mem::take(&mut frags.data);
                    return finish_data_frame(op, data);
                }
            }
            other => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("unsupported WebSocket opcode 0x{other:x}"),
                ));
            }
        }
    }
}

fn finish_data_frame(opcode: u8, data: Vec<u8>) -> io::Result<WsFrame> {
    if opcode == OP_BINARY {
        Ok(WsFrame::Binary(data))
    } else {
        String::from_utf8(data)
            .map(WsFrame::Text)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "invalid utf8"))
    }
}

/// Computes RFC 6455 `Sec-WebSocket-Accept = base64(SHA-1(key + GUID))`.
pub fn compute_accept_key(sec_ws_key: &str) -> String {
    let mut combined = Vec::with_capacity(sec_ws_key.len() + WS_GUID.len());
    combined.extend_from_slice(sec_ws_key.as_bytes());
    combined.extend_from_slice(WS_GUID.as_bytes());
    base64_encode(&sha1_digest(&combined))
}

fn sha1_digest(data: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [
        0x6745_2301,
        0xEFCD_AB89,
        0x98BA_DCFE,
        0x1032_5476,
        0xC3D2_E1F0,
    ];
    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut msg = Vec::with_capacity(data.len() + 72);
    msg.extend_from_slice(data);
    msg.push(0x80);
    while (msg.len() % 64) != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());

    let mut w = [0u32; 80];
    for chunk in msg.as_chunks::<64>().0 {
        for (slot, word) in w[..16].iter_mut().zip(chunk.as_chunks::<4>().0) {
            *slot = u32::from_be_bytes(*word);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let (mut a, mut b, mut c, mut d, mut e) = (h[0], h[1], h[2], h[3], h[4]);
        for (i, &wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5A82_7999u32),
                20..=39 => (b ^ c ^ d, 0x6ED9_EBA1u32),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1B_BCDC_u32),
                _ => (b ^ c ^ d, 0xCA62_C1D6u32),
            };
            let temp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
    }

    let mut out = [0u8; 20];
    for (i, word) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

pub(crate) fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = chunk.get(1).copied().map(u32::from).unwrap_or(0);
        let b2 = chunk.get(2).copied().map(u32::from).unwrap_or(0);
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3F) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((n >> 6) & 0x3F) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(n & 0x3F) as usize] as char
        } else {
            '='
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    #[test]
    fn rfc6455_accept_key_matches_spec_vector() {
        assert_eq!(
            compute_accept_key("dGhlIHNhbXBsZSBub25jZQ=="),
            "s3pPLMBiTxaQ9kYGzzhZRbK+xOo="
        );
    }

    #[test]
    fn rfc6455_framing_enforces_mask_rsv_control_limits_and_interleaved_ping() {
        let payload: Vec<u8> = (0..6000).map(|i| (i & 0xFF) as u8).collect();
        let mut wire = Vec::new();
        write_ws_frame(&mut wire, OP_BINARY, &payload, true).unwrap();
        let mut frags = WsFragmentBuf::default();
        assert!(
            read_ws_frame(
                &mut Cursor::new(&wire),
                MAX_WS_FRAME_BYTES,
                false,
                &mut frags
            )
            .is_err()
        );
        assert_eq!(
            read_ws_frame(
                &mut Cursor::new(&wire),
                MAX_WS_FRAME_BYTES,
                true,
                &mut frags
            )
            .unwrap(),
            WsFrame::Binary(payload)
        );

        let mut stream = Vec::new();
        stream.extend_from_slice(&[OP_BINARY, 2, b'h', b'i']);
        stream.extend_from_slice(&[0x80 | OP_PING, 1, b'!']);
        stream.extend_from_slice(&[0x80 | OP_CONT, 2, b'!', b'?']);
        let mut cur = Cursor::new(stream);
        let mut frags = WsFragmentBuf::default();
        assert_eq!(
            read_ws_frame(&mut cur, MAX_WS_FRAME_BYTES, false, &mut frags).unwrap(),
            WsFrame::Ping(vec![b'!'])
        );
        assert_eq!(
            read_ws_frame(&mut cur, MAX_WS_FRAME_BYTES, false, &mut frags).unwrap(),
            WsFrame::Binary(b"hi!?".to_vec())
        );

        let mut f = WsFragmentBuf::default();
        assert!(
            read_ws_frame(
                &mut Cursor::new(&[0xC2, 0x00]),
                MAX_WS_FRAME_BYTES,
                false,
                &mut f
            )
            .is_err()
        );
        assert!(
            read_ws_frame(
                &mut Cursor::new(&[OP_PING, 0x00]),
                MAX_WS_FRAME_BYTES,
                false,
                &mut f
            )
            .is_err()
        );
        assert!(
            read_ws_frame(
                &mut Cursor::new(&[0x89, 126, 0, 126]),
                MAX_WS_FRAME_BYTES,
                false,
                &mut f
            )
            .is_err()
        );
        assert!(
            read_ws_frame(
                &mut Cursor::new(&[0x80 | OP_CONT, 0x00]),
                MAX_WS_FRAME_BYTES,
                false,
                &mut f
            )
            .is_err()
        );

        // Overlapping data frame rejected
        let mut overlap = Vec::new();
        overlap.extend_from_slice(&[OP_BINARY, 1, b'a']);
        overlap.extend_from_slice(&[0x80 | OP_BINARY, 1, b'b']);
        let mut f2 = WsFragmentBuf::default();
        assert!(
            read_ws_frame(
                &mut Cursor::new(overlap),
                MAX_WS_FRAME_BYTES,
                false,
                &mut f2
            )
            .is_err()
        );
    }
}
