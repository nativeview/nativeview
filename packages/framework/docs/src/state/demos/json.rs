//! Zero-dependency JSON serializer and parser for [`DemoManifest`].

use std::fmt::Write as _;

use super::{DemoCaptureEntry, DemoManifest, DemoPlatform};

pub(super) fn serialize_manifest(manifest: &DemoManifest) -> String {
    let mut out = String::from("{");
    for (demo_idx, (demo_id, entries)) in manifest.iter().enumerate() {
        if demo_idx > 0 {
            out.push(',');
        }
        write_json_str(&mut out, demo_id);
        out.push_str(":[");
        for (idx, entry) in entries.iter().enumerate() {
            if idx > 0 {
                out.push(',');
            }
            out.push_str("{\"platform\":");
            write_json_str(&mut out, entry.platform.slug());
            if let Some(dark) = &entry.dark {
                out.push_str(",\"dark\":");
                write_json_str(&mut out, dark);
            }
            if let Some(light) = &entry.light {
                out.push_str(",\"light\":");
                write_json_str(&mut out, light);
            }
            if entry.width > 0 {
                let _ = write!(out, ",\"width\":{}", entry.width);
            }
            if entry.height > 0 {
                let _ = write!(out, ",\"height\":{}", entry.height);
            }
            out.push('}');
        }
        out.push(']');
    }
    out.push('}');
    out
}

pub(super) fn parse_manifest(raw: &str) -> Result<DemoManifest, String> {
    let mut parser = JsonParser::new(raw);
    let value = parser.parse_value()?;
    parser.skip_ws();
    if !parser.is_eof() {
        return Err(format!("unexpected trailing input at byte {}", parser.pos));
    }
    let JsonVal::Object(mut root) = value else {
        return Err("demo manifest JSON root must be an object".to_owned());
    };
    let map = if root.len() == 1
        && matches!(root.first(), Some((k, JsonVal::Object(_))) if k == "demos")
    {
        match root.pop() {
            Some((_, JsonVal::Object(inner))) => inner,
            _ => Vec::new(),
        }
    } else {
        root
    };

    let mut manifest = DemoManifest::new();
    for (demo_id, val) in map {
        let JsonVal::Array(items) = val else {
            return Err(format!("demo '{demo_id}' value must be a JSON array"));
        };
        let mut entries = Vec::with_capacity(items.len());
        for item in items {
            let JsonVal::Object(fields) = item else {
                return Err(format!("capture entry in demo '{demo_id}' must be an object"));
            };
            if let Some(entry) = parse_capture_entry(&demo_id, &fields)? {
                entries.push(entry);
            }
        }
        manifest.insert(demo_id, entries);
    }
    Ok(manifest)
}

