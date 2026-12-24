//! Shared test vectors for the generated record readers: for every record, inputs derived from its
//! descriptor (each shape, each bound, one step past each bound, every kind of truncation) plus
//! real payloads from the Rust encoders, with the verdict and the values the Rust reader reports, and
//! literals written by hand, which the Rust reader itself has to match.
//!
//! One vector is one line, so each host suite needs one small parser:
//!
//! ```text
//! name|bytes|reject            bytes  = HEX or HEX+HEX*N (the second part repeated N times)
//! name|bytes|values            values = the words the reader reports, in the same notation
//! ```
//!
//! The words are: tag and header fields, every fixed field of the view in order, the string's UTF-8
//! length and bytes (one word each), then each item's fields.

use std::fmt::Write as _;

use askama::Template;
use nativeview_codec::{
    FlatOpFieldType, FlatRecordDesc, FlatRecordField, FlatRecordRules, FlatRecordShape, FlatRecordTail, FlatStrPolicy,
    flat_record_words,
};

use super::model::{Field, Record};
use crate::abi::{CXX, DART, JAVA, SWIFT, TS, render_with_cap};
use crate::error::CodegenError;
use crate::schema::export::GeneratedFile;

/// A record and real payloads of it.
#[derive(Debug, Clone)]
pub struct FlatRecordSamples {
    /// The record.
    pub desc: &'static FlatRecordDesc,
    /// `(name, words)` from the resource's Rust encoder.
    pub payloads: Vec<(&'static str, Vec<u32>)>,
    /// `(name, words, reported words or None)` written by hand, independent of [`Self::desc`].
    pub literals: Vec<FlatRecordLiteral>,
}

/// An input and the words every reader has to report (`None`: malformed).
pub type FlatRecordLiteral = (&'static str, Vec<u32>, Option<Vec<u32>>);

/// One input and what the Rust reader makes of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlatRecordVector {
    /// Unique within its record.
    pub name: String,
    /// The record's bytes.
    pub bytes: Vec<u8>,
    /// The reported words, or `None` when the input is malformed.
    pub values: Option<Vec<u32>>,
}

impl FlatRecordVector {
    fn line(&self) -> String {
        let values = self.values.as_ref().map_or_else(|| "reject".to_owned(), |v| blob(&le_bytes(v)));
        format!("{}|{}|{values}", self.name, blob(&self.bytes))
    }
}

fn le_bytes(words: &[u32]) -> Vec<u8> {
    words.iter().flat_map(|w| w.to_le_bytes()).collect()
}

/// Hex of `bytes`, with a long run of equal word groups at the end written once.
fn blob(bytes: &[u8]) -> String {
    let runs = |unit: usize| {
        let tail = &bytes[bytes.len() - unit..];
        bytes.rchunks_exact(unit).take_while(|c| *c == tail).count()
    };
    let best = (1..=24)
        .map(|words| words * 4)
        .filter(|unit| *unit <= bytes.len())
        .map(|unit| (unit, runs(unit)))
        .filter(|(_, n)| *n >= 16)
        .max_by_key(|(unit, n)| (unit * n, usize::MAX - unit));
    let (head, tail) = match best {
        Some((unit, n)) => (&bytes[..bytes.len() - unit * n], Some((&bytes[bytes.len() - unit..], n))),
        None => (bytes, None),
    };
    let mut out = String::new();
    let hex = |out: &mut String, bytes: &[u8]| {
        for b in bytes {
            let _ = write!(out, "{b:02x}");
        }
    };
    hex(&mut out, head);
    if let Some((unit, n)) = tail {
        out.push('+');
        hex(&mut out, unit);
        let _ = write!(out, "*{n}");
    }
    out
}

/// What the Rust reader reports for `words` of `r`.
fn read(r: &Record, rules: &FlatRecordRules, words: &[u32]) -> Option<Vec<u32>> {
    let bytes = le_bytes(words);
    if !rules.accept(words, |tail| &bytes[bytes.len() - tail.len() * 4..]) {
        return None;
    }
    let start = usize::from(r.desc.header.is_some());
    let tag = r.desc.header.as_ref().map_or(0, |h| h.tag(words[0]));
    let shape = r.desc.shapes.iter().find(|s| s.tag == tag)?;
    let builder = Builder { desc: r.desc, shape };
    let after = start + flat_record_words(shape.fields);
    let mut out = Vec::new();
    if let Some(h) = &r.desc.header {
        out.push(h.tag(words[0]));
        out.extend(h.fields.iter().map(|f| f.read(words[0])));
    }
    for union in &r.fields {
        let mut at = start;
        let mut word = 0;
        for f in shape.fields {
            if f.name == union.name {
                word = f.read_word(words[at]);
            }
            at += f.words as usize;
        }
        out.push(word);
    }
    if r.string.is_some() {
        let text = match shape.tail {
            FlatRecordTail::Str(_) => {
                let text = (after + 1) * 4;
                bytes[text..text + words[after] as usize].to_vec()
            }
            _ => Vec::new(),
        };
        out.push(text.len() as u32);
        out.extend(text.iter().map(|b| u32::from(*b)));
    }
    if let FlatRecordTail::List(l) = &shape.tail {
        let items = l.offset.map_or(after, |offset| words[builder.word(offset)] as usize);
        for item in words[items..].chunks_exact(flat_record_words(l.fields)) {
            let mut at = 0;
            for f in l.fields {
                out.extend(item[at..at + f.words as usize].iter().map(|w| f.read_word(*w)));
                at += f.words as usize;
            }
        }
    }
    Some(out)
}

/// Strings every UTF-8 reader and every policy must agree on.
fn texts(max: usize, policy: Option<FlatStrPolicy>) -> Vec<(String, Vec<u8>)> {
    let mut out: Vec<(String, Vec<u8>)> = Vec::new();
    let mut add = |name: &str, bytes: &[u8]| out.push((name.to_owned(), bytes.to_vec()));
    for (i, s) in ["", "a", "ab", "abc", "abcd", "/masks/ümläut-🦀.png"].iter().enumerate() {
        add(&format!("text {i}"), s.as_bytes());
    }
    add("text of max length", &vec![b'a'; max]);
    add("text over max length", &vec![b'a'; max + 1]);
    for (name, bytes) in [
        ("lone continuation", &[b'a', 0x80][..]),
        ("overlong 2-byte", &[0xC0, 0xAF]),
        ("overlong 3-byte", &[0xE0, 0x80, 0x80]),
        ("overlong 4-byte", &[0xF0, 0x80, 0x80, 0x80]),
        ("surrogate", &[0xED, 0xA0, 0x80]),
        ("above U+10FFFF", &[0xF4, 0x90, 0x80, 0x80]),
        ("lead byte F5", &[0xF5, 0x80, 0x80, 0x80]),
        ("cut 2-byte", &[b'a', 0xC3]),
        ("cut 3-byte", &[b'a', 0xE2, 0x82]),
        ("cut 4-byte", &[0xF0, 0x9F, 0xA6]),
        ("U+D7FF", "\u{D7FF}".as_bytes()),
        ("U+E000", "\u{E000}".as_bytes()),
        ("U+10FFFF", "\u{10FFFF}".as_bytes()),
    ] {
        add(&format!("utf8 {name}"), bytes);
    }
    if policy == Some(FlatStrPolicy::ResourceUri) {
        for (name, uri) in [
            ("https", "https://example.com/a.png?x=1&y=2#f"),
            ("relative", "../a b.png"),
            ("data image", "data:image/svg+xml;base64,PHN2Zz4="),
            ("data with spaces", "data:  image/png;base64,AA=="),
            ("leading spaces", "  /a.png"),
            ("less-than alone", "a<b"),
            ("less-than last", "a<"),
            ("scheme later", "/x?javascript:1"),
            ("scheme prefix only", "javascrip"),
            ("scheme without colon", "javascript"),
            ("bom inside", "a\u{FEFF}b"),
            ("nbsp inside", "a\u{A0}b"),
            ("U+200B first", "\u{200B}a"),
            ("U+200B neighbour", "\u{200E}a"),
            ("only spaces", "   "),
            ("nul", "a\0b"),
            ("tab", "\ta"),
            ("newline", "a\nb"),
            ("unit separator", "a\u{1F}b"),
            ("delete", "a\u{7F}b"),
            ("close paren", "a)b"),
            ("double quote", "a\"b"),
            ("single quote", "a'b"),
            ("backslash", "a\\b"),
            ("close tag", "a</b"),
            ("javascript", "javascript:alert(1"),
            ("javascript any case", " JaVaScRiPt:1"),
            ("vbscript", "vbscript:x"),
            ("vbscript any case", "VBScript:x"),
            ("data html", "data:text/html,x"),
            ("data html any case", "  DATA:  Text/HTML;base64,AA=="),
            ("data xhtml", "data:application/xhtml+xml,x"),
            ("bom first", "\u{FEFF}/a.png"),
            ("bom after spaces", "  \u{FEFF}/a.png"),
            ("U+0085 first", "\u{85}a"),
            ("nbsp first", "\u{A0}javascript:1"),
            ("U+1680 first", "\u{1680}a"),
            ("U+2000 first", "\u{2000}a"),
            ("U+200A first", "\u{200A}a"),
            ("U+2028 first", "\u{2028}a"),
            ("U+2029 first", "\u{2029}a"),
            ("U+202F first", "\u{202F}a"),
            ("U+205F first", "\u{205F}a"),
            ("U+3000 first", " \u{3000}a"),
        ] {
            add(&format!("uri {name}"), uri.as_bytes());
        }
    }
    out
}

/// Words on, around and far outside every bound of `f`.
fn probes(f: &FlatRecordField) -> Vec<(String, u32)> {
    let mut out = Vec::new();
    match f.ty {
        FlatOpFieldType::F32(_) => {
            for (name, v) in [
                ("nan", f32::NAN),
                ("inf", f32::INFINITY),
                ("-inf", f32::NEG_INFINITY),
                ("max", f32::MAX),
                ("min", f32::MIN),
                ("0", 0.0),
                ("-0", -0.0),
                ("smallest", f32::from_bits(1)),
                ("-smallest", -f32::from_bits(1)),
            ] {
                out.push((name.to_owned(), v.to_bits()));
            }
            if let Some(r) = f.range {
                for (name, bound) in [("lower bound", r.min as f32), ("upper bound", r.max as f32)] {
                    out.push((name.to_owned(), bound.to_bits()));
                    out.push((format!("below {name}"), bound.next_down().to_bits()));
                    out.push((format!("above {name}"), bound.next_up().to_bits()));
                }
            }
        }
        _ => {
            out.extend([("0".to_owned(), 0), ("2^31".to_owned(), 1 << 31), ("2^32-1".to_owned(), u32::MAX)]);
            if let Some(r) = f.range {
                let (min, max) = (r.min as u32, r.max as u32);
                out.extend([("lower bound".to_owned(), min), ("upper bound".to_owned(), max), ("above upper bound".to_owned(), max + 1)]);
                if min > 0 {
                    out.push(("below lower bound".to_owned(), min - 1));
                }
            }
        }
    }
    out
}

/// A valid word for `f`, different for each `seed` where the field allows it.
fn typical(f: &FlatRecordField, seed: u32) -> u32 {
    match (f.ty, f.range) {
        (FlatOpFieldType::F32(_), Some(r)) if f.accepts(((r.min + (r.max - r.min) / 4.0) as f32).to_bits()) => {
            ((r.min + (r.max - r.min) / 256.0 * f64::from(seed % 128 + 1)) as f32).to_bits()
        }
        (FlatOpFieldType::F32(_), _) => (0.75 + seed as f32).to_bits(),
        (FlatOpFieldType::ColorRgba, _) => 0x8040_2010u32.wrapping_add(seed),
        (_, Some(r)) => r.min as u32 + seed % ((r.max - r.min) as u32 + 1),
        _ => 0x0102_0304 + seed,
    }
}

/// Builds the inputs of one shape.
struct Builder<'a> {
    desc: &'a FlatRecordDesc,
    shape: &'a FlatRecordShape,
}

