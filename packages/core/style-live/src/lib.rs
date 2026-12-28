//! Styles that change in an app that runs, without a compiler.
//!
//! `tw!` and `class: ".."` become Rust code when an app is built, so an app knows nothing about
//! class names. When somebody edits a class, `nv` translates it with the code the macros use, and
//! sends the result as a [`Expr`] program. The app calls the same `TypedStyle` builders by name, with
//! its own theme, platform and direction. The result is therefore what the next build will show.
//!
//! The same goes for the values of elements (`Node(width: Length::percent(50.0))`) and for texts.
//!
//! - `compile` (tools): [`class_program`], [`call_program`] and [`value_program`] turn source into an
//!   [`Expr`].
//! - `run` (apps, development builds only): [`Expr::apply`] and [`Expr::value`] carry it out.
//! - An [`Edit`] says at which place of the source something else stands now.
//!
//! ```rust
//! use nativeview_codec::{NvDecode, NvEncode};
//! use nativeview_style::{StyleEnv, ThemeValues, TypedStyle};
//! use nativeview_style_live::{class_program, Expr};
//!
//! let sent = class_program("opacity-50").unwrap().encode_to_vec().unwrap();
//! let program = Expr::decode_exact(&sent).unwrap();
//! let style = program
//!     .apply(TypedStyle::new(), &ThemeValues::default(), &StyleEnv::default())
//!     .unwrap();
//! assert_eq!(style, TypedStyle::new().opacity(0.5));
//! ```

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]
#![forbid(unsafe_code)]
#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]

#[cfg(feature = "compile")]
mod compile;
mod program;
#[cfg(feature = "run")]
mod run;

#[cfg(feature = "compile")]
pub use compile::{call_program, class_program, value_program, CompileError};
#[cfg(feature = "compile")]
pub use nativeview_style_lower::recipe_variant_enum_name;
pub use program::{
    Code, Edit, Expr, Field, LiveTemplate, Part, Step, TemplateCheckError, TemplateOp, ENV, STYLE,
    THEME,
};
#[cfg(feature = "run")]
pub use run::RunError;
