//! Registry of Tier-1 patchable native-element style attributes: exactly the attributes the
//! runtime applies through `nve_components::css` (`css_key_bits`, plus `style`), with the rule by
//! which numeric literals reach the store on the typed attribute path.
//!
//! Identity (`test_id`, `key`), event handlers (`on*`), content props and every unknown attribute
//! are deliberately absent: an edit to them is a logic/structure change that needs a Tier-2 build.

use super::eval::TypedAttrValue;

/// How a compiled number literal reaches the store on the typed attribute path (`nve-dioxus`
/// `apply_numeric_attr` / `apply_int_attr`), mirrored so the lowered CSS lands on the same value.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum NumberRule {
    /// `Length::points((v as f32).max(min))`.
    Px { min: f32 },
    /// Unitless `(v as f32).clamp(min, max)`.
    Unitless { min: f32, max: f32 },
    /// Floats: `(v as f32) as i32`; integers: clamped into `i32`.
    ZIndex,
}

/// A patchable attribute.
#[derive(Debug, PartialEq)]
pub struct AttrSpec {
    /// Canonical kebab-case NVE/CSS name.
    pub name: &'static str,
    /// Rule for number literals; `None`: the typed path ignores numbers for this attribute.
    pub number: Option<NumberRule>,
}

impl AttrSpec {
    /// Whether the compiled app honours `value` for this attribute.
    pub fn accepts_value(&self, value: &TypedAttrValue) -> bool {
        match value {
            TypedAttrValue::String(_) => true,
            TypedAttrValue::Float(_) | TypedAttrValue::Int(_) => self.number.is_some(),
        }
    }
}

const NON_NEGATIVE: Option<NumberRule> = Some(NumberRule::Px { min: 0.0 });
const SIGNED: Option<NumberRule> = Some(NumberRule::Px {
    min: f32::NEG_INFINITY,
});
const GROW: Option<NumberRule> = Some(NumberRule::Unitless {
    min: 0.0,
    max: f32::INFINITY,
});

macro_rules! attr_table {
    ($($name:literal => $number:expr,)*) => {
        fn lookup_canonical(name: &str) -> Option<&'static AttrSpec> {
            match name {
                $($name => Some(const { &AttrSpec { name: $name, number: $number } }),)*
                _ => None,
            }
        }

        /// Every patchable attribute's canonical kebab-case name.
        #[cfg(test)]
        pub(super) const PATCHABLE_ATTR_NAMES: &[&str] = &[$($name),*];
    };
}

attr_table! {
    "style" => None,
    "width" => NON_NEGATIVE,
    "height" => NON_NEGATIVE,
    "min-width" => NON_NEGATIVE,
    "min-height" => NON_NEGATIVE,
    "max-width" => NON_NEGATIVE,
    "max-height" => NON_NEGATIVE,
    "display" => None,
    "flex-direction" => None,
    "flex-wrap" => None,
    "justify-content" => None,
    "align-items" => None,
    "flex" => GROW,
    "flex-grow" => GROW,
    "flex-shrink" => GROW,
    "gap" => NON_NEGATIVE,
    "row-gap" => NON_NEGATIVE,
    "column-gap" => NON_NEGATIVE,
    "padding" => NON_NEGATIVE,
    "padding-horizontal" => NON_NEGATIVE,
    "padding-vertical" => NON_NEGATIVE,
    "margin" => SIGNED,
    "background" => None,
    "background-color" => None,
    "color" => None,
    "border-color" => None,
    "border-width" => NON_NEGATIVE,
    "border-radius" => NON_NEGATIVE,
    "box-shadow" => None,
    "opacity" => Some(NumberRule::Unitless { min: 0.0, max: 1.0 }),
    "visibility" => None,
    "overflow" => None,
    "overflow-x" => None,
    "overflow-y" => None,
    "z-index" => Some(NumberRule::ZIndex),
    "font-size" => Some(NumberRule::Px { min: 1.0 }),
    "font-weight" => None,
    "line-height" => None,
    "text-align" => None,
    "white-space" => None,
    "overflow-wrap" => None,
    "word-break" => None,
}

/// Longest canonical attribute name (`padding-horizontal`), bounding the normalization buffer.
const MAX_ATTR_NAME: usize = 32;

/// Resolves an RSX attribute name to its patchable spec without allocating: identifiers
/// (`min_width`) map `_` to `-`; quoted names (`"min-width"`) must already be canonical, exactly
/// as the runtime receives them. `None` for identity, event, content and unknown attributes.
pub fn lookup_patchable_attr(name: &str, quoted: bool) -> Option<&'static AttrSpec> {
    if quoted {
        return lookup_canonical(name);
    }
    let bytes = name.as_bytes();
    if bytes.len() > MAX_ATTR_NAME {
        return None;
    }
    let mut buf = [0u8; MAX_ATTR_NAME];
    for (dst, &b) in buf.iter_mut().zip(bytes) {
        *dst = if b == b'_' { b'-' } else { b };
    }
    lookup_canonical(std::str::from_utf8(&buf[..bytes.len()]).ok()?)
}

/// Attributes that write `DebugId::test_id` (the last one on an element wins).
pub fn is_test_id_attr(name: &str) -> bool {
    matches!(name, "test_id" | "testID" | "data-testid")
}

/// Native element tags of `nve_dioxus::dioxus_elements` (everything else is a component).
pub fn is_native_tag(tag: &str) -> bool {
    matches!(
        tag,
        "view"
            | "div"
            | "text"
            | "span"
            | "p"
            | "a"
            | "pressable"
            | "button"
            | "scrollview"
            | "image"
            | "textinput"
            | "input"
    )
}
