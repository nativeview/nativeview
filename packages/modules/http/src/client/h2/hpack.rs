//! RFC 7541 HPACK header compression (encoder + decoder with full static table, dynamic table,
//! and RFC 7541 Appendix B Huffman decoder).

use std::collections::VecDeque;
use std::sync::OnceLock;

use crate::error::HttpError;
use crate::policy::{MAX_HEADER_LINE_BYTES, MAX_RESPONSE_HEADERS};

/// Maximum total decoded header list size (RFC 7541 §4.1 sizing) accepted per response.
pub(crate) const MAX_DECODED_HEADER_LIST_BYTES: usize = 128 * 1024;
/// Default HPACK dynamic table size (RFC 9113 §6.5.2).
pub(crate) const DEFAULT_HEADER_TABLE_SIZE: usize = 4096;

/// RFC 7541 Appendix A static table (1-indexed: entry `i` is `STATIC_TABLE[i - 1]`).
const STATIC_TABLE: [(&str, &str); 61] = [
    (":authority", ""),
    (":method", "GET"),
    (":method", "POST"),
    (":path", "/"),
    (":path", "/index.html"),
    (":scheme", "http"),
    (":scheme", "https"),
    (":status", "200"),
    (":status", "204"),
    (":status", "206"),
    (":status", "304"),
    (":status", "400"),
    (":status", "404"),
    (":status", "500"),
    ("accept-charset", ""),
    ("accept-encoding", "gzip, deflate"),
    ("accept-language", ""),
    ("accept-ranges", ""),
    ("accept", ""),
    ("access-control-allow-origin", ""),
    ("age", ""),
    ("allow", ""),
    ("authorization", ""),
    ("cache-control", ""),
    ("content-disposition", ""),
    ("content-encoding", ""),
    ("content-language", ""),
    ("content-length", ""),
    ("content-location", ""),
    ("content-range", ""),
    ("content-type", ""),
    ("cookie", ""),
    ("date", ""),
    ("etag", ""),
    ("expect", ""),
    ("expires", ""),
    ("from", ""),
    ("host", ""),
    ("if-match", ""),
    ("if-modified-since", ""),
    ("if-none-match", ""),
    ("if-range", ""),
    ("if-unmodified-since", ""),
    ("last-modified", ""),
    ("link", ""),
    ("location", ""),
    ("max-forwards", ""),
    ("proxy-authenticate", ""),
    ("proxy-authorization", ""),
    ("range", ""),
    ("referer", ""),
    ("refresh", ""),
    ("retry-after", ""),
    ("server", ""),
    ("set-cookie", ""),
    ("strict-transport-security", ""),
    ("transfer-encoding", ""),
    ("user-agent", ""),
    ("vary", ""),
    ("via", ""),
    ("www-authenticate", ""),
];

/// Stateful HPACK decoder maintaining the peer's dynamic table across frames on one connection.
pub(crate) struct HpackDecoder {
    dynamic: VecDeque<(Vec<u8>, Vec<u8>)>,
    size: usize,
    max_size: usize,
    protocol_max_size: usize,
}

impl HpackDecoder {
    pub(crate) fn new(protocol_max_size: usize) -> Self {
        Self {
            dynamic: VecDeque::new(),
            size: 0,
            max_size: protocol_max_size,
            protocol_max_size,
        }
    }

