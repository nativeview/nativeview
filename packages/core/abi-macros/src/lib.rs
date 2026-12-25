//! Zero-dependency procedural macros powering Native View Engine's single-source C ABI schemas,
//! data-oriented `NodeStore` word tables, Tier-2 binary codecs, and integer-backed enums.
//!
//! ![NodeStore Data-Oriented Layout](https://nativeview.org/assets/docs/nodestore-layout.svg)
//!
//! Most applications depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella
//! crate (which re-exports the derive macros through `nativeview::abi`, `nativeview::codec`, and
//! `nativeview::store`). Depend on `nativeview-abi-macros` directly only when authoring low-level
//! schema crates or custom ABI definitions without pulling in `syn` or `quote`.
//!
//! ## Quick Start
//!
//! [`ReprEnum`] expands strictly to `::core::*` items and works with zero runtime dependencies:
//!
//! ```rust
//! use nativeview_abi_macros::ReprEnum;
//!
//! #[derive(Debug, Clone, Copy, PartialEq, Eq, ReprEnum)]
//! #[repr(u8)]
//! #[repr_enum(fallback = Standard)]
//! pub enum Contrast {
//!     Standard = 0,
//!     High = 1,
//! }
//!
//! assert_eq!(Contrast::COUNT, 2);
//! assert_eq!(Contrast::ALL, [Contrast::Standard, Contrast::High]);
//! assert_eq!(Contrast::High.as_u8(), 1);
//! assert_eq!(Contrast::try_from_u8(1), Some(Contrast::High));
//! assert_eq!(Contrast::try_from_u8(99), None);
//! assert_eq!(Contrast::from_u8(99), Contrast::Standard);
//! ```
//!
//! ## Macro Overview
//!
//! | Macro | Kind | Purpose |
//! | :--- | :--- | :--- |
//! | [`NvAbi`] | Derive | Emits `Nv*Schema` + `NvSchema` descriptors and compile-time size/align/offset asserts for C ABI types |
//! | [`abi_consts!`] | Function-like | Declares ABI constants alongside a `const &[AbiConstDescriptor]` slice |
//! | [`abi_aliases!`] | Function-like | Declares ABI `pub type` aliases alongside a `const &[AbiAliasDescriptor]` slice |
//! | [`abi_callbacks!`] | Function-like | Declares ABI `extern "C" fn` typedefs alongside a `const &[AbiCallbackDescriptor]` slice |
//! | [`NvTable`] | Derive | Bin-packs a word-table schema into `NvTable` + zero-copy `<T>Ref`, `<T>Mut`, and `<T>Value` |
//! | [`NvCodec`] | Derive | Generates bounds-checked little-endian `NvEncode` and `NvDecode` implementations |
//! | [`ReprEnum`] | Derive | Emits `COUNT`, `ALL`, `as_<repr>`, `try_from_<repr>`, and optional `from_<repr>` on integer enums |
//! | [`WordEnum`] | Derive | Packs contiguous `0..N` `#[repr(u8)]` enums into `NvTable` bitfields (`WordValue` + `OptWord`) |
//! | [`macro@origins`] | Attribute | Lets builders and writers record their caller |
//! | [`macro@without_origins`] | Attribute | Stands in for `origins` in builds that record nothing |
//! | [`EventEnum`] | Derive | Derives `EventEnum`, `EventSet` bitmask helpers, and `BitOr` combinators for `0..N` (`<= 32`) event enums |

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

extern crate proc_macro;

mod abi;
mod codec;
mod emit;
mod event_enum;
mod fn_sig;
mod lit;
mod origins;
mod parse;
mod repr;
mod table;
mod tok;
mod word;

use proc_macro::{Group, LexError, Span, TokenStream, TokenTree};

use crate::fn_sig::ParsedFnSig;

pub(crate) enum ParsedItem {
    Struct(ParsedRecord),
    Union(ParsedRecord),
    Enum(ParsedEnum),
    Vtable(ParsedVtable),
    Alias(ParsedAlias),
}

pub(crate) struct ParsedRecord {
    pub rust_ident: String,
    pub abi_name: String,
    pub doc: Option<String>,
    pub crate_path: String,
    pub explicit_align: Option<usize>,
    pub expected_size: Option<usize>,
    pub expected_size_64: Option<usize>,
    pub fields: Vec<ParsedField>,
}

pub(crate) struct ParsedField {
    pub rust_ident: String,
    pub abi_name: String,
    pub ty: String,
    pub c_type: Option<String>,
    pub doc: Option<String>,
    pub expected_offset: Option<usize>,
    pub expected_offset_64: Option<usize>,
}

