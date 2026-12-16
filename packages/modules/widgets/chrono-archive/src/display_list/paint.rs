//! Paint, color, geometry, shadow, image, and `RBPath` vector primitives for iOS 27 `DisplayList`.

use nativeview_store::Rgba;

use crate::proto::ProtoWriter;

/// Linear-light extended sRGB color (`Color.Resolved` / `Color.ResolvedHDR`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ColorHdr {
    pub linear_r: f32,
    pub linear_g: f32,
    pub linear_b: f32,
    pub opacity: f32,
    pub headroom: f32,
}

impl ColorHdr {
    /// Converts a packed sRGB [`Rgba`] to linear-light `Color.ResolvedHDR`.
    pub fn from_rgba(c: Rgba) -> Self {
        Self {
            linear_r: srgb_u8_to_linear(c.r()),
            linear_g: srgb_u8_to_linear(c.g()),
            linear_b: srgb_u8_to_linear(c.b()),
            opacity: f32::from(c.a()) / 255.0,
            headroom: 0.0,
        }
    }

    /// Creates a linear-light color from sRGB `[0.0..=1.0]` floats.
    pub fn from_srgb_f32(r: f32, g: f32, b: f32, a: f32) -> Self {
        Self {
            linear_r: srgb_f32_to_linear(r),
            linear_g: srgb_f32_to_linear(g),
            linear_b: srgb_f32_to_linear(b),
            opacity: a.clamp(0.0, 1.0),
            headroom: 0.0,
        }
    }

    pub const CLEAR: Self = Self {
        linear_r: 0.0,
        linear_g: 0.0,
        linear_b: 0.0,
        opacity: 0.0,
        headroom: 0.0,
    };

    pub const WHITE: Self = Self {
        linear_r: 1.0,
        linear_g: 1.0,
        linear_b: 1.0,
        opacity: 1.0,
        headroom: 0.0,
    };

    pub const BLACK: Self = Self {
        linear_r: 0.0,
        linear_g: 0.0,
        linear_b: 0.0,
        opacity: 1.0,
        headroom: 0.0,
    };

    pub fn encode(&self, w: &mut ProtoWriter) {
        w.write_f32_if_nonzero(1, self.linear_r);
        w.write_f32_if_nonzero(2, self.linear_g);
        w.write_f32_if_nonzero(3, self.linear_b);
        if (self.opacity - 1.0).abs() > 1e-6 {
            w.write_f32(4, self.opacity);
        }
        w.write_f32_if_nonzero(5, self.headroom);
    }
}

/// Converts an sRGB `[0..=255]` component to linear light (IEC 61966-2-1).
#[inline]
pub fn srgb_u8_to_linear(v: u8) -> f32 {
    srgb_f32_to_linear(f32::from(v) / 255.0)
}

/// Converts an sRGB float component to linear light (IEC 61966-2-1).
#[inline]
pub fn srgb_f32_to_linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// Writes a `SwiftUICore` `cgFloatField`: `f32` (wire 5) if `|v| < 65536`, else `f64` (wire 1).
#[inline]
pub fn write_cg_float(w: &mut ProtoWriter, field: u32, v: f32, omit_zero: bool) {
    if omit_zero && v == 0.0 {
        return;
    }
    if v.abs() < 65_536.0 {
        w.write_f32(field, v);
    } else {
        w.write_f64(field, f64::from(v));
    }
}

/// `CGRect` encoded with SwiftUI zero-omission rules.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub const fn size_only(w: f32, h: f32) -> Self {
        Self { x: 0.0, y: 0.0, w, h }
    }

    pub fn encode(&self, w: &mut ProtoWriter) {
        write_cg_float(w, 1, self.x, true);
        write_cg_float(w, 2, self.y, true);
        write_cg_float(w, 3, self.w, true);
        write_cg_float(w, 4, self.h, true);
    }
}

/// `CGSize` / `CGPoint` / `UnitPoint` encoded with zero-omission rules.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Vec2 {
    pub x: f32,
    pub y: f32,
}

impl Vec2 {
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }

    pub fn encode(&self, w: &mut ProtoWriter) {
        write_cg_float(w, 1, self.x, true);
        write_cg_float(w, 2, self.y, true);
    }
}

/// `RBPath` (`Path` tag 4) vector path builder using RenderBox's Protobuf wire schema.
#[derive(Debug, Default, Clone)]
pub struct RbPathBuilder {
    ops: Vec<u8>,
    coords: Vec<f32>,
    stroke: Option<RbStrokeStyle>,
}

/// Stroke style attached to an `RBPath` via tag 4 -> inner tag 4.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RbStrokeStyle {
    pub line_width: f32,
    pub line_cap: u8,  // 0 = butt, 1 = round, 2 = square
    pub line_join: u8, // 0 = miter, 1 = round, 2 = bevel
    pub miter_limit: f32,
}

