//! Typed DevTools override value ([`OverrideValue`]), CLI text parsers, and scalar bit encoders.

use nativeview_abi::table::{FieldDesc, FieldKind, OptEncoding};

use super::InspectError;
use crate::id::NodeId;
use crate::value::{GridLine, Length, Rgba, WordValue};

/// Typed input value accepted by [`super::OverrideLedger::apply`] for live DevTools mutation.
#[derive(Debug, Clone, PartialEq)]
pub enum OverrideValue {
    /// Clears an optional field to `None`.
    None,
    /// Boolean value.
    Bool(bool),
    /// Unsigned 32-bit integer.
    U32(u32),
    /// Signed 32-bit integer.
    I32(i32),
    /// 32-bit float.
    F32(f32),
    /// Unsigned 64-bit integer.
    U64(u64),
    /// Signed 64-bit integer.
    I64(i64),
    /// 64-bit float.
    F64(f64),
    /// RGBA8888 color.
    Color(Rgba),
    /// Tagged CSS/Flexbox length.
    Length(Length),
    /// Packed CSS Grid line placement.
    GridLine(GridLine),
    /// Enum variant by raw discriminant.
    EnumRaw(u32),
    /// Enum variant or flag expression by name (case-insensitive; flags joined by `|`).
    EnumName(String),
    /// Raw bitflag mask.
    FlagsRaw(u32),
    /// UTF-8 string value.
    Str(String),
    /// Node handle.
    Node(NodeId),
}

impl OverrideValue {
    /// Parses a CLI/DevTools text input into a typed [`OverrideValue`] matching `field`.
    pub fn parse_for_field(field: &FieldDesc, raw: &str) -> Result<Self, InspectError> {
        let s = raw.trim();
        if field.opt_encoding != OptEncoding::Required
            && (s.eq_ignore_ascii_case("none") || s.eq_ignore_ascii_case("unset"))
            && field.kind != FieldKind::Str
        {
            return Ok(Self::None);
        }

        if let Some(vs) = field.values {
            if vs.flags {
                if s == "0" || s.eq_ignore_ascii_case("empty") {
                    return Ok(Self::FlagsRaw(0));
                }
                if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
                    let v = u32::from_str_radix(hex, 16).map_err(|e| InspectError::ParseError {
                        field: field.name,
                        detail: e.to_string(),
                    })?;
                    return Ok(Self::FlagsRaw(v));
                }
                return Ok(Self::EnumName(s.to_owned()));
            }
            if field.kind == FieldKind::Enum || field.kind == FieldKind::U32 {
                if let Ok(v) = s.parse::<u32>() {
                    return Ok(Self::EnumRaw(v));
                }
                return Ok(Self::EnumName(s.to_owned()));
            }
        }

        match field.kind {
            FieldKind::Bool => parse_bool(field.name, s),
            FieldKind::U32 => s
                .parse::<u32>()
                .map(Self::U32)
                .map_err(|e| InspectError::ParseError { field: field.name, detail: e.to_string() }),
            FieldKind::I32 => s
                .parse::<i32>()
                .map(Self::I32)
                .map_err(|e| InspectError::ParseError { field: field.name, detail: e.to_string() }),
            FieldKind::F32 => s
                .parse::<f32>()
                .map(Self::F32)
                .map_err(|e| InspectError::ParseError { field: field.name, detail: e.to_string() }),
            FieldKind::U64 => s
                .parse::<u64>()
                .map(Self::U64)
                .map_err(|e| InspectError::ParseError { field: field.name, detail: e.to_string() }),
            FieldKind::I64 => s
                .parse::<i64>()
                .map(Self::I64)
                .map_err(|e| InspectError::ParseError { field: field.name, detail: e.to_string() }),
            FieldKind::F64 => s
                .parse::<f64>()
                .map(Self::F64)
                .map_err(|e| InspectError::ParseError { field: field.name, detail: e.to_string() }),
            FieldKind::Color => parse_color(s).map(Self::Color).ok_or_else(|| {
                InspectError::ParseError {
                    field: field.name,
                    detail: format!("expected #rgb/#rrggbb/#rrggbbaa or transparent, got `{s}`"),
                }
            }),
            FieldKind::Length => parse_length(s).map(Self::Length).ok_or_else(|| {
                InspectError::ParseError {
                    field: field.name,
                    detail: format!("expected auto, <n>px, <n>%, or <n>cqw/cqh/cqi/cqb, got `{s}`"),
                }
            }),
            FieldKind::GridLine => parse_grid_line(s).map(Self::GridLine).ok_or_else(|| {
                InspectError::ParseError {
                    field: field.name,
                    detail: format!("expected auto, <line>, or span <n>, got `{s}`"),
                }
            }),
            FieldKind::Enum => {
                if field.opt_encoding == OptEncoding::PlusOne
                    && field.bits == 2
                    && field.values.is_none()
                {
                    return parse_bool(field.name, s);
                }
                if let Ok(v) = s.parse::<u32>() {
                    Ok(Self::EnumRaw(v))
                } else {
                    Ok(Self::EnumName(s.to_owned()))
                }
            }
            FieldKind::Str => Ok(Self::Str(raw.to_owned())),
            FieldKind::Node => {
                let trimmed = s.strip_prefix('#').unwrap_or(s);
                let raw_id = trimmed.parse::<u32>().map_err(|e| InspectError::ParseError {
                    field: field.name,
                    detail: e.to_string(),
                })?;
                Ok(Self::Node(NodeId::from_raw_or_null(raw_id)))
            }
            FieldKind::Resource => Err(InspectError::UnsupportedFieldKind {
                table: "",
                field: field.name,
                kind: FieldKind::Resource,
            }),
        }
    }
}