pub(crate) struct ParsedEnum {
    pub rust_ident: String,
    pub abi_name: String,
    pub repr: String,
    pub doc: Option<String>,
    pub crate_path: String,
    pub c_prefix: Option<String>,
    pub dart_fallback: Option<String>,
    pub variants: Vec<ParsedVariant>,
}

pub(crate) struct ParsedVariant {
    pub rust_ident: String,
    pub abi_name: String,
    pub doc: Option<String>,
}

pub(crate) struct ParsedVtable {
    pub rust_ident: String,
    pub abi_name: String,
    pub module_name: Option<String>,
    pub interface_id: Option<String>,
    pub slots_offset: Option<usize>,
    pub doc: Option<String>,
    pub crate_path: String,
    pub header_fields: Vec<ParsedField>,
    pub methods: Vec<ParsedVtableMethod>,
}

pub(crate) struct ParsedVtableMethod {
    pub rust_ident: String,
    pub abi_name: String,
    pub doc: Option<String>,
    pub sig: ParsedFnSig,
}

pub(crate) struct ParsedAlias {
    pub rust_ident: String,
    pub abi_name: String,
    pub rust_target: String,
    pub abi_target: String,
    pub doc: Option<String>,
    pub crate_path: String,
}

/// Derives single-source C ABI schema descriptors and compile-time layout assertions.
///
/// # Supported Inputs
///
/// - `#[repr(C)]` structs and unions (`#[nativeview_abi(size = N, align = A, size64 = N64)]` and
///   per-field `#[nativeview_abi(offset = O, offset64 = O64, c_type = "...")]`).
/// - `#[repr(C)]` function-pointer vtable structs (`#[nativeview_abi(vtable, slots_offset = N)]`
///   or `#[nativeview_abi(interface = CONST)]`).
/// - `#[repr(transparent)]` single-field handle newtypes (`#[nativeview_abi(name = "Nv...")]`).
/// - Unit-only `#[repr(u8|u16|u32|i32)]` enums (`#[nativeview_abi(c_prefix = "...", dart_fallback = "...")]`).
///
/// # Generated Items
///
/// - `impl NvStructSchema` / `NvUnionSchema` / `NvEnumSchema` / `NvVtableSchema` / `NvAliasSchema`
/// - `impl NvSchema` returning `AbiItemDescriptor`
/// - Compile-time `const _: ()` assertions checking `size_of`, `align_of`, and `offset_of!`
///
/// # Example
///
/// ```rust,ignore
/// use nativeview_abi::schema::NvAbi;
///
/// #[repr(C)]
/// #[derive(NvAbi)]
/// #[nativeview_abi(size = 8)]
/// pub struct PointF32 {
///     #[nativeview_abi(offset = 0)]
///     pub x: f32,
///     #[nativeview_abi(offset = 4)]
///     pub y: f32,
/// }
/// ```
#[proc_macro_derive(NvAbi, attributes(nativeview_abi))]
pub fn derive_nv_abi(input: TokenStream) -> TokenStream {
    run_derive_parsed(input, "nativeview-abi-macros", parse::parse_item_tokens, emit::emit_item)
}

/// Declares ABI constants verbatim alongside a `const` `&[AbiConstDescriptor]` metadata slice.
///
/// # Input Syntax
///
/// Starts with a header `[vis] const SLICE_NAME [(impl Type, prefix = "NV_", crate_path = "...")];`
/// followed by `const` items (optionally annotated with `#[nativeview_abi(hex|skip|name = "..."|doc = "...")]`).
///
/// # Generated Items
///
/// - Every input `const` verbatim (inside `impl Type { ... }` when `impl Type` is specified),
///   preserving doc comments and non-helper attributes.
/// - `[vis] const SLICE_NAME: &[AbiConstDescriptor]` listing every non-skipped constant.
///
/// # Example
///
/// ```rust,ignore
/// use nativeview_abi_macros::abi_consts;
///
/// abi_consts! {
///     pub const PROTOCOL_CONSTS;
///
///     /// Current wire protocol version.
///     pub const NV_WIRE_VERSION: u32 = 2;
/// }
/// ```
#[proc_macro]
pub fn abi_consts(input: TokenStream) -> TokenStream {
    match abi::expand_consts(input) {
        Ok(code) => parse_at_call_site(&code)
            .unwrap_or_else(|e| compile_error(&format!("abi_consts! emit error: {e}"))),
        Err(msg) => compile_error(&msg),
    }
}

