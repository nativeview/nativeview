//! Validation of a [`FlatRecordDesc`] and the view model its templates render.

use std::collections::BTreeSet;

use nativeview_codec::{
    FLAT_RECORD_MAX_SLOTS, FlatOpFieldType, FlatRange, FlatRecordDesc, FlatRecordField,
    FlatRecordHeader, FlatRecordList, FlatRecordShape, FlatRecordStr, FlatRecordTail,
    OutOfRange, flat_record_words,
};
use nativeview_hash::Key64;

use crate::abi::flat_op::ScalarKind;
use crate::abi::flat_op::names::{
    MAX_SAFE_COUNT, is_pascal_ident, is_reserved_name, is_snake_ident,
};
use crate::abi::model::U64Split;
use crate::abi::spell;
use crate::abi::top_layer_vectors::F;
use crate::error::CodegenError;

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

pub(super) const CXX: Lang =
    Lang { not_finite: "!std::isfinite({})", float: F::c, uint: "u", signed_words: false };
pub(super) const JAVA: Lang =
    Lang { not_finite: "!Float.isFinite({})", float: F::java, uint: "", signed_words: true };
pub(super) const DART: Lang =
    Lang { not_finite: "!{}.isFinite", float: F::dart, uint: "", signed_words: false };
pub(super) const SWIFT: Lang =
    Lang { not_finite: "!{}.isFinite", float: F::swift, uint: "", signed_words: false };
pub(super) const TS: Lang =
    Lang { not_finite: "!Number.isFinite({})", float: F::ts, uint: "", signed_words: false };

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
    fn new(f: &FlatRecordField, kind: ScalarKind, at: usize) -> Self {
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

    fn rejects(&self) -> Option<FlatRange> {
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
                if self.is_float() { (lang.float)(&F(v as f32)) } else { format!("{}{}", v as u32, lang.uint) }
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
                let (min, max) = ((lang.float)(&F(r.min as f32)), (lang.float)(&F(r.max as f32)));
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
        if self.flag { "false" } else if self.is_float() { "0.0f" } else { "0u" }
    }

    pub(super) fn java_type(&self) -> &'static str {
        if self.flag { "boolean" } else { self.kind.java_type() }
    }

    pub(super) fn java_zero(&self) -> &'static str {
        if self.flag { "false" } else if self.is_float() { "0f" } else { "0" }
    }

    pub(super) fn dart_type(&self) -> &'static str {
        if self.flag { "bool" } else { self.kind.dart_type() }
    }

    pub(super) fn dart_zero(&self) -> &'static str {
        if self.flag { "false" } else if self.is_float() { "0.0" } else { "0" }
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
        if self.flag { "boolean" } else { self.kind.ts_type() }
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
        self.fields.iter().any(|f| f.is_checked() || f.non_decreasing)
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
    /// Fields without a member that `decode` still reads into locals.
    locals: BTreeSet<&'static str>,
}

impl Record {
    /// Validates `desc` up-front so every target language compiles cleanly.
    pub(super) fn new(desc: &'static FlatRecordDesc) -> Result<Self, CodegenError> {
        Self::build(desc).map_err(|msg| {
            CodegenError::validation(format!("flat record `{}`: {msg}", desc.name))
        })
    }

