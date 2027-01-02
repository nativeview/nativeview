//! Compact, versioned binary codec for [`InkDocument`] built on `nativeview-codec`.
//!
//! Wire layout (`NVIK` v1):
//! - Magic: `b"NVIK"` (4 bytes)
//! - Version: `u16` LE (`1`)
//! - Flags: `u16` LE (`bit 0 = 0` exact `f32` coords/pressure, `bit 0 = 1` compact 1/64 px delta
//!   zigzag varints + `u16` pressure; bits `1..15` reserved and must be `0`)
//! - Viewport: `width: f32`, `height: f32`
//! - Stroke count: `var_u32` (`<= MAX_INK_STROKES`)
//! - Per stroke:
//!   - `stroke_flags: u8` (`bits 0..=1` pointer kind, `bit 2` has_pressure, `bits 3..=7` zero)
//!   - `style`: `min_width`, `max_width`, `pressure_gamma`, `smoothing`, `velocity_sensitivity`,
//!     `velocity_max_px_per_s`, `min_distance` (`f32` each), `color` (`u32` RGBA)
//!   - `point_count: var_u32` (`<= MAX_INK_POINTS_PER_STROKE`)
//!   - If `point_count > 0`:
//!     - `start_time_us: var_u64`
//!     - Exact mode: per point `dt_us: var_u64` (omitted for pt 0), `x: f32`, `y: f32`,
//!       optional `pressure: f32` (with `has_pressure` stroke flag, negative = `None`)
//!     - Compact mode: `x0: f32`, `y0: f32`, optional `p0: u16` (`0xFFFF` = `None`); then for each
//!       subsequent point `dt_us: var_u64`, `dx_q64: zigzag var_u64`, `dy_q64: zigzag var_u64`,
//!       optional `p: u16` (`0xFFFF` = `None`, `0..=65534` maps `[0.0, 1.0]`).

use nativeview_abi::ColorRgba;
use nativeview_codec::{ByteReader, ByteWriter, CodecError};

use crate::types::{finite_or, InkDocument, InkPoint, InkStroke, PointerKind, StrokeStyle};

/// Four-byte file/wire magic prefix for binary ink documents.
pub const INK_BINARY_MAGIC: [u8; 4] = *b"NVIK";

/// Current binary format version.
pub const INK_BINARY_VERSION: u16 = 1;

/// Maximum number of strokes permitted in one binary ink document.
pub const MAX_INK_STROKES: usize = 65_536;

/// Maximum number of points permitted in one binary ink stroke.
pub const MAX_INK_POINTS_PER_STROKE: usize = 262_144;

const FLAG_COMPACT: u16 = 1 << 0;
const FLAG_RESERVED_MASK: u16 = !FLAG_COMPACT;

const STROKE_FLAG_POINTER_MASK: u8 = 0x03;
const STROKE_FLAG_HAS_PRESSURE: u8 = 1 << 2;
const STROKE_FLAG_RESERVED_MASK: u8 = !(STROKE_FLAG_POINTER_MASK | STROKE_FLAG_HAS_PRESSURE);

const COMPACT_COORD_SCALE: f64 = 64.0;
const COMPACT_PRESSURE_NONE: u16 = 0xFFFF;
const COMPACT_PRESSURE_MAX: u16 = 0xFFFE;

/// Binary encoding precision mode for [`encode_into`] and [`InkDocument::encode_with`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum InkBinaryEncoding {
    /// Lossless `f32` coordinates and pressure with delta-varint timestamps (~10–14 B/point).
    #[default]
    Exact,
    /// Delta-varint coordinates quantized to `1/64 px` + `u16` pressure (~4–6 B/point).
    Compact,
}

#[inline]
const fn zigzag_encode(v: i64) -> u64 {
    ((v << 1) ^ (v >> 63)) as u64
}

#[inline]
const fn zigzag_decode(v: u64) -> i64 {
    ((v >> 1) as i64) ^ (-((v & 1) as i64))
}

#[inline]
fn encode_compact_pressure(p: Option<f32>) -> u16 {
    match p.filter(|v| v.is_finite()) {
        Some(v) => (f64::from(v.clamp(0.0, 1.0)) * f64::from(COMPACT_PRESSURE_MAX)).round() as u16,
        None => COMPACT_PRESSURE_NONE,
    }
}

