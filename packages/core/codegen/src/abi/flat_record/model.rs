//! Validation of a [`FlatRecordDesc`] and the view model its templates render.

use std::collections::BTreeSet;

use nativeview_codec::{
    FLAT_RECORD_MAX_SLOTS, FlatRange, FlatRecordDesc, FlatRecordField, FlatRecordShape,
    FlatRecordTail, OutOfRange, flat_record_words,
};
use nativeview_hash::Key64;

use crate::abi::flat_op::ScalarKind;
use crate::abi::flat_op::names::{is_pascal_ident, is_reserved_name, is_snake_ident};
use crate::abi::model::U64Split;
use crate::abi::spell;
use crate::abi::top_layer_vectors::F;
use crate::error::CodegenError;

use super::validate::{claim, fields, header, list, string, word_slices};

/// Members every generated view has besides its fields.
const VIEW_MEMBERS: &[&str] = &[
    "bytes", "buf", "data", "decode", "encode", "equals", "header", "items", "retained", "size",
    "tag", "at", "count",
];

/// How a language spells the pieces of a value check.
#[derive(Clone, Copy)]
pub(super) struct Lang {
    /// "is not finite" of `{}`.
    not_finite: &'static str,
    float: fn(&F) -> String,
    /// Suffix of an unsigned integer literal.
    uint: &'static str,
    /// The language reads a word as a signed `int`: a lower bound of `0` still has to be checked.
    signed_words: bool,
}

pub(super) const CXX: Lang = Lang {
    not_finite: "!std::isfinite({})",
    float: F::c,
    uint: "u",
    signed_words: false,
};
pub(super) const JAVA: Lang = Lang {
    not_finite: "!Float.isFinite({})",
    float: F::java,
    uint: "",
    signed_words: true,
};
pub(super) const DART: Lang = Lang {
    not_finite: "!{}.isFinite",
    float: F::dart,
    uint: "",
    signed_words: false,
};
pub(super) const SWIFT: Lang = Lang {
    not_finite: "!{}.isFinite",
    float: F::swift,
    uint: "",
    signed_words: false,
};
pub(super) const TS: Lang = Lang {
    not_finite: "!Number.isFinite({})",
    float: F::ts,
    uint: "",
    signed_words: false,
};

/// One field as the templates see it.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Field {
    pub(super) name: &'static str,
    pub(super) camel: String,
    pub(super) pascal: String,
    pub(super) kind: ScalarKind,
    pub(super) words: u32,
    pub(super) flag: bool,
    pub(super) non_decreasing: bool,
    pub(super) rust_only: bool,
    range: Option<FlatRange>,
    /// Byte offset from the start of the record (fixed fields) or of the item.
    pub(super) at: usize,
}

impl Field {
    pub(super) fn new(f: &FlatRecordField, kind: ScalarKind, at: usize) -> Self {
        Self {
            name: f.name,
            camel: spell::camel(f.name),
            pascal: spell::pascal(f.name),
            kind,
            words: f.words,
            flag: f.flag,
            non_decreasing: f.non_decreasing,
            rust_only: f.rust_only,
            range: f.range,
            at,
        }
    }

    pub(super) fn is_float(&self) -> bool {
        self.kind.is_float()
    }

    pub(super) fn is_array(&self) -> bool {
        self.words > 1
    }

    /// Whether any value of the wire type is rejected.
    pub(super) fn is_checked(&self) -> bool {
        self.is_float() || self.rejects().is_some()
    }

    pub(super) fn rejects(&self) -> Option<FlatRange> {
        self.range.filter(|r| r.outside == OutOfRange::Reject)
    }

    /// The condition under which `var` is malformed (only for [`Self::is_checked`] fields).
    pub(super) fn bad(&self, lang: &Lang, var: &str) -> String {
        let mut out = Vec::new();
        let zero = (lang.float)(&F(0.0));
        if self.is_float() {
            out.push(lang.not_finite.replace("{}", var));
        }
        if self.kind.rejects_negative() {
            out.push(format!("{var} < {zero}"));
        } else if self.kind.rejects_non_positive() {
            out.push(format!("{var} <= {zero}"));
        }
        if let Some(r) = self.rejects() {
            let lit = |v: f64| {
                if self.is_float() {
                    (lang.float)(&F(v as f32))
                } else {
                    format!("{}{}", v as u32, lang.uint)
                }
            };
            if self.is_float() || r.min > 0.0 || lang.signed_words {
                out.push(format!("{var} < {}", lit(r.min)));
            }
            out.push(format!("{var} > {}", lit(r.max)));
        }
        out.dedup();
        out.join(" || ")
    }

    pub(super) fn is_clamped(&self) -> bool {
        self.range.is_some_and(|r| r.outside == OutOfRange::Clamp)
    }

