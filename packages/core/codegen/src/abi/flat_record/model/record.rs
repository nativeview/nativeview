//! Validated flat record model and shape builder for [`FlatRecordDesc`].

use std::collections::BTreeSet;

use nativeview_codec::{
    FLAT_RECORD_MAX_SLOTS, FlatRecordDesc, FlatRecordShape, FlatRecordTail, flat_record_words,
};
use nativeview_hash::Key64;

use crate::abi::flat_op::names::{is_pascal_ident, is_reserved_name, is_snake_ident};
use crate::abi::model::U64Split;
use crate::abi::spell;
use crate::error::CodegenError;

use super::super::validate::{claim, fields, header, list, string, word_slices};
use super::{Field, Header, List, Str, WordSlices};

/// Members every generated view has besides its fields.
const VIEW_MEMBERS: &[&str] = &[
    "bytes", "buf", "data", "decode", "encode", "equals", "header", "items", "retained", "size",
    "tag", "at", "count",
];

/// One variant.
#[derive(Debug, Clone)]
pub(in crate::abi::flat_record) struct Shape {
    pub(in crate::abi::flat_record) name: &'static str,
    pub(in crate::abi::flat_record) tag: u32,
    pub(in crate::abi::flat_record) fields: Vec<Field>,
    /// Byte offset of the first byte after the fixed fields.
    pub(in crate::abi::flat_record) after: usize,
    pub(in crate::abi::flat_record) has_list: bool,
    pub(in crate::abi::flat_record) has_str: bool,
    pub(in crate::abi::flat_record) has_slices: bool,
}

/// A validated record.
#[derive(Debug, Clone)]
pub(in crate::abi::flat_record) struct Record {
    pub(in crate::abi::flat_record) desc: &'static FlatRecordDesc,
    pub(in crate::abi::flat_record) name: &'static str,
    pub(in crate::abi::flat_record) snake: String,
    pub(in crate::abi::flat_record) camel: String,
    pub(in crate::abi::flat_record) kind_name: &'static str,
    pub(in crate::abi::flat_record) kind: U64Split,
    pub(in crate::abi::flat_record) header: Option<Header>,
    /// The fixed fields of the view: every shape's once, in order of first use, without the list's
    /// offset and the ones only Rust reads.
    pub(in crate::abi::flat_record) fields: Vec<Field>,
    pub(in crate::abi::flat_record) shapes: Vec<Shape>,
    pub(in crate::abi::flat_record) list: Option<List>,
    pub(in crate::abi::flat_record) string: Option<Str>,
    pub(in crate::abi::flat_record) slices: Option<WordSlices>,
    /// Fields without a member that `decode` still reads into locals.
    locals: BTreeSet<&'static str>,
}

impl Record {
    /// Validates `desc` up-front so every target language compiles cleanly.
    pub(in crate::abi::flat_record) fn new(
        desc: &'static FlatRecordDesc,
    ) -> Result<Self, CodegenError> {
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
    pub(in crate::abi::flat_record) fn has_optional_fields(&self) -> bool {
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