fn parse_bool(field: &'static str, s: &str) -> Result<OverrideValue, InspectError> {
    let is = |words: [&str; 4]| words.iter().any(|w| s.eq_ignore_ascii_case(w));
    if is(["true", "1", "yes", "on"]) {
        Ok(OverrideValue::Bool(true))
    } else if is(["false", "0", "no", "off"]) {
        Ok(OverrideValue::Bool(false))
    } else {
        Err(InspectError::ParseError {
            field,
            detail: format!("expected bool, got `{s}`"),
        })
    }
}

fn parse_color(s: &str) -> Option<Rgba> {
    if s.eq_ignore_ascii_case("transparent") {
        return Some(Rgba::TRANSPARENT);
    }
    let hex = s.strip_prefix('#')?;
    match hex.len() {
        3 => {
            let r = u8::from_str_radix(&hex[0..1], 16).ok()? * 17;
            let g = u8::from_str_radix(&hex[1..2], 16).ok()? * 17;
            let b = u8::from_str_radix(&hex[2..3], 16).ok()? * 17;
            Some(Rgba::rgb(r, g, b))
        }
        4 => {
            let r = u8::from_str_radix(&hex[0..1], 16).ok()? * 17;
            let g = u8::from_str_radix(&hex[1..2], 16).ok()? * 17;
            let b = u8::from_str_radix(&hex[2..3], 16).ok()? * 17;
            let a = u8::from_str_radix(&hex[3..4], 16).ok()? * 17;
            Some(Rgba::new(r, g, b, a))
        }
        6 => {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            Some(Rgba::rgb(r, g, b))
        }
        8 => {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            let a = u8::from_str_radix(&hex[6..8], 16).ok()?;
            Some(Rgba::new(r, g, b, a))
        }
        _ => None,
    }
}

fn parse_length(s: &str) -> Option<Length> {
    if s.eq_ignore_ascii_case("auto") {
        return Some(Length::AUTO);
    }
    if let Some(n) = s.strip_suffix('%') {
        return n.trim().parse::<f32>().ok().map(Length::percent);
    }
    if let Some(n) = s.strip_suffix("px") {
        return n.trim().parse::<f32>().ok().map(Length::points);
    }
    if let Some(n) = s.strip_suffix("cqw") {
        return n.trim().parse::<f32>().ok().map(Length::cqw);
    }
    if let Some(n) = s.strip_suffix("cqh") {
        return n.trim().parse::<f32>().ok().map(Length::cqh);
    }
    if let Some(n) = s.strip_suffix("cqi") {
        return n.trim().parse::<f32>().ok().map(Length::cqi);
    }
    if let Some(n) = s.strip_suffix("cqb") {
        return n.trim().parse::<f32>().ok().map(Length::cqb);
    }
    s.parse::<f32>().ok().map(Length::points)
}