    /// `var` or its nearest bound (`-0.0` stays `-0.0`, like the Rust reader's comparison).
    pub(super) fn clamp(&self, lang: &Lang, var: &str) -> String {
        match self.range {
            Some(r) if self.is_clamped() => {
                let (min, max) = (
                    (lang.float)(&F(r.min as f32)),
                    (lang.float)(&F(r.max as f32)),
                );
                format!("{var} < {min} ? {min} : {var} > {max} ? {max} : {var}")
            }
            _ => var.to_owned(),
        }
    }

    pub(super) fn cxx_type(&self) -> &'static str {
        match self.kind {
            _ if self.flag => "bool",
            ScalarKind::F32(_) => "float",
            ScalarKind::U32 | ScalarKind::ColorRgba => "uint32_t",
        }
    }

    pub(super) fn cxx_zero(&self) -> &'static str {
        if self.flag {
            "false"
        } else if self.is_float() {
            "0.0f"
        } else {
            "0u"
        }
    }

    pub(super) fn java_type(&self) -> &'static str {
        if self.flag {
            "boolean"
        } else {
            self.kind.java_type()
        }
    }

    pub(super) fn java_zero(&self) -> &'static str {
        if self.flag {
            "false"
        } else if self.is_float() {
            "0f"
        } else {
            "0"
        }
    }

    pub(super) fn dart_type(&self) -> &'static str {
        if self.flag {
            "bool"
        } else {
            self.kind.dart_type()
        }
    }

    pub(super) fn dart_zero(&self) -> &'static str {
        if self.flag {
            "false"
        } else if self.is_float() {
            "0.0"
        } else {
            "0"
        }
    }

    pub(super) fn swift_type(&self) -> &'static str {
        match self.kind {
            _ if self.flag => "Bool",
            ScalarKind::ColorRgba => "Rgba",
            _ => self.kind.swift_type(),
        }
    }

    pub(super) fn swift_zero(&self) -> &'static str {
        match self.kind {
            _ if self.flag => "false",
            ScalarKind::ColorRgba => "Rgba(packed: 0)",
            _ => "0",
        }
    }

    pub(super) fn ts_type(&self) -> &'static str {
        if self.flag {
            "boolean"
        } else {
            self.kind.ts_type()
        }
    }

    pub(super) fn ts_zero(&self) -> &'static str {
        if self.flag { "false" } else { "0" }
    }
}

/// An enum packed into the header word.
#[derive(Debug, Clone)]
pub(super) struct HeaderField {
    pub(super) name: &'static str,
    pub(super) camel: String,
    pub(super) shift: u32,
    pub(super) mask: u32,
    pub(super) max: u32,
}

/// The tagged first word.
#[derive(Debug, Clone)]
pub(super) struct Header {
    pub(super) tag_mask: u32,
    pub(super) reserved_mask: u32,
    pub(super) fields: Vec<HeaderField>,
}

impl Header {
    pub(super) fn reserved_hex(&self) -> String {
        format!("0x{:08X}", self.reserved_mask)
    }
}

/// The trailing list.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct List {
    pub(super) name: &'static str,
    pub(super) camel: String,
    pub(super) pascal: String,
    pub(super) item: &'static str,
    pub(super) count: Field,
    pub(super) offset: Option<&'static str>,
    pub(super) max: u32,
    pub(super) stride: usize,
    pub(super) fields: Vec<Field>,
}

impl List {
    pub(super) fn scalars(&self) -> impl Iterator<Item = &Field> {
        self.fields.iter().filter(|f| !f.is_array())
    }

    pub(super) fn arrays(&self) -> impl Iterator<Item = &Field> {
        self.fields.iter().filter(|f| f.is_array())
    }

    pub(super) fn has_check(&self) -> bool {
        self.fields
            .iter()
            .any(|f| f.is_checked() || f.non_decreasing)
    }
}

/// The trailing string.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Str {
    pub(super) name: &'static str,
    pub(super) camel: String,
    pub(super) max_bytes: u32,
    /// `snake_case` name of the content rule.
    pub(super) policy: Option<&'static str>,
}

impl Str {
    pub(super) fn policy_camel(&self) -> String {
        self.policy.map(spell::camel).unwrap_or_default()
    }

    pub(super) fn policy_pascal(&self) -> String {
        self.policy.map(spell::pascal).unwrap_or_default()
    }
}

/// Trailing counted word-slices with monotonic end-word offsets.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct WordSlices {
    pub(super) name: &'static str,
    pub(super) camel: String,
    pub(super) pascal: String,
    pub(super) count: Field,
    pub(super) max: u32,
    pub(super) max_slice_words: u32,
}

