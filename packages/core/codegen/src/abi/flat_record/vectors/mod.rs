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

mod builder;

use std::fmt::Write as _;

use askama::Template;
use nativeview_codec::{FlatRecordDesc, FlatRecordRules, FlatRecordTail, flat_record_words};

use super::model::{Field, Record};
use builder::Builder;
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
        let values = self
            .values
            .as_ref()
            .map_or_else(|| "reject".to_owned(), |v| blob(&le_bytes(v)));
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
        Some((unit, n)) => (
            &bytes[..bytes.len() - unit * n],
            Some((&bytes[bytes.len() - unit..], n)),
        ),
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
    let builder = Builder {
        desc: r.desc,
        shape,
    };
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
        let items = l
            .offset
            .map_or(after, |offset| words[builder.word(offset)] as usize);
        for item in words[items..].chunks_exact(flat_record_words(l.fields)) {
            let mut at = 0;
            for f in l.fields {
                out.extend(
                    item[at..at + f.words as usize]
                        .iter()
                        .map(|w| f.read_word(*w)),
                );
                at += f.words as usize;
            }
        }
    }
    if let FlatRecordTail::WordSlices(ws) = &shape.tail {
        let count = words[builder.word(ws.count)] as usize;
        let mut prev = after + count;
        for i in 0..count {
            let end = words[after + i] as usize;
            out.push((end - prev) as u32);
            out.extend_from_slice(&words[prev..end]);
            prev = end;
        }
    }
    Some(out)
}

/// Every vector of `samples`, with the Rust reader's verdicts.
pub fn flat_record_vectors(
    samples: &FlatRecordSamples,
) -> Result<Vec<FlatRecordVector>, CodegenError> {
    vectors_of(&Record::new(samples.desc)?, samples)
}

fn vectors_of(
    r: &Record,
    samples: &FlatRecordSamples,
) -> Result<Vec<FlatRecordVector>, CodegenError> {
    let desc = samples.desc;
    let rules = &desc.rules();
    let mut inputs: Vec<(String, Vec<u32>)> = samples
        .payloads
        .iter()
        .map(|(name, words)| (format!("payload: {name}"), words.clone()))
        .collect();
    if let Some((name, _)) = inputs
        .iter()
        .find(|(_, words)| read(r, rules, words).is_none())
    {
        return Err(CodegenError::validation(format!(
            "`{}` rejects its own {name}",
            desc.kind_name
        )));
    }
    for (name, words, values) in &samples.literals {
        let got = read(r, rules, words);
        if got != *values {
            let kind = desc.kind_name;
            return Err(CodegenError::validation(format!(
                "`{kind}` literal: {name} reads {got:x?}, not {values:x?}"
            )));
        }
        inputs.push((format!("literal: {name}"), words.clone()));
    }
    if let Some(h) = &desc.header {
        let used: Vec<u32> = desc.shapes.iter().map(|s| s.tag).collect();
        for tag in (0..1u32 << h.tag_bits.min(16))
            .filter(|t| !used.contains(t))
            .take(2)
        {
            let mut words = Builder {
                desc,
                shape: &desc.shapes[0],
            }
            .valid();
            words[0] = tag;
            inputs.push((format!("unknown tag {tag}"), words));
        }
    }
    for shape in desc.shapes {
        inputs.extend(Builder { desc, shape }.inputs());
    }
    let mut out: Vec<FlatRecordVector> = inputs
        .into_iter()
        .map(|(name, words)| FlatRecordVector {
            name,
            bytes: le_bytes(&words),
            values: read(r, rules, &words),
        })
        .collect();
    for shape in desc.shapes {
        let whole = le_bytes(&Builder { desc, shape }.valid());
        for cut in 1..4 {
            let short = whole[..whole.len() - cut].to_vec();
            let long = [&whole[..], &[0; 3][..cut]].concat();
            for (name, bytes) in [("short", short), ("long", long)] {
                out.push(FlatRecordVector {
                    name: format!("{}: {cut} bytes too {name}", shape.name),
                    bytes,
                    values: None,
                });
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
        if self.flag {
            "flag"
        } else if self.is_float() {
            "f32"
        } else {
            "u32"
        }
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
    let models: Vec<Record> = samples
        .iter()
        .map(|s| Record::new(s.desc))
        .collect::<Result<_, _>>()?;
    let mut records = Vec::with_capacity(models.len());
    for (r, s) in models.iter().zip(samples) {
        let lines = vectors_of(r, s)?
            .iter()
            .map(FlatRecordVector::line)
            .collect();
        records.push(RecordVectors { r, lines });
    }
    let records = records.as_slice();
    const CAP: usize = 256 * 1024;
    Ok(vec![
        render_with_cap(
            &CxxVectors { records },
            format!("{CXX}/tests/flat_record_vectors.generated.hpp"),
            CAP,
        )?,
        render_with_cap(
            &JavaVectors { records },
            format!("{JAVA}/test/java/io/github/nativeview/host/generated/FlatRecordVectors.java"),
            CAP,
        )?,
        render_with_cap(
            &DartVectors { records },
            format!("{DART}/test/src/flat_record_vectors.generated.dart"),
            CAP,
        )?,
        render_with_cap(
            &SwiftVectors { records },
            format!("{SWIFT}/Tests/NativeViewHostTests/FlatRecordVectors.generated.swift"),
            CAP,
        )?,
        render_with_cap(
            &TsVectors { records },
            format!("{TS}/test/flat_record_vectors.generated.ts"),
            CAP,
        )?,
    ])
}
