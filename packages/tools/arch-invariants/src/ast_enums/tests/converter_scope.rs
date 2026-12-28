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

#[test]
fn an_enum_that_carries_the_other_is_no_copy_of_it() {
    let codec = |variants: &str| {
        format!(
            r#"
            pub enum Stored {{ Null, Int(i64), Text(String), List(Vec<Stored>) }}
            pub enum Formula {{ {variants} }}
            impl Formula {{
                pub fn to_value(&self) -> Stored {{
                    match self {{
                        Self::Today => Stored::Null,
                        Self::Days(days) => Stored::Int(*days),
                        Self::Field(id) => Stored::Text(id.clone()),
                        Self::All(all) => Stored::List(all.iter().map(Self::to_value).collect()),
                        _ => Stored::Null,
                    }}
                }}
                pub fn from_value(stored: &Stored) -> Option<Self> {{
                    Some(match stored {{
                        Stored::Null => Self::Today,
                        Stored::Int(days) => Self::Days(*days),
                        Stored::Text(id) => Self::Field(id.clone()),
                        Stored::List(all) => Self::All(all.iter().filter_map(Self::from_value).collect()),
                    }})
                }}
            }}
            "#
        )
    };
    let converters = |variants: &str| {
        let src = codec(variants);
        let ast = syn::parse_file(&src).expect("valid");
        let mut violations = Vec::new();
        scan_duplicate_enums_and_converters(&[("examples/a/src/lib.rs".into(), &src, &ast)], &mut violations);
        violations
    };
    let carrying = converters("Today, Days(i64), Field(String), All(Vec<Formula>), Value(Stored)");
    assert!(carrying.is_empty(), "a codec into the enum that is carried is no converter: {carrying:?}");
    let copying = converters("Today, Days(i64), Field(String), All(Vec<Formula>)");
    for name in ["`fn to_value`", "`fn from_value`"] {
        assert!(
            copying.iter().any(|v| v.reason.contains(name)),
            "{name} between two enums that say the same stays flagged: {copying:?}"
        );
    }
}

#[test]
fn hybrid_spec_enums_flag_same_crate_duplicates_but_allow_cross_crate_and_tagged_wire_projections() {
    let core_src = r#"
        pub enum FlyoutEdge { Top, Bottom, Left, Right, Auto }
    "#;
    let mod_spec_src = r#"
        #[nativeview_hybrid_macros::nativeview_hybrid_spec(namespace = "app_scene")]
        pub mod ffi {
            #[nv_hybrid_enum]
            pub enum FlyoutEdge { Top = 0, Bottom = 1, Left = 2, Right = 3, Auto = 4 }
            #[nv_hybrid_enum]
            pub enum ImageFit { Cover = 0, Contain = 1, Fill = 2, None = 3, ScaleDown = 4 }
            #[nv_hybrid_tagged_enum]
            pub enum StaggerFrom { First, Index { idx: u32 } }
        }
    "#;
    let same_crate_dup_src = r#"
        pub enum ImageFit { Cover, Contain, Fill, None, ScaleDown }
        pub enum StaggerFrom { First, Index(usize) }
    "#;
    let ast_core = syn::parse_file(core_src).expect("valid");
    let ast_spec = syn::parse_file(mod_spec_src).expect("valid");
    let ast_dup = syn::parse_file(same_crate_dup_src).expect("valid");
    let mut violations = Vec::new();
    scan_duplicate_enums_and_converters(
        &[
            ("packages/core/interop/src/window/mod.rs".into(), core_src, &ast_core),
            ("packages/modules/app-scene/src/spec.rs".into(), mod_spec_src, &ast_spec),
            ("packages/modules/app-scene/src/lib.rs".into(), same_crate_dup_src, &ast_dup),
        ],
        &mut violations,
    );
    assert!(
        !violations.iter().any(|v| v.reason.contains("FlyoutEdge")),
        "cross-crate hybrid wire enum must not collide with core enum: {violations:?}"
    );
    assert!(
        !violations.iter().any(|v| v.reason.contains("StaggerFrom")),
        "tagged hybrid wire enum projection must not collide with Rust domain enum: {violations:?}"
    );
    assert!(
        violations.iter().any(|v| v.reason.contains("ImageFit")),
        "same-crate unit #[nv_hybrid_enum] duplicate must stay flagged: {violations:?}"
    );
}

#[test]
fn wrapped_derived_decoder_forwarders_are_allowed_while_manual_int_matches_fail() {
    let src = r#"
        pub enum BlurMaterial { UltraThin = 0, Thin = 1, Regular = 2, Thick = 3 }
        impl BlurMaterial {
            pub const fn from_hint_word(word: u32) -> Result<Option<Self>, ()> {
                if word == 0 { return Ok(None); }
                match Self::try_from_word(word - 1) {
                    Some(m) => Ok(Some(m)),
                    None => Err(()),
                }
            }
            pub fn from_word_via_fn_item(word: u32) -> Option<Self> {
                u8::try_from(word).ok().and_then(Self::try_from_u8)
            }
            pub const fn from_u8(raw: u8) -> Option<Self> {
                match raw {
                    0 => Some(Self::UltraThin),
                    1 => Some(Self::Thin),
                    2 => Some(Self::Regular),
                    3 => Some(Self::Thick),
                    _ => None,
                }
            }
        }
    "#;
    let ast = syn::parse_file(src).expect("valid");
    let mut violations = Vec::new();
    scan_duplicate_enums_and_converters(&[("packages/core/style/src/material.rs".into(), src, &ast)], &mut violations);
    assert!(
        !violations.iter().any(|v| v.reason.contains("`fn from_hint_word`")
            || v.reason.contains("`fn from_word_via_fn_item`")),
        "delegating to `Self::try_from_word`/`Self::try_from_u8` without manual int arms must not be flagged: {violations:?}"
    );
    assert!(
        violations.iter().any(|v| v.reason.contains("`fn from_u8`")),
        "manual compact int-match decoder must stay flagged: {violations:?}"
    );
}