fn parse_capture_entry(
    demo_id: &str,
    fields: &[(String, JsonVal)],
) -> Result<Option<DemoCaptureEntry>, String> {
    let mut platform: Option<DemoPlatform> = None;
    let mut dark: Option<String> = None;
    let mut light: Option<String> = None;
    let mut ext: Option<String> = None;
    let mut has_dark: Option<bool> = None;
    let mut has_light: Option<bool> = None;
    let mut width: u32 = 0;
    let mut height: u32 = 0;

    for (k, v) in fields {
        match k.as_str() {
            "platform" => {
                let JsonVal::Str(s) = v else {
                    return Err(format!("demo '{demo_id}' entry 'platform' must be a string"));
                };
                platform = DemoPlatform::parse(s);
                if platform.is_none() {
                    return Ok(None);
                }
            }
            "dark" => match v {
                JsonVal::Str(s) if !s.trim().is_empty() => dark = Some(s.clone()),
                JsonVal::Null | JsonVal::Str(_) => dark = None,
                _ => return Err(format!("demo '{demo_id}' entry 'dark' must be a string or null")),
            },
            "light" => match v {
                JsonVal::Str(s) if !s.trim().is_empty() => light = Some(s.clone()),
                JsonVal::Null | JsonVal::Str(_) => light = None,
                _ => return Err(format!("demo '{demo_id}' entry 'light' must be a string or null")),
            },
            "ext" => match v {
                JsonVal::Str(s) => ext = Some(s.clone()),
                JsonVal::Null => {}
                _ => return Err(format!("demo '{demo_id}' entry 'ext' must be a string")),
            },
            "has_dark" => match v {
                JsonVal::Bool(b) => has_dark = Some(*b),
                _ => return Err(format!("demo '{demo_id}' entry 'has_dark' must be a boolean")),
            },
            "has_light" => match v {
                JsonVal::Bool(b) => has_light = Some(*b),
                _ => return Err(format!("demo '{demo_id}' entry 'has_light' must be a boolean")),
            },
            "width" => match v {
                JsonVal::Int(n) => width = u32::try_from(*n).unwrap_or(0),
                JsonVal::Null => {}
                _ => return Err(format!("demo '{demo_id}' entry 'width' must be an integer")),
            },
            "height" => match v {
                JsonVal::Int(n) => height = u32::try_from(*n).unwrap_or(0),
                JsonVal::Null => {}
                _ => return Err(format!("demo '{demo_id}' entry 'height' must be an integer")),
            },
            _ => {}
        }
    }

    let Some(platform) = platform else {
        return Err(format!("demo '{demo_id}' entry missing required 'platform' field"));
    };

    if dark.is_none() && light.is_none() && (has_dark.is_some() || has_light.is_some()) {
        let entry = DemoCaptureEntry::from_convention(
            demo_id,
            platform,
            ext.as_deref().unwrap_or("webp"),
            has_dark.unwrap_or(false),
            has_light.unwrap_or(false),
            width,
            height,
        );
        return Ok(entry.has_any_capture().then_some(entry));
    }

    let entry = DemoCaptureEntry {
        platform,
        dark,
        light,
        width,
        height,
    };
    Ok(entry.has_any_capture().then_some(entry))
}

fn write_json_str(out: &mut String, s: &str) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

enum JsonVal {
    Null,
    Bool(bool),
    Int(i64),
    Str(String),
    Array(Vec<JsonVal>),
    Object(Vec<(String, JsonVal)>),
}

const MAX_DEPTH: usize = 32;

struct JsonParser<'a> {
    src: &'a [u8],
    pos: usize,
    depth: usize,
}

impl<'a> JsonParser<'a> {
    const fn new(s: &'a str) -> Self {
        Self {
            src: s.as_bytes(),
            pos: 0,
            depth: 0,
        }
    }

    const fn is_eof(&self) -> bool {
        self.pos >= self.src.len()
    }

    fn peek(&self) -> Option<u8> {
        self.src.get(self.pos).copied()
    }

