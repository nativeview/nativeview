//! Freehand ink stroke capture, zero-lag tip smoothing, pressure/velocity variable-width
//! outlines, undo/redo, time replay, SVG export, and compact versioned binary persistence for
//! **Native View Engine**.
//!
//! `nativeview-ink` is a pure-Rust data and geometry module with zero OS or rendering leaves:
//! its outlines emit canonical [`nativeview_abi::svg_path::SvgPathCmd`] paths (directly compatible
//! with `nativeview-svg` across every host), optional [`nativeview_canvas::CanvasPainter`] draw
//! calls (`canvas` feature, enabled by default), standalone `<svg>` text, and versioned binary
//! payloads encoded with `nativeview-codec`.
//!
//! ## Quick Start
//!
//! ```rust
//! use nativeview_ink::{
//!     InkDocument, InkPoint, InkRect, InkSession, PointerKind, SvgExportOptions,
//! };
//!
//! let mut session = InkSession::new(320.0, 120.0);
//! assert!(session.begin(1, PointerKind::Pen, InkPoint::new(16.0, 64.0, 0, Some(0.3)), None));
//! session.extend(1, PointerKind::Pen, InkPoint::new(96.0, 42.0, 12_000, Some(0.75)));
//! session.extend(1, PointerKind::Pen, InkPoint::new(220.0, 74.0, 28_000, Some(0.5)));
//! assert!(session.end(1));
//!
//! let trimmed = session.trim(4.0);
//! let svg = trimmed.to_svg(&SvgExportOptions::default());
//! assert!(svg.contains("<svg "));
//! assert!(svg.contains("<path "));
//!
//! let bytes = trimmed.encode().expect("encode");
//! let restored = InkDocument::decode(&bytes).expect("decode");
//! assert_eq!(restored, trimmed);
//!
//! let fitted = trimmed.scale_to_box(InkRect::new(0.0, 0.0, 160.0, 60.0), true);
//! assert!(fitted.bounds().is_some());
//! ```

#![cfg_attr(docsrs, feature(doc_cfg))]
#![cfg_attr(doctest, doc = include_str!("../README.md"))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod codec;
pub mod document;
pub mod outline;
pub mod session;
pub mod svg;
pub mod types;

pub use codec::{
    decode, encode, encode_into, InkBinaryEncoding, INK_BINARY_MAGIC, INK_BINARY_VERSION,
    MAX_INK_POINTS_PER_STROKE, MAX_INK_STROKES,
};
pub use document::{InkDocument, InkStroke};
pub use nativeview_abi::svg_path::SvgPathCmd;
pub use nativeview_abi::ColorRgba;
pub use nativeview_codec::CodecError;
pub use nativeview_physics::PalmRejectionConfig;
pub use outline::{SpinePoint, StrokeOutline};
pub use session::InkSession;
pub use svg::{to_svg, write_outline_svg_path_d, write_svg_into, SvgExportOptions};
pub use types::{
    ExtendDelta, ExtendOutcome, InkEventOutcome, InkPoint, InkRect, PointerKind, ResizePolicy,
    StrokeStyle,
};

#[cfg(doctest)]
#[allow(rustdoc::invalid_codeblock_attributes)]
mod mdx_doctests {
    #[doc = include_str!("../docs/index.mdx")]
    mod index {}

    #[doc = include_str!("../docs/getting-started.mdx")]
    mod getting_started {}
}
