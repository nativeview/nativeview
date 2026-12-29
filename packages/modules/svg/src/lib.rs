//! Standalone vector SVG primitive (`nv.svg` / `nv.res.svg_picture`) for
//! [Native View Engine](https://docs.rs/nativeview).
//!
//! `nativeview-svg` defines the published [`Svg`] table, the immutable content-hashed
//! [`SvgPicture`] flat op-stream resource ([`SVG_PICTURE_CODEC_DESC`]), a bounded SVG path
//! `d="..."` parser ([`parse_svg_path_data`]), opt-in runtime XML parsing (`markup`), layout
//! hooks (`layout`), and deterministic XSS-safe inline `<svg>` emission. For guides covering
//! compile-time baking (`nativeview-svg-macros::svg_picture!`), `currentColor` tinting,
//! gradients, filters, and host registration, see the module guides in
//! `packages/modules/svg/docs/` (`index.mdx`, `getting-started.mdx`,
//! `styling-and-effects.mdx`, `testing-and-platforms.mdx`).
//!
//! ![nativeview-svg Vector Paths, Fill Rules, and RTL Mirroring](https://nativeview.org/assets/docs/module-svg.svg)
//!
//! ## Quickstart
//!
//! ```rust
//! use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};
//! use nativeview_svg::{ColorRgba, Svg, SvgPicture};
//!
//! fn main() {
//!     let check = SvgPicture::from_stroked_paths(24.0, 24.0, 2.0, &["M5 13l4 4L19 7"]);
//!     assert_eq!(check.shape_count(), 1);
//!     assert!(check.has_current_color());
//!
//!     let mut store = NodeStore::new();
//!     let mut tx = store.tx();
//!     let icon = tx.create();
//!     tx.set_children(NodeId::ROOT, &[icon]);
//!     tx.edit::<Svg>(icon)
//!         .picture(Some(&check))
//!         .tint(Some(Rgba::rgb(34, 197, 94)));
//!     tx.commit_into(&mut ChangeSet::default());
//!
//!     let html = check.to_inline_svg_html(24.0, 24.0, Some(ColorRgba::rgb(34, 197, 94)));
//!     assert!(html.contains("viewBox=\"0 0 24 24\""));
//!     assert!(html.contains("#22c55e"));
//! }
//! ```
//!
//! ## Platforms & Feature Flags
//!
//! Every native leaf replays the same validated flat word stream onto its platform vector API:
//! Skia (`nativeview-svg-skia`), Web/WASM (`nativeview-svg-web`), Apple/SwiftUI (CoreGraphics +
//! CoreImage), Android Views & Jetpack Compose (`android.graphics.Path`), Windows (Direct2D 1.1),
//! Linux GTK4 (Cairo), Linux Qt 6 (`QPainter`), and Dart/Flutter (`dart:ui`).
//!
//! - `markup`: runtime `<svg>` XML parser (`SvgPicture::from_markup`, `SvgMarkupResourceDecoder`,
//!   `SvgMarkupError`). Leave off when baking icons at compile time via `nativeview-svg-macros`.
//! - `layout`: `SvgMeasureHook` and `SvgHitTestHook` for `LaidOutScene`.
//! - `proc-macro`: token builders (`macro_support`) shared by SVG/icon proc-macro crates.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

mod arc;
mod decoder;
mod desc;
pub mod direct;
mod emit;
mod flat;
mod gradient;
#[cfg(feature = "layout")]
pub mod layout_hooks;
#[cfg(all(feature = "proc-macro", not(target_family = "wasm")))]
pub mod macro_support;
#[cfg(feature = "markup")]
mod markup;
pub mod path_parser;
mod picture;
pub mod runtime_service;
mod shape;
#[macro_use]
pub mod spec;
#[cfg(all(feature = "cdylib", nv_runtime_module))]
mod cdylib_exports;

#[cfg(feature = "layout")]
pub use layout_hooks::{SvgHitTestHook, SvgMeasureHook};

#[cfg(feature = "markup")]
pub use decoder::SvgMarkupResourceDecoder;
pub use decoder::{svg_decoders, SvgFlatResourceDecoder};
#[cfg(feature = "markup")]
pub use markup::{SvgMarkupError, MAX_SVG_MARKUP_BYTES};