fn parse_grid_line(s: &str) -> Option<GridLine> {
    if s.eq_ignore_ascii_case("auto") {
        return Some(GridLine::Auto);
    }
    if let Some(rest) = s
        .strip_prefix("span ")
        .or_else(|| s.strip_prefix("SPAN "))
    {
        return rest.trim().parse::<u16>().ok().map(GridLine::Span);
    }
    s.parse::<i16>().ok().map(GridLine::Line)
}

pub(crate) fn resolve_named_value(
    table: &'static str,
    field: &FieldDesc,
    name: &str,
) -> Result<u32, InspectError> {
    let Some(vs) = field.values else {
        return Err(InspectError::TypeMismatch {
            table,
            field: field.name,
            expected: "numeric value (no named variants declared)",
        });
    };
    if vs.flags {
        let mut acc = 0u32;
        for part in name.split('|').map(str::trim).filter(|p| !p.is_empty()) {
            let Some(&(_, bit)) = vs
                .values
                .iter()
                .find(|&&(vname, _)| vname.eq_ignore_ascii_case(part))
            else {
                return Err(InspectError::ParseError {
                    field: field.name,
                    detail: format!("unknown flag `{part}` in {}", vs.name),
                });
            };
            acc |= bit;
        }
        return Ok(acc);
    }
    vs.values
        .iter()
        .find_map(|&(vname, raw)| vname.eq_ignore_ascii_case(name).then_some(raw))
        .ok_or_else(|| InspectError::ParseError {
            field: field.name,
            detail: format!("unknown variant `{name}` in {}", vs.name),
        })
}

pub(crate) fn encode_payload(
    table: &'static str,
    field: &FieldDesc,
    value: &OverrideValue,
) -> Result<u32, InspectError> {
    match (field.kind, value) {
        (FieldKind::Bool, OverrideValue::Bool(b)) => Ok(u32::from(*b)),
        (FieldKind::U32, OverrideValue::U32(v)) => Ok(*v),
        (FieldKind::U32, OverrideValue::EnumRaw(v)) => Ok(*v),
        (FieldKind::U32, OverrideValue::FlagsRaw(v)) => Ok(*v),
        (FieldKind::U32, OverrideValue::EnumName(n)) => resolve_named_value(table, field, n),
        (FieldKind::I32, OverrideValue::I32(v)) => Ok(*v as u32),
        (FieldKind::F32, OverrideValue::F32(v)) => Ok(v.to_bits()),
        (FieldKind::Color, OverrideValue::Color(c)) => Ok(c.to_bits()),
        (FieldKind::Length, OverrideValue::Length(l)) => Ok(l.to_word()),
        (FieldKind::GridLine, OverrideValue::GridLine(g)) => Ok(g.to_word()),
        (FieldKind::Enum, OverrideValue::Bool(b))
            if field.opt_encoding == OptEncoding::PlusOne
                && field.bits == 2
                && field.values.is_none() =>
        {
            Ok(u32::from(*b))
        }
        (FieldKind::Enum, OverrideValue::EnumRaw(v)) => Ok(*v),
        (FieldKind::Enum, OverrideValue::U32(v)) => Ok(*v),
        (FieldKind::Enum, OverrideValue::FlagsRaw(v)) => Ok(*v),
        (FieldKind::Enum, OverrideValue::EnumName(n)) => resolve_named_value(table, field, n),
        (FieldKind::Node, OverrideValue::Node(id)) => Ok(id.raw()),
        (FieldKind::Node, OverrideValue::U32(raw)) => Ok(*raw),
        (kind, _) => Err(InspectError::TypeMismatch {
            table,
            field: field.name,
            expected: kind_label(kind),
        }),
    }
}

pub(crate) fn kind_label(kind: FieldKind) -> &'static str {
    match kind {
        FieldKind::Bool => "bool",
        FieldKind::U32 => "u32",
        FieldKind::I32 => "i32",
        FieldKind::F32 => "f32",
        FieldKind::U64 => "u64",
        FieldKind::I64 => "i64",
        FieldKind::F64 => "f64",
        FieldKind::Color => "color",
        FieldKind::Length => "length",
        FieldKind::GridLine => "grid_line",
        FieldKind::Enum => "enum",
        FieldKind::Str => "string",
        FieldKind::Node => "node_id",
        FieldKind::Resource => "resource",
    }
}