impl Builder<'_> {
    fn start(&self) -> usize {
        usize::from(self.desc.header.is_some())
    }

    /// Word index of fixed field `name`.
    fn word(&self, name: &str) -> usize {
        let at = self.shape.fields.iter().position(|f| f.name == name).unwrap_or(0);
        self.start() + flat_record_words(&self.shape.fields[..at])
    }

    /// Header and fixed fields; the list's count and offset are set for `items` items.
    fn fixed(&self, items: u32) -> Vec<u32> {
        let mut out = Vec::new();
        if self.desc.header.is_some() {
            out.push(self.shape.tag);
        }
        for (i, f) in self.shape.fields.iter().enumerate() {
            out.extend((0..f.words).map(|_| typical(f, i as u32)));
        }
        if let FlatRecordTail::List(l) = &self.shape.tail {
            let after = out.len() as u32;
            let count = self.word(l.count);
            out[count] = items;
            if let Some(offset) = l.offset {
                let offset = self.word(offset);
                out[offset] = after;
            }
        }
        out
    }

    fn with_items(&self, items: u32) -> Vec<u32> {
        let mut out = self.fixed(items);
        if let FlatRecordTail::List(l) = &self.shape.tail {
            for i in 0..items {
                // A long list repeats one item, so its vector stays short.
                let i = if items > 64 { 0 } else { i };
                for (k, f) in l.fields.iter().enumerate() {
                    let seed = if f.non_decreasing { i } else { i * 7 + k as u32 };
                    out.extend((0..f.words).map(|w| typical(f, seed + w)));
                }
            }
        }
        out
    }

    fn with_text(&self, text: &[u8]) -> Vec<u32> {
        let mut out = self.fixed(0);
        nativeview_codec::write_flat_op_bytes_words(&mut out, text, usize::MAX);
        out
    }

    /// A valid record of this shape.
    fn valid(&self) -> Vec<u32> {
        match &self.shape.tail {
            FlatRecordTail::None => self.fixed(0),
            FlatRecordTail::List(l) => self.with_items(4.clamp(self.count_bounds(l.count).0, self.count_bounds(l.count).1)),
            FlatRecordTail::Str(_) => self.with_text(b"a.png"),
        }
    }

    fn count_bounds(&self, count: &str) -> (u32, u32) {
        let range = self.shape.fields.iter().find(|f| f.name == count).and_then(|f| f.range);
        range.map_or((0, 0), |r| (r.min as u32, r.max as u32))
    }

    /// `(name, words)` of every input.
    fn inputs(&self) -> Vec<(String, Vec<u32>)> {
        let shape = self.shape.name;
        let valid = self.valid();
        let mut out = vec![(format!("{shape}: valid"), valid.clone())];
        let mut set = |name: String, at: usize, word: u32| {
            let mut words = valid.clone();
            words[at] = word;
            out.push((name, words));
        };
        if let Some(h) = &self.desc.header {
            let reserved = h.reserved_mask();
            if reserved != 0 {
                for bit in [reserved.trailing_zeros(), 31 - reserved.leading_zeros()] {
                    set(format!("{shape}: reserved bit {bit}"), 0, valid[0] | 1 << bit);
                }
            }
            for f in h.fields {
                for v in 1..=f.max {
                    set(format!("{shape}: {} {v}", f.name), 0, valid[0] | v << f.shift);
                }
                if f.max + 1 < 1 << f.bits {
                    set(format!("{shape}: {} over max", f.name), 0, valid[0] | (f.max + 1) << f.shift);
                }
            }
        }
        for f in self.shape.fields {
            for (probe, word) in probes(f) {
                set(format!("{shape}: {} {probe}", f.name), self.word(f.name), word);
            }
        }
        if let FlatRecordTail::List(l) = &self.shape.tail {
            let stride = flat_record_words(l.fields);
            let count = valid[self.word(l.count)] as usize;
            let items = valid.len() - count * stride;
            for item in 0..count {
                for (i, f) in l.fields.iter().enumerate() {
                    let at = items + item * stride + flat_record_words(&l.fields[..i]);
                    let name = format!("{shape}: {} {item} {}", l.name, f.name);
                    let last = f.words as usize - 1;
                    for (probe, word) in probes(f) {
                        set(format!("{name} {probe}"), at, word);
                        if last > 0 {
                            set(format!("{name}[{last}] {probe}"), at + last, word);
                        }
                    }
                    for k in 1..last {
                        set(format!("{name}[{k}] all bits"), at + k, u32::MAX);
                    }
                    if f.non_decreasing && item > 0 {
                        let before = valid[at - stride];
                        set(format!("{name} repeats"), at, before);
                        set(format!("{name} falls"), at, f32::from_bits(before).next_down().to_bits());
                    }
                }
            }
            if let Some(offset) = l.offset {
                let (at, after) = (self.word(offset), valid[self.word(offset)]);
                set(format!("{shape}: {offset} inside the fixed fields"), at, after - 1);
                set(format!("{shape}: {offset} one word late"), at, after + 1);
                // Times 4 this is the right byte position modulo 2^32.
                set(format!("{shape}: {offset} wraps"), at, after | 1 << 30);
                let mut gap = valid.clone();
                gap[at] += 3;
                gap.splice(after as usize..after as usize, [7, 8, 9]);
                out.push((format!("{shape}: {offset} after other data"), gap));
            }
            let (min, max) = self.count_bounds(l.count);
            out.push((format!("{shape}: fewest {}s", l.name), self.with_items(min)));
            out.push((format!("{shape}: most {}s", l.name), self.with_items(max)));
            out.push((format!("{shape}: too many {}s", l.name), self.with_items(max + 1)));
            if min > 0 {
                out.push((format!("{shape}: too few {}s", l.name), self.with_items(min - 1)));
            }
        }
        if let FlatRecordTail::Str(s) = &self.shape.tail {
            for (name, text) in texts(s.max_bytes as usize, s.policy) {
                out.push((format!("{shape}: {name}"), self.with_text(&text)));
            }
            let len = self.start() + flat_record_words(self.shape.fields);
            for text in ["a", "ab", "abc"] {
                for byte in text.len()..4 {
                    let mut words = self.with_text(text.as_bytes());
                    words[len + 1] |= 1 << (byte * 8);
                    out.push((format!("{shape}: padding byte {byte} of `{text}` set"), words));
                }
            }
            // A wrong length within the same word: the rest is no padding.
            for short in 0..4 {
                let mut words = self.with_text(b"abcd");
                words[len] = short;
                out.push((format!("{shape}: 4 bytes said to be {short}"), words));
            }
            for (name, word) in [("one word short", 9), ("2^31", 1 << 31), ("2^32-1", u32::MAX)] {
                let mut words = self.with_text(b"abcd");
                words[len] = word;
                out.push((format!("{shape}: length {name}"), words));
            }
        }
        for words in 0..valid.len() {
            out.push((format!("{shape}: first {words} words"), valid[..words].to_vec()));
        }
        let mut long = valid;
        long.push(0);
        out.push((format!("{shape}: trailing word"), long));
        out
    }
}