pub use nativeview_abi::norm_zero_f32;
pub use arc::{circle_path, CircularArc};
pub use desc::{
    GRADIENT_SLOT_FILL, GRADIENT_SLOT_STROKE, MAX_SVG_DASH_PAIRS, MAX_SVG_FILTER_SIGMA,
    MAX_SVG_GRADIENT_STOPS, MAX_SVG_MORPHOLOGY_RADIUS, MAX_SVG_SCOPE_DEPTH, MORPHOLOGY_DILATE,
    MORPHOLOGY_ERODE, PAINT_EVEN_ODD, PAINT_FILL, PAINT_FILL_CURRENT_COLOR, PAINT_FILL_GRADIENT,
    PAINT_STROKE, PAINT_STROKE_CAP_BUTT, PAINT_STROKE_CAP_SQUARE, PAINT_STROKE_CURRENT_COLOR,
    PAINT_STROKE_GRADIENT, PAINT_STROKE_JOIN_BEVEL, PAINT_STROKE_JOIN_MITER, SPREAD_PAD,
    SPREAD_REFLECT, SPREAD_REPEAT, SVG_PICTURE_CODEC_DESC,
};
pub use direct::DirectSvgEngine;
pub use emit::{view_box_transform, write_path_data_into};
pub use runtime_service::{
    register_svg_direct_service, svg_runtime_service, unregister_svg_direct_service,
    wire_to_direct_svg_service, SvgRuntimeServiceHandle, SvgRuntimeServiceOps,
};
pub use flat::{
    compute_svg_content_hash, compute_svg_items_content_hash, SvgOpIter, SvgOpVisitor,
    SvgPictureView, SvgStreamOp, VectorPathCmdsIter, VectorShapeView, VectorShapesIter,
};
pub use gradient::{
    Affine2D, DropShadow, Gradient, GradientStop, LayerEffect, LinearGradient, MorphologyEffect,
    MorphologyOperator, OpenGradientBuilder, PathGradients, RadialGradient, SpreadMethod,
    StrokeDash,
};
pub use picture::{
    parse_svg_path_data, FillRule, Paint, StrokeCap, StrokeJoin, SvgItem, SvgPicture,
    VectorPathCmd, VectorShape, MAX_SVG_PATH_COMMANDS, MAX_SVG_PATH_INPUT_BYTES,
};

pub use nativeview_abi::ColorRgba;
use nativeview_store::{NvTable, Res, Rgba};

/// Typed resource proof emitted by the SVG and icon macros after host-side validation.
#[doc(hidden)]
pub type BakedSvgWords = nativeview_store::PrevalidatedWords<'static, SvgPicture>;

/// Vector SVG node table (`nv.svg`).
#[derive(NvTable)]
#[nv_table(name = "nv.svg", storage = "sparse", flags = "publish", priority = 110)]
pub struct Svg {
    /// Interned [`SvgPicture`] flat op-stream resource drawn for this node.
    #[effect(realize, measure, paint)]
    pub picture: Res<SvgPicture>,
    /// The CSS `color` for `currentColor` paints ([`Paint::CurrentColor`], keeping their opacity);
    /// fixed colors never change. `None` inherits the node's resolved text color (`Typography::color`,
    /// defaulting to opaque black when unset).
    #[effect(paint)]
    pub tint: Option<Rgba>,
    /// Mirror horizontally under RTL layouts (`[dir=rtl]`).
    #[effect(paint)]
    pub mirror_directional: bool,
}

/// Maximum number of painted shapes accepted in one [`SvgPicture`].
pub const MAX_SVG_SHAPES: usize = 4096;
/// Maximum number of path commands accepted in a single [`VectorShape`].
pub const MAX_SVG_CMDS: usize = 65536;
/// Upper bound on flat ops (path commands plus one `PaintPath` per shape) in one picture.
pub const MAX_SVG_OPS: usize = 1 << 20;

#[cfg(doctest)]
mod mdx_doctests {
    #[doc = include_str!("../docs/index.mdx")]
    mod index {}