    fn skip_ws(&mut self) {
        while let Some(b) = self.peek() {
            if matches!(b, b' ' | b'\t' | b'\r' | b'\n') {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn expect_byte(&mut self, expected: u8) -> Result<(), String> {
        self.skip_ws();
        match self.peek() {
            Some(b) if b == expected => {
                self.pos += 1;
                Ok(())
            }
            _ => Err(format!("expected '{}' at byte {}", expected as char, self.pos)),
        }
    }

    fn parse_value(&mut self) -> Result<JsonVal, String> {
        self.skip_ws();
        match self.peek() {
            Some(b'{') => self.parse_object(),
            Some(b'[') => self.parse_array(),
            Some(b'"') => self.parse_string().map(JsonVal::Str),
            Some(b't') => self.parse_literal(b"true", JsonVal::Bool(true)),
            Some(b'f') => self.parse_literal(b"false", JsonVal::Bool(false)),
            Some(b'n') => self.parse_literal(b"null", JsonVal::Null),
            Some(b'-' | b'0'..=b'9') => self.parse_number(),
            _ => Err(format!("unexpected token at byte {}", self.pos)),
        }
    }

    fn parse_literal(&mut self, lit: &[u8], val: JsonVal) -> Result<JsonVal, String> {
        if self.src.get(self.pos..self.pos + lit.len()) == Some(lit) {
            self.pos += lit.len();
            Ok(val)
        } else {
            Err(format!("invalid literal at byte {}", self.pos))
        }
    }

    fn parse_number(&mut self) -> Result<JsonVal, String> {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        let digits_start = self.pos;
        while self.peek().is_some_and(|b| b.is_ascii_digit()) {
            self.pos += 1;
        }
        if self.pos == digits_start {
            return Err(format!("invalid number at byte {start}"));
        }
        let int_end = self.pos;
        if self.peek() == Some(b'.') {
            self.pos += 1;
            while self.peek().is_some_and(|b| b.is_ascii_digit()) {
                self.pos += 1;
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.pos += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            while self.peek().is_some_and(|b| b.is_ascii_digit()) {
                self.pos += 1;
            }
        }
        let slice = std::str::from_utf8(&self.src[start..int_end])
            .map_err(|_| format!("invalid number UTF-8 at byte {start}"))?;
        let n = slice
            .parse::<i64>()
            .map_err(|e| format!("invalid integer '{slice}': {e}"))?;
        Ok(JsonVal::Int(n))
    }

    fn parse_string(&mut self) -> Result<String, String> {
        self.expect_byte(b'"')?;
        let mut out = String::new();
        while !self.is_eof() {
            let b = self.src[self.pos];
            self.pos += 1;
            if b == b'"' {
                return Ok(out);
            }
            if b == b'\\' {
                let esc = self
                    .peek()
                    .ok_or_else(|| "unterminated escape in JSON string".to_owned())?;
                self.pos += 1;
                match esc {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'b' => out.push('\u{0008}'),
                    b'f' => out.push('\u{000C}'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    b'u' => {
                        let hex = self
                            .src
                            .get(self.pos..self.pos + 4)
                            .and_then(|bs| std::str::from_utf8(bs).ok())
                            .ok_or_else(|| "truncated \\u escape in JSON string".to_owned())?;
                        let code = u32::from_str_radix(hex, 16)
                            .map_err(|_| format!("invalid \\u{hex} escape"))?;
                        self.pos += 4;
                        if let Some(c) = char::from_u32(code) {
                            out.push(c);
                        }
                    }
                    other => return Err(format!("unsupported JSON escape '\\{}'", other as char)),
                }
            } else if b < 0x80 {
                out.push(b as char);
            } else {
                let start = self.pos - 1;
                let rest = std::str::from_utf8(&self.src[start..])
                    .map_err(|_| format!("invalid UTF-8 at byte {start}"))?;
                let Some(ch) = rest.chars().next() else {
                    return Err("unterminated JSON string".to_owned());
                };
                out.push(ch);
                self.pos = start + ch.len_utf8();
            }
        }
        Err("unterminated JSON string".to_owned())
    }

    fn parse_array(&mut self) -> Result<JsonVal, String> {
        if self.depth >= MAX_DEPTH {
            return Err(format!(
                "JSON nesting depth exceeded {MAX_DEPTH} at byte {}",
                self.pos
            ));
        }
        self.depth += 1;
        let res = self.parse_array_inner();
        self.depth -= 1;
        res
    }

    fn parse_array_inner(&mut self) -> Result<JsonVal, String> {
        self.expect_byte(b'[')?;
        let mut items = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(JsonVal::Array(items));
        }
        loop {
            items.push(self.parse_value()?);
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b']') => {
                    self.pos += 1;
                    return Ok(JsonVal::Array(items));
                }
                _ => return Err(format!("expected ',' or ']' at byte {}", self.pos)),
            }
        }
    }

    fn parse_object(&mut self) -> Result<JsonVal, String> {
        if self.depth >= MAX_DEPTH {
            return Err(format!(
                "JSON nesting depth exceeded {MAX_DEPTH} at byte {}",
                self.pos
            ));
        }
        self.depth += 1;
        let res = self.parse_object_inner();
        self.depth -= 1;
        res
    }

    fn parse_object_inner(&mut self) -> Result<JsonVal, String> {
        self.expect_byte(b'{')?;
        let mut pairs = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(JsonVal::Object(pairs));
        }
        loop {
            self.skip_ws();
            let key = self.parse_string()?;
            self.expect_byte(b':')?;
            let val = self.parse_value()?;
            pairs.push((key, val));
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b'}') => {
                    self.pos += 1;
                    return Ok(JsonVal::Object(pairs));
                }
                _ => return Err(format!("expected ',' or '}}' at byte {}", self.pos)),
            }
        }
    }
}