impl RbPathBuilder {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn move_to(&mut self, x: f32, y: f32) {
        self.ops.push(0x00);
        self.coords.push(x);
        self.coords.push(y);
    }

    pub fn line_to(&mut self, x: f32, y: f32) {
        self.ops.push(0x01);
        self.coords.push(x);
        self.coords.push(y);
    }

    pub fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        self.ops.push(0x02);
        self.coords.extend_from_slice(&[cx, cy, x, y]);
    }

    pub fn cubic_to(&mut self, c1x: f32, c1y: f32, c2x: f32, c2y: f32, x: f32, y: f32) {
        self.ops.push(0x03);
        self.coords.extend_from_slice(&[c1x, c1y, c2x, c2y, x, y]);
    }

    pub fn close(&mut self) {
        self.ops.push(0x04);
    }

    /// Appends a stroked/closed axis-aligned rounded rectangle using cubic Beziers.
    pub fn add_rounded_rect(&mut self, x: f32, y: f32, w: f32, h: f32, radius: f32) {
        if !x.is_finite() || !y.is_finite() || !w.is_finite() || !h.is_finite() || w <= 0.0 || h <= 0.0 {
            return;
        }
        let max_r = (w * 0.5).min(h * 0.5).max(0.0);
        let r = if radius.is_finite() { radius.clamp(0.0, max_r) } else { 0.0 };
        if r <= 0.001 {
            self.move_to(x, y);
            self.line_to(x + w, y);
            self.line_to(x + w, y + h);
            self.line_to(x, y + h);
            self.close();
            return;
        }
        let k = r * 0.552_284_8;
        self.move_to(x + r, y);
        self.line_to(x + w - r, y);
        self.cubic_to(x + w - r + k, y, x + w, y + r - k, x + w, y + r);
        self.line_to(x + w, y + h - r);
        self.cubic_to(x + w, y + h - r + k, x + w - r + k, y + h, x + w - r, y + h);
        self.line_to(x + r, y + h);
        self.cubic_to(x + r - k, y + h, x, y + h - r + k, x, y + h - r);
        self.line_to(x, y + r);
        self.cubic_to(x, y + r - k, x + r - k, y, x + r, y);
        self.close();
    }

    /// Appends a circular arc from `start_rad` to `end_rad` using cubic Bezier segments.
    pub fn add_arc(&mut self, cx: f32, cy: f32, r: f32, start_rad: f32, end_rad: f32) {
        let sweep = end_rad - start_rad;
        if sweep.abs() < 1e-5 || r <= 0.0 {
            return;
        }
        let segments = ((sweep.abs() / core::f32::consts::FRAC_PI_2).ceil() as usize).clamp(1, 16);
        let step = sweep / (segments as f32);
        let k = (4.0 / 3.0) * (step * 0.25).tan();
        let x0 = cx + r * start_rad.cos();
        let y0 = cy + r * start_rad.sin();
        self.move_to(x0, y0);
        for i in 0..segments {
            let a0 = start_rad + step * (i as f32);
            let a1 = a0 + step;
            let (s0, c0) = a0.sin_cos();
            let (s1, c1) = a1.sin_cos();
            let p1x = cx + r * (c0 - k * s0);
            let p1y = cy + r * (s0 + k * c0);
            let p2x = cx + r * (c1 + k * s1);
            let p2y = cy + r * (s1 - k * c1);
            let p3x = cx + r * c1;
            let p3y = cy + r * s1;
            self.cubic_to(p1x, p1y, p2x, p2y, p3x, p3y);
        }
    }

    /// Converts this path into a stroked outline via RenderBox `RBPath` stroke modifier.
    pub fn with_stroke(mut self, stroke: RbStrokeStyle) -> Self {
        self.stroke = Some(stroke);
        self
    }

    pub fn is_empty(&self) -> bool {
        self.ops.is_empty()
    }

    /// Encodes into `RBPath` Protobuf bytes (`Path` tag 4).
    pub fn encode_bytes(&self) -> Vec<u8> {
        let mut w = ProtoWriter::with_capacity(self.ops.len() + self.coords.len() * 4 + 32);
        if !self.ops.is_empty() {
            w.write_bytes(3, &self.ops);
        }
        if !self.coords.is_empty() {
            let mut raw = Vec::with_capacity(self.coords.len() * 4);
            for &c in &self.coords {
                raw.extend_from_slice(&c.to_le_bytes());
            }
            w.write_bytes(2, &raw);
        }
        if let Some(st) = self.stroke {
            w.write_message(4, |m| {
                m.write_message(4, |s| {
                    let cap_join =
                        u64::from(st.line_cap & 0x03) | (u64::from(st.line_join & 0x03) << 2);
                    if cap_join != 0 {
                        s.write_varint(1, cap_join);
                    }
                    s.write_message(5, |p| {
                        p.write_f32(1, st.line_width);
                        if (st.miter_limit - 10.0).abs() > 1e-4 && st.miter_limit > 0.0 {
                            p.write_f32(2, st.miter_limit);
                        }
                    });
                });
            });
        }
        w.into_bytes()
    }
}

