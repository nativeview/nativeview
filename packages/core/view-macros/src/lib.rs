//! Procedural macros for Native View Engine's zero-VDOM declarative view layer and flat reactive
//! state model: [`view!`], [`#[component]`](macro@component), [`#[derive(FlatState)]`](FlatState),
//! and [`#[derive(ReactiveStore)]`](ReactiveStore).
//!
//! Most applications import these macros through the
//! [`nativeview`](https://crates.io/crates/nativeview) umbrella crate (`use nativeview::prelude::*`)
//! or `nativeview-view::prelude::*`. The parser of `view!` is `nativeview-view-syntax`, which tools use
//! too.
//!
//! ![Native View Engine Reactivity & View Macro Flow](https://nativeview.org/assets/docs/reactivity-flow.svg)
//!
//! ## Quick Start
//!
//! Combine [`#[derive(ReactiveStore)]`](ReactiveStore), [`#[component]`](macro@component), and
//! [`view!`] to write fine-grained declarative UI with zero virtual DOM diffing:
//!
//! ```rust
//! use nativeview_abi::{FrameId, SurfaceId};
//! use nativeview_view::prelude::*;
//!
//! #[derive(ReactiveStore)]
//! struct CounterState {
//!     count: i32,
//!     label: String,
//! }
//!
//! #[component]
//! fn CounterCard(state: CounterStateStore) -> impl View {
//!     view! {
//!         Node(test_id: "counter-card") {
//!             Text(move || format!("{}: {}", state.label().get(), state.count().get()))
//!         }
//!     }
//! }
//!
//! let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
//!     let state = CounterState {
//!         count: 42,
//!         label: "Clicks".into(),
//!     }
//!     .into_store();
//!     CounterCard::new(state)
//! });
//! surface.reconcile(FrameId(1));
//! assert!(surface.store().live_nodes().count() >= 2);
//! ```
//!
//! ## Macros at a Glance
//!
//! | Macro | Kind | Purpose |
//! | :--- | :--- | :--- |
//! | [`view!`] | Function-like | 1:1 typed builder sugar for `Node`, `Text`, components, string interpolation, and reactive `if` / `match` / `for ... key ...` |
//! | [`#[component]`](macro@component) | Attribute | Turns a function into a lazy concrete `View` struct with child `ScopeId`, positional `::new(...)`, setters, and typestate `::builder()` |
//! | [`#[derive(FlatState)]`](FlatState) | Derive | Compact `u32`-word slab serialization with deterministic `XXH64` `TYPE_TAG` and zero-copy `<Name>View<'a>` projections |
//! | [`#[derive(ReactiveStore)]`](ReactiveStore) | Derive | Generates a `Copy` `<Name>Store` handle with per-field reactive `FieldSignal`s and `#[ephemeral]` non-persisted fields |

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

extern crate proc_macro;

mod component;
mod crate_root;
mod flat_state;
mod reactive_store;
mod story;
mod view_macro;

use proc_macro::TokenStream;

/// Declarative 1:1 typed Rust builder sugar for `nativeview-view`.
///
/// Supports:
/// - **Elements & components**: `Node(test_id: "card", style: ...) { ... }`, `Text("Hello")`,
///   and any `#[component]` struct via its typestate `::builder()`.
/// - **Reactive & eager string interpolation**: `Text("Count: {count}")` automatically specializes
///   reactive signals vs plain values via autoref dispatch.
/// - **Fine-grained control flow**: `if cond { ... } else { ... }`, `if let Some(v) = ... { ... }`,
///   `match expr { ... }`, and keyed `for item in list key |x| x.id { ... }`.
/// - **Embedded Rust expressions**: `{my_child_view}` splices any `impl View` directly.
///
/// # Examples
///
/// ```rust
/// use nativeview_abi::{FrameId, SurfaceId};
/// use nativeview_reactive::Signal;
/// use nativeview_style::TypedStyle;
/// use nativeview_view::prelude::*;
///
/// let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
///     let show_badge = Signal::new(true);
///     let items = Signal::new(vec!["Alpha".to_owned(), "Beta".to_owned()]);
///
///     view! {
///         Node(test_id: "panel", style: TypedStyle::new().padding(12.0).gap(8.0)) {
///             Text("Dashboard")
///             if show_badge.get() {
///                 Text("Live")
///             }
///             for label in items.get() key |s| s.clone() {
///                 Text(label)
///             }
///         }
///     }
/// });
/// surface.reconcile(FrameId(1));
/// assert!(surface.store().live_nodes().count() >= 4);
/// ```
#[proc_macro]
pub fn view(input: TokenStream) -> TokenStream {
    view_macro::expand_view(input.into(), false).into()
}