    pub(crate) fn decode(&mut self, block: &[u8]) -> Result<Vec<(String, String)>, HttpError> {
        let mut pos = 0usize;
        let mut out = Vec::new();
        let mut list_bytes = 0usize;
        let mut saw_header = false;

        while pos < block.len() {
            let b = block[pos];
            if b & 0x80 != 0 {
                // Indexed Header Field Representation (RFC 7541 §6.1).
                saw_header = true;
                let idx = decode_int(block, &mut pos, 7)?;
                let (name, value) = self.lookup(idx)?;
                push_header(&mut out, &mut list_bytes, name, value)?;
            } else if b & 0x40 != 0 {
                // Literal Header Field with Incremental Indexing (RFC 7541 §6.2.1).
                saw_header = true;
                let idx = decode_int(block, &mut pos, 6)?;
                let name = if idx == 0 {
                    decode_string(block, &mut pos)?
                } else {
                    self.lookup_name(idx)?
                };
                let value = decode_string(block, &mut pos)?;
                self.insert(name.clone(), value.clone());
                push_header(&mut out, &mut list_bytes, name, value)?;
            } else if b & 0x20 != 0 {
                // Dynamic Table Size Update (RFC 7541 §6.3).
                if saw_header {
                    return Err(HttpError::MalformedResponse(
                        "HPACK dynamic table size update after header field".into(),
                    ));
                }
                let new_max = decode_int(block, &mut pos, 5)?;
                if new_max > self.protocol_max_size {
                    return Err(HttpError::MalformedResponse(
                        "HPACK dynamic table size update exceeds SETTINGS_HEADER_TABLE_SIZE".into(),
                    ));
                }
                self.max_size = new_max;
                self.evict();
            } else {
                // Literal Header Field without Indexing (0x00..=0x0F) or Never Indexed (0x10..=0x1F).
                saw_header = true;
                let idx = decode_int(block, &mut pos, 4)?;
                let name = if idx == 0 {
                    decode_string(block, &mut pos)?
                } else {
                    self.lookup_name(idx)?
                };
                let value = decode_string(block, &mut pos)?;
                push_header(&mut out, &mut list_bytes, name, value)?;
            }
        }
        Ok(out)
    }

    fn lookup(&self, idx: usize) -> Result<(Vec<u8>, Vec<u8>), HttpError> {
        if idx == 0 {
            return Err(HttpError::MalformedResponse("HPACK index 0 is invalid".into()));
        }
        if let Some((n, v)) = STATIC_TABLE.get(idx - 1) {
            return Ok((n.as_bytes().to_vec(), v.as_bytes().to_vec()));
        }
        let dyn_idx = idx - 1 - STATIC_TABLE.len();
        self.dynamic
            .get(dyn_idx)
            .cloned()
            .ok_or_else(|| HttpError::MalformedResponse(format!("HPACK index {idx} out of range")))
    }

    fn lookup_name(&self, idx: usize) -> Result<Vec<u8>, HttpError> {
        if idx == 0 {
            return Err(HttpError::MalformedResponse("HPACK index 0 is invalid".into()));
        }
        if let Some((n, _)) = STATIC_TABLE.get(idx - 1) {
            return Ok(n.as_bytes().to_vec());
        }
        let dyn_idx = idx - 1 - STATIC_TABLE.len();
        self.dynamic
            .get(dyn_idx)
            .map(|(n, _)| n.clone())
            .ok_or_else(|| HttpError::MalformedResponse(format!("HPACK index {idx} out of range")))
    }

    fn insert(&mut self, name: Vec<u8>, value: Vec<u8>) {
        let entry_size = name.len().saturating_add(value.len()).saturating_add(32);
        if entry_size > self.max_size {
            self.dynamic.clear();
            self.size = 0;
            return;
        }
        while self.size.saturating_add(entry_size) > self.max_size {
            let Some((old_n, old_v)) = self.dynamic.pop_back() else {
                self.size = 0;
                break;
            };
            let old_sz = old_n.len().saturating_add(old_v.len()).saturating_add(32);
            self.size = self.size.saturating_sub(old_sz);
        }
        self.dynamic.push_front((name, value));
        self.size = self.size.saturating_add(entry_size);
    }

    fn evict(&mut self) {
        while self.size > self.max_size {
            let Some((old_n, old_v)) = self.dynamic.pop_back() else {
                self.size = 0;
                break;
            };
            let old_sz = old_n.len().saturating_add(old_v.len()).saturating_add(32);
            self.size = self.size.saturating_sub(old_sz);
        }
    }
}

fn push_header(
    out: &mut Vec<(String, String)>,
    list_bytes: &mut usize,
    name: Vec<u8>,
    value: Vec<u8>,
) -> Result<(), HttpError> {
    if out.len() >= MAX_RESPONSE_HEADERS {
        return Err(HttpError::MalformedResponse(format!(
            "HTTP/2 response exceeded {MAX_RESPONSE_HEADERS} headers"
        )));
    }
    if name.len().saturating_add(value.len()) > MAX_HEADER_LINE_BYTES {
        return Err(HttpError::MalformedResponse(
            "HTTP/2 header exceeded maximum line length".into(),
        ));
    }
    *list_bytes = list_bytes
        .saturating_add(name.len())
        .saturating_add(value.len())
        .saturating_add(32);
    if *list_bytes > MAX_DECODED_HEADER_LIST_BYTES {
        return Err(HttpError::MalformedResponse(
            "HTTP/2 header list exceeded maximum size".into(),
        ));
    }
    let name_str = String::from_utf8(name)
        .map_err(|_| HttpError::MalformedResponse("non-UTF-8 HTTP/2 header name".into()))?;
    let val_str = String::from_utf8(value)
        .map_err(|_| HttpError::MalformedResponse("non-UTF-8 HTTP/2 header value".into()))?;
    out.push((name_str, val_str));
    Ok(())
}

