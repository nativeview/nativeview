//! PDF content-stream tokenizer and text-showing operator interpreter (`BT`/`ET`/`Tj`/`TJ`).

use std::collections::HashMap;

use crate::text::decode_win1252_byte;

#[derive(Debug, Clone)]
enum PdfToken {
    Str(Vec<u8>),
    Hex(Vec<u8>),
    Array(Vec<PdfToken>),
    Number(f64),
    Op(String),
}

pub(crate) fn parse_content_stream(stream: &[u8], cmap: &HashMap<u32, String>) -> String {
    let tokens = tokenize_pdf_stream(stream);
    let mut out = String::new();
    let mut in_text = false;
    let mut operands: Vec<PdfToken> = Vec::new();

    for tok in tokens {
        match tok {
            PdfToken::Op(op) => {
                match op.as_str() {
                    "BT" => {
                        in_text = true;
                        if !out.is_empty() && !out.ends_with('\n') {
                            out.push('\n');
                        }
                    }
                    "ET" => {
                        in_text = false;
                        if !out.is_empty() && !out.ends_with('\n') {
                            out.push('\n');
                        }
                    }
                    "T*" => {
                        if in_text && !out.ends_with('\n') {
                            out.push('\n');
                        }
                    }
                    "Td" | "TD" => {
                        if in_text
                            && let Some(PdfToken::Number(ty)) = operands.last()
                            && ty.abs() > 0.5
                            && !out.is_empty()
                            && !out.ends_with('\n')
                        {
                            out.push('\n');
                        }
                    }
                    "Tj" => {
                        if in_text && let Some(arg) = operands.last() {
                            emit_text_token(arg, cmap, &mut out);
                        }
                    }
                    "'" | "\"" => {
                        if in_text {
                            if !out.is_empty() && !out.ends_with('\n') {
                                out.push('\n');
                            }
                            if let Some(arg) = operands.last() {
                                emit_text_token(arg, cmap, &mut out);
                            }
                        }
                    }
                    "TJ" => {
                        if in_text && let Some(PdfToken::Array(items)) = operands.last() {
                            for item in items {
                                match item {
                                    PdfToken::Str(_) | PdfToken::Hex(_) => {
                                        emit_text_token(item, cmap, &mut out);
                                    }
                                    PdfToken::Number(n)
                                        if *n < -120.0 && !out.ends_with([' ', '\n']) =>
                                    {
                                        out.push(' ');
                                    }
                                    _ => {}
                                }
                            }
                        }
                    }
                    _ => {}
                }
                operands.clear();
            }
            other => {
                if operands.len() < 32 {
                    operands.push(other);
                }
            }
        }
    }

    out
}

fn emit_text_token(tok: &PdfToken, cmap: &HashMap<u32, String>, out: &mut String) {
    match tok {
        PdfToken::Str(bytes) => out.push_str(&decode_pdf_bytes(bytes, cmap, false)),
        PdfToken::Hex(bytes) => out.push_str(&decode_pdf_bytes(bytes, cmap, true)),
        _ => {}
    }
}

fn decode_pdf_bytes(bytes: &[u8], cmap: &HashMap<u32, String>, is_hex: bool) -> String {
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        let units: Vec<u16> = rest
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&p| u16::from_be_bytes(p))
            .collect();
        return String::from_utf16_lossy(&units);
    }

    if !cmap.is_empty() && is_hex {
        if bytes.len() >= 2 && bytes.len().is_multiple_of(2) {
            let mut mapped = String::new();
            let mut hits = 0usize;
            for &pair in bytes.as_chunks::<2>().0 {
                let code = u32::from(u16::from_be_bytes(pair));
                if let Some(s) = cmap.get(&code) {
                    mapped.push_str(s);
                    hits += 1;
                }
            }
            if hits > 0 {
                return mapped;
            }
        }
        let mut mapped = String::new();
        let mut hits = 0usize;
        for &b in bytes {
            if let Some(s) = cmap.get(&u32::from(b)) {
                mapped.push_str(s);
                hits += 1;
            } else {
                mapped.push(decode_win1252_byte(b));
            }
        }
        if hits > 0 {
            return mapped;
        }
    }

    bytes.iter().map(|&b| decode_win1252_byte(b)).collect()
}

