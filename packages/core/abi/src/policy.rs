//! Cross-host policy constants declared once in Rust ([`nv_policy!`](crate::nv_policy)).
//!
//! A policy is a family of integer constants (scalars and ascending tables) that several hosts
//! must apply identically: image decode buckets, deep-link queue caps, … `nv_policy!` declares
//! the Rust `const`s themselves plus one [`Policy`] descriptor `const` listing them. `nv codegen
//! abi` renders every registered descriptor for each host language its [`PolicyConsumer`]s use,
//! and `nativeview-arch-invariants` derives its hand-copy detector manifest from the same descriptors
//! and checks that every consumer reads every generated symbol (`[INV:host-policy-single-source]`).
//!
//! Zero runtime cost: descriptors are `const` items, materialised only where tools read them.

/// Every [`PolicyHome::Core`] policy. `nativeview_codegen::generate_all_abi_files` renders them
/// with the rest of the core host files, so a core host package never exports a generated policy
/// file the core generator does not write; module-homed policies are registered by the tools.
pub const CORE_POLICIES: &[&Policy] = &[&crate::runtime::GESTURE_POLICY];

/// Where a policy's generated host files live.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PolicyHome {
    /// The core host runtimes (`packages/core/host-*`).
    Core,
    /// The leaves of `packages/modules/<cap_dir>` (located through its discovered Direct-FFI spec).
    Module(&'static str),
}

/// A host language a policy is generated for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum PolicyLang {
    /// A C header, read from C, C++, Objective-C and Objective-C++.
    C,
    Swift,
    Java,
    Kotlin,
    TypeScript,
    Dart,
}

impl PolicyLang {
    /// Every language, in emission order.
    pub const ALL: [Self; 6] = [Self::C, Self::Swift, Self::Java, Self::Kotlin, Self::TypeScript, Self::Dart];

    /// Source extensions whose files read this language's generated symbols.
    pub const fn source_exts(self) -> &'static [&'static str] {
        match self {
            Self::C => &["c", "h", "cc", "cpp", "hpp", "m", "mm"],
            Self::Swift => &["swift"],
            Self::Java => &["java"],
            Self::Kotlin => &["kt"],
            Self::TypeScript => &["ts", "tsx"],
            Self::Dart => &["dart"],
        }
    }
}

/// A host that must read every constant of its policy, in `lang`, from production code under
/// the `path` prefix.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PolicyConsumer {
    pub lang: PolicyLang,
    pub path: &'static str,
}

/// A constant's value, widened to `u64` (policies are unsigned).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PolicyValue {
    /// A scalar of Rust type `ty`.
    Int { ty: &'static str, value: u64 },
    /// An array of Rust element type `elem`.
    Table { elem: &'static str, values: &'static [u64] },
}

/// One constant of a policy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PolicyConstant {
    /// The Rust `SCREAMING_SNAKE` name; every host spelling derives from it.
    pub name: &'static str,
    /// The Rust doc comment, one line per `///` line.
    pub doc: &'static str,
    pub value: PolicyValue,
}

/// One policy family.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Policy {
    /// `kebab-case` family name (`image-cache`); generated containers are `Nv<Pascal>Policy`.
    pub family: &'static str,
    pub doc: &'static str,
    pub home: PolicyHome,
    /// The hosts that read it; their languages are the generated ones.
    pub consumers: &'static [PolicyConsumer],
    pub constants: &'static [PolicyConstant],
}

/// Declares a policy family: its Rust `const`s (as written) plus a [`Policy`] descriptor `const`.
///
/// ```
/// nativeview_abi::nv_policy! {
///     /// Example policy.
///     pub policy EXAMPLE_POLICY = "example" in nativeview_abi::policy::PolicyHome::Core, consumers [];
///     /// A cap.
///     pub const MAX_ITEMS: usize = 16;
///     /// Ascending sizes.
///     pub const SIZES: [u16; 3] = [8, 16, 32];
/// }
/// assert_eq!(MAX_ITEMS, 16);
/// assert_eq!(EXAMPLE_POLICY.constants[1].value, nativeview_abi::policy::PolicyValue::Table { elem: "u16", values: &[8, 16, 32] });
/// ```
#[macro_export]
macro_rules! nv_policy {
    (
        $(#[doc = $pdoc:literal])*
        $pvis:vis policy $policy:ident = $family:literal in $home:expr, consumers [$($consumer:expr),* $(,)?];
        $(
            $(#[doc = $doc:literal])*
            $vis:vis const $name:ident : $ty:tt = $value:expr;
        )+
    ) => {
        $(
            $(#[doc = $doc])*
            $vis const $name: $ty = $value;
        )+

        $(#[doc = $pdoc])*
        $pvis const $policy: $crate::policy::Policy = $crate::policy::Policy {
            family: $family,
            doc: concat!($($pdoc, "\n"),*),
            home: $home,
            consumers: &[$($consumer),*],
            constants: &[$(
                $crate::policy::PolicyConstant {
                    name: stringify!($name),
                    doc: concat!($($doc, "\n"),*),
                    value: $crate::nv_policy!(@value $name $ty),
                }
            ),+],
        };
    };
    (@value $name:ident [$elem:ident ; $len:expr]) => {
        $crate::policy::PolicyValue::Table {
            elem: stringify!($elem),
            values: {
                const WIDE: [u64; $name.len()] = {
                    let mut out = [0u64; $name.len()];
                    let mut i = 0;
                    while i < out.len() {
                        out[i] = $name[i] as u64;
                        i += 1;
                    }
                    out
                };
                &WIDE
            },
        }
    };
    (@value $name:ident $ty:ident) => {
        $crate::policy::PolicyValue::Int { ty: stringify!($ty), value: $name as u64 }
    };
}