#[inline]
fn decode_compact_pressure(raw: u16) -> Option<f32> {
    if raw == COMPACT_PRESSURE_NONE {
        None
    } else {
        Some((f32::from(raw) / f32::from(COMPACT_PRESSURE_MAX)).clamp(0.0, 1.0))
    }
}

#[inline]
fn read_finite_f32(r: &mut ByteReader<'_>) -> Result<f32, CodecError> {
    let v = r.read_f32()?;
    if v.is_finite() {
        Ok(v)
    } else {
        Err(CodecError::BadEnum { ty: "finite_f32", raw: i64::from(v.to_bits()) })
    }
}

/// Encodes `doc` into a caller-reused byte buffer `out` using `encoding` (0 steady-state allocs
/// once `out` has sufficient capacity).
pub fn encode_into(
    doc: &InkDocument,
    encoding: InkBinaryEncoding,
    out: &mut Vec<u8>,
) -> Result<(), CodecError> {
    if doc.strokes.len() > MAX_INK_STROKES {
        return Err(CodecError::LenOverflow { len: doc.strokes.len(), max: MAX_INK_STROKES });
    }
    for stroke in &doc.strokes {
        if stroke.points.len() > MAX_INK_POINTS_PER_STROKE {
            return Err(CodecError::LenOverflow {
                len: stroke.points.len(),
                max: MAX_INK_POINTS_PER_STROKE,
            });
        }
    }

    out.clear();
    ByteWriter::with_buf(out, |w| {
        w.write_raw(&INK_BINARY_MAGIC);
        w.write_u16(INK_BINARY_VERSION);
        let flags = match encoding {
            InkBinaryEncoding::Exact => 0u16,
            InkBinaryEncoding::Compact => FLAG_COMPACT,
        };
        w.write_u16(flags);
        w.write_f32(finite_or(doc.width, 0.0).max(0.0));
        w.write_f32(finite_or(doc.height, 0.0).max(0.0));
        w.write_var_u32(doc.strokes.len() as u32);

        for stroke in &doc.strokes {
            let style = stroke.style.sanitized();
            let has_pressure = stroke
                .points
                .iter()
                .any(|p| p.pressure.is_some_and(f32::is_finite));
            let sflags = (stroke.pointer_kind as u8 & STROKE_FLAG_POINTER_MASK)
                | if has_pressure { STROKE_FLAG_HAS_PRESSURE } else { 0 };
            w.write_u8(sflags);
            w.write_f32(style.min_width);
            w.write_f32(style.max_width);
            w.write_f32(style.pressure_gamma);
            w.write_f32(style.smoothing);
            w.write_f32(style.velocity_sensitivity);
            w.write_f32(style.velocity_max_px_per_s);
            w.write_f32(style.min_distance);
            w.write_u32(style.color.to_u32());
            w.write_var_u32(stroke.points.len() as u32);

            if stroke.points.is_empty() {
                continue;
            }
            let first = stroke.points[0];
            let mut prev_t = first.time_us;
            w.write_var_u64(prev_t);

            match encoding {
                InkBinaryEncoding::Exact => {
                    for (idx, &pt) in stroke.points.iter().enumerate() {
                        let t = pt.time_us.max(prev_t);
                        if idx > 0 {
                            w.write_var_u64(t - prev_t);
                        }
                        prev_t = t;
                        w.write_f32(finite_or(pt.x, 0.0));
                        w.write_f32(finite_or(pt.y, 0.0));
                        if has_pressure {
                            let p = pt
                                .pressure
                                .filter(|v| v.is_finite())
                                .map_or(-1.0f32, |v| v.clamp(0.0, 1.0));
                            w.write_f32(p);
                        }
                    }
                }
                InkBinaryEncoding::Compact => {
                    let x0 = finite_or(first.x, 0.0);
                    let y0 = finite_or(first.y, 0.0);
                    w.write_f32(x0);
                    w.write_f32(y0);
                    if has_pressure {
                        w.write_u16(encode_compact_pressure(first.pressure));
                    }
                    let mut qx_prev = (f64::from(x0) * COMPACT_COORD_SCALE).round() as i64;
                    let mut qy_prev = (f64::from(y0) * COMPACT_COORD_SCALE).round() as i64;
                    for &pt in &stroke.points[1..] {
                        let t = pt.time_us.max(prev_t);
                        w.write_var_u64(t - prev_t);
                        prev_t = t;
                        let qx = (f64::from(finite_or(pt.x, 0.0)) * COMPACT_COORD_SCALE).round() as i64;
                        let qy = (f64::from(finite_or(pt.y, 0.0)) * COMPACT_COORD_SCALE).round() as i64;
                        w.write_var_u64(zigzag_encode(qx.saturating_sub(qx_prev)));
                        w.write_var_u64(zigzag_encode(qy.saturating_sub(qy_prev)));
                        qx_prev = qx;
                        qy_prev = qy;
                        if has_pressure {
                            w.write_u16(encode_compact_pressure(pt.pressure));
                        }
                    }
                }
            }
        }
    });
    Ok(())
}