    #[doc = include_str!("../docs/getting-started.mdx")]
    mod getting_started {}

    #[doc = include_str!("../docs/styling-and-effects.mdx")]
    mod styling_and_effects {}

    #[doc = include_str!("../docs/testing-and-platforms.mdx")]
    mod testing_and_platforms {}
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use nativeview_store::wire::{WireDecoder, WireEncoder};
    use nativeview_store::{ChangeSet, FlatResource, NodeId, NodeStore, ValidatedWords};

    #[test]
    fn codec_desc_matches_flat_resource() {
        assert_eq!(nativeview_abi::Key64::of(SVG_PICTURE_CODEC_DESC.kind_name), SvgPicture::KIND);
        assert_eq!(SVG_PICTURE_CODEC_DESC.max_ops as usize, MAX_SVG_OPS);
        assert_eq!(SVG_PICTURE_CODEC_DESC.header.len(), 6, "hash lo/hi + viewBox");
        let names: Vec<_> = SVG_PICTURE_CODEC_DESC.ops.iter().map(|o| (o.name, o.opcode)).collect();
        assert_eq!(
            names,
            [
                ("MoveTo", 1),
                ("LineTo", 2),
                ("QuadTo", 3),
                ("CubicTo", 4),
                ("Close", 5),
                ("PaintPath", 6),
                ("BeginLinearGradient", 7),
                ("BeginRadialGradient", 8),
                ("GradientStop", 9),
                ("StrokeDashPair", 10),
                ("StrokeDashOffset", 11),
                ("PushClip", 12),
                ("PopClip", 13),
                ("PushLayer", 14),
                ("PopLayer", 15),
                ("SetLayerMorphology", 16),
            ]
        );
        let morph = SVG_PICTURE_CODEC_DESC.ops.last().expect("SetLayerMorphology op");
        let morph_fields: Vec<_> = morph.fields.iter().map(|f| f.name).collect();
        assert_eq!(morph_fields, ["morph_op", "rx", "ry", "shadow_spread"]);
        assert_eq!(
            (PAINT_FILL, PAINT_STROKE, PAINT_EVEN_ODD, PAINT_FILL_CURRENT_COLOR, PAINT_STROKE_CURRENT_COLOR),
            (1, 2, 4, 8, 16)
        );
    }

    #[test]
    fn tint_reaches_only_current_color_and_keeps_its_opacity() {
        let tint = ColorRgba::rgba(32, 96, 192, 204);
        let fixed = Paint::Color(ColorRgba::rgba(255, 128, 0, 153));
        assert_eq!((fixed.resolve(None), fixed.resolve(Some(tint))), (ColorRgba::rgba(255, 128, 0, 153), ColorRgba::rgba(255, 128, 0, 153)));
        assert_eq!(Paint::CURRENT_COLOR.resolve(None), ColorRgba::BLACK);
        assert_eq!(Paint::CURRENT_COLOR.resolve(Some(tint)), tint);
        // `(tint.a * alpha + 127) / 255` (round to nearest, exact at both ends). The host drivers
        // repeat these vectors; the last three tell rounding from truncation.
        for (tint_a, alpha, want) in [(204, 153, 122), (255, 153, 153), (204, 255, 204), (255, 0, 0), (0, 255, 0), (128, 128, 64), (128, 129, 65), (3, 128, 2), (254, 1, 1)] {
            let got = Paint::CurrentColor { alpha }.resolve(Some(ColorRgba { a: tint_a, ..tint }));
            assert_eq!(got, ColorRgba { a: want, ..tint }, "tint.a {tint_a} alpha {alpha}");
        }
        let shape = VectorShape::filled(vec![VectorPathCmd::Close], Paint::CurrentColor { alpha: 153 })
            .with_stroke(ColorRgba::rgb(1, 2, 3), 1.0);
        assert_eq!(shape.effective_colors(Some(tint)), (Some(ColorRgba { a: 122, ..tint }), Some(ColorRgba::rgb(1, 2, 3))));
        let line = VectorShape::stroked(vec![VectorPathCmd::Close], Paint::CURRENT_COLOR, 1.0);
        assert_eq!(line.effective_colors(Some(tint)), (None, Some(tint)), "a tint never adds a fill");
    }