/// Every vector of `samples`, with the Rust reader's verdicts.
pub fn flat_record_vectors(samples: &FlatRecordSamples) -> Result<Vec<FlatRecordVector>, CodegenError> {
    vectors_of(&Record::new(samples.desc)?, samples)
}

fn vectors_of(r: &Record, samples: &FlatRecordSamples) -> Result<Vec<FlatRecordVector>, CodegenError> {
    let desc = samples.desc;
    let rules = &desc.rules();
    let mut inputs: Vec<(String, Vec<u32>)> =
        samples.payloads.iter().map(|(name, words)| (format!("payload: {name}"), words.clone())).collect();
    if let Some((name, _)) = inputs.iter().find(|(_, words)| read(r, rules, words).is_none()) {
        return Err(CodegenError::validation(format!("`{}` rejects its own {name}", desc.kind_name)));
    }
    for (name, words, values) in &samples.literals {
        let got = read(r, rules, words);
        if got != *values {
            let kind = desc.kind_name;
            return Err(CodegenError::validation(format!("`{kind}` literal: {name} reads {got:x?}, not {values:x?}")));
        }
        inputs.push((format!("literal: {name}"), words.clone()));
    }
    if let Some(h) = &desc.header {
        let used: Vec<u32> = desc.shapes.iter().map(|s| s.tag).collect();
        for tag in (0..1u32 << h.tag_bits.min(16)).filter(|t| !used.contains(t)).take(2) {
            let mut words = Builder { desc, shape: &desc.shapes[0] }.valid();
            words[0] = tag;
            inputs.push((format!("unknown tag {tag}"), words));
        }
    }
    for shape in desc.shapes {
        inputs.extend(Builder { desc, shape }.inputs());
    }
    let mut out: Vec<FlatRecordVector> = inputs
        .into_iter()
        .map(|(name, words)| FlatRecordVector { name, bytes: le_bytes(&words), values: read(r, rules, &words) })
        .collect();
    for shape in desc.shapes {
        let whole = le_bytes(&Builder { desc, shape }.valid());
        for cut in 1..4 {
            let short = whole[..whole.len() - cut].to_vec();
            let long = [&whole[..], &[0; 3][..cut]].concat();
            for (name, bytes) in [("short", short), ("long", long)] {
                out.push(FlatRecordVector { name: format!("{}: {cut} bytes too {name}", shape.name), bytes, values: None });
            }
        }
    }
    Ok(out)
}