/// Encodes `doc` into a new byte vector using `encoding`.
pub fn encode(doc: &InkDocument, encoding: InkBinaryEncoding) -> Result<Vec<u8>, CodecError> {
    let est_points: usize = doc.strokes.iter().map(|s| s.points.len()).sum();
    let per_pt = match encoding {
        InkBinaryEncoding::Exact => 12,
        InkBinaryEncoding::Compact => 6,
    };
    let mut out = Vec::with_capacity(32 + doc.strokes.len() * 36 + est_points * per_pt);
    encode_into(doc, encoding, &mut out)?;
    Ok(out)
}

/// Decodes and strictly validates an `NVIK` binary ink payload.
pub fn decode(bytes: &[u8]) -> Result<InkDocument, CodecError> {
    let mut r = ByteReader::new(bytes);
    r.expect_magic(&INK_BINARY_MAGIC)?;
    let version = r.read_u16()?;
    if version != INK_BINARY_VERSION {
        return Err(CodecError::BadVersion(u32::from(version)));
    }
    let flags = r.read_u16()?;
    if flags & FLAG_RESERVED_MASK != 0 {
        return Err(CodecError::NonZeroReserved(u64::from(flags & FLAG_RESERVED_MASK)));
    }
    let compact = (flags & FLAG_COMPACT) != 0;
    let width = read_finite_f32(&mut r)?.max(0.0);
    let height = read_finite_f32(&mut r)?.max(0.0);

    let stroke_count = r.read_var_u32()? as usize;
    if stroke_count > MAX_INK_STROKES {
        return Err(CodecError::LenOverflow { len: stroke_count, max: MAX_INK_STROKES });
    }
    // Each stroke consumes at least 34 bytes (1 flag + 7*4 style + 4 color + 1 point count).
    let max_possible_strokes = r.remaining() / 34;
    if stroke_count > max_possible_strokes {
        return Err(CodecError::Truncated {
            needed: stroke_count.saturating_mul(34),
            remaining: r.remaining(),
        });
    }

    let mut strokes = Vec::with_capacity(stroke_count);
    for _ in 0..stroke_count {
        let sflags = r.read_u8()?;
        if sflags & STROKE_FLAG_RESERVED_MASK != 0 {
            return Err(CodecError::NonZeroReserved(u64::from(
                sflags & STROKE_FLAG_RESERVED_MASK,
            )));
        }
        let raw_pk = sflags & STROKE_FLAG_POINTER_MASK;
        let pointer_kind = match raw_pk {
            0 => PointerKind::Mouse,
            1 => PointerKind::Pen,
            2 => PointerKind::Touch,
            other => {
                return Err(CodecError::BadEnum { ty: "PointerKind", raw: i64::from(other) });
            }
        };
        let has_pressure = (sflags & STROKE_FLAG_HAS_PRESSURE) != 0;
        let style = StrokeStyle {
            min_width: read_finite_f32(&mut r)?,
            max_width: read_finite_f32(&mut r)?,
            pressure_gamma: read_finite_f32(&mut r)?,
            smoothing: read_finite_f32(&mut r)?,
            velocity_sensitivity: read_finite_f32(&mut r)?,
            velocity_max_px_per_s: read_finite_f32(&mut r)?,
            min_distance: read_finite_f32(&mut r)?,
            color: ColorRgba::from_u32(r.read_u32()?),
        }
        .sanitized();

        let point_count = r.read_var_u32()? as usize;
        if point_count > MAX_INK_POINTS_PER_STROKE {
            return Err(CodecError::LenOverflow {
                len: point_count,
                max: MAX_INK_POINTS_PER_STROKE,
            });
        }
        let min_per_pt = if compact {
            if has_pressure { 5 } else { 3 }
        } else if has_pressure {
            12
        } else {
            8
        };
        let max_possible_pts = if point_count == 0 {
            0
        } else {
            1 + r.remaining() / min_per_pt
        };
        if point_count > max_possible_pts {
            return Err(CodecError::Truncated {
                needed: point_count.saturating_mul(min_per_pt),
                remaining: r.remaining(),
            });
        }

        let mut points = Vec::with_capacity(point_count);
        if point_count > 0 {
            let mut cur_t = r.read_var_u64()?;
            if !compact {
                for idx in 0..point_count {
                    if idx > 0 {
                        let dt = r.read_var_u64()?;
                        cur_t = cur_t.saturating_add(dt);
                    }
                    let x = read_finite_f32(&mut r)?;
                    let y = read_finite_f32(&mut r)?;
                    let pressure = if has_pressure {
                        let raw_p = read_finite_f32(&mut r)?;
                        if raw_p < 0.0 {
                            None
                        } else {
                            Some(raw_p.clamp(0.0, 1.0))
                        }
                    } else {
                        None
                    };
                    points.push(InkPoint { x, y, time_us: cur_t, pressure });
                }
            } else {
                let x0 = read_finite_f32(&mut r)?;
                let y0 = read_finite_f32(&mut r)?;
                let p0 = if has_pressure {
                    decode_compact_pressure(r.read_u16()?)
                } else {
                    None
                };
                points.push(InkPoint { x: x0, y: y0, time_us: cur_t, pressure: p0 });
                let mut qx = (f64::from(x0) * COMPACT_COORD_SCALE).round() as i64;
                let mut qy = (f64::from(y0) * COMPACT_COORD_SCALE).round() as i64;
                for _ in 1..point_count {
                    let dt = r.read_var_u64()?;
                    cur_t = cur_t.saturating_add(dt);
                    let dx = zigzag_decode(r.read_var_u64()?);
                    let dy = zigzag_decode(r.read_var_u64()?);
                    qx = qx.saturating_add(dx);
                    qy = qy.saturating_add(dy);
                    let x = (qx as f64 / COMPACT_COORD_SCALE) as f32;
                    let y = (qy as f64 / COMPACT_COORD_SCALE) as f32;
                    let pressure = if has_pressure {
                        decode_compact_pressure(r.read_u16()?)
                    } else {
                        None
                    };
                    points.push(InkPoint { x, y, time_us: cur_t, pressure });
                }
            }
        }
        strokes.push(InkStroke { pointer_kind, style, points });
    }
    r.finish()?;
    Ok(InkDocument { width, height, strokes })
}

impl InkDocument {
    /// Encodes this document into exact versioned `NVIK` binary bytes.
    pub fn encode(&self) -> Result<Vec<u8>, CodecError> {
        encode(self, InkBinaryEncoding::Exact)
    }

    /// Encodes this document with an explicit [`InkBinaryEncoding`] precision mode.
    pub fn encode_with(&self, encoding: InkBinaryEncoding) -> Result<Vec<u8>, CodecError> {
        encode(self, encoding)
    }

    /// Encodes this document into a caller-reused byte buffer.
    pub fn encode_into(
        &self,
        encoding: InkBinaryEncoding,
        out: &mut Vec<u8>,
    ) -> Result<(), CodecError> {
        encode_into(self, encoding, out)
    }

    /// Decodes a versioned `NVIK` binary ink document.
    pub fn decode(bytes: &[u8]) -> Result<Self, CodecError> {
        decode(bytes)
    }
}
