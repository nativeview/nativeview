//! Column-major 4×4 projective matrix ([`Mat4`]) and 2D affine helpers for [`super::Transform2D`].

use super::{safe_skew_tan, DET_EPS, EPS, W_EPS};

/// Column-major 4×4 projective matrix (`m[col * 4 + row]`), matching CSS Transforms Level 2,
/// OpenGL, Skia `M44` (column-major), CoreAnimation `CATransform3D`, and Flutter `Matrix4`.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mat4(pub [f32; 16]);

impl Default for Mat4 {
    #[inline]
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl Mat4 {
    /// 4×4 identity matrix.
    pub const IDENTITY: Self = Self([
        1.0, 0.0, 0.0, 0.0, // col 0
        0.0, 1.0, 0.0, 0.0, // col 1
        0.0, 0.0, 1.0, 0.0, // col 2
        0.0, 0.0, 0.0, 1.0, // col 3
    ]);

    /// Lifts a 2D affine matrix `[a, b, c, d, tx, ty]` into a 4×4 column-major matrix.
    #[inline]
    pub const fn from_affine_2d(m: &[f32; 6]) -> Self {
        Self([
            m[0], m[1], 0.0, 0.0, //
            m[2], m[3], 0.0, 0.0, //
            0.0, 0.0, 1.0, 0.0, //
            m[4], m[5], 0.0, 1.0, //
        ])
    }

    /// 3D translation matrix `(tx, ty, tz)`.
    #[inline]
    pub const fn translation(tx: f32, ty: f32, tz: f32) -> Self {
        Self([
            1.0, 0.0, 0.0, 0.0, //
            0.0, 1.0, 0.0, 0.0, //
            0.0, 0.0, 1.0, 0.0, //
            tx, ty, tz, 1.0, //
        ])
    }

    /// 3D scale matrix `(sx, sy, sz)`.
    #[inline]
    pub const fn scale(sx: f32, sy: f32, sz: f32) -> Self {
        Self([
            sx, 0.0, 0.0, 0.0, //
            0.0, sy, 0.0, 0.0, //
            0.0, 0.0, sz, 0.0, //
            0.0, 0.0, 0.0, 1.0, //
        ])
    }

    /// Rotation around the X axis by `deg` degrees (CSS `rotateX(deg)`).
    #[inline]
    pub fn rotate_x(deg: f32) -> Self {
        let (s, c) = deg.to_radians().sin_cos();
        Self([
            1.0, 0.0, 0.0, 0.0, //
            0.0, c, s, 0.0, //
            0.0, -s, c, 0.0, //
            0.0, 0.0, 0.0, 1.0, //
        ])
    }

    /// Rotation around the Y axis by `deg` degrees (CSS `rotateY(deg)`).
    #[inline]
    pub fn rotate_y(deg: f32) -> Self {
        let (s, c) = deg.to_radians().sin_cos();
        Self([
            c, 0.0, -s, 0.0, //
            0.0, 1.0, 0.0, 0.0, //
            s, 0.0, c, 0.0, //
            0.0, 0.0, 0.0, 1.0, //
        ])
    }

    /// Clockwise rotation around the Z axis by `deg` degrees (CSS `rotate(deg)` / `rotateZ(deg)`).
    #[inline]
    pub fn rotate_z(deg: f32) -> Self {
        let (s, c) = deg.to_radians().sin_cos();
        Self([
            c, s, 0.0, 0.0, //
            -s, c, 0.0, 0.0, //
            0.0, 0.0, 1.0, 0.0, //
            0.0, 0.0, 0.0, 1.0, //
        ])
    }

    /// Horizontal 2D shear matrix by `deg` degrees (CSS `skewX(deg)`), clamped away from `±90°`
    /// singularities via [`safe_skew_tan`].
    #[inline]
    pub fn skew_x(deg: f32) -> Self {
        let t = safe_skew_tan(deg);
        Self([
            1.0, 0.0, 0.0, 0.0, //
            t, 1.0, 0.0, 0.0, //
            0.0, 0.0, 1.0, 0.0, //
            0.0, 0.0, 0.0, 1.0, //
        ])
    }

    /// Vertical 2D shear matrix by `deg` degrees (CSS `skewY(deg)`), clamped away from `±90°`
    /// singularities via [`safe_skew_tan`].
    #[inline]
    pub fn skew_y(deg: f32) -> Self {
        let t = safe_skew_tan(deg);
        Self([
            1.0, t, 0.0, 0.0, //
            0.0, 1.0, 0.0, 0.0, //
            0.0, 0.0, 1.0, 0.0, //
            0.0, 0.0, 0.0, 1.0, //
        ])
    }

    /// Perspective projection matrix `m[2*4 + 3] = -1/d` (`IDENTITY` when `d <= 0` or non-finite).
    #[inline]
    pub fn perspective(d: f32) -> Self {
        if !d.is_finite() || d <= EPS {
            return Self::IDENTITY;
        }
        Self([
            1.0, 0.0, 0.0, 0.0, //
            0.0, 1.0, 0.0, 0.0, //
            0.0, 0.0, 1.0, -1.0 / d, //
            0.0, 0.0, 0.0, 1.0, //
        ])
    }

    /// Perspective projection matrix centered at `(cx, cy)`: `T(cx, cy) * P(d) * T(-cx, -cy)`.
    #[inline]
    pub fn perspective_about(d: f32, cx: f32, cy: f32) -> Self {
        if !d.is_finite() || d <= EPS {
            return Self::IDENTITY;
        }
        Self::translation(cx, cy, 0.0)
            .mul(&Self::perspective(d))
            .mul(&Self::translation(-cx, -cy, 0.0))
    }

    /// Multiplies `self * rhs` (column-major).
    #[inline]
    pub fn mul(&self, rhs: &Self) -> Self {
        let a = &self.0;
        let b = &rhs.0;
        let mut out = [0.0f32; 16];
        let mut col = 0;
        while col < 4 {
            let b0 = b[col * 4];
            let b1 = b[col * 4 + 1];
            let b2 = b[col * 4 + 2];
            let b3 = b[col * 4 + 3];
            out[col * 4] = a[0] * b0 + a[4] * b1 + a[8] * b2 + a[12] * b3;
            out[col * 4 + 1] = a[1] * b0 + a[5] * b1 + a[9] * b2 + a[13] * b3;
            out[col * 4 + 2] = a[2] * b0 + a[6] * b1 + a[10] * b2 + a[14] * b3;
            out[col * 4 + 3] = a[3] * b0 + a[7] * b1 + a[11] * b2 + a[15] * b3;
            col += 1;
        }
        Self(out)
    }

    /// Flattens the Z input column (`self * FlattenZ`) for CSS `transform-style: flat` children,
    /// projecting any descendant's Z onto this node's `z = 0` plane before applying `self`.
    #[inline]
    pub const fn flatten_z(&self) -> Self {
        let mut m = self.0;
        m[8] = 0.0;
        m[9] = 0.0;
        m[10] = 0.0;
        m[11] = 0.0;
        Self(m)
    }

    /// Returns `true` when all 16 entries are finite and the matrix is a pure 2D affine mapping.
    #[inline]
    pub fn is_2d_affine(&self) -> bool {
        let m = &self.0;
        m[2].abs() <= EPS
            && m[3].abs() <= EPS
            && m[6].abs() <= EPS
            && m[7].abs() <= EPS
            && m[8].abs() <= EPS
            && m[9].abs() <= EPS
            && (m[10] - 1.0).abs() <= EPS
            && m[11].abs() <= EPS
            && m[14].abs() <= EPS
            && (m[15] - 1.0).abs() <= EPS
    }

    /// Extracts the 2D affine `[a, b, c, d, tx, ty]` entries.
    #[inline]
    pub const fn to_affine_2d(&self) -> [f32; 6] {
        [self.0[0], self.0[1], self.0[4], self.0[5], self.0[12], self.0[13]]
    }

    /// Returns row-major `[r0c0, r0c1, ...]` 16 floats (for APIs like Skia `M44::new`).
    #[inline]
    pub const fn to_row_major(&self) -> [f32; 16] {
        let m = &self.0;
        [
            m[0], m[4], m[8], m[12], //
            m[1], m[5], m[9], m[13], //
            m[2], m[6], m[10], m[14], //
            m[3], m[7], m[11], m[15], //
        ]
    }

    /// Projects a 3D point `(x, y, z, 1)` to `(x'/w, y'/w, z'/w)`, returning `None` if behind the
    /// camera (`w <= W_EPS`) or non-finite.
    #[inline]
    pub fn map_point_3d(&self, x: f32, y: f32, z: f32) -> Option<(f32, f32, f32)> {
        let m = &self.0;
        let w = m[3] * x + m[7] * y + m[11] * z + m[15];
        if !w.is_finite() || w <= W_EPS {
            return None;
        }
        let inv_w = 1.0 / w;
        let ox = (m[0] * x + m[4] * y + m[8] * z + m[12]) * inv_w;
        let oy = (m[1] * x + m[5] * y + m[9] * z + m[13]) * inv_w;
        let oz = (m[2] * x + m[6] * y + m[10] * z + m[14]) * inv_w;
        (ox.is_finite() && oy.is_finite() && oz.is_finite()).then_some((ox, oy, oz))
    }

    /// Projects a 2D point `(x, y, 0, 1)` to screen `(x'/w, y'/w)`.
    #[inline]
    pub fn map_point_2d(&self, x: f32, y: f32) -> Option<(f32, f32)> {
        self.map_point_3d(x, y, 0.0).map(|(ox, oy, _)| (ox, oy))
    }

    /// Unprojects screen point `(px, py)` back onto the local `z = 0` plane by inverting the
    /// exact 3×3 projective homography `H = [col0, col1, col3]` (rows `x, y, w`), verifying the
    /// recovered point lies in front of the camera (`w_forward > W_EPS`).
    #[inline]
    pub fn unproject_point_2d(&self, px: f32, py: f32) -> Option<(f32, f32)> {
        let m = &self.0;
        let (h00, h01, h02) = (m[0], m[4], m[12]);
        let (h10, h11, h12) = (m[1], m[5], m[13]);
        let (h20, h21, h22) = (m[3], m[7], m[15]);

        let c00 = h11 * h22 - h12 * h21;
        let c01 = h02 * h21 - h01 * h22;
        let c02 = h01 * h12 - h02 * h11;
        let det = h00 * c00 + h10 * c01 + h20 * c02;
        if !det.is_finite() || det.abs() < DET_EPS {
            return None;
        }
        let c10 = h12 * h20 - h10 * h22;
        let c11 = h00 * h22 - h02 * h20;
        let c12 = h02 * h10 - h00 * h12;
        let c20 = h10 * h21 - h11 * h20;
        let c21 = h01 * h20 - h00 * h21;
        let c22 = h00 * h11 - h01 * h10;

        let u = c00 * px + c01 * py + c02;
        let v = c10 * px + c11 * py + c12;
        let w = c20 * px + c21 * py + c22;
        if !w.is_finite() || w.abs() < DET_EPS {
            return None;
        }
        let lx = u / w;
        let ly = v / w;
        if !lx.is_finite() || !ly.is_finite() {
            return None;
        }
        let w_fwd = h20 * lx + h21 * ly + h22;
        (w_fwd.is_finite() && w_fwd > W_EPS).then_some((lx, ly))
    }

    /// Exact 4×4 determinant.
    #[inline]
    pub fn determinant(&self) -> f32 {
        let m = &self.0;
        let s0 = m[0] * m[5] - m[4] * m[1];
        let s1 = m[0] * m[9] - m[8] * m[1];
        let s2 = m[0] * m[13] - m[12] * m[1];
        let s3 = m[4] * m[9] - m[8] * m[5];
        let s4 = m[4] * m[13] - m[12] * m[5];
        let s5 = m[8] * m[13] - m[12] * m[9];

        let c5 = m[10] * m[15] - m[14] * m[11];
        let c4 = m[6] * m[15] - m[14] * m[7];
        let c3 = m[6] * m[11] - m[10] * m[7];
        let c2 = m[2] * m[15] - m[14] * m[3];
        let c1 = m[2] * m[11] - m[10] * m[3];
        let c0 = m[2] * m[7] - m[6] * m[3];

        s0 * c5 - s1 * c4 + s2 * c3 + s3 * c2 - s4 * c1 + s5 * c0
    }

    /// Returns `true` when the `z = 0` plane centered at `(cx, cy)` faces away from the viewer
    /// (CSS Transforms Level 2 §7.1: `M^-1[2][2] <= 0` or center behind camera `w <= 0`), so a
    /// node with `backface-visibility: hidden` should be culled from paint and hit-testing.
    ///
    /// Handles perspective foreshortening, off-center `perspective-origin`, and negative 2D scales
    /// (a pure `scaleX(-1)` is NOT back-facing, matching Blink/WebKit/CSS).
    #[inline]
    pub fn is_backface(&self, cx: f32, cy: f32) -> bool {
        let m = &self.0;
        let w_center = m[3] * cx + m[7] * cy + m[15];
        if !w_center.is_finite() || w_center <= W_EPS {
            return true;
        }
        let cof22 = m[0] * (m[5] * m[15] - m[13] * m[7])
            - m[4] * (m[1] * m[15] - m[13] * m[3])
            + m[12] * (m[1] * m[7] - m[5] * m[3]);
        if !cof22.is_finite() || cof22.abs() <= DET_EPS {
            return true;
        }
        let det = self.determinant();
        if !det.is_finite() || det.abs() <= 1e-10 {
            return cof22 <= W_EPS;
        }
        (cof22 / det) <= W_EPS
    }

    /// Maps axis-aligned rectangle `(x0, y0, x1, y1)` on `z = 0` through `self` and returns the
    /// screen-space axis-aligned bounding box of its 4 projected corners, or `None` if any corner
    /// lies at or behind the camera plane.
    #[inline]
    pub fn map_aabb_2d(&self, x0: f32, y0: f32, x1: f32, y1: f32) -> Option<(f32, f32, f32, f32)> {
        let c0 = self.map_point_2d(x0, y0)?;
        let c1 = self.map_point_2d(x1, y0)?;
        let c2 = self.map_point_2d(x1, y1)?;
        let c3 = self.map_point_2d(x0, y1)?;
        let min_x = c0.0.min(c1.0).min(c2.0).min(c3.0);
        let min_y = c0.1.min(c1.1).min(c2.1).min(c3.1);
        let max_x = c0.0.max(c1.0).max(c2.0).max(c3.0);
        let max_y = c0.1.max(c1.1).max(c2.1).max(c3.1);
        Some((min_x, min_y, max_x, max_y))
    }
}

/// Applies 2D affine matrix `m = [a, b, c, d, tx, ty]` to `(x, y)`.
#[inline]
pub fn affine_map_point(m: &[f32; 6], x: f32, y: f32) -> (f32, f32) {
    (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5])
}