/// Encodes `(name, value)` pairs into an RFC 7541 HPACK header block using static-table indexing
/// and literal-without-indexing / never-indexed (for sensitive headers) representations.
pub(crate) fn encode_headers(headers: &[(&str, &str)]) -> Vec<u8> {
    let mut out = Vec::with_capacity(256);
    for &(name, value) in headers {
        let sensitive = matches!(
            name,
            "authorization" | "proxy-authorization" | "cookie" | "set-cookie"
        );
        if !sensitive
            && let Some(exact) = STATIC_TABLE
                .iter()
                .position(|&(n, v)| n == name && v == value)
        {
            encode_int(&mut out, exact + 1, 7, 0x80);
            continue;
        }
        let prefix_bits = if sensitive { 0x10 } else { 0x00 };
        if let Some(name_idx) = STATIC_TABLE.iter().position(|&(n, _)| n == name) {
            encode_int(&mut out, name_idx + 1, 4, prefix_bits);
        } else {
            out.push(prefix_bits);
            encode_literal_str(&mut out, name.as_bytes());
        }
        encode_literal_str(&mut out, value.as_bytes());
    }
    out
}

fn encode_int(out: &mut Vec<u8>, value: usize, prefix_bits: u8, prefix_mask: u8) {
    let max_prefix = (1usize << prefix_bits) - 1;
    if value < max_prefix {
        out.push(prefix_mask | (value as u8));
        return;
    }
    out.push(prefix_mask | (max_prefix as u8));
    let mut rem = value - max_prefix;
    while rem >= 128 {
        out.push(((rem & 0x7F) as u8) | 0x80);
        rem >>= 7;
    }
    out.push(rem as u8);
}

fn encode_literal_str(out: &mut Vec<u8>, bytes: &[u8]) {
    encode_int(out, bytes.len(), 7, 0x00);
    out.extend_from_slice(bytes);
}

fn decode_int(buf: &[u8], pos: &mut usize, prefix_bits: u8) -> Result<usize, HttpError> {
    let &first = buf
        .get(*pos)
        .ok_or_else(|| HttpError::MalformedResponse("truncated HPACK integer".into()))?;
    *pos += 1;
    let mask = ((1u16 << prefix_bits) - 1) as u8;
    let mut value = usize::from(first & mask);
    if value < usize::from(mask) {
        return Ok(value);
    }
    let mut shift = 0u32;
    loop {
        let &b = buf
            .get(*pos)
            .ok_or_else(|| HttpError::MalformedResponse("truncated HPACK integer".into()))?;
        *pos += 1;
        if shift >= 28 {
            return Err(HttpError::MalformedResponse("HPACK integer overflow".into()));
        }
        let add = usize::from(b & 0x7F)
            .checked_shl(shift)
            .ok_or_else(|| HttpError::MalformedResponse("HPACK integer overflow".into()))?;
        value = value
            .checked_add(add)
            .ok_or_else(|| HttpError::MalformedResponse("HPACK integer overflow".into()))?;
        if b & 0x80 == 0 {
            return Ok(value);
        }
        shift += 7;
    }
}

fn decode_string(buf: &[u8], pos: &mut usize) -> Result<Vec<u8>, HttpError> {
    let &first = buf
        .get(*pos)
        .ok_or_else(|| HttpError::MalformedResponse("truncated HPACK string".into()))?;
    let huffman = first & 0x80 != 0;
    let len = decode_int(buf, pos, 7)?;
    if len > MAX_HEADER_LINE_BYTES {
        return Err(HttpError::MalformedResponse(
            "HPACK string exceeds maximum header size".into(),
        ));
    }
    let end = pos
        .checked_add(len)
        .filter(|&e| e <= buf.len())
        .ok_or_else(|| HttpError::MalformedResponse("truncated HPACK string payload".into()))?;
    let raw = &buf[*pos..end];
    *pos = end;
    if huffman {
        huffman_decode(raw)
    } else {
        Ok(raw.to_vec())
    }
}