struct RecordVectors<'a> {
    r: &'a Record,
    lines: Vec<String>,
}

macro_rules! vector_templates {
    ($($name:ident: $path:literal;)*) => {$(
        #[derive(Template)]
        #[template(path = $path, escape = "none")]
        struct $name<'a> {
            records: &'a [RecordVectors<'a>],
        }
    )*};
}

vector_templates! {
    CxxVectors: "c/flat_record_vectors.hpp";
    JavaVectors: "java/FlatRecordVectors.java";
    DartVectors: "dart/flat_record_vectors.dart";
    SwiftVectors: "swift/FlatRecordVectors.swift";
    TsVectors: "ts/flat_record_vectors.ts";
}

impl Field {
    /// Dart / TypeScript / Java helper that turns this field's value into its word.
    fn word_fn(&self) -> &'static str {
        if self.flag { "flag" } else if self.is_float() { "f32" } else { "u32" }
    }

    /// Swift suffix that turns this field's value into its word.
    fn swift_word(&self) -> &'static str {
        match self.swift_type() {
            "Bool" => " ? 1 : 0",
            "Float" => ".bitPattern",
            "Rgba" => ".packed",
            _ => "",
        }
    }
}

/// The vector files of the five host suites.
pub fn generate_flat_record_vector_files(
    samples: &[FlatRecordSamples],
) -> Result<Vec<GeneratedFile>, CodegenError> {
    let models: Vec<Record> = samples.iter().map(|s| Record::new(s.desc)).collect::<Result<_, _>>()?;
    let mut records = Vec::with_capacity(models.len());
    for (r, s) in models.iter().zip(samples) {
        let lines = vectors_of(r, s)?.iter().map(FlatRecordVector::line).collect();
        records.push(RecordVectors { r, lines });
    }
    let records = records.as_slice();
    const CAP: usize = 256 * 1024;
    Ok(vec![
        render_with_cap(&CxxVectors { records }, format!("{CXX}/tests/flat_record_vectors.generated.hpp"), CAP)?,
        render_with_cap(
            &JavaVectors { records },
            format!("{JAVA}/test/java/io/github/nativeview/host/generated/FlatRecordVectors.java"),
            CAP,
        )?,
        render_with_cap(&DartVectors { records }, format!("{DART}/test/src/flat_record_vectors.generated.dart"), CAP)?,
        render_with_cap(
            &SwiftVectors { records },
            format!("{SWIFT}/Tests/NativeViewHostTests/FlatRecordVectors.generated.swift"),
            CAP,
        )?,
        render_with_cap(&TsVectors { records }, format!("{TS}/test/flat_record_vectors.generated.ts"), CAP)?,
    ])
}