    #[test]
    fn current_color_alpha_is_the_nearest_product_for_every_input() {
        // `t * a / 255` is never exactly half-way (255 is odd), so nearest is unambiguous.
        for tint_a in 0..=255u8 {
            for alpha in 0..=255u8 {
                let want = (f64::from(tint_a) * f64::from(alpha) / 255.0).round() as u8;
                let got = Paint::CurrentColor { alpha }.resolve(Some(ColorRgba::rgba(1, 2, 3, tint_a)));
                assert_eq!(got.a, want, "tint.a {tint_a} alpha {alpha}");
            }
        }
    }

    #[test]
    fn svg_table_and_picture_resource_roundtrip() {
        let pic = SvgPicture::from_paths(24.0, 24.0, &["M0 0 L24 24 Z"]);
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<Svg>(n)
            .picture(Some(&pic))
            .tint(Some(Rgba::rgb(10, 20, 30)))
            .mirror_directional(true);
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);

        let row = store.try_row::<Svg>(n).unwrap();
        assert_eq!(row.tint(), Some(Rgba::rgb(10, 20, 30)));
        assert!(row.mirror_directional());
        let got = store.resource::<SvgPicture>(row.picture()).unwrap();
        assert_eq!(got.content_hash(), pic.content_hash);
        assert_eq!(got.view_box(), pic.view_box);
        assert_eq!(got.shapes().count(), 1);
        assert_eq!(got.to_owned(), pic);

