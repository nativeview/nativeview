//! Validation of a [`FlatRecordDesc`] and the view model its templates render.

mod record;

use nativeview_codec::{FlatRange, FlatRecordField, OutOfRange};

use crate::abi::flat_op::ScalarKind;
use crate::abi::spell;
use crate::abi::top_layer_vectors::F;

pub(super) use record::Record;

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
