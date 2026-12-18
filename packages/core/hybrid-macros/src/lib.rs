//! Procedural attribute macro [`#[nativeview_hybrid_spec]`](macro@nativeview_hybrid_spec) for
//! declaring Native View Engine Direct-FFI / Hybrid FFI capability modules and views inline in
//! Rust.
//!
//! Write one declarative `mod` describing your enums (`#[nv_hybrid_enum]`), structs
//! (`#[nv_hybrid_struct]`), host/Rust capability modules (`#[nv_hybrid_module]`), and native
//! views (`#[nv_hybrid_view]`). The macro expands directly into zero-copy C-ABI bindings,
//! typed Rust clients, batch command buffers, and host adapters — while `nv codegen hybrid`
//! parses the exact same `src/spec.rs` file to emit matching C++20, Swift, Kotlin/Java, Dart,
//! and TypeScript bindings.
//!
//! Most applications depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella
//! crate (`features = ["codegen"]` re-exports this crate under `nativeview::codegen::hybrid_macros`).
//!
//! ![Module Platform Host Pipeline](https://nativeview.org/assets/docs/module-platform-host.svg)
//!
//! ## Quick Start
//!
//! Add `nativeview-hybrid-macros` alongside `nativeview-abi` in your capability module crate:
//!
//! ```toml
//! [dependencies]
//! nativeview-abi = "0.1"
//! nativeview-hybrid-macros = "0.1"
//! ```
//!
//! Declare a Direct-FFI module inline with [`#[nativeview_hybrid_spec]`](macro@nativeview_hybrid_spec):
//!
//! ```rust
//! use nativeview_abi::NvModStatus;
//! use nativeview_hybrid_macros::nativeview_hybrid_spec;
//!
//! #[nativeview_hybrid_spec(namespace = "greeter")]
//! pub mod ffi {
//!     /// Stateless Rust-implemented Direct-FFI module.
//!     #[nv_hybrid_module(name = "Greeter", binding = "direct", impl = "rust", stateless = true)]
//!     pub trait GreeterSpec {
//!         #[batchable]
//!         fn greet(name: &str) -> Result<String, NvModStatus>;
//!     }
//! }
//!
//! use ffi::GreeterHybrid;
//!
//! struct GreeterImpl;
//!
//! impl GreeterHybrid for GreeterImpl {
//!     fn greet(name: &str) -> Result<String, NvModStatus> {
//!         Ok(format!("Hello, {name}!"))
//!     }
//! }
//!
//! # fn main() {
//! assert_ne!(ffi::NV_HYBRID_FILE_SCHEMA_HASH, 0);
//! assert_eq!(GreeterImpl::greet("NativeView"), Ok("Hello, NativeView!".into()));
//! # }
//! ```
//!
//! ## Supported Spec Attributes
//!
//! Inside a `#[nativeview_hybrid_spec(namespace = "...")]` module you can declare:
//!
//! - `#[nv_hybrid_enum]` on `#[repr(u8 | u32 | i32)] pub enum` — cross-language enums and
//!   signed domain error enums.
//! - `#[nv_hybrid_struct]` on `#[repr(C)] pub struct` (POD) or owned `pub struct` (with
//!   `String`, `Vec<u8>`, `Vec<T>`, `Option<T>`).
//! - `#[nv_hybrid_module(name = "...", binding = "direct" | "vtable", impl = "host" | "rust")]`
//!   on `pub trait` — capability APIs supporting sync methods, `async fn`, `#[optional]`,
//!   `#[batchable]` command buffers, and `#[event]` / `#[event(retained)]` push events.
//! - `#[nv_hybrid_view(name = "...", binding = "vtable")]` on `pub trait` — native view
//!   contracts with `#[prop]`, `#[prop(default = ...)]`, `#[event]`, and `#[method]`, ready to
//!   export to React Native Fabric, Nitro UI, Flutter, SwiftUI, Jetpack Compose, and Web Components.
//!
//! Generated modules automatically carry `#[allow(missing_docs)]` so crates using
//! `#![warn(missing_docs)]` or `#![deny(missing_docs)]` compile cleanly without boilerplate.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

extern crate proc_macro;

use proc_macro::{Group, LexError, Span, TokenStream, TokenTree};
use syn::{AttrStyle, Attribute, Expr, ItemMod, Lit, MacroDelimiter, Meta, Visibility};