fn tokenize_pdf_stream(stream: &[u8]) -> Vec<PdfToken> {
    let mut tokens = Vec::new();
    let mut i = 0usize;
    while i < stream.len() {
        let b = stream[i];
        if b.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if b == b'%' {
            while i < stream.len() && stream[i] != b'\n' && stream[i] != b'\r' {
                i += 1;
            }
            continue;
        }
        if b == b'(' {
            let (s, next) = parse_literal_string(stream, i);
            tokens.push(PdfToken::Str(s));
            i = next;
            continue;
        }
        if b == b'<' {
            if stream.get(i + 1) == Some(&b'<') {
                i += 2;
                continue;
            }
            let (h, next) = parse_hex_string(stream, i);
            tokens.push(PdfToken::Hex(h));
            i = next;
            continue;
        }
        if b == b'>' || b == b']' {
            i += 1;
            continue;
        }
        if b == b'[' {
            let (arr, next) = parse_array(stream, i);
            tokens.push(PdfToken::Array(arr));
            i = next;
            continue;
        }
        if b == b'/' {
            i += 1;
            while i < stream.len() && !is_pdf_delim_or_ws(stream[i]) {
                i += 1;
            }
            continue;
        }
        let start = i;
        while i < stream.len() && !is_pdf_delim_or_ws(stream[i]) {
            i += 1;
        }
        if i > start {
            let word = String::from_utf8_lossy(&stream[start..i]);
            if let Ok(num) = word.parse::<f64>() {
                tokens.push(PdfToken::Number(num));
            } else {
                tokens.push(PdfToken::Op(word.into_owned()));
            }
        } else {
            i += 1;
        }
    }
    tokens
}

fn parse_array(stream: &[u8], start: usize) -> (Vec<PdfToken>, usize) {
    let mut items = Vec::new();
    let mut i = start + 1;
    while i < stream.len() {
        let b = stream[i];
        if b.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if b == b']' {
            return (items, i + 1);
        }
        if b == b'(' {
            let (s, next) = parse_literal_string(stream, i);
            items.push(PdfToken::Str(s));
            i = next;
        } else if b == b'<' && stream.get(i + 1) != Some(&b'<') {
            let (h, next) = parse_hex_string(stream, i);
            items.push(PdfToken::Hex(h));
            i = next;
        } else {
            let num_start = i;
            while i < stream.len() && !is_pdf_delim_or_ws(stream[i]) {
                i += 1;
            }
            if i > num_start {
                if let Ok(num) = std::str::from_utf8(&stream[num_start..i])
                    .unwrap_or("")
                    .parse::<f64>()
                {
                    items.push(PdfToken::Number(num));
                }
            } else {
                i += 1;
            }
        }
    }
    (items, i)
}

fn parse_literal_string(stream: &[u8], start: usize) -> (Vec<u8>, usize) {
    let mut out = Vec::new();
    let mut i = start + 1;
    let mut depth = 1usize;

    while i < stream.len() && depth > 0 {
        match stream[i] {
            b'\\' => {
                i += 1;
                if i >= stream.len() {
                    break;
                }
                match stream[i] {
                    b'n' => {
                        out.push(b'\n');
                        i += 1;
                    }
                    b'r' => {
                        out.push(b'\r');
                        i += 1;
                    }
                    b't' => {
                        out.push(b'\t');
                        i += 1;
                    }
                    b'b' => {
                        out.push(0x08);
                        i += 1;
                    }
                    b'f' => {
                        out.push(0x0C);
                        i += 1;
                    }
                    b'\r' => {
                        i += 1;
                        if stream.get(i) == Some(&b'\n') {
                            i += 1;
                        }
                    }
                    b'\n' => {
                        i += 1;
                    }
                    b'0'..=b'7' => {
                        let mut val = u32::from(stream[i] - b'0');
                        i += 1;
                        for _ in 0..2 {
                            if let Some(&d @ b'0'..=b'7') = stream.get(i) {
                                val = (val << 3) | u32::from(d - b'0');
                                i += 1;
                            } else {
                                break;
                            }
                        }
                        out.push((val & 0xFF) as u8);
                    }
                    other => {
                        out.push(other);
                        i += 1;
                    }
                }
            }
            b'(' => {
                depth += 1;
                out.push(b'(');
                i += 1;
            }
            b')' => {
                depth -= 1;
                if depth > 0 {
                    out.push(b')');
                }
                i += 1;
            }
            other => {
                out.push(other);
                i += 1;
            }
        }
    }
    (out, i)
}

fn parse_hex_string(stream: &[u8], start: usize) -> (Vec<u8>, usize) {
    let mut hex = String::new();
    let mut i = start + 1;
    while i < stream.len() && stream[i] != b'>' {
        if stream[i].is_ascii_hexdigit() {
            hex.push(char::from(stream[i]));
        }
        i += 1;
    }
    if i < stream.len() && stream[i] == b'>' {
        i += 1;
    }
    (hex_to_bytes(&hex), i)
}

pub(crate) fn hex_to_bytes(hex: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(hex.len().div_ceil(2));
    let raw = hex.as_bytes();
    let mut i = 0usize;
    while i < raw.len() {
        let hi = hex_nibble(raw[i]);
        let lo = if i + 1 < raw.len() {
            hex_nibble(raw[i + 1])
        } else {
            0
        };
        out.push((hi << 4) | lo);
        i += 2;
    }
    out
}

fn hex_nibble(b: u8) -> u8 {
    match b {
        b'0'..=b'9' => b - b'0',
        b'a'..=b'f' => b - b'a' + 10,
        b'A'..=b'F' => b - b'A' + 10,
        _ => 0,
    }
}

fn is_pdf_delim_or_ws(b: u8) -> bool {
    b.is_ascii_whitespace()
        || matches!(
            b,
            b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%'
        )
}