/// [`view!`] for builds that lead from the screen to the source: everything it makes keeps its
/// place.
///
/// `nativeview-view` exports it as `view!` with its `origins` feature. This crate has no feature of
/// its own for that: Cargo builds a proc macro once for the whole build, whatever the libraries that
/// use it are built with.
#[proc_macro]
pub fn view_with_origins(input: TokenStream) -> TokenStream {
    view_macro::expand_view(input.into(), true).into()
}

/// Transforms a component function into a lazy concrete `View` struct executing its single
/// monomorphization-firewall `mount_body` in a fresh child `ScopeId`.
///
/// For a function `fn MyCard(...) -> impl View`, the macro generates:
/// - A concrete struct `MyCard` implementing `View` (constructing it is strictly lazy; the body
///   runs only when mounted inside a new child `ScopeId`).
/// - Positional `MyCard::new(...)` accepting required props in declaration order.
/// - Chainable setter methods `.prop_name(value)` for every prop.
/// - A compile-time-checked typestate `MyCard::builder()` (used automatically by [`view!`]).
///
/// Supported parameter attributes:
/// - `#[prop(optional)]` — optional prop initialized with `Default::default()`.
/// - `#[prop(default = expr)]` — optional prop initialized with `expr` (or `Default::default()`
///   when no expression is given).
/// - `#[prop(into)]` — accepts `impl Into<T>` in `::new(...)` and setters.
/// - `#[prop(strip_option)]` — accepts `T` directly for an `Option<T>` prop and wraps in `Some`.
///
/// # Examples
///
/// ```rust
/// use nativeview_abi::{FrameId, SurfaceId};
/// use nativeview_view::prelude::*;
///
/// #[component]
/// fn GreetingCard(
///     title: TextProp,
///     #[prop(default = 1)] level: Prop<u8>,
///     #[prop(optional, strip_option, into)] subtitle: Option<String>,
///     children: AnyView,
/// ) -> impl View {
///     let sub = subtitle.unwrap_or_default();
///     view! {
///         Node(test_id: "greeting") {
///             Text(title)
///             Text(move || format!("H{}: {sub}", level.get())),
///             {children}
///         }
///     }
/// }
///
/// // Mount via `view!` (uses typestate `::builder()`) or direct `::new(...)`.
/// let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
///     view! {
///         GreetingCard(title: "Welcome", subtitle: "Zero VDOM") {
///             Text("Body content")
///         }
///     }
/// });
/// surface.reconcile(FrameId(1));
/// assert!(surface.store().live_nodes().count() >= 4);
/// ```
#[proc_macro_attribute]
pub fn component(attr: TokenStream, item: TokenStream) -> TokenStream {
    component::expand_component(attr.into(), item.into(), false).into()
}

/// [`macro@component`] for builds that lead from the screen to the source: every use of a component
/// keeps where it stands and where its inputs were given. See [`view_with_origins!`].
#[proc_macro_attribute]
pub fn component_with_origins(attr: TokenStream, item: TokenStream) -> TokenStream {
    component::expand_component(attr.into(), item.into(), true).into()
}

/// Marks a zero-argument `fn() -> impl View` function as a discoverable component story
/// (`docs/design/studio.md` §6).
///
/// Supports optional metadata arguments:
/// `#[story(name = "...", group = "...", widths = [320, 390, 768, 1280], contexts = [...])]`.
///
/// Emits a companion `<fn_name>_story() -> StorySpec` descriptor and lazily self-registers in
/// dev/test builds with zero linker sections and zero overhead in release builds.
#[proc_macro_attribute]
pub fn story(attr: TokenStream, item: TokenStream) -> TokenStream {
    story::expand_story(attr.into(), item.into()).into()
}