#[derive(Clone, Copy)]
struct HuffNode {
    children: [u16; 2],
    symbol: u16, // 0..=255 = byte, 256 = EOS, u16::MAX = internal
}

fn huffman_trie() -> &'static [HuffNode] {
    static TRIE: OnceLock<Vec<HuffNode>> = OnceLock::new();
    TRIE.get_or_init(|| {
        let mut nodes = vec![HuffNode {
            children: [0, 0],
            symbol: u16::MAX,
        }];
        for (sym, &(code, bits)) in HUFFMAN_TABLE.iter().enumerate() {
            let mut cur = 0usize;
            for shift in (0..bits).rev() {
                let bit = ((code >> shift) & 1) as usize;
                if nodes[cur].children[bit] == 0 {
                    let next = nodes.len() as u16;
                    nodes.push(HuffNode {
                        children: [0, 0],
                        symbol: u16::MAX,
                    });
                    nodes[cur].children[bit] = next;
                }
                cur = usize::from(nodes[cur].children[bit]);
            }
            nodes[cur].symbol = sym as u16;
        }
        nodes
    })
}

fn huffman_decode(input: &[u8]) -> Result<Vec<u8>, HttpError> {
    let trie = huffman_trie();
    let mut out = Vec::with_capacity(input.len() * 2);
    let mut cur = 0usize;
    let mut pending_bits = 0u8;
    let mut all_ones = true;

    for &byte in input {
        for shift in (0..8).rev() {
            let bit = ((byte >> shift) & 1) as usize;
            let next = usize::from(trie[cur].children[bit]);
            if next == 0 {
                return Err(HttpError::MalformedResponse("invalid HPACK Huffman code".into()));
            }
            cur = next;
            pending_bits = pending_bits.saturating_add(1);
            if bit == 0 {
                all_ones = false;
            }
            let sym = trie[cur].symbol;
            if sym != u16::MAX {
                if sym == 256 {
                    return Err(HttpError::MalformedResponse("HPACK Huffman EOS in string".into()));
                }
                if out.len() >= MAX_HEADER_LINE_BYTES {
                    return Err(HttpError::MalformedResponse(
                        "HPACK Huffman decoded string exceeds header limit".into(),
                    ));
                }
                out.push(sym as u8);
                cur = 0;
                pending_bits = 0;
                all_ones = true;
            }
        }
    }
    // RFC 7541 §5.2: trailing padding must be at most 7 bits and strictly 1-bits (prefix of EOS).
    if cur != 0 && (pending_bits > 7 || !all_ones) {
        return Err(HttpError::MalformedResponse("invalid HPACK Huffman padding".into()));
    }
    Ok(out)
}