/// Expands an inline Hybrid / Direct-FFI specification module into its Rust bindings.
///
/// The macro parses the annotated `mod` with `nativeview-hybrid-spec` and replaces its body with
/// deterministic schema hashes (`NV_HYBRID_FILE_SCHEMA_HASH`), `#[repr(C)]` POD/owned types,
/// Direct-FFI client/host traits and batch command buffers (`#[nv_hybrid_module]`), and typed
/// view props/events/vtable builders (`#[nv_hybrid_view]`).
///
/// Safe module attributes (`#[doc]`, `#[allow]`, `#[deprecated]`, inner `#![allow]`) are
/// preserved verbatim, and the emitted module carries `#[allow(missing_docs)]` so consumer crates
/// can enable `#![warn(missing_docs)]` without warnings on generated items.
///
/// # Macro Arguments
///
/// - `namespace = "<snake_case>"` *(optional)* — logical namespace and generated file stem
///   (defaults to the module identifier).
///
/// # Examples
///
/// ## Direct-FFI Host Module (`#[nv_hybrid_module]`)
///
/// ```rust
/// use nativeview_abi::NvModStatus;
/// use nativeview_hybrid_macros::nativeview_hybrid_spec;
///
/// #[nativeview_hybrid_spec(namespace = "clipboard_demo")]
/// pub mod clipboard_ffi {
///     #[nv_hybrid_module(name = "Clipboard", binding = "direct", impl = "host")]
///     pub trait ClipboardSpec {
///         #[batchable]
///         fn write_text(&self, text: String) -> Result<(), NvModStatus>;
///         fn read_text(&self) -> Result<Option<String>, NvModStatus>;
///         #[event]
///         fn on_changed(&self, text: String);
///     }
/// }
///
/// struct MemoryClipboard;
///
/// impl clipboard_ffi::ClipboardBackend for MemoryClipboard {
///     fn write_text(&self, _text: &str) -> Result<(), NvModStatus> {
///         Ok(())
///     }
///     fn read_text(&self) -> Result<Option<String>, NvModStatus> {
///         Ok(Some("hello".into()))
///     }
/// }
///
/// # fn main() {
/// assert_ne!(clipboard_ffi::NV_MOD_CLIPBOARD_SCHEMA_HASH, 0);
/// # }
/// ```
///
/// ## Native View Contract (`#[nv_hybrid_view]`)
///
/// ```rust
/// use nativeview_hybrid_macros::nativeview_hybrid_spec;
///
/// #[nativeview_hybrid_spec(namespace = "video_demo")]
/// pub mod video_ffi {
///     #[nv_hybrid_enum]
///     #[repr(u32)]
///     pub enum VideoQuality {
///         Auto = 0,
///         Hd = 1,
///     }
///
///     #[nv_hybrid_view(name = "VideoSurface", binding = "vtable")]
///     pub trait VideoSurfaceSpec {
///         #[prop]
///         fn source_url(&self) -> String;
///         #[prop(default = false)]
///         fn muted(&self) -> bool;
///         #[prop(default = VideoQuality::Auto)]
///         fn quality(&self) -> VideoQuality;
///         #[event]
///         fn on_ended(&self);
///         #[method]
///         fn seek(&self, position_ms: i64);
///     }
/// }
///
/// # fn main() {
/// let props = video_ffi::VideoSurfaceProps {
///     source_url: "https://example.com/clip.mp4".into(),
///     muted: false,
///     quality: video_ffi::VideoQuality::Auto,
/// };
/// assert_eq!(props.quality, video_ffi::VideoQuality::Auto);
/// # }
/// ```
#[proc_macro_attribute]
pub fn nativeview_hybrid_spec(attr: TokenStream, item: TokenStream) -> TokenStream {
    let item_mod = match syn::parse::<ItemMod>(item) {
        Ok(m) => m,
        Err(err) => return err.into_compile_error().into(),
    };

    let base_dir = proc_macro::Span::call_site()
        .local_file()
        .and_then(|p| p.parent().map(std::path::PathBuf::from));
    let (spec, included) = match nativeview_hybrid_spec::parse_hybrid_mod_in(
        attr.into(),
        &item_mod,
        base_dir.as_deref(),
    ) {
        Ok(s) => s,
        Err(err) => {
            let span = err.span().unwrap_or_else(|| item_mod.ident.span());
            return syn::Error::new(span, err.message())
                .into_compile_error()
                .into();
        }
    };

    let body = match nativeview_hybrid_spec::generate_hybrid_rust_body_validated(&spec) {
        Ok(b) => b,
        Err(err) => {
            let span = err.span().unwrap_or_else(|| item_mod.ident.span());
            return syn::Error::new(span, err.message())
                .into_compile_error()
                .into();
        }
    };

    let (mut outer_attrs, inner_attrs) = format_module_attrs(&item_mod.attrs);
    outer_attrs.push_str("#[macro_use]\n");
    let vis = format_visibility(&item_mod.vis);
    let ident = item_mod.ident.to_string();
    let mut deps = String::new();
    for rel in &included {
        deps.push_str(&format!("const _: &[u8] = include_bytes!({rel:?});\n"));
    }
    let full_body = if inner_attrs.is_empty() && deps.is_empty() {
        body
    } else {
        format!("{inner_attrs}{deps}{body}")
    };
    let wrapped = nativeview_hybrid_spec::wrap_rust_module(&outer_attrs, &vis, &ident, &full_body);

    match parse_at_call_site(&wrapped) {
        Ok(ts) => ts,
        Err(err) => syn::Error::new(
            item_mod.ident.span(),
            format!("nativeview_hybrid_spec emit lex error: {err}"),
        )
        .into_compile_error()
        .into(),
    }
}

