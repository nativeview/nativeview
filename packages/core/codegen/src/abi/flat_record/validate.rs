//! Descriptor validation helpers for flat records (`FlatRecordHeader`, `FlatRecordField`,
//! `FlatRecordList`, `FlatRecordStr`, `FlatRecordWordSlices`).

use std::collections::BTreeSet;

use nativeview_codec::{
    FLAT_RECORD_MAX_SLOTS, FlatOpFieldType, FlatRange, FlatRecordField, FlatRecordHeader,
    FlatRecordList, FlatRecordStr, FlatRecordWordSlices, OutOfRange, flat_record_words,
};

use crate::abi::flat_op::ScalarKind;
use crate::abi::flat_op::names::{
    MAX_SAFE_COUNT, is_pascal_ident, is_reserved_name, is_snake_ident,
};
use crate::abi::spell;

use super::model::{Field, Header, HeaderField, List, Str, WordSlices};

/// Reserves member `name` (compared in lowerCamel, the spelling of four languages).
pub(super) fn claim(members: &mut BTreeSet<String>, name: &str) -> Result<(), String> {
    if members.insert(spell::camel(name)) {
        Ok(())
    } else {
        Err(format!("`{name}` collides with another member of the view"))
    }
}

pub(super) fn ident(name: &str) -> Result<(), String> {
    if !is_snake_ident(name) || is_reserved_name(name) || is_reserved_name(&spell::camel(name)) {
        return Err(format!(
            "`{name}` must match `[a-z][a-z0-9_]*` and avoid reserved words"
        ));
    }
    Ok(())
}

pub(super) fn header(h: &FlatRecordHeader) -> Result<Header, String> {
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
            return Err(format!(
                "header field `{}` does not fit the header word",
                f.name
            ));
        }
        let mask = (1u32 << f.bits) - 1;
        if used & (mask << f.shift) != 0 {
            return Err(format!(
                "header field `{}` overlaps other header bits",
                f.name
            ));
        }
        if f.max > mask {
            return Err(format!(
                "header field `{}` cannot hold its max {}",
                f.name, f.max
            ));
        }
        used |= mask << f.shift;
        fields.push(HeaderField {
            name: f.name,
            camel: spell::camel(f.name),
            shift: f.shift,
            mask,
            max: f.max,
        });
    }
    Ok(Header {
        tag_mask: (1u32 << h.tag_bits) - 1,
        reserved_mask: h.reserved_mask(),
        fields,
    })
}

pub(super) fn fields(
    descs: &'static [FlatRecordField],
    start: usize,
) -> Result<Vec<Field>, String> {
    let mut names = BTreeSet::new();
    let mut at = start;
    let mut out = Vec::with_capacity(descs.len());
    for f in descs {
        ident(f.name)?;
        if !names.insert(spell::camel(f.name)) {
            return Err(format!("duplicate field `{}`", f.name));
        }
        let kind = match f.ty {
            FlatOpFieldType::U32 | FlatOpFieldType::ColorRgba | FlatOpFieldType::F32(_) => {
                ScalarKind::of(f.ty)
            }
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
            return Err(format!(
                "rust_only `{}` must be one U32 word with a range for the hosts to check",
                f.name
            ));
        }
        out.push(Field::new(f, kind, at));
        at += f.words as usize * 4;
    }
    if out
        .iter()
        .filter(|f: &&Field| f.is_checked() && !f.non_decreasing)
        .count()
        > FLAT_RECORD_MAX_SLOTS
    {
        return Err(format!(
            "at most {FLAT_RECORD_MAX_SLOTS} fields in a row can have rules"
        ));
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
        return Err(format!(
            "range {}..={} of `{}` is empty or not exact in its type",
            r.min, r.max, f.name
        ));
    }
    if let ScalarKind::F32(c) = kind
        && !c.check(r.min as f32)
    {
        return Err(format!("range of `{}` contradicts its constraint", f.name));
    }
    Ok(())
}

pub(super) fn list(l: &'static FlatRecordList, fixed: &[Field]) -> Result<List, String> {
    ident(l.name)?;
    if !is_pascal_ident(l.item) {
        return Err(format!(
            "item type `{}` must match `[A-Z][A-Za-z0-9]*`",
            l.item
        ));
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
        _ => {
            return Err(format!(
                "count `{}` needs a range that keeps the list below 2^28 bytes",
                l.count
            ));
        }
    };
    if let Some(name) = l.offset
        && (name == l.count || word(name)?.rejects().is_some())
    {
        return Err(format!(
            "offset `{name}` must be its own field without a range"
        ));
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

pub(super) fn string(s: &FlatRecordStr) -> Result<Str, String> {
    ident(s.name)?;
    if s.max_bytes == 0 || s.max_bytes > MAX_SAFE_COUNT {
        return Err(format!(
            "`{}` max_bytes must be in 1..={MAX_SAFE_COUNT}",
            s.name
        ));
    }
    Ok(Str {
        name: s.name,
        camel: spell::camel(s.name),
        max_bytes: s.max_bytes,
        policy: s.policy.map(|p| p.name()),
    })
}

pub(super) fn word_slices(
    ws: &FlatRecordWordSlices,
    fixed: &[Field],
) -> Result<WordSlices, String> {
    ident(ws.name)?;
    if ws.max_slice_words == 0 || u64::from(ws.max_slice_words) * 4 > u64::from(MAX_SAFE_COUNT) {
        return Err(format!(
            "`{}` max_slice_words must be positive and below 2^28 bytes",
            ws.name
        ));
    }
    let count = fixed
        .iter()
        .find(|f| f.name == ws.count && f.kind == ScalarKind::U32 && !f.flag)
        .ok_or_else(|| format!("word_slices `{}` needs a U32 field `{}`", ws.name, ws.count))?;
    let max = match count.rejects() {
        Some(r)
            if (r.max as u64).saturating_mul(4 + u64::from(ws.max_slice_words) * 4)
                <= u64::from(MAX_SAFE_COUNT) =>
        {
            r.max as u32
        }
        _ => {
            return Err(format!(
                "count `{}` needs a range that keeps the word slices below 2^28 bytes",
                ws.count
            ));
        }
    };
    Ok(WordSlices {
        name: ws.name,
        camel: spell::camel(ws.name),
        pascal: spell::pascal(ws.name),
        count: count.clone(),
        max,
        max_slice_words: ws.max_slice_words,
    })
}