    fn build(desc: &'static FlatRecordDesc) -> Result<Self, String> {
        let snake = spell::snake(desc.name);
        if !is_pascal_ident(desc.name) || is_reserved_name(&snake) {
            return Err("name must match `[A-Z][A-Za-z0-9]*` and avoid reserved words".into());
        }
        if desc.kind_name.is_empty() || !desc.kind_name.split('.').all(is_snake_ident) {
            return Err(format!("kind_name `{}` must be dot-separated snake_case", desc.kind_name));
        }
        let header = desc.header.as_ref().map(header).transpose()?;
        match (&header, desc.shapes) {
            (_, []) => return Err("must declare at least one shape".into()),
            (None, [only]) if only.tag == 0 => {}
            (None, _) => return Err("a record without header has exactly one shape, with tag 0".into()),
            (Some(h), shapes) => {
                let mut tags = BTreeSet::new();
                for s in shapes {
                    if s.tag & !h.tag_mask != 0 {
                        return Err(format!("tag {} of `{}` does not fit the header", s.tag, s.name));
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
            locals: BTreeSet::new(),
        };
        let mut shape_names = BTreeSet::new();
        for shape in desc.shapes {
            if !is_pascal_ident(shape.name) || !shape_names.insert(shape.name) {
                return Err(format!("shape `{}` must be a unique `[A-Z][A-Za-z0-9]*` name", shape.name));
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
            && self.list.as_ref().is_some_and(|l| l.offset.is_none() && l.arrays().next().is_none());
        if encodable { Ok(()) } else { Err("host_encoder needs a record that is its count and scalar items".into()) }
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
            return Err(format!("`{}`: only list items can hold arrays or ordered fields", f.name));
        }
        if let FlatRecordTail::List(l) = &shape.tail
            && let Some(f) = fixed.iter().find(|f| f.rust_only && (f.name == l.count || Some(f.name) == l.offset))
        {
            return Err(format!("`{}` places the list, so the hosts read it", f.name));
        }
        let mut offset_name = None;
        match &shape.tail {
            FlatRecordTail::None => {}
            FlatRecordTail::List(l) => {
                let l = list(l, &fixed)?;
                offset_name = l.offset;
                match &self.list {
                    None => {
                        claim(members, l.name)?;
                        self.list = Some(l);
                    }
                    Some(prev) if same_list(prev, &l) => {}
                    Some(_) => return Err("every list of a record must have the same items and bounds".into()),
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
                    Some(_) => return Err("every string of a record must have the same name and rules".into()),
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
                Some(_) => return Err(format!("`{}` has another type in an earlier shape", f.name)),
            }
        }
        self.shapes.push(Shape {
            name: shape.name,
            tag: shape.tag,
            after: start + flat_record_words(shape.fields) * 4,
            fields: fixed,
            has_list: matches!(shape.tail, FlatRecordTail::List(_)),
            has_str: matches!(shape.tail, FlatRecordTail::Str(_)),
        });
        Ok(())
    }
}

/// The lists of two shapes differ only in where their count is.
fn same_list(a: &List, b: &List) -> bool {
    let unplaced = |l: &List| List { count: Field { at: 0, ..l.count.clone() }, ..l.clone() };
    unplaced(a) == unplaced(b)
}

/// Reserves member `name` (compared in lowerCamel, the spelling of four languages).
fn claim(members: &mut BTreeSet<String>, name: &str) -> Result<(), String> {
    if members.insert(spell::camel(name)) {
        Ok(())
    } else {
        Err(format!("`{name}` collides with another member of the view"))
    }
}

fn ident(name: &str) -> Result<(), String> {
    if !is_snake_ident(name) || is_reserved_name(name) || is_reserved_name(&spell::camel(name)) {
        return Err(format!("`{name}` must match `[a-z][a-z0-9_]*` and avoid reserved words"));
    }
    Ok(())
}

fn header(h: &FlatRecordHeader) -> Result<Header, String> {
    if h.tag_bits == 0 || h.tag_bits > 31 {
        return Err("header tag_bits must be in 1..=31".into());
    }
    if h.fields.len() > FLAT_RECORD_MAX_SLOTS {
        return Err(format!("at most {FLAT_RECORD_MAX_SLOTS} header fields"));
    }
    let mut used = (1u32 << h.tag_bits) - 1;
    let mut fields = Vec::new();
    for f in h.fields {
        ident(f.name)?;
        if f.bits == 0 || f.bits > 31 || f.shift > 31 || f.shift + f.bits > 32 {
            return Err(format!("header field `{}` does not fit the header word", f.name));
        }
        let mask = (1u32 << f.bits) - 1;
        if used & (mask << f.shift) != 0 {
            return Err(format!("header field `{}` overlaps other header bits", f.name));
        }
        if f.max > mask {
            return Err(format!("header field `{}` cannot hold its max {}", f.name, f.max));
        }
        used |= mask << f.shift;
        fields.push(HeaderField { name: f.name, camel: spell::camel(f.name), shift: f.shift, mask, max: f.max });
    }
    Ok(Header { tag_mask: (1u32 << h.tag_bits) - 1, reserved_mask: h.reserved_mask(), fields })
}

fn fields(descs: &'static [FlatRecordField], start: usize) -> Result<Vec<Field>, String> {
    let mut names = BTreeSet::new();
    let mut at = start;
    let mut out = Vec::with_capacity(descs.len());
    for f in descs {
        ident(f.name)?;
        if !names.insert(spell::camel(f.name)) {
            return Err(format!("duplicate field `{}`", f.name));
        }
        let kind = match f.ty {
            FlatOpFieldType::U32 | FlatOpFieldType::ColorRgba | FlatOpFieldType::F32(_) => ScalarKind::of(f.ty),
            _ => None,
        };
        let Some(kind) = kind else {
            return Err(format!("`{}` must be U32, ColorRgba or F32", f.name));
        };
        if f.words == 0 || f.words > 1024 {
            return Err(format!("`{}` must span 1..=1024 words", f.name));
        }
        if f.flag && (kind != ScalarKind::U32 || f.words != 1) {
            return Err(format!("flag `{}` must be one U32 word", f.name));
        }
        if f.non_decreasing && (!kind.is_float() || f.words != 1) {
            return Err(format!("ordered field `{}` must be one F32 word", f.name));
        }
        if f.non_decreasing && f.range.is_some_and(|r| r.outside == OutOfRange::Clamp) {
            // It would be unclear whether the raw or the clamped values are ordered.
            return Err(format!("ordered field `{}` cannot be clamped", f.name));
        }
        if let Some(r) = f.range {
            range(f, kind, r)?;
        }
        if f.rust_only && (kind != ScalarKind::U32 || f.words != 1 || f.range.is_none()) {
            return Err(format!("rust_only `{}` must be one U32 word with a range for the hosts to check", f.name));
        }
        out.push(Field::new(f, kind, at));
        at += f.words as usize * 4;
    }
    if out.iter().filter(|f: &&Field| f.is_checked() && !f.non_decreasing).count() > FLAT_RECORD_MAX_SLOTS {
        return Err(format!("at most {FLAT_RECORD_MAX_SLOTS} fields in a row can have rules"));
    }
    Ok(out)
}

fn range(f: &FlatRecordField, kind: ScalarKind, r: FlatRange) -> Result<(), String> {
    let exact = match kind {
        ScalarKind::ColorRgba => return Err(format!("color `{}` cannot have a range", f.name)),
        ScalarKind::U32 if r.outside == OutOfRange::Clamp => {
            return Err(format!("`{}`: only F32 fields can be clamped", f.name));
        }
        // `int` in Java: a larger bound would compare as negative.
        ScalarKind::U32 => |v: f64| v >= 0.0 && v <= f64::from(i32::MAX) && v.fract() == 0.0,
        ScalarKind::F32(_) => |v: f64| v.is_finite() && f64::from(v as f32) == v,
    };
    if !(r.min <= r.max && exact(r.min) && exact(r.max)) {
        return Err(format!("range {}..={} of `{}` is empty or not exact in its type", r.min, r.max, f.name));
    }
    if let ScalarKind::F32(c) = kind
        && !c.check(r.min as f32)
    {
        return Err(format!("range of `{}` contradicts its constraint", f.name));
    }
    Ok(())
}

fn list(l: &'static FlatRecordList, fixed: &[Field]) -> Result<List, String> {
    ident(l.name)?;
    if !is_pascal_ident(l.item) {
        return Err(format!("item type `{}` must match `[A-Z][A-Za-z0-9]*`", l.item));
    }
    if l.fields.is_empty() {
        return Err(format!("items of `{}` must have a field", l.name));
    }
    let word = |name: &str| {
        fixed
            .iter()
            .find(|f| f.name == name && f.kind == ScalarKind::U32 && !f.flag)
            .ok_or_else(|| format!("list `{}` needs a U32 field `{name}`", l.name))
    };
    let count = word(l.count)?;
    let stride = flat_record_words(l.fields) * 4;
    let max = match count.rejects() {
        Some(r) if r.max as u64 * stride as u64 <= u64::from(MAX_SAFE_COUNT) => r.max as u32,
        _ => return Err(format!("count `{}` needs a range that keeps the list below 2^28 bytes", l.count)),
    };
    if let Some(name) = l.offset
        && (name == l.count || word(name)?.rejects().is_some())
    {
        return Err(format!("offset `{name}` must be its own field without a range"));
    }
    let list_fields = fields(l.fields, 0)?;
    if let Some(f) = list_fields.iter().find(|f| f.rust_only) {
        return Err(format!("`{}`: only fixed fields can be rust_only", f.name));
    }
    if list_fields.iter().filter(|f| f.non_decreasing).count() > 1 {
        return Err(format!("items of `{}` can have one ordered field", l.name));
    }
    Ok(List {
        name: l.name,
        camel: spell::camel(l.name),
        pascal: spell::pascal(l.name),
        item: l.item,
        count: count.clone(),
        offset: l.offset,
        max,
        stride,
        fields: list_fields,
    })
}

fn string(s: &FlatRecordStr) -> Result<Str, String> {
    ident(s.name)?;
    if s.max_bytes == 0 || s.max_bytes > MAX_SAFE_COUNT {
        return Err(format!("`{}` max_bytes must be in 1..={MAX_SAFE_COUNT}", s.name));
    }
    Ok(Str {
        name: s.name,
        camel: spell::camel(s.name),
        max_bytes: s.max_bytes,
        policy: s.policy.map(|p| p.name()),
    })
}