/// RFC 7541 Appendix B Huffman codes: `(code, bit_len)` for symbols `0..=255` + `256` (EOS).
#[rustfmt::skip]
const HUFFMAN_TABLE: [(u32, u8); 257] = [
    (0x1ff8,13),(0x7fffd8,23),(0xfffffe2,28),(0xfffffe3,28),(0xfffffe4,28),(0xfffffe5,28),(0xfffffe6,28),(0xfffffe7,28),
    (0xfffffe8,28),(0xffffea,24),(0x3ffffffc,30),(0xfffffe9,28),(0xfffffea,28),(0x3ffffffd,30),(0xfffffeb,28),(0xfffffec,28),
    (0xfffffed,28),(0xfffffee,28),(0xfffffef,28),(0xffffff0,28),(0xffffff1,28),(0xffffff2,28),(0x3ffffffe,30),(0xffffff3,28),
    (0xffffff4,28),(0xffffff5,28),(0xffffff6,28),(0xffffff7,28),(0xffffff8,28),(0xffffff9,28),(0xffffffa,28),(0xffffffb,28),
    (0x14,6),(0x3f8,10),(0x3f9,10),(0xffa,12),(0x1ff9,13),(0x15,6),(0xf8,8),(0x7fa,11),
    (0x3fa,10),(0x3fb,10),(0xf9,8),(0x7fb,11),(0xfa,8),(0x16,6),(0x17,6),(0x18,6),
    (0x0,5),(0x1,5),(0x2,5),(0x19,6),(0x1a,6),(0x1b,6),(0x1c,6),(0x1d,6),
    (0x1e,6),(0x1f,6),(0x5c,7),(0xfb,8),(0x7ffc,15),(0x20,6),(0xffb,12),(0x3fc,10),
    (0x1ffa,13),(0x21,6),(0x5d,7),(0x5e,7),(0x5f,7),(0x60,7),(0x61,7),(0x62,7),
    (0x63,7),(0x64,7),(0x65,7),(0x66,7),(0x67,7),(0x68,7),(0x69,7),(0x6a,7),
    (0x6b,7),(0x6c,7),(0x6d,7),(0x6e,7),(0x6f,7),(0x70,7),(0x71,7),(0x72,7),
    (0xfc,8),(0x73,7),(0xfd,8),(0x1ffb,13),(0x7fff0,19),(0x1ffc,13),(0x3ffc,14),(0x22,6),
    (0x7ffd,15),(0x3,5),(0x23,6),(0x4,5),(0x24,6),(0x5,5),(0x25,6),(0x26,6),
    (0x27,6),(0x6,5),(0x74,7),(0x75,7),(0x28,6),(0x29,6),(0x2a,6),(0x7,5),
    (0x2b,6),(0x76,7),(0x2c,6),(0x8,5),(0x9,5),(0x2d,6),(0x77,7),(0x78,7),
    (0x79,7),(0x7a,7),(0x7b,7),(0x7ffe,15),(0x7fc,11),(0x3ffd,14),(0x1ffd,13),(0xffffffc,28),
    (0xfffe6,20),(0x3fffd2,22),(0xfffe7,20),(0xfffe8,20),(0x3fffd3,22),(0x3fffd4,22),(0x3fffd5,22),(0x7fffd9,23),
    (0x3fffd6,22),(0x7fffda,23),(0x7fffdb,23),(0x7fffdc,23),(0x7fffdd,23),(0x7fffde,23),(0xffffeb,24),(0x7fffdf,23),
    (0xffffec,24),(0xffffed,24),(0x3fffd7,22),(0x7fffe0,23),(0xffffee,24),(0x7fffe1,23),(0x7fffe2,23),(0x7fffe3,23),
    (0x7fffe4,23),(0x1fffdc,21),(0x3fffd8,22),(0x7fffe5,23),(0x3fffd9,22),(0x7fffe6,23),(0x7fffe7,23),(0xffffef,24),
    (0x3fffda,22),(0x1fffdd,21),(0xfffe9,20),(0x3fffdb,22),(0x3fffdc,22),(0x7fffe8,23),(0x7fffe9,23),(0x1fffde,21),
    (0x7fffea,23),(0x3fffdd,22),(0x3fffde,22),(0xfffff0,24),(0x1fffdf,21),(0x3fffdf,22),(0x7fffeb,23),(0x7fffec,23),
    (0x1fffe0,21),(0x1fffe1,21),(0x3fffe0,22),(0x1fffe2,21),(0x7fffed,23),(0x3fffe1,22),(0x7fffee,23),(0x7fffef,23),
    (0xfffea,20),(0x3fffe2,22),(0x3fffe3,22),(0x3fffe4,22),(0x7ffff0,23),(0x3fffe5,22),(0x3fffe6,22),(0x7ffff1,23),
    (0x3ffffe0,26),(0x3ffffe1,26),(0xfffeb,20),(0x7fff1,19),(0x3fffe7,22),(0x7ffff2,23),(0x3fffe8,22),(0x1ffffec,25),
    (0x3ffffe2,26),(0x3ffffe3,26),(0x3ffffe4,26),(0x7ffffde,27),(0x7ffffdf,27),(0x3ffffe5,26),(0xfffff1,24),(0x1ffffed,25),
    (0x7fff2,19),(0x1fffe3,21),(0x3ffffe6,26),(0x7ffffe0,27),(0x7ffffe1,27),(0x3ffffe7,26),(0x7ffffe2,27),(0xfffff2,24),
    (0x1fffe4,21),(0x1fffe5,21),(0x3ffffe8,26),(0x3ffffe9,26),(0xffffffd,28),(0x7ffffe3,27),(0x7ffffe4,27),(0x7ffffe5,27),
    (0xfffec,20),(0xfffff3,24),(0xfffed,20),(0x1fffe6,21),(0x3fffe9,22),(0x1fffe7,21),(0x1fffe8,21),(0x7ffff3,23),
    (0x3fffea,22),(0x3fffeb,22),(0x1ffffee,25),(0x1ffffef,25),(0xfffff4,24),(0xfffff5,24),(0x3ffffea,26),(0x7ffff4,23),
    (0x3ffffeb,26),(0x7ffffe6,27),(0x3ffffec,26),(0x3ffffed,26),(0x7ffffe7,27),(0x7ffffe8,27),(0x7ffffe9,27),(0x7ffffea,27),
    (0x7ffffeb,27),(0xffffffe,28),(0x7ffffec,27),(0x7ffffed,27),(0x7ffffee,27),(0x7ffffef,27),(0x7fffff0,27),(0x3ffffee,26),
    (0x3fffffff,30),
];