/// SwiftUI `Path` Protobuf variants.
#[derive(Debug, Clone)]
pub enum DlPath {
    Rect(Rect),
    Ellipse(Rect),
    RoundedRect { rect: Rect, corner_w: f32, corner_h: f32, continuous: bool },
    RbPath(Vec<u8>),
}

impl DlPath {
    pub fn encode(&self, w: &mut ProtoWriter) {
        match self {
            Self::Rect(r) => w.write_message(1, |m| r.encode(m)),
            Self::Ellipse(r) => w.write_message(2, |m| r.encode(m)),
            Self::RoundedRect { rect, corner_w, corner_h, continuous } => {
                w.write_message(3, |m| {
                    m.write_message(1, |rm| rect.encode(rm));
                    m.write_message(2, |sm| Vec2::new(*corner_w, *corner_h).encode(sm));
                    if *continuous {
                        m.write_varint(3, 1);
                    }
                });
            }
            Self::RbPath(bytes) => w.write_bytes(4, bytes),
        }
    }
}

/// Gradient stop inside `ResolvedGradient`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GradientStop {
    pub color: ColorHdr,
    pub location: f32,
}

/// `CodableResolvedPaint` variants.
#[derive(Debug, Clone)]
pub enum DlPaint {
    Solid(ColorHdr),
    LinearGradient { stops: Vec<GradientStop>, start: Vec2, end: Vec2 },
    RadialGradient { stops: Vec<GradientStop>, center: Vec2, start_radius: f32, end_radius: f32 },
    AngularGradient { stops: Vec<GradientStop>, center: Vec2, start_rad: f32, end_rad: f32 },
}

impl DlPaint {
    pub fn encode(&self, w: &mut ProtoWriter) {
        match self {
            Self::Solid(c) => w.write_message(1, |m| c.encode(m)),
            Self::LinearGradient { stops, start, end } => {
                w.write_message(2, |m| {
                    m.write_message(1, |gm| encode_gradient(gm, stops));
                    m.write_message(2, |pm| start.encode(pm));
                    m.write_message(3, |pm| end.encode(pm));
                });
            }
            Self::RadialGradient { stops, center, start_radius, end_radius } => {
                w.write_message(3, |m| {
                    m.write_message(1, |gm| encode_gradient(gm, stops));
                    m.write_message(2, |pm| center.encode(pm));
                    write_cg_float(m, 3, *start_radius, true);
                    write_cg_float(m, 4, *end_radius, true);
                });
            }
            Self::AngularGradient { stops, center, start_rad, end_rad } => {
                w.write_message(4, |m| {
                    m.write_message(1, |gm| encode_gradient(gm, stops));
                    m.write_message(2, |pm| center.encode(pm));
                    write_cg_float(m, 3, *start_rad, true);
                    write_cg_float(m, 4, *end_rad, true);
                });
            }
        }
    }
}

fn encode_gradient(w: &mut ProtoWriter, stops: &[GradientStop]) {
    for stop in stops {
        w.write_message(1, |m| {
            m.write_message(1, |cm| stop.color.encode(cm));
            write_cg_float(m, 2, stop.location, true);
        });
    }
}

/// Shadow style (`ResolvedShadowStyle`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShadowStyle {
    pub color: ColorHdr,
    pub radius: f32,
    pub offset: Vec2,
    pub inset: bool,
}

impl ShadowStyle {
    pub fn encode(&self, w: &mut ProtoWriter) {
        w.write_message(1, |m| self.color.encode(m));
        write_cg_float(w, 2, self.radius, true);
        if self.offset.x != 0.0 || self.offset.y != 0.0 {
            w.write_message(3, |m| self.offset.encode(m));
        }
        if self.inset {
            w.write_varint(4, 1);
        }
    }
}

/// `GraphicsImage` (Content tag 2 & `VariableBlurStyle.Mask`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DlImage {
    pub chunk_index: u32,
    pub scale: f32,
    pub pixel_width: f32,
    pub pixel_height: f32,
    pub mask_color: Option<ColorHdr>,
}

impl DlImage {
    pub fn encode(&self, w: &mut ProtoWriter) {
        // f2: CodableCGImage (AttachedValue: f1 = chunk_index)
        w.write_message(2, |m| {
            m.write_varint(1, u64::from(self.chunk_index));
        });
        if (self.scale - 1.0).abs() > 1e-4 {
            write_cg_float(w, 5, self.scale, false);
        }
        w.write_message(6, |m| Vec2::new(self.pixel_width, self.pixel_height).encode(m));
        if let Some(mc) = self.mask_color {
            w.write_message(8, |m| mc.encode(m));
        }
    }
}
