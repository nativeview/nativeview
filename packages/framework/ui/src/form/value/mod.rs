//! Typed non-string form values ([`DraftValue`]), strict binary encoding/decoding, unified
//! borrowed nested path parsing (`address.city`, `items[0].sku`, `orders.items[0].sku`), and
//! structured [`NestedValue`] tree projection.

use std::fmt;

use nativeview_codec::{ByteReader, ByteWriter, CodecError, DEFAULT_MAX_BYTES};
use nativeview_primitives::craft::{CivilDate, days_in_month};

mod path;
pub use self::path::{
    FieldPathIter, FormPathSegment, MAX_FORM_ARRAY_PROJECTION_INDEX,
    MAX_FORM_NESTED_PROJECTION_NODES, MAX_FORM_PATH_DEPTH, NestedValue, build_nested_values,
    format_array_field_path, is_valid_field_path, parse_array_path, parse_field_path,
};

/// Typed value stored in [`crate::form::FormController`], dynamic field arrays, runtime schemas,
/// and binary `NV_FORM_DRAFT_V02` form drafts.
#[derive(Debug, Clone)]
pub enum DraftValue {
    /// Explicit null / empty typed value.
    Null,
    /// Boolean toggle / checkbox value.
    Bool(bool),
    /// Signed 64-bit integer value.
    Int(i64),
    /// Finite IEEE-754 double-precision floating-point value.
    Float(f64),
    /// UTF-8 text string value.
    Text(String),
    /// Civil calendar date (`YYYY-MM-DD`).
    Date {
        /// ISO year.
        year: i32,
        /// Month in `1..=12`.
        month: u8,
        /// Day in `1..=31`.
        day: u8,
    },
    /// Discriminated enum variant tag (e.g. `"admin"`, `"priority_high"`).
    Enum(String),
}

impl PartialEq for DraftValue {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Null, Self::Null) => true,
            (Self::Bool(a), Self::Bool(b)) => a == b,
            (Self::Int(a), Self::Int(b)) => a == b,
            (Self::Float(a), Self::Float(b)) => {
                if *a == 0.0 && *b == 0.0 {
                    true
                } else {
                    a.to_bits() == b.to_bits()
                }
            }
            (Self::Text(a), Self::Text(b)) => a == b,
            (
                Self::Date {
                    year: y1,
                    month: m1,
                    day: d1,
                },
                Self::Date {
                    year: y2,
                    month: m2,
                    day: d2,
                },
            ) => y1 == y2 && m1 == m2 && d1 == d2,
            (Self::Enum(a), Self::Enum(b)) => a == b,
            _ => false,
        }
    }
}

impl Eq for DraftValue {}

impl Default for DraftValue {
    #[inline]
    fn default() -> Self {
        Self::Null
    }
}

impl DraftValue {
    /// Creates a [`DraftValue::Date`] after validating `(year, month, day)`.
    pub fn date(year: i32, month: u8, day: u8) -> Option<Self> {
        if !(1..=12).contains(&month) {
            return None;
        }
        let max_day = days_in_month(year, month);
        (1..=max_day)
            .contains(&day)
            .then_some(Self::Date { year, month, day })
    }

    /// Creates a [`DraftValue::Date`] from a [`CivilDate`].
    #[inline]
    pub const fn from_civil_date(d: CivilDate) -> Self {
        Self::Date {
            year: d.year,
            month: d.month,
            day: d.day,
        }
    }

    /// Creates a [`DraftValue::Float`], rejecting `NaN` and infinities.
    #[inline]
    pub fn finite_float(v: f64) -> Option<Self> {
        v.is_finite()
            .then_some(Self::Float(if v == 0.0 { 0.0 } else { v }))
    }

    /// Returns `false` for a non-finite [`Self::Float`] or an impossible calendar [`Self::Date`]
    /// (values that can only be built by bypassing [`Self::finite_float`] / [`Self::date`]).
    #[inline]
    pub fn is_well_formed(&self) -> bool {
        match *self {
            Self::Float(v) => v.is_finite(),
            Self::Date { year, month, day } => Self::date(year, month, day).is_some(),
            _ => true,
        }
    }

    /// Creates a [`DraftValue::Enum`] variant tag.
    #[inline]
    pub fn enum_variant(variant: impl Into<String>) -> Self {
        Self::Enum(variant.into())
    }

    /// Returns `true` when this value is empty (`Null`, empty `Text`, or empty `Enum`).
    #[inline]
    pub fn is_empty(&self) -> bool {
        match self {
            Self::Null => true,
            Self::Text(s) | Self::Enum(s) => s.is_empty(),
            Self::Bool(_) | Self::Int(_) | Self::Float(_) | Self::Date { .. } => false,
        }
    }