/// Declares ABI `pub type` aliases verbatim alongside a `const` `&[AbiAliasDescriptor]` slice.
///
/// # Input Syntax
///
/// Starts with `[vis] const SLICE_NAME [(crate_path = "...")];` followed by `type` alias items
/// (optionally annotated with `#[nativeview_abi(name = "..."|target = "..."|doc = "..."|skip)]`).
///
/// # Generated Items
///
/// - Every input `type` alias verbatim with its doc comments and attributes preserved.
/// - `[vis] const SLICE_NAME: &[AbiAliasDescriptor]` for cross-language ABI codegen.
///
/// # Example
///
/// ```rust,ignore
/// use core::ffi::c_void;
/// use nativeview_abi_macros::abi_aliases;
///
/// abi_aliases! {
///     pub const HANDLE_ALIASES;
///
///     /// Opaque host application handle.
///     pub type NvAppHandle = *mut c_void;
/// }
/// ```
#[proc_macro]
pub fn abi_aliases(input: TokenStream) -> TokenStream {
    match abi::expand_aliases(input) {
        Ok(code) => parse_at_call_site(&code)
            .unwrap_or_else(|e| compile_error(&format!("abi_aliases! emit error: {e}"))),
        Err(msg) => compile_error(&msg),
    }
}

/// Declares ABI `extern "C" fn` callback typedefs alongside a `const` `&[AbiCallbackDescriptor]` slice.
///
/// # Input Syntax
///
/// Starts with `[vis] const SLICE_NAME [(crate_path = "...")];` followed by `type` aliases whose
/// right-hand side is an `extern "C" fn` (or `unsafe extern "C" fn`) with named parameters.
///
/// # Generated Items
///
/// - Every callback `type` alias verbatim with doc comments preserved.
/// - `[vis] const SLICE_NAME: &[AbiCallbackDescriptor]` with parsed parameter and return types.
///
/// # Example
///
/// ```rust,ignore
/// use core::ffi::c_void;
/// use nativeview_abi_macros::abi_callbacks;
///
/// abi_callbacks! {
///     pub const RUNTIME_CALLBACKS;
///
///     /// Wakes the host runloop from a background thread.
///     pub type NvRuntimeWakeFn = unsafe extern "C" fn(ctx: *mut c_void);
/// }
/// ```
#[proc_macro]
pub fn abi_callbacks(input: TokenStream) -> TokenStream {
    match abi::expand_callbacks(input) {
        Ok(code) => parse_at_call_site(&code)
            .unwrap_or_else(|e| compile_error(&format!("abi_callbacks! emit error: {e}"))),
        Err(msg) => compile_error(&msg),
    }
}

fn run_derive(
    input: TokenStream,
    name: &str,
    expand: fn(&[tok::Tok]) -> Result<String, String>,
) -> TokenStream {
    match expand(&tok::from_stream(input)) {
        Ok(code) => parse_at_call_site(&code)
            .unwrap_or_else(|e| compile_error(&format!("{name} emit error: {e}"))),
        Err(msg) => compile_error(&msg),
    }
}

fn run_derive_parsed<T>(
    input: TokenStream,
    name: &str,
    parse: fn(&[tok::Tok]) -> Result<T, String>,
    emit: fn(&T) -> String,
) -> TokenStream {
    match parse(&tok::from_stream(input)) {
        Ok(parsed) => parse_at_call_site(&emit(&parsed))
            .unwrap_or_else(|e| compile_error(&format!("{name} emit error: {e}"))),
        Err(msg) => compile_error(&msg),
    }
}

/// Zero-dependency derive for unit-only `#[repr(u8|u16|u32|u64|i8|i16|i32|i64)]` enums.
///
/// Supports contiguous, 1-based, sparse, and signed integer discriminants and expands strictly to
/// `::core::*` items.
///
/// # Generated Items
///
/// - `pub const COUNT: usize` — number of declared variants
/// - `pub const ALL: [Self; COUNT]` — all variants in declaration order
/// - `pub const fn as_<repr>(self) -> <repr>` — converts to the raw integer discriminant
/// - `pub const fn try_from_<repr>(raw: <repr>) -> Option<Self>` — fallible conversion
/// - `pub const fn from_<repr>(raw: <repr>) -> Self` — emitted **only** when explicitly opted in
///   with `#[repr_enum(fallback = Variant)]`
///
/// # Example
///
/// ```rust
/// use nativeview_abi_macros::ReprEnum;
///
/// #[derive(Debug, Clone, Copy, PartialEq, Eq, ReprEnum)]
/// #[repr(i32)]
/// #[repr_enum(fallback = Unknown)]
/// pub enum StatusCode {
///     Ok = 0,
///     NotFound = -404,
///     Unknown = -1,
/// }
///
/// assert_eq!(StatusCode::COUNT, 3);
/// assert_eq!(StatusCode::try_from_i32(-404), Some(StatusCode::NotFound));
/// assert_eq!(StatusCode::from_i32(999), StatusCode::Unknown);
/// ```
#[proc_macro_derive(ReprEnum, attributes(repr_enum))]
pub fn derive_repr_enum(input: TokenStream) -> TokenStream {
    run_derive_parsed(input, "ReprEnum", repr::parse, repr::emit)
}