#[cfg(test)]
mod tests {
    use super::*;

    fn huffman_encode_for_test(input: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut acc = 0u64;
        let mut bits = 0u8;
        for &b in input {
            let (code, len) = HUFFMAN_TABLE[usize::from(b)];
            acc = (acc << len) | u64::from(code);
            bits += len;
            while bits >= 8 {
                bits -= 8;
                out.push((acc >> bits) as u8);
            }
        }
        if bits > 0 {
            let pad = 8 - bits;
            out.push(((acc << pad) | ((1u64 << pad) - 1)) as u8);
        }
        out
    }

    #[test]
    fn hpack_rfc7541_huffman_and_dynamic_table_vectors() {
        // RFC 7541 Appendix C.4.1 (Huffman-encoded request headers).
        let block = [
            0x82, 0x86, 0x84, 0x41, 0x8c, 0xf1, 0xe3, 0xc2, 0xe5, 0xf2, 0x3a, 0x6b, 0xa0, 0xab,
            0x90, 0xf4, 0xff,
        ];
        let mut dec = HpackDecoder::new(DEFAULT_HEADER_TABLE_SIZE);
        let headers = dec.decode(&block).unwrap();
        assert_eq!(
            headers,
            vec![
                (":method".into(), "GET".into()),
                (":scheme".into(), "http".into()),
                (":path".into(), "/".into()),
                (":authority".into(), "www.example.com".into()),
            ]
        );
        // Second block referencing dynamic entry 62 (`:authority: www.example.com`).
        let block2 = [0x82, 0x86, 0x84, 0xbe, 0x58, 0x86, 0xa8, 0xeb, 0x10, 0x64, 0x9c, 0xbf];
        let headers2 = dec.decode(&block2).unwrap();
        assert_eq!(
            headers2,
            vec![
                (":method".into(), "GET".into()),
                (":scheme".into(), "http".into()),
                (":path".into(), "/".into()),
                (":authority".into(), "www.example.com".into()),
                ("cache-control".into(), "no-cache".into()),
            ]
        );
    }

    #[test]
    fn huffman_roundtrips_all_256_bytes_and_rejects_bad_padding() {
        let all: Vec<u8> = (0u8..=255).collect();
        let encoded = huffman_encode_for_test(&all);
        assert_eq!(huffman_decode(&encoded).unwrap(), all);
        // Zero-bit padding instead of all-ones must fail.
        assert!(huffman_decode(&[0x00]).is_err());
        // >7 bits of all-ones padding must fail.
        assert!(huffman_decode(&[0xff]).is_err());
    }

    #[test]
    fn encode_and_decode_roundtrip() {
        let input = [
            (":method", "POST"),
            (":scheme", "https"),
            (":authority", "api.example.test"),
            (":path", "/v1/items?limit=10"),
            ("authorization", "Basic dTpw"),
            ("x-custom", "hello world"),
        ];
        let encoded = encode_headers(&input);
        let mut dec = HpackDecoder::new(DEFAULT_HEADER_TABLE_SIZE);
        let decoded = dec.decode(&encoded).unwrap();
        let expected: Vec<(String, String)> = input
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        assert_eq!(decoded, expected);
    }
}