/// One variant.
#[derive(Debug, Clone)]
pub(super) struct Shape {
    pub(super) name: &'static str,
    pub(super) tag: u32,
    pub(super) fields: Vec<Field>,
    /// Byte offset of the first byte after the fixed fields.
    pub(super) after: usize,
    pub(super) has_list: bool,
    pub(super) has_str: bool,
    pub(super) has_slices: bool,
}

/// A validated record.
#[derive(Debug, Clone)]
pub(super) struct Record {
    pub(super) desc: &'static FlatRecordDesc,
    pub(super) name: &'static str,
    pub(super) snake: String,
    pub(super) camel: String,
    pub(super) kind_name: &'static str,
    pub(super) kind: U64Split,
    pub(super) header: Option<Header>,
    /// The fixed fields of the view: every shape's once, in order of first use, without the list's
    /// offset and the ones only Rust reads.
    pub(super) fields: Vec<Field>,
    pub(super) shapes: Vec<Shape>,
    pub(super) list: Option<List>,
    pub(super) string: Option<Str>,
    pub(super) slices: Option<WordSlices>,
    /// Fields without a member that `decode` still reads into locals.
    locals: BTreeSet<&'static str>,
}

impl Record {
    /// Validates `desc` up-front so every target language compiles cleanly.
    pub(super) fn new(desc: &'static FlatRecordDesc) -> Result<Self, CodegenError> {
        Self::build(desc)
            .map_err(|msg| CodegenError::validation(format!("flat record `{}`: {msg}", desc.name)))
    }

    fn build(desc: &'static FlatRecordDesc) -> Result<Self, String> {
        let snake = spell::snake(desc.name);
        if !is_pascal_ident(desc.name) || is_reserved_name(&snake) {
            return Err("name must match `[A-Z][A-Za-z0-9]*` and avoid reserved words".into());
        }
        if desc.kind_name.is_empty() || !desc.kind_name.split('.').all(is_snake_ident) {
            return Err(format!(
                "kind_name `{}` must be dot-separated snake_case",
                desc.kind_name
            ));
        }
        let header = desc.header.as_ref().map(header).transpose()?;
        match (&header, desc.shapes) {
            (_, []) => return Err("must declare at least one shape".into()),
            (None, [only]) if only.tag == 0 => {}
            (None, _) => {
                return Err("a record without header has exactly one shape, with tag 0".into());
            }
            (Some(h), shapes) => {
                let mut tags = BTreeSet::new();
                for s in shapes {
                    if s.tag & !h.tag_mask != 0 {
                        return Err(format!(
                            "tag {} of `{}` does not fit the header",
                            s.tag, s.name
                        ));
                    }
                    if !tags.insert(s.tag) {
                        return Err(format!("duplicate tag {} on `{}`", s.tag, s.name));
                    }
                }
            }
        }

        let start = if header.is_some() { 4 } else { 0 };
        let mut members: BTreeSet<String> = VIEW_MEMBERS.iter().map(|m| (*m).to_owned()).collect();
        for f in header.iter().flat_map(|h| &h.fields) {
            claim(&mut members, f.name)?;
        }
        let mut record = Self {
            desc,
            name: desc.name,
            camel: spell::camel(&snake),
            snake,
            kind_name: desc.kind_name,
            kind: U64Split::new(Key64::of(desc.kind_name).0),
            header,
            fields: Vec::new(),
            shapes: Vec::new(),
            list: None,
            string: None,
            slices: None,
            locals: BTreeSet::new(),
        };
        let mut shape_names = BTreeSet::new();
        for shape in desc.shapes {
            if !is_pascal_ident(shape.name) || !shape_names.insert(shape.name) {
                return Err(format!(
                    "shape `{}` must be a unique `[A-Z][A-Za-z0-9]*` name",
                    shape.name
                ));
            }
            record
                .add_shape(shape, start, &mut members)
                .map_err(|e| format!("shape `{}`: {e}", shape.name))?;
        }
        if desc.shapes.len() > FLAT_RECORD_MAX_SLOTS {
            return Err(format!("at most {FLAT_RECORD_MAX_SLOTS} shapes"));
        }
        if desc.host_encoder {
            record.check_host_encoder()?;
        }
        Ok(record)
    }

    /// The host encoders write a count and scalar items, nothing else.
    fn check_host_encoder(&self) -> Result<(), String> {
        let encodable = self.header.is_none()
            && self.shapes[0].fields.len() == 1
            && self
                .list
                .as_ref()
                .is_some_and(|l| l.offset.is_none() && l.arrays().next().is_none());
        if encodable {
            Ok(())
        } else {
            Err("host_encoder needs a record that is its count and scalar items".into())
        }
    }