        let mut words = Vec::new();
        assert!(pic.write_words(&mut words));
        let vw = ValidatedWords::<SvgPicture>::try_new(&words).expect("valid flat SvgPicture");
        assert_eq!(SvgPicture::view(vw).to_owned(), pic);
        assert!(!SvgPicture::validate(&[]));
        assert!(!SvgPicture::validate(&[0, 0, 0, 0, 0, 0, 99999]));
    }

    #[test]
    fn svg_flat_resource_roundtrips_all_variants_rejects_spoofed_hash_and_caps() {
        let rich = SvgPicture::new(
            (1.0, 2.0, 64.0, 48.0),
            vec![
                VectorShape {
                    path: Arc::from([
                        VectorPathCmd::MoveTo(0.0, 0.0),
                        VectorPathCmd::LineTo(12.5, 4.0),
                        VectorPathCmd::QuadTo(16.0, 8.0, 24.0, 16.0),
                        VectorPathCmd::CubicTo(28.0, 20.0, 32.0, 12.0, 48.0, 36.0),
                        VectorPathCmd::Close,
                    ]),
                    fill: Some(Paint::Color(ColorRgba::rgba(10, 20, 30, 200))),
                    stroke: Some(Paint::CurrentColor { alpha: 128 }),
                    stroke_width: 2.5,
                    stroke_cap: StrokeCap::Round,
                    stroke_join: StrokeJoin::Round,
                    fill_rule: FillRule::EvenOdd,
                    fill_gradient: None,
                    stroke_gradient: None,
                    stroke_dash: None,
                },
                VectorShape {
                    path: Arc::from([VectorPathCmd::MoveTo(4.0, 4.0), VectorPathCmd::Close]),
                    fill: None,
                    stroke: None,
                    stroke_width: 0.0,
                    stroke_cap: StrokeCap::Round,
                    stroke_join: StrokeJoin::Round,
                    fill_rule: FillRule::NonZero,
                    fill_gradient: None,
                    stroke_gradient: None,
                    stroke_dash: None,
                },
            ],
        );

        let mut words = Vec::new();
        assert!(rich.write_words(&mut words));
        let vw = ValidatedWords::<SvgPicture>::try_new(&words).expect("valid rich SvgPicture");
        assert_eq!(SvgPicture::view(vw).to_owned(), rich);

        // Per-word truncation across the entire flat buffer must fail cleanly.
        for cut in 0..words.len() {
            assert!(!SvgPicture::validate(&words[..cut]), "cut {cut} must fail");
        }
        // Trailing word rejected.
        let mut trailing = words.clone();
        trailing.push(0);
        assert!(!SvgPicture::validate(&trailing));

        // Spoofed `content_hash` MUST be rejected (prevents process-global `SvgCache` poisoning).
        let mut spoofed = words.clone();
        spoofed[1] ^= 1;
        assert!(!SvgPicture::validate(&spoofed), "spoofed content_hash lo must fail");
        let mut spoofed_hi = words.clone();
        spoofed_hi[2] ^= 0x8000_0000;
        assert!(!SvgPicture::validate(&spoofed_hi), "spoofed content_hash hi must fail");
        // Tampered coordinate with stale hash must also fail.
        let mut tampered_coord = words.clone();
        tampered_coord[3] = 999.0f32.to_bits();
        assert!(!SvgPicture::validate(&tampered_coord), "tampered viewBox with stale hash must fail");
        // A wrong op count can never re-frame the same words.
        for delta in [1u32, u32::MAX] {
            let mut recount = words.clone();
            recount[0] = recount[0].wrapping_add(delta);
            assert!(!SvgPicture::validate(&recount), "op_count {delta:+} must fail");
        }

        // Non-finite geometry is rejected even where it would leave the hash plausible.
        let zero = 0.0f32.to_bits();
        let zero_positions: Vec<usize> =
            (3..words.len()).filter(|&i| words[i] == zero).collect();
        assert!(zero_positions.len() >= 3, "fixture has zero viewBox origin + zero stroke width");
        for &i in &zero_positions {
            for poison in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
                let mut poisoned = words.clone();
                poisoned[i] = poison.to_bits();
                assert!(!SvgPicture::validate(&poisoned), "non-finite word {i} must fail");
            }
        }
        // Degenerate extents and negative stroke widths are rejected too (on write and on read).
        // Fixtures carry a correctly recomputed hash, so only the new checks can reject them.
        let rehashed = |view_box: (f32, f32, f32, f32), shapes: Arc<[VectorShape]>| {
            SvgPicture::from_raw_shapes(view_box, shapes)
        };
        let rich_shapes: Arc<[VectorShape]> = Arc::from(rich.shapes().as_ref());
        let zero_extent = rehashed((0.0, 0.0, 0.0, 24.0), Arc::clone(&rich_shapes));
        assert!(!zero_extent.write_words(&mut Vec::new()), "zero-width viewBox must not intern");
        let mut neg_shapes = rich_shapes.to_vec();
        neg_shapes[0].stroke_width = -1.0;
        let neg_stroke = rehashed(rich.view_box, Arc::from(neg_shapes));
        assert!(!neg_stroke.write_words(&mut Vec::new()), "negative stroke width must not intern");
        let mut ok_shapes = rich_shapes.to_vec();
        ok_shapes[0].stroke_width = 3.0;
        assert!(rehashed(rich.view_box, Arc::from(ok_shapes)).write_words(&mut Vec::new()));

        // End-to-end wire test: legitimate SvgPicture passes, tampered wire payload is rejected on replica.
        let mut prod = NodeStore::new();
        let mut tx = prod.tx();
        let node = tx.create();
        tx.set_children(NodeId::ROOT, &[node]);
        tx.edit::<Svg>(node).picture(Some(&rich));
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);
        let mut wire = Vec::new();
        WireEncoder::default().encode(&prod, &changes, &mut wire);

        let mut replica = NodeStore::replica();
        let mut dec = WireDecoder::default();
        let mut rtx = replica.tx();
        dec.apply(&mut rtx, &wire).unwrap();
        rtx.commit_into(&mut ChangeSet::default());
        let rid = replica.try_row::<Svg>(node).unwrap().picture();
        assert_eq!(replica.resource::<SvgPicture>(rid).unwrap().to_owned(), rich);

        // Tamper with the encoded content_hash bytes inside the wire frame -> replica refuses to view it.
        let hash_bytes = rich.content_hash.to_le_bytes();
        let pos = wire
            .windows(8)
            .position(|w| w == hash_bytes)
            .expect("content_hash present in wire frame");
        let mut poisoned_wire = wire.clone();
        poisoned_wire[pos] ^= 0xFF;
        let mut poisoned_replica = NodeStore::replica();
        let mut pdec = WireDecoder::default();
        let mut prtx = poisoned_replica.tx();
        pdec.apply(&mut prtx, &poisoned_wire).unwrap();
        prtx.commit_into(&mut ChangeSet::default());
        let prid = poisoned_replica.try_row::<Svg>(node).unwrap().picture();
        assert!(
            poisoned_replica.resource::<SvgPicture>(prid).is_none(),
            "wire replica must reject SvgPicture with forged content_hash before cache lookup"
        );

        // Bad paint flags, paints without their flag, unknown opcodes, and dangling (never
        // painted) commands are rejected, each with a correctly recomputed hash.
        let rehash = |mut w: Vec<u32>| {
            let mut h = nativeview_abi::Xxh64Hasher::new(0);
            w[3..].iter().for_each(|&x| h.update_u32(x));
            let d = h.digest();
            (w[1], w[2]) = (d as u32, (d >> 32) as u32);
            w
        };
        assert!(SvgPicture::validate(&rehash(words.clone())));
        // First shape: MoveTo(3) LineTo(3) QuadTo(5) CubicTo(7) Close(1) = 19 words after the header.
        let paint = 7 + 19;
        assert_eq!(words[paint], 6, "PaintPath opcode");
        assert_eq!(words[paint + 1], PAINT_FILL | PAINT_STROKE | PAINT_STROKE_CURRENT_COLOR | PAINT_EVEN_ODD);
        assert_eq!(words[paint + 3], 128 << 24, "currentColor stores its untinted color: black at its opacity");
        let second_paint = words.len() - 5;
        for (word, value) in [
            (paint + 1, words[paint + 1] | 1 << 11),
            (paint + 1, words[paint + 1] | PAINT_STROKE_CAP_BUTT | PAINT_STROKE_CAP_SQUARE),
            (paint + 1, words[paint + 1] | PAINT_STROKE_JOIN_MITER | PAINT_STROKE_JOIN_BEVEL),
            (paint + 1, 0),
            (7, 77),
            (paint + 4, (-1.0f32).to_bits()),
            // A `currentColor` word carries only alpha; the flag needs its paint.
            (paint + 1, words[paint + 1] | PAINT_FILL_CURRENT_COLOR),
            (paint + 3, words[paint + 3] | 1),
            (second_paint + 1, PAINT_STROKE_CURRENT_COLOR),
            (second_paint + 1, PAINT_FILL_CURRENT_COLOR),
            (second_paint + 1, PAINT_STROKE_CAP_BUTT),
            (second_paint + 1, PAINT_STROKE_JOIN_MITER),
        ] {
            let mut bad = words.clone();
            bad[word] = value;
            assert!(!SvgPicture::validate(&rehash(bad)), "word {word} = {value:#x} must fail");
        }
        assert_eq!(words[second_paint], 6);
        let mut unpainted = words[..second_paint].to_vec();
        unpainted[0] -= 1;
        assert!(!SvgPicture::validate(&rehash(unpainted)), "dangling path must fail");

        // Encode-side caps reject MAX_SVG_SHAPES + 1 and MAX_SVG_CMDS + 1 without partial output.
        let dummy_shape = VectorShape::filled(vec![VectorPathCmd::Close], ColorRgba::BLACK);
        let too_many_shapes =
            SvgPicture::new((0.0, 0.0, 10.0, 10.0), vec![dummy_shape; MAX_SVG_SHAPES + 1]);
        let mut out_rollback = vec![0xDEAD_BEEFu32];
        assert!(!too_many_shapes.write_words(&mut out_rollback));
        assert_eq!(out_rollback, vec![0xDEAD_BEEFu32]);

        let too_many_cmds = SvgPicture::new(
            (0.0, 0.0, 10.0, 10.0),
            vec![VectorShape::filled(
                vec![VectorPathCmd::Close; MAX_SVG_CMDS + 1],
                ColorRgba::BLACK,
            )],
        );
        let mut out_cmds = vec![0xCAFE_BABEu32];
        assert!(!too_many_cmds.write_words(&mut out_cmds));
        assert_eq!(out_cmds, vec![0xCAFE_BABEu32]);
    }
}
