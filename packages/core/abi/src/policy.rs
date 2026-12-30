//! Cross-host policy constants declared once in Rust ([`nv_policy!`](crate::nv_policy)).
//!
//! A policy is a family of constants (integers, ascending tables and lists of names) that several
//! hosts must apply identically: image decode buckets, deep-link queue caps, … `nv_policy!` declares
//! the Rust `const`s themselves plus one [`Policy`] descriptor `const` listing them. `nv codegen
//! abi` renders every registered descriptor for each host language its [`PolicyConsumer`]s use,
//! and `nativeview-arch-invariants` derives its hand-copy detector manifest from the same descriptors
//! and checks that every consumer reads every generated symbol (`[INV:host-policy-single-source]`).
//!
//! Zero runtime cost: descriptors are `const` items, materialised only where tools read them.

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
    /// Swift source file.
    Swift,
    /// Java source file.
    Java,
    /// Kotlin source file.
    Kotlin,
    /// TypeScript source file.
    TypeScript,
    /// JavaScript source file.
    JavaScript,
    /// Dart source file.
    Dart,
}

impl PolicyLang {
    /// Every language, in emission order.
    pub const ALL: [Self; 7] = [
        Self::C,
        Self::Swift,
        Self::Java,
        Self::Kotlin,
        Self::TypeScript,
        Self::JavaScript,
        Self::Dart,
    ];

    /// Source extensions whose files read this language's generated symbols.
    pub const fn source_exts(self) -> &'static [&'static str] {
        match self {
            Self::C => &["c", "h", "cc", "cpp", "hpp", "m", "mm"],
            Self::Swift => &["swift"],
            Self::Java => &["java"],
            Self::Kotlin => &["kt"],
            Self::TypeScript => &["ts", "tsx"],
            Self::JavaScript => &["js", "mjs"],
            Self::Dart => &["dart"],
        }
    }
}

/// A host that must read every constant of its policy, in `lang`, from production code under
/// the `path` prefix.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PolicyConsumer {
    /// Host language that consumes this policy's generated constants.
    pub lang: PolicyLang,
    /// Workspace-relative directory prefix whose production sources must read the generated symbols.
    pub path: &'static str,
}

/// A constant's value. Integers are widened to `u64` (policies are unsigned).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PolicyValue {
    /// A scalar of Rust type `ty`.
    Int {
        /// Rust integer type name (e.g. `"u32"`, `"usize"`).
        ty: &'static str,
        /// Unsigned scalar value widened to `u64`.
        value: u64,
    },
    /// An array of Rust element type `elem`.
    Table {
        /// Rust element type name (e.g. `"u16"`, `"u32"`).
        elem: &'static str,
        /// Ordered array elements widened to `u64`.
        values: &'static [u64],
    },
    /// A list of printable ASCII names (`[&str; N]`), such as HTTP header names.
    Strings(&'static [&'static str]),
}

/// One constant of a policy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PolicyConstant {
    /// The Rust `SCREAMING_SNAKE` name; every host spelling derives from it.
    pub name: &'static str,
    /// The Rust doc comment, one line per `///` line.
    pub doc: &'static str,
    /// Typed scalar or table value of this constant.
    pub value: PolicyValue,
}

/// One policy family.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Policy {
    /// `kebab-case` family name (`image-cache`); generated containers are `Nv<Pascal>Policy`.
    pub family: &'static str,
    /// Policy-level documentation string concatenated from `///` lines.
    pub doc: &'static str,
    /// Destination home (core host runtimes vs a standalone module).
    pub home: PolicyHome,
    /// The hosts that read it; their languages are the generated ones.
    pub consumers: &'static [PolicyConsumer],
    /// All declared constants belonging to this policy family.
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
///     /// Names.
///     pub const NAMES: [&str; 2] = ["range", "if-range"];
/// }
/// assert_eq!(MAX_ITEMS, 16);
/// assert_eq!(EXAMPLE_POLICY.constants[1].value, nativeview_abi::policy::PolicyValue::Table { elem: "u16", values: &[8, 16, 32] });
/// assert_eq!(EXAMPLE_POLICY.constants[2].value, nativeview_abi::policy::PolicyValue::Strings(&["range", "if-range"]));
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
    (@value $name:ident [&str ; $len:expr]) => {
        $crate::policy::PolicyValue::Strings(&$name)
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