/// Derives `nativeview_reactive::FlatState` (and `FlatStateOwned`) for structs and enums stored
/// inside `StateSlab` and `Signal<T>`.
///
/// Features:
/// - **Deterministic `TYPE_TAG`**: compile-time `XXH64` hash over type/field/variant layout so
///   persisted snapshots reject mismatched schemas safely.
/// - **Fixed-width fast path**: types whose fields all have known fixed word widths emit zero
///   directory header words (`FIXED_WORDS = Some(n)`).
/// - **Variable-width bounds-checked layout**: `String`, `Vec<T>`, `Option<T>`, and payload enums
///   validate offsets and lengths before creating zero-copy `<Name>View<'a>` projections.
/// - **`#[flat(view_only)]`**: skips `FlatStateOwned` when only zero-copy borrowing is needed.
///
/// # Examples
///
/// ```rust
/// use nativeview_reactive::{FlatState as _, FlatStateOwned};
/// use nativeview_view_macros::FlatState;
///
/// #[derive(Debug, Clone, PartialEq, FlatState)]
/// struct Profile {
///     id: u64,
///     name: String,
///     active: bool,
/// }
///
/// let original = Profile {
///     id: 7,
///     name: "Ada".into(),
///     active: true,
/// };
///
/// let mut words = Vec::new();
/// original.encode_words(&mut words);
/// assert_eq!(<Profile as nativeview_reactive::FlatState>::validate_words(&words), Some(words.len()));
///
/// // Borrow zero-copy fields directly from the encoded word slice.
/// let (view, _) = <Profile as nativeview_reactive::FlatState>::view_from_words(&words);
/// assert_eq!(view.id, 7);
/// assert_eq!(view.name, "Ada");
/// assert!(view.active);
///
/// // Or decode back to an owned value.
/// let (decoded, _) = Profile::decode_words(&words).expect("valid words");
/// assert_eq!(decoded, original);
/// ```
#[proc_macro_derive(FlatState, attributes(flat))]
pub fn derive_flat_state(input: TokenStream) -> TokenStream {
    flat_state::expand_flat_state(input.into()).into()
}

/// Derives `nativeview_reactive::ReactiveStore` and generates a `Copy` `<Name>Store` handle
/// (plus `<Name>Handle` alias and `<Name>FlatView<'a>`) for fine-grained per-field reactivity.
///
/// Each regular field becomes a `StateSlab`-backed `Signal<T>` paired with a `Copy`
/// `FieldSignal<T>` getter (`.field()`), signal getter (`.field_signal()`), change-deduped setter
/// (`.set_field(v)`), and mutator (`.update_field(|v| ...)`). Updating one field notifies only
/// subscribers reading that field.
///
/// Supported field attributes:
/// - `#[ephemeral]` — stored in a non-persisted `LocalSignal<T>` (skipped by snapshots).
/// - `#[ephemeral(stored)]` — stored in a non-reactive `StoredValue<T>`.
/// - `#[ephemeral(default)]` — initializes via `Default::default()` when rehydrating.
/// - `#[ephemeral(init = |view| ...)]` — derives the ephemeral field automatically from a
///   `<Name>FlatView<'_>` of the persisted fields on construction and cold-restore.
///
/// # Examples
///
/// ```rust
/// use std::cell::Cell;
/// use std::rc::Rc;
/// use nativeview_reactive::{create_effect, FlushMode, ReactiveRuntime};
/// use nativeview_view_macros::ReactiveStore;
///
/// #[derive(ReactiveStore)]
/// struct EditorState {
///     title: String,
///     cursor: u32,
///     #[ephemeral(init = |v| format!("{}@{}", v.title, v.cursor))]
///     summary: String,
/// }
///
/// let rt = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
/// rt.run(|| {
///     let store = EditorState {
///         title: "notes.md".into(),
///         cursor: 12,
///         summary: String::new(),
///     }
///     .into_store();
///
///     // `#[ephemeral(init = ...)]` runs automatically from the flat fields.
///     assert_eq!(store.summary().get(), "notes.md@12");
///
///     let title_runs = Rc::new(Cell::new(0usize));
///     let runs = Rc::clone(&title_runs);
///     create_effect(move || {
///         let _ = store.title().with(String::len);
///         runs.set(runs.get() + 1);
///     });
///     assert_eq!(title_runs.get(), 1);
///
///     // Mutating `cursor` does NOT re-run subscribers of `title`.
///     assert!(store.set_cursor(24));
///     assert_eq!(title_runs.get(), 1);
///     assert!(store.set_title("README.md".into()));
///     assert_eq!(title_runs.get(), 2);
/// });
/// ```
#[proc_macro_derive(ReactiveStore, attributes(ephemeral))]
pub fn derive_reactive_store(input: TokenStream) -> TokenStream {
    reactive_store::expand_reactive_store(input.into()).into()
}

#[cfg(test)]
mod tests {
    use nativeview_view_syntax::ByteSpan;
    use quote::quote;

