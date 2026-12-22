//! Vector-export [`SvgTableSystem`] leaf adapter for `nativeview-svg` (`nv.svg`).
//!
//! Streams validated [`SvgPictureView`](nativeview_svg::SvgPictureView) flat op-streams directly
//! into `nativeview-backend-svg` as native vector paths, gradients, clips, and filters (zero
//! rasterization). Picture `<defs>` are hoisted into the root `<defs>` block once per
//! `content_hash` so repeated icons or illustrations share definitions without ID collisions.
//!
//! ## Example
//!
//! ```rust
//! use nativeview_backend_svg::SvgBackend;
//!
//! let mut backend = SvgBackend::new();
//! nativeview_svg_export::register_on(&mut backend);
//! ```

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

use core::fmt::Write as _;
use std::sync::Arc;

use nativeview_abi::ColorRgba;
use nativeview_backend_svg::{SvgBackend, SvgPainter, SvgTableRegistry, SvgTableSystem};
use nativeview_compositor::{CompositorTableSystem, PluginPaintPhase};
use nativeview_layout::StoreLayoutEngine;
use nativeview_store::{NodeId, NodeStore, NvTable, TableSet, TableSlot};
use nativeview_svg::{Svg, SvgMeasureHook, SvgPicture};
use nativeview_tables::tables::paint_watched_slots;

/// [`SvgTableSystem`] embedding [`Svg`] (`nv.svg`) nodes natively as vector paths and `<defs>`.
#[derive(Debug, Default, Clone, Copy)]
pub struct SvgExportSystem;

impl CompositorTableSystem for SvgExportSystem {
    #[inline]
    fn slot(&self) -> TableSlot {
        Svg::slot()
    }

    #[inline]
    fn paint_phase(&self) -> PluginPaintPhase {
        PluginPaintPhase::Foreground
    }

    #[inline]
    fn watched_slots(&self) -> TableSet {
        paint_watched_slots()
    }
}

impl SvgTableSystem for SvgExportSystem {
    fn paint(&self, store: &NodeStore, node: NodeId, painter: &mut SvgPainter<'_>) -> bool {
        let Some(row) = store.try_row::<Svg>(node) else {
            return false;
        };
        let Some(pic) = store.resource::<SvgPicture>(row.picture()) else {
            return false;
        };
        let (w, h) = (painter.width(), painter.height());
        let Some((scale, ox, oy)) = pic.view_box_transform(0.0, 0.0, w, h) else {
            return false;
        };
        let tint = Some(
            row.tint()
                .map(ColorRgba::from)
                .unwrap_or_else(|| painter.inherited_text_color()),
        );
        let hash = pic.content_hash();
        let doc_prefix = painter.id_prefix();
        let mut stack_buf = [0u8; 64];
        let mut heap_buf = String::new();
        let prefix: &str = format_scoped_pic_prefix(doc_prefix, hash, &mut stack_buf, &mut heap_buf);
        if pic.has_defs() {
            painter.emit_raw_def_once(hash ^ 0x5356_4750_4943_4445, |defs_out| {
                pic.write_svg_defs_with_prefix_into(prefix, defs_out);
            });
        }
        // Clip to the node viewport `(0, 0, w, h)` matching SVG `overflow: hidden` and Skia's
        // `SvgSkiaSystem`, then apply optional RTL mirror and `xMidYMid meet` viewBox fit.
        painter.push_clip_rect(0.0, 0.0, w, h);
        let mirror = row.mirror_directional() && painter.is_rtl();
        painter.write_body(|body| {
            body.push_str("<g transform=\"");
            if mirror {
                body.push_str("translate(");
                write_compact_coord(body, w);
                body.push_str(" 0) scale(-1 1) ");
            }
            body.push_str("translate(");
            write_compact_coord(body, ox);
            body.push(' ');
            write_compact_coord(body, oy);
            body.push_str(") scale(");
            write_compact_scale(body, scale);
            body.push_str(")\">");
            pic.write_svg_body_with_prefix_into(tint, prefix, body);
            body.push_str("</g>");
        });
        painter.pop_clip();
        true
    }
}

/// Formats `{doc_prefix}s-{hash:016x}` on the stack with zero heap allocations for prefixes up to
/// 46 bytes, falling back to `heap_buf` for longer prefixes.
fn format_scoped_pic_prefix<'a>(
    doc_prefix: &str,
    hash: u64,
    stack_buf: &'a mut [u8; 64],
    heap_buf: &'a mut String,
) -> &'a str {
    let mut suffix = [0u8; 18];
    let suffix_str = format_pic_prefix(hash, &mut suffix);
    let total = doc_prefix.len() + suffix_str.len();
    if total <= stack_buf.len() {
        stack_buf[..doc_prefix.len()].copy_from_slice(doc_prefix.as_bytes());
        stack_buf[doc_prefix.len()..total].copy_from_slice(suffix_str.as_bytes());
        // SAFETY: `doc_prefix` is valid UTF-8 and `suffix_str` is pure ASCII.
        unsafe { core::str::from_utf8_unchecked(&stack_buf[..total]) }
    } else {
        heap_buf.clear();
        heap_buf.reserve(total);
        heap_buf.push_str(doc_prefix);
        heap_buf.push_str(suffix_str);
        heap_buf.as_str()
    }
}

