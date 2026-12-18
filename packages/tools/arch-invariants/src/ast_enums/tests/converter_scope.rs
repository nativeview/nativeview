//! What counts as an enum converter: `-> Self` decoders only on internal enums, and enum-to-enum
//! maps only with one-variant arms (or-pattern arms classify, they do not convert).

use crate::ast_enums::converters::scan_duplicate_enums_and_converters;

#[test]
fn struct_word_unpackers_are_not_enum_converters_but_enum_decoders_are() {
    let src = r#"
        pub struct ColorRgba { pub r: u8, pub g: u8, pub b: u8, pub a: u8 }
        impl ColorRgba {
            pub const fn from_u32(v: u32) -> Self {
                let [r, g, b, a] = v.to_le_bytes();
                Self { r, g, b, a }
            }
        }
        pub enum Phase { Begin, Middle, End }
        impl Phase {
            pub const fn from_u8(raw: u8) -> Option<Self> {
                match raw { 0 => Some(Self::Begin), 1 => Some(Self::Middle), 2 => Some(Self::End), _ => None }
            }
        }
    "#;
    let ast = syn::parse_file(src).expect("valid");
    let mut violations = Vec::new();
    scan_duplicate_enums_and_converters(&[("packages/core/abi/src/lib.rs".into(), src, &ast)], &mut violations);
    assert!(
        !violations.iter().any(|v| v.reason.contains("`fn from_u32`")),
        "a struct's `from_u32` unpacks bits and is no enum converter: {violations:?}"
    );
    assert!(
        violations.iter().any(|v| v.reason.contains("`fn from_u8`")),
        "an internal enum's hand-written `from_u8` stays flagged: {violations:?}"
    );
}

#[test]
fn many_to_one_classifications_are_not_converters_but_one_to_one_maps_are() {
    let src = r#"
        pub enum Section { Overview, Forms, Selection, Overlays, Layout, Motion, Vector }
        pub enum Group { Foundations, Structure, Media }
        pub enum Mirror { A, B, C }
        impl Section {
            pub const fn group(self) -> Group {
                match self {
                    Self::Overview | Self::Forms | Self::Selection => Group::Foundations,
                    Self::Overlays | Self::Layout => Group::Structure,
                    Self::Motion | Self::Vector => Group::Media,
                }
            }
        }
        impl Group {
            pub const fn mirror(self) -> Mirror {
                match self { Self::Foundations => Mirror::A, Self::Structure => Mirror::B, Self::Media => Mirror::C }
            }
        }
    "#;
    let ast = syn::parse_file(src).expect("valid");
    let mut violations = Vec::new();
    scan_duplicate_enums_and_converters(&[("examples/a/src/lib.rs".into(), src, &ast)], &mut violations);
    assert!(
        !violations.iter().any(|v| v.reason.contains("`fn group`")),
        "or-pattern arms classify many variants into one and are no converter: {violations:?}"
    );
    assert!(
        violations.iter().any(|v| v.reason.contains("`fn mirror`")),
        "a one-variant-per-arm enum-to-enum map stays flagged: {violations:?}"
    );
}

#[test]
fn per_variant_value_tables_are_not_converters() {
    let src = r#"
        pub enum Kind { Heading, Paragraph, Code }
        pub enum StyleSpec { Classes(u32), Inline(u32) }
        pub fn kind_class(kind: Kind) -> StyleSpec {
            match kind { Kind::Heading => tw!("text-lg"), Kind::Paragraph => tw!("text-sm"), Kind::Code => tw!("font-mono") }
        }
    "#;
    let ast = syn::parse_file(src).expect("valid");
    let mut violations = Vec::new();
    scan_duplicate_enums_and_converters(&[("examples/a/src/lib.rs".into(), src, &ast)], &mut violations);
    assert!(
        !violations.iter().any(|v| v.reason.contains("`fn kind_class`")),
        "arms computing values (not variants) are no enum converter: {violations:?}"
    );
}
