// A node's `nv.transform` row and its 2D affine paint matrix, mirroring
// `Transform2D::to_surface_matrix_2d` (`packages/core/tables/src/transform.rs`) and
// `nv/host/transform.hpp` exactly:
//
//   M = T(origin) * T(translate) * S(scale) * R(rotate_deg) * T(-origin)
//
// around `origin = (x + origin_x * width, y + origin_y * height)` for a box at `(x, y)`, Y down,
// clockwise degrees.
import Foundation

/// 2D affine matrix `[a, b, c, d, tx, ty]`: `x' = a*x + c*y + tx`, `y' = b*x + d*y + ty`.
public struct NvAffine2D: Equatable, Sendable {
    public var a: Float, b: Float, c: Float, d: Float, tx: Float, ty: Float

    public static let identity = NvAffine2D(a: 1, b: 0, c: 0, d: 1, tx: 0, ty: 0)

    public init(a: Float, b: Float, c: Float, d: Float, tx: Float, ty: Float) {
        self.a = a; self.b = b; self.c = c; self.d = d; self.tx = tx; self.ty = ty
    }

    public func map(x: Float, y: Float) -> (x: Float, y: Float) { (a * x + c * y + tx, b * x + d * y + ty) }

    /// `false` for a singular matrix (a zero scale): it paints and hit-tests nothing (the
    /// `1e-8` determinant threshold of `nv/host/transform.hpp`).
    public var isInvertible: Bool {
        let det = a * d - b * c
        return det.isFinite && abs(det) >= 1e-8
    }
}

/// One node's sealed `nv.transform` row (identity when the node has none).
public struct NvTransform2D: Equatable, Hashable, Sendable {
    public var translateX: Float = 0, translateY: Float = 0
    public var scaleX: Float = 1, scaleY: Float = 1
    public var rotateDeg: Float = 0
    public var originX: Float = 0.5, originY: Float = 0.5

    public static let identity = NvTransform2D()

    public init(translateX: Float = 0, translateY: Float = 0, scaleX: Float = 1, scaleY: Float = 1,
                rotateDeg: Float = 0, originX: Float = 0.5, originY: Float = 0.5) {
        func fin(_ v: Float, _ fallback: Float) -> Float { v.isFinite ? v : fallback }
        self.translateX = fin(translateX, 0)
        self.translateY = fin(translateY, 0)
        self.scaleX = fin(scaleX, 1)
        self.scaleY = fin(scaleY, 1)
        self.rotateDeg = fin(rotateDeg, 0)
        self.originX = min(max(fin(originX, 0.5), 0), 1)
        self.originY = min(max(fin(originY, 0.5), 0), 1)
    }

    /// Reads row `r` of the published `nv.transform` table, sealing non-finite values and
    /// clamping the origin to `0...1`.
    public init(_ table: TableReader, row r: Int) {
        typealias T = NvTables.Transform
        self.init(translateX: table.f32(r, T.translateX) ?? 0, translateY: table.f32(r, T.translateY) ?? 0,
                  scaleX: table.f32(r, T.scaleX) ?? 1, scaleY: table.f32(r, T.scaleY) ?? 1,
                  rotateDeg: table.f32(r, T.rotateDeg) ?? 0,
                  originX: table.f32(r, T.originX) ?? 0.5, originY: table.f32(r, T.originY) ?? 0.5)
    }

    /// Maps every point to itself (the origin is irrelevant), within the reference's `1e-6`.
    public var isIdentity: Bool {
        abs(translateX) <= 1e-6 && abs(translateY) <= 1e-6 && abs(scaleX - 1) <= 1e-6
            && abs(scaleY - 1) <= 1e-6 && abs(rotateDeg) <= 1e-6
    }

    /// The paint matrix for a `width` x `height` box whose top-left corner is `(x, y)` (pass
    /// `0, 0` for the box's own coordinates).
    public func matrix(x: Float = 0, y: Float = 0, width: Float, height: Float) -> NvAffine2D {
        if isIdentity { return .identity }
        var sinR: Float = 0, cosR: Float = 1
        if abs(rotateDeg) > 1e-6 {
            let rad = rotateDeg * (Float.pi / 180)
            sinR = sin(rad)
            cosR = cos(rad)
        }
        let w = width.isFinite ? max(width, 0) : 0, h = height.isFinite ? max(height, 0) : 0
        let rx = x.isFinite ? x : 0, ry = y.isFinite ? y : 0
        let a = scaleX * cosR, b = scaleY * sinR, c = -scaleX * sinR, d = scaleY * cosR
        let ox = rx + originX * w, oy = ry + originY * h
        return NvAffine2D(a: a, b: b, c: c, d: d, tx: ox + translateX - (a * ox + c * oy), ty: oy + translateY - (b * ox + d * oy))
    }
}
