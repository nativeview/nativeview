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

#[test]
fn view_to_owned_payload_tag_and_derived_forwarders_are_not_converters() {
    let src = r#"
        pub enum BoxShape { Rounded(f32), Squircle(f32), Circle }
        pub enum BoxShapeView<'a> { Rounded(&'a f32), Squircle(&'a f32), Circle }
        impl BoxShapeView<'_> {
            pub fn to_owned(self) -> BoxShape {
                match self {
                    Self::Rounded(r) => BoxShape::Rounded(*r),
                    Self::Squircle(r) => BoxShape::Squircle(*r),
                    Self::Circle => BoxShape::Circle,
                }
            }
        }
        pub enum CanvasOp { Clear, Fill, Stroke }
        pub enum CanvasOpRef<'a> { Clear, Fill, Stroke(&'a [u8]) }
        impl CanvasOpRef<'_> {
            pub fn to_owned(self) -> CanvasOp {
                match self {
                    Self::Clear => CanvasOp::Clear,
                    Self::Fill => CanvasOp::Fill,
                    Self::Stroke(_) => CanvasOp::Stroke,
                }
            }
        }
        pub enum RpcCode { Ok, Invalid, NotFound, Internal }
        impl RpcCode {
            pub fn from_http_status(code: u16) -> Self {
                match code {
                    200 => Self::Ok,
                    400 => Self::Invalid,
                    404 => Self::NotFound,
                    _ => Self::Internal,
                }
            }
        }
        pub enum Filter { Blur(f32), Contrast(f32), Grayscale(f32) }
        pub enum FilterKind { Blur, Contrast, Grayscale }
        impl Filter {
            pub const fn kind(&self) -> FilterKind {
                match self {
                    Self::Blur(_) => FilterKind::Blur,
                    Self::Contrast(_) => FilterKind::Contrast,
                    Self::Grayscale(_) => FilterKind::Grayscale,
                }
            }
        }
        pub trait BytePref { fn from_byte(b: u8) -> Self; }
        pub enum ThemeMode { Light, Dark, System }
        impl BytePref for ThemeMode {
            fn from_byte(b: u8) -> Self { Self::from_u8(b) }
        }
        pub enum PlatformOs { MacOs, Windows, Linux, Ios, Android, Web }
        pub enum PlatformKind { Desktop, Mobile, Web }
        pub const fn from_os(os: PlatformOs) -> PlatformKind {
            match os {
                PlatformOs::MacOs | PlatformOs::Windows | PlatformOs::Linux => PlatformKind::Desktop,
                PlatformOs::Ios | PlatformOs::Android => PlatformKind::Mobile,
                PlatformOs::Web => PlatformKind::Web,
            }
        }
    "#;
    let ast = syn::parse_file(src).expect("valid");
    let mut violations = Vec::new();
    scan_duplicate_enums_and_converters(&[("packages/core/tables/src/lib.rs".into(), src, &ast)], &mut violations);
    assert!(
        violations.is_empty(),
        "view->owned, payload->tag, derived forwarder, and or-pattern classification must not be flagged: {violations:?}"
    );
}