    /// Borrows the inner string for [`Self::Text`] or [`Self::Enum`].
    #[inline]
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::Text(s) | Self::Enum(s) => Some(s.as_str()),
            _ => None,
        }
    }

    /// Returns the inner boolean for [`Self::Bool`].
    #[inline]
    pub const fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(b) => Some(*b),
            _ => None,
        }
    }

    /// Returns the inner `i64` for [`Self::Int`].
    #[inline]
    pub const fn as_i64(&self) -> Option<i64> {
        match self {
            Self::Int(n) => Some(*n),
            _ => None,
        }
    }

    /// Returns the numeric value as `f64` for [`Self::Float`] or [`Self::Int`].
    #[inline]
    pub const fn as_f64(&self) -> Option<f64> {
        match self {
            Self::Float(v) => Some(*v),
            Self::Int(n) => Some(*n as f64),
            _ => None,
        }
    }

    /// Returns the civil calendar date for [`Self::Date`].
    #[inline]
    pub const fn as_date(&self) -> Option<CivilDate> {
        match self {
            Self::Date { year, month, day } => Some(CivilDate {
                year: *year,
                month: *month,
                day: *day,
            }),
            _ => None,
        }
    }

    /// Returns the enum variant tag for [`Self::Enum`].
    #[inline]
    pub fn as_enum(&self) -> Option<&str> {
        match self {
            Self::Enum(v) => Some(v.as_str()),
            _ => None,
        }
    }

    /// Formats this typed value into a deterministic string representation for wire interop.
    #[must_use]
    pub fn to_wire_string(&self) -> String {
        match self {
            Self::Null => String::new(),
            Self::Bool(b) => {
                if *b {
                    "true".to_owned()
                } else {
                    "false".to_owned()
                }
            }
            Self::Int(n) => n.to_string(),
            Self::Float(v) => v.to_string(),
            Self::Text(s) | Self::Enum(s) => s.clone(),
            Self::Date { year, month, day } => format!("{year:04}-{month:02}-{day:02}"),
        }
    }

    /// Encodes this typed value into `w` using canonical `nativeview-codec` primitives.
    pub(crate) fn encode(&self, w: &mut ByteWriter) -> Result<(), CodecError> {
        match self {
            Self::Null => w.write_u8(0),
            Self::Bool(b) => {
                w.write_u8(1);
                w.write_bool(*b);
            }
            Self::Int(n) => {
                w.write_u8(2);
                w.write_i64(*n);
            }
            Self::Float(v) => {
                if !self.is_well_formed() {
                    return Err(CodecError::BadEnum {
                        ty: "DraftValue::Float",
                        raw: 3,
                    });
                }
                w.write_u8(3);
                w.write_f64(if *v == 0.0 { 0.0 } else { *v });
            }
            Self::Text(s) => {
                w.write_u8(4);
                w.write_str_max(s, DEFAULT_MAX_BYTES)?;
            }
            Self::Date { year, month, day } => {
                if !self.is_well_formed() {
                    return Err(CodecError::BadEnum {
                        ty: "DraftValue::Date",
                        raw: 5,
                    });
                }
                w.write_u8(5);
                w.write_i32(*year);
                w.write_u8(*month);
                w.write_u8(*day);
            }
            Self::Enum(v) => {
                w.write_u8(6);
                w.write_str_max(v, DEFAULT_MAX_BYTES)?;
            }
        }
        Ok(())
    }

    /// Exact encoded byte length written by [`Self::encode`] (1-byte tag + payload; `Date` is
    /// 1-byte tag + 4-byte year + 1-byte month + 1-byte day = 7 bytes).
    #[inline]
    pub fn encoded_len(&self) -> usize {
        match self {
            Self::Null => 1,
            Self::Bool(_) => 2,
            Self::Int(_) | Self::Float(_) => 9,
            Self::Text(s) | Self::Enum(s) => 5 + s.len(),
            Self::Date { .. } => 7,
        }
    }

    /// Strictly decodes a typed value from `r`.
    pub(crate) fn decode(r: &mut ByteReader<'_>) -> Result<Self, CodecError> {
        match r.read_u8()? {
            0 => Ok(Self::Null),
            1 => Ok(Self::Bool(r.read_bool()?)),
            2 => Ok(Self::Int(r.read_i64()?)),
            3 => {
                let v = r.read_f64()?;
                Self::finite_float(v).ok_or(CodecError::BadEnum {
                    ty: "DraftValue::Float",
                    raw: 3,
                })
            }
            4 => Ok(Self::Text(r.read_string(DEFAULT_MAX_BYTES)?)),
            5 => {
                let year = r.read_i32()?;
                let month = r.read_u8()?;
                let day = r.read_u8()?;
                Self::date(year, month, day).ok_or(CodecError::BadEnum {
                    ty: "DraftValue::Date",
                    raw: 5,
                })
            }
            6 => Ok(Self::Enum(r.read_string(DEFAULT_MAX_BYTES)?)),
            bad => Err(CodecError::BadEnum {
                ty: "DraftValue",
                raw: i64::from(bad),
            }),
        }
    }
}

impl fmt::Display for DraftValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_wire_string())
    }
}

#[cfg(test)]
mod tests;

impl From<String> for DraftValue {
    #[inline]
    fn from(s: String) -> Self {
        Self::Text(s)
    }
}
impl From<&str> for DraftValue {
    #[inline]
    fn from(s: &str) -> Self {
        Self::Text(s.to_owned())
    }
}
impl From<bool> for DraftValue {
    #[inline]
    fn from(b: bool) -> Self {
        Self::Bool(b)
    }
}
impl From<i64> for DraftValue {
    #[inline]
    fn from(n: i64) -> Self {
        Self::Int(n)
    }
}
impl From<i32> for DraftValue {
    #[inline]
    fn from(n: i32) -> Self {
        Self::Int(i64::from(n))
    }
}
impl From<CivilDate> for DraftValue {
    #[inline]
    fn from(d: CivilDate) -> Self {
        Self::from_civil_date(d)
    }
}