    use crate::component::expand_component;
    use crate::reactive_store::expand_reactive_store;
    use crate::view_macro::FlatTokens;

    #[test]
    fn component_rejects_param_cfg_and_conflicting_prop_attrs() {
        let cases = [
            (
                quote! { fn BadCfg(#[cfg(test)] x: i32) -> impl View { () } },
                "#[cfg]",
            ),
            (
                quote! { fn BadReqOpt(#[prop(required, optional)] x: i32) -> impl View { () } },
                "mutually exclusive",
            ),
            (
                quote! { fn BadReqDef(#[prop(required, default = 1)] x: i32) -> impl View { () } },
                "mutually exclusive",
            ),
            (
                quote! { fn BadIntoProp(#[prop(into)] x: Prop<i32>) -> impl View { () } },
                "#[prop(into)]",
            ),
            (
                quote! { fn BadIntoText(#[prop(into)] x: TextProp) -> impl View { () } },
                "#[prop(into)]",
            ),
            (
                quote! { fn BadStrip(#[prop(strip_option)] x: i32) -> impl View { () } },
                "Option<T>",
            ),
        ];

        for (item, expected_substr) in cases {
            for records in [false, true] {
                let out = expand_component(quote! {}, item.clone(), records).to_string();
                assert!(
                    out.contains("compile_error") && out.contains(expected_substr),
                    "expected compile_error containing `{expected_substr}`, got: {out}"
                );
            }
        }
    }

    #[test]
    fn story_rejects_invalid_signatures_and_arguments() {
        let cases = [
            (
                quote! {},
                quote! { fn bad_arg(x: i32) -> impl View { () } },
                "zero arguments",
            ),
            (
                quote! {},
                quote! { async fn bad_async() -> impl View { () } },
                "cannot be `async`",
            ),
            (
                quote! {},
                quote! { fn bad_generic<T>() -> impl View { () } },
                "generic parameters",
            ),
            (
                quote! {},
                quote! { fn bad_return() {} },
                "must return a view",
            ),
            (
                quote! { unknown = "x" },
                quote! { fn bad_key() -> impl View { () } },
                "unknown `#[story]` argument",
            ),
            (
                quote! { name = "a", name = "b" },
                quote! { fn bad_dup() -> impl View { () } },
                "duplicate `#[story]` argument `name`",
            ),
            (
                quote! { name = "" },
                quote! { fn bad_empty() -> impl View { () } },
                "cannot be empty",
            ),
            (
                quote! { widths = [0] },
                quote! { fn bad_zero_width() -> impl View { () } },
                "1..=16384",
            ),
            (
                quote! { widths = "320" },
                quote! { fn bad_widths_type() -> impl View { () } },
                "array of positive pixel widths",
            ),
            (
                quote! {},
                quote! { struct NotAFn; },
                "expected `fn`",
            ),
        ];

        for (attr, item, expected_substr) in cases {
            let out = crate::story::expand_story(attr, item).to_string();
            assert!(
                out.contains("compile_error") && out.contains(expected_substr),
                "expected compile_error containing `{expected_substr}`, got: {out}"
            );
        }
    }

    #[test]
    fn reactive_store_rejects_mutually_exclusive_default_and_init() {
        let out = expand_reactive_store(quote! {
            struct BadStore {
                a: i32,
                #[ephemeral(default, init = |_| 0)]
                b: i32,
            }
        })
        .to_string();
        assert!(
            out.contains("compile_error") && out.contains("mutually exclusive"),
            "expected mutually exclusive error, got: {out}"
        );
    }

    #[test]
    fn flat_tokens_binary_search_slices_and_maps_offsets() {
        let ts = quote! {
            Node(test_id: "root") {
                Text("hello")
                LeafNode(test_id: "leaf")
            }
        };
        let flat = FlatTokens::new(ts, false);
        let text_pos = flat.src.find("Text").expect("Text");
        let hello_end = flat.src.find("\"hello\"").expect("hello") + "\"hello\"".len() + 1;
        let sliced = flat
            .slice_tokens(ByteSpan::new(text_pos, hello_end))
            .to_string();
        assert!(sliced.contains("Text") && sliced.contains("\"hello\""), "got: {sliced}");
        let _ = flat.first_span(ByteSpan::new(text_pos, hello_end));
        let _ = flat.span_at_offset(text_pos + 6);
        let _ = flat.span_at_offset(flat.src.len() + 5);
    }
}