fn format_module_attrs(attrs: &[Attribute]) -> (String, String) {
    let mut outer = String::new();
    let mut inner = String::new();
    for attr in attrs {
        let Some(ident) = attr.path().get_ident() else {
            continue;
        };
        if !nativeview_hybrid_spec::SAFE_MODULE_ATTRS
            .iter()
            .any(|allowed| ident == *allowed)
        {
            continue;
        }
        let (target, prefix) = match attr.style {
            AttrStyle::Outer => (&mut outer, "#["),
            AttrStyle::Inner(_) => (&mut inner, "#!["),
        };
        let name = ident.to_string();
        match &attr.meta {
            Meta::Path(_) => {
                target.push_str(prefix);
                target.push_str(&name);
                target.push_str("]\n");
            }
            Meta::List(list) => {
                let (open, close) = match list.delimiter {
                    MacroDelimiter::Paren(_) => ("(", ")"),
                    MacroDelimiter::Bracket(_) => ("[", "]"),
                    MacroDelimiter::Brace(_) => ("{", "}"),
                };
                target.push_str(prefix);
                target.push_str(&name);
                target.push_str(open);
                target.push_str(&list.tokens.to_string());
                target.push_str(close);
                target.push_str("]\n");
            }
            Meta::NameValue(nv) => {
                if let Expr::Lit(syn::ExprLit {
                    lit: Lit::Str(s), ..
                }) = &nv.value
                {
                    target.push_str(prefix);
                    target.push_str(&name);
                    target.push_str(" = ");
                    target.push_str(&format!("{:?}", s.value()));
                    target.push_str("]\n");
                }
            }
        }
    }
    (outer, inner)
}

fn format_visibility(vis: &Visibility) -> String {
    match vis {
        Visibility::Public(_) => "pub ".to_owned(),
        Visibility::Inherited => String::new(),
        Visibility::Restricted(r) => {
            let mut path = String::new();
            if r.path.leading_colon.is_some() {
                path.push_str("::");
            }
            for (i, seg) in r.path.segments.iter().enumerate() {
                if i > 0 {
                    path.push_str("::");
                }
                path.push_str(&seg.ident.to_string());
            }
            if r.in_token.is_some() {
                format!("pub(in {path}) ")
            } else {
                format!("pub({path}) ")
            }
        }
    }
}

/// Parses emitted source and pins every token to [`Span::call_site()`] so `rust-analyzer` never
/// panics on `codeLens/resolve` (`docs/UPSTREAM.md`, `rust-analyzer#22482`).
fn parse_at_call_site(src: &str) -> Result<TokenStream, LexError> {
    let parsed: TokenStream = src.parse()?;
    Ok(pin_stream_to_call_site(parsed))
}

fn pin_stream_to_call_site(stream: TokenStream) -> TokenStream {
    let site = Span::call_site();
    stream
        .into_iter()
        .map(|tt| {
            let mut pinned = match tt {
                TokenTree::Group(g) => TokenTree::Group(Group::new(
                    g.delimiter(),
                    pin_stream_to_call_site(g.stream()),
                )),
                other => other,
            };
            pinned.set_span(site);
            pinned
        })
        .collect()
}