/// Applies the inverse of 2D affine matrix `m = [a, b, c, d, tx, ty]` to `(x, y)`.
#[inline]
pub fn affine_inverse_map_point(m: &[f32; 6], x: f32, y: f32) -> Option<(f32, f32)> {
    let det = m[0] * m[3] - m[1] * m[2];
    if !det.is_finite() || det.abs() < DET_EPS {
        return None;
    }
    let dx = x - m[4];
    let dy = y - m[5];
    let inv_x = (m[3] * dx - m[2] * dy) / det;
    let inv_y = (-m[1] * dx + m[0] * dy) / det;
    (inv_x.is_finite() && inv_y.is_finite()).then_some((inv_x, inv_y))
}

/// Multiplies two 2D affine matrices (`outer * inner`), so `map(concat(o, i), p) == map(o, map(i, p))`.
#[inline]
pub fn affine_concat(outer: &[f32; 6], inner: &[f32; 6]) -> [f32; 6] {
    [
        outer[0] * inner[0] + outer[2] * inner[1],
        outer[1] * inner[0] + outer[3] * inner[1],
        outer[0] * inner[2] + outer[2] * inner[3],
        outer[1] * inner[2] + outer[3] * inner[3],
        outer[0] * inner[4] + outer[2] * inner[5] + outer[4],
        outer[1] * inner[4] + outer[3] * inner[5] + outer[5],
    ]
}

/// Maps axis-aligned rectangle `(x0, y0, x1, y1)` through 2D affine matrix `m` and returns the
/// axis-aligned bounding box `(min_x, min_y, max_x, max_y)` of its 4 transformed corners.
#[inline]
pub fn affine_map_aabb(m: &[f32; 6], x0: f32, y0: f32, x1: f32, y1: f32) -> (f32, f32, f32, f32) {
    let corners = [
        affine_map_point(m, x0, y0),
        affine_map_point(m, x1, y0),
        affine_map_point(m, x1, y1),
        affine_map_point(m, x0, y1),
    ];
    let (mut min_x, mut min_y) = (f32::INFINITY, f32::INFINITY);
    let (mut max_x, mut max_y) = (f32::NEG_INFINITY, f32::NEG_INFINITY);
    for (cx, cy) in corners {
        if !cx.is_finite() || !cy.is_finite() {
            return (x0, y0, x1, y1);
        }
        min_x = min_x.min(cx);
        min_y = min_y.min(cy);
        max_x = max_x.max(cx);
        max_y = max_y.max(cy);
    }
    (min_x, min_y, max_x, max_y)
}