    /// Whether some shape lacks a field of the view.
    pub(super) fn has_optional_fields(&self) -> bool {
        self.shapes.len() > 1
    }

    fn add_shape(
        &mut self,
        shape: &'static FlatRecordShape,
        start: usize,
        members: &mut BTreeSet<String>,
    ) -> Result<(), String> {
        let fixed = fields(shape.fields, start)?;
        if let Some(f) = fixed.iter().find(|f| f.is_array() || f.non_decreasing) {
            return Err(format!(
                "`{}`: only list items can hold arrays or ordered fields",
                f.name
            ));
        }
        if let FlatRecordTail::List(l) = &shape.tail
            && let Some(f) = fixed
                .iter()
                .find(|f| f.rust_only && (f.name == l.count || Some(f.name) == l.offset))
        {
            return Err(format!(
                "`{}` places the list, so the hosts read it",
                f.name
            ));
        }
        if let FlatRecordTail::WordSlices(ws) = &shape.tail
            && let Some(f) = fixed.iter().find(|f| f.rust_only && f.name == ws.count)
        {
            return Err(format!(
                "`{}` places the word slices, so the hosts read it",
                f.name
            ));
        }
        let mut offset_name = None;
        match &shape.tail {
            FlatRecordTail::None => {}
            FlatRecordTail::List(l) => {
                let l = list(l, &fixed)?;
                offset_name = l.offset;
                if self
                    .slices
                    .as_ref()
                    .is_some_and(|ws| spell::camel(ws.count.name) == spell::camel(l.count.name))
                {
                    return Err(format!(
                        "list count `{}` cannot share its field with word_slices",
                        l.count.name
                    ));
                }
                match &self.list {
                    None => {
                        claim(members, l.name)?;
                        self.list = Some(l);
                    }
                    Some(prev) if same_list(prev, &l) => {}
                    Some(_) => {
                        return Err(
                            "every list of a record must have the same items and bounds".into()
                        );
                    }
                }
            }
            FlatRecordTail::Str(s) => {
                let s = string(s)?;
                match &self.string {
                    None => {
                        claim(members, s.name)?;
                        self.string = Some(s);
                    }
                    Some(prev) if *prev == s => {}
                    Some(_) => {
                        return Err(
                            "every string of a record must have the same name and rules".into()
                        );
                    }
                }
            }
            FlatRecordTail::WordSlices(ws) => {
                let ws = word_slices(ws, &fixed)?;
                if self
                    .list
                    .as_ref()
                    .is_some_and(|l| spell::camel(l.count.name) == spell::camel(ws.count.name))
                {
                    return Err(format!(
                        "word_slices count `{}` cannot share its field with a list",
                        ws.count.name
                    ));
                }
                match &self.slices {
                    None => {
                        claim(members, ws.name)?;
                        self.slices = Some(ws);
                    }
                    Some(prev) if same_slices(prev, &ws) => {}
                    Some(_) => {
                        return Err(
                            "every word_slices of a record must have the same name and bounds"
                                .into(),
                        );
                    }
                }
            }
        }
        for f in &fixed {
            if Some(f.name) == offset_name || f.rust_only {
                // No member, but `decode` has a local of this name in every shape that uses it.
                if self.locals.insert(f.name) {
                    claim(members, f.name)?;
                }
                continue;
            }
            match self.fields.iter().find(|u| u.name == f.name) {
                None => {
                    claim(members, f.name)?;
                    self.fields.push(f.clone());
                }
                Some(u) if u.kind == f.kind && u.flag == f.flag => {}
                Some(_) => {
                    return Err(format!("`{}` has another type in an earlier shape", f.name));
                }
            }
        }
        self.shapes.push(Shape {
            name: shape.name,
            tag: shape.tag,
            after: start + flat_record_words(shape.fields) * 4,
            fields: fixed,
            has_list: matches!(shape.tail, FlatRecordTail::List(_)),
            has_str: matches!(shape.tail, FlatRecordTail::Str(_)),
            has_slices: matches!(shape.tail, FlatRecordTail::WordSlices(_)),
        });
        Ok(())
    }
}

/// The lists of two shapes differ only in where their count is.
fn same_list(a: &List, b: &List) -> bool {
    let unplaced = |l: &List| List {
        count: Field {
            at: 0,
            ..l.count.clone()
        },
        ..l.clone()
    };
    unplaced(a) == unplaced(b)
}

/// The word-slice tails of two shapes differ only in where their count is.
fn same_slices(a: &WordSlices, b: &WordSlices) -> bool {
    let unplaced = |ws: &WordSlices| WordSlices {
        count: Field {
            at: 0,
            ..ws.count.clone()
        },
        ..ws.clone()
    };
    unplaced(a) == unplaced(b)
}