fn compile_error(msg: &str) -> TokenStream {
    parse_at_call_site(&format!("::core::compile_error!({});", emit::quote_str(msg)))
        .expect("compile_error! must parse as TokenStream")
}

/// Parses emitted source and pins every token to `Span::call_site()`.
///
/// rustc already gives string-parsed tokens the call-site span, but rust-analyzer's proc-macro
/// server keeps the call-site anchor while replacing each range with the token's byte offset in
/// `src`. Those ranges point past the derive (often past EOF) and panic IDE features such as the
/// impls code lens (`line-index: invalid offset`). See docs/UPSTREAM.md.
fn parse_at_call_site(src: &str) -> Result<TokenStream, LexError> {
    Ok(respan(src.parse()?, Span::call_site()))
}

fn respan(stream: TokenStream, span: Span) -> TokenStream {
    stream
        .into_iter()
        .map(|mut tt| {
            if let TokenTree::Group(g) = &tt {
                tt = TokenTree::Group(Group::new(g.delimiter(), respan(g.stream(), span)));
            }
            tt.set_span(span);
            tt
        })
        .collect()
}

/// Derives `nativeview_store::NvTable` for a word-packed `NodeStore` component table struct.
///
/// Uses compile-time first-fit bin-packing over effect-matched 32-bit words, supporting narrow
/// scalars (`WordValue`), narrow `Option<T: OptWord>`, wide `Option<f32|u32|i32|Rgba>`, 64-bit
/// scalars, `Str`, and `Res<R>` fields.
///
/// # Attributes
///
/// - Container: `#[nv_table(name = "nv.example", storage = "dense"|"sparse", inherited, events = MyEvent, priority = N)]`
/// - Field: `#[effect(layout|measure|paint|composite|semantics|realize|events)]`, `#[default(expr)]`,
///   `#[bits(N)]`, `#[no_inherit]`
///
/// # Generated Items
///
/// - `unsafe impl NvTable` (plus `InheritedTable` when `inherited`, `HasEvents` when `events = E`)
/// - `impl <Table>` with `KEY` and typed `Prop` / `StrProp` / `ResProp` constants
/// - `<Table>Ref<'a>` zero-copy typed row reader
/// - `<Table>Mut<'a>` fluent typed row writer
/// - `<Table>Value` owned, value-compared snapshot (`impl TableValue`)
///
/// # Example
///
/// ```rust,ignore
/// use nativeview_store::NvTable;
///
/// #[derive(NvTable)]
/// #[nv_table(name = "app.badge", storage = "sparse")]
/// pub struct Badge {
///     /// Unread badge count.
///     #[effect(paint)]
///     #[default(0)]
///     pub count: u32,
/// }
/// ```
#[proc_macro_derive(NvTable, attributes(nv_table, effect, default, bits, no_inherit, witness))]
pub fn derive_nv_table(input: TokenStream) -> TokenStream {
    run_derive(input, "NvTable", table::derive_tokens)
}

/// Derives `nativeview_codec::{NvEncode, NvDecode}` for Tier-2 little-endian binary structs and enums.
///
/// # Supported Inputs
///
/// - Named, tuple, and unit non-generic structs.
/// - Unit-only `#[repr(u8|u16|u32|i32)]` enums and data-carrying `#[repr(u8)]` enums with explicit
///   or `#[nativeview_codec(tag = N)]` discriminants (`0..=255`).
/// - Optional `#[nativeview_codec(crate_path = "...")]` container attribute.
///
/// # Generated Items
///
/// - `impl NvEncode` encoding fields/tags in deterministic little-endian order
/// - `impl NvDecode` with conservative `MIN_ENCODED_BYTES` and strict bounds/tag validation
///
/// # Example
///
/// ```rust,ignore
/// use nativeview_codec::{NvCodec, NvDecode, NvEncode};
///
/// #[derive(Debug, PartialEq, NvCodec)]
/// pub struct CursorPos {
///     pub x: f32,
///     pub y: f32,
/// }
/// ```
#[proc_macro_derive(NvCodec, attributes(nativeview_codec))]
pub fn derive_nv_codec(input: TokenStream) -> TokenStream {
    run_derive(input, "NvCodec", codec::derive_tokens)
}