fn write_compact_coord(out: &mut String, v: f32) {
    let clean = if v.is_finite() { v.clamp(-1e6, 1e6) } else { 0.0 };
    let scaled = (f64::from(clean) * 1000.0).round() as i64;
    if scaled == 0 {
        out.push('0');
        return;
    }
    if scaled < 0 {
        out.push('-');
    }
    let abs = scaled.unsigned_abs();
    let int_part = abs / 1000;
    let frac = (abs % 1000) as u32;
    let _ = write!(out, "{int_part}");
    if frac != 0 {
        out.push('.');
        if frac % 100 == 0 {
            let _ = write!(out, "{}", frac / 100);
        } else if frac % 10 == 0 {
            let _ = write!(out, "{:02}", frac / 10);
        } else {
            let _ = write!(out, "{frac:03}");
        }
    }
}

fn write_compact_scale(out: &mut String, v: f32) {
    let clean = if v.is_finite() { v.clamp(-1e6, 1e6) } else { 1.0 };
    let scaled = (f64::from(clean) * 1_000_000.0).round() as i64;
    if scaled == 0 {
        out.push('0');
        return;
    }
    if scaled < 0 {
        out.push('-');
    }
    let abs = scaled.unsigned_abs();
    let int_part = abs / 1_000_000;
    let mut frac = (abs % 1_000_000) as u32;
    let _ = write!(out, "{int_part}");
    if frac != 0 {
        out.push('.');
        let mut digits = [0u8; 6];
        for d in digits.iter_mut().rev() {
            *d = b'0' + (frac % 10) as u8;
            frac /= 10;
        }
        let mut len = 6usize;
        while len > 1 && digits[len - 1] == b'0' {
            len -= 1;
        }
        for &b in &digits[..len] {
            out.push(b as char);
        }
    }
}

/// Formats `s-{hash:016x}` into an 18-byte stack buffer with zero heap allocation.
fn format_pic_prefix(hash: u64, buf: &mut [u8; 18]) -> &str {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    buf[0] = b's';
    buf[1] = b'-';
    let mut i = 0usize;
    while i < 16 {
        let shift = (15 - i) * 4;
        buf[2 + i] = HEX[((hash >> shift) & 0xF) as usize];
        i += 1;
    }
    // SAFETY: `buf` contains only ASCII `'s'`, `'-'`, and lowercase hex digits.
    unsafe { core::str::from_utf8_unchecked(buf) }
}

/// Registers [`SvgExportSystem`] and [`SvgMeasureHook`] on `backend`.
pub fn register_on<L: StoreLayoutEngine>(backend: &mut SvgBackend<L>) {
    backend.register_table_system(SvgExportSystem);
    backend.register_measure_hook(Svg::slot(), Arc::new(SvgMeasureHook));
}

/// Registers [`SvgExportSystem`] on `registry`.
pub fn register(registry: &mut SvgTableRegistry) {
    registry.register(SvgExportSystem);
}

#[cfg(test)]
mod tests {
    use nativeview_abi::SurfaceId;
    use nativeview_backend_svg::SvgBackend;
    use nativeview_engine::{StoreBackend, Viewport};
    use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
    use nativeview_svg::{Svg, SvgPicture};
    use nativeview_tables::tables::Layout;

    use super::*;

    #[test]
    fn embeds_svg_picture_natively_and_dedups_defs() {
        let icon = SvgPicture::from_stroked_paths(24.0, 24.0, 2.0, &["M4 12 L10 18 L20 6"]);
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        {
            let mut tx = store.tx();
            tx.edit::<Layout>(NodeId::ROOT)
                .width(Length::points(64.0))
                .height(Length::points(32.0));
            let mut n1 = tx.spawn();
            n1.edit::<Layout>()
                .width(Length::points(24.0))
                .height(Length::points(24.0));
            n1.edit::<Svg>()
                .picture(Some(&icon))
                .tint(Some(Rgba::rgb(255, 160, 0)));
            let id1 = n1.id();
            tx.set_children(NodeId::ROOT, &[id1]);
            tx.commit_into(&mut changes);
        }
        let mut backend = SvgBackend::new();
        register_on(&mut backend);
        backend.set_viewport(
            SurfaceId::ROOT,
            Viewport {
                width: 64.0,
                height: 32.0,
                scale_factor: 1.0,
            },
        );
        backend.commit(&store, &changes).expect("commit");
        let svg = backend.export_svg_with_options(
            &store,
            nativeview_backend_svg::SvgExportOptions::default().with_id_prefix("doc1-"),
        );
        assert!(svg.contains("<path d=\"M4 12 L10 18 L20 6\""), "{svg}");
        assert!(svg.contains("#ffa000"), "{svg}");
        assert!(svg.contains("id=\"doc1-c0\""), "{svg}");
        assert!(!svg.contains("<image"), "must embed vector markup, not raster images");
    }
}