/// Derives `nativeview_store::{WordValue, OptWord}` for fieldless `#[repr(u8)]` contiguous `0..N` enums.
///
/// # Supported Inputs
///
/// - Fieldless `#[repr(u8)]` enums with `1..=256` contiguous variants (`0..N`), optional
///   `#[default]` fallback variant, and optional `#[word_enum(crate_path = "...")]`.
/// - Rejects `Unset` sentinel variants at compile time (use `Option<Self>` instead).
///
/// # Generated Items
///
/// - `COUNT`, `BITS`, `ALL`, `VALUE_SET`
/// - `to_word`, `try_from_word`, `from_word`, `opt_to_word`
/// - `impl WordValue` and `impl OptWord` (`0 = None`, `disc + 1 = Some(v)`)
///
/// # Example
///
/// ```rust,ignore
/// use nativeview_store::WordEnum;
///
/// #[derive(Debug, Clone, Copy, PartialEq, Eq, Default, WordEnum)]
/// #[repr(u8)]
/// pub enum Axis {
///     #[default]
///     Row = 0,
///     Column = 1,
/// }
/// ```
#[proc_macro_derive(WordEnum, attributes(word_enum))]
pub fn derive_word_enum(input: TokenStream) -> TokenStream {
    run_derive_parsed(input, "WordEnum", word::parse, word::emit)
}

/// Derives `nativeview_abi::EventEnum` and bitset helpers for table-scoped `#[repr(u8)]` event enums.
///
/// # Supported Inputs
///
/// - Fieldless `#[repr(u8)]` enums with `1..=32` contiguous variants (`0..N`) and optional
///   `#[event_enum(crate_path = "...")]`.
///
/// # Generated Items
///
/// - `COUNT`, `ALL`, `event_id`, `bit`, `set`, `from_event_id`
/// - `impl EventEnum`, `impl From<Self> for EventSet<Self>`, and `BitOr` combinators
///
/// # Example
///
/// ```rust,ignore
/// use nativeview_abi::EventEnum;
///
/// #[derive(Debug, Clone, Copy, PartialEq, Eq, EventEnum)]
/// #[repr(u8)]
/// pub enum PressEvent {
///     Press = 0,
///     LongPress = 1,
/// }
/// ```
#[proc_macro_derive(EventEnum, attributes(event_enum))]
pub fn derive_event_enum(input: TokenStream) -> TokenStream {
    run_derive_parsed(input, "EventEnum", event_enum::parse, event_enum::emit)
}

/// Records where functions are called, for builds that lead from the screen to the source.
///
/// - `#[origins(callers)]` on a function or an `impl` block: every function passes its caller on
///   (`#[track_caller]`).
/// - `#[origins(writes)]` on an `impl` block of a style: builders `fn(self, ..) -> Self` go through
///   `Self::record_write`, which notes the caller and what the call sets. A builder made of others
///   is one write. When it takes a closure or a reference it passes its caller on instead.
///
/// Arguments of a recorded builder must be `Clone`, or `impl Into<T>` / `impl IntoIterator` of
/// something that is. The body gets the converted value, so it has to name the type:
/// `let name: String = name.into();`.
///
/// Whether to record is up to the library, not to a feature of this crate: Cargo builds a proc
/// macro once for the whole build, whatever the libraries that use it are built with. A library
/// exports this attribute with its `origins` feature, and [`macro@without_origins`] under the same
/// name without it.
#[proc_macro_attribute]
pub fn origins(attr: TokenStream, item: TokenStream) -> TokenStream {
    match origins::expand(attr, item) {
        Ok(ts) => ts,
        Err(msg) => format!("::core::compile_error!({msg:?});").parse().unwrap_or_default(),
    }
}

/// Takes the place of [`macro@origins`] in builds that record nothing: the item stays as it is
/// written.
#[proc_macro_attribute]
pub fn without_origins(_attr: TokenStream, item: TokenStream) -> TokenStream {
    item
}
