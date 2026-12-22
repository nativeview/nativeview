// A node's `nv.transform` row and its 2D affine / 4x4 projective 3D paint matrices, mirroring
// `Transform2D` and `Mat4` (`packages/core/tables/src/transform.rs`) and `nv/host/transform.hpp`:
//
//   M = T(origin) * P_self * T(tx, ty, tz) * S(sx, sy, 1) * Rz(deg) * Rx(rx) * Ry(ry) * T(-origin)
//
// around `origin = (x + origin_x * width, y + origin_y * height)` for a box at `(x, y)`, Y down,
// clockwise Z degrees.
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

/// Column-major 4x4 projective matrix (`m[col * 4 + row]`), mirroring `nativeview_tables::Mat4`.
public struct NvMat4: Equatable, Sendable {
    public var m: (
        Float, Float, Float, Float,
        Float, Float, Float, Float,
        Float, Float, Float, Float,
        Float, Float, Float, Float
    )

    public static let identity = NvMat4(
        1, 0, 0, 0,
        0, 1, 0, 0,
        0, 0, 1, 0,
        0, 0, 0, 1
    )

    public init(
        _ m0: Float, _ m1: Float, _ m2: Float, _ m3: Float,
        _ m4: Float, _ m5: Float, _ m6: Float, _ m7: Float,
        _ m8: Float, _ m9: Float, _ m10: Float, _ m11: Float,
        _ m12: Float, _ m13: Float, _ m14: Float, _ m15: Float
    ) {
        self.m = (m0, m1, m2, m3, m4, m5, m6, m7, m8, m9, m10, m11, m12, m13, m14, m15)
    }

    public static func == (lhs: NvMat4, rhs: NvMat4) -> Bool {
        lhs.m.0 == rhs.m.0 && lhs.m.1 == rhs.m.1 && lhs.m.2 == rhs.m.2 && lhs.m.3 == rhs.m.3
            && lhs.m.4 == rhs.m.4 && lhs.m.5 == rhs.m.5 && lhs.m.6 == rhs.m.6 && lhs.m.7 == rhs.m.7
            && lhs.m.8 == rhs.m.8 && lhs.m.9 == rhs.m.9 && lhs.m.10 == rhs.m.10 && lhs.m.11 == rhs.m.11
            && lhs.m.12 == rhs.m.12 && lhs.m.13 == rhs.m.13 && lhs.m.14 == rhs.m.14 && lhs.m.15 == rhs.m.15
    }

    public static func fromAffine2D(_ a: NvAffine2D) -> NvMat4 {
        NvMat4(a.a, a.b, 0, 0, a.c, a.d, 0, 0, 0, 0, 1, 0, a.tx, a.ty, 0, 1)
    }

    public static func translation(_ tx: Float, _ ty: Float, _ tz: Float = 0) -> NvMat4 {
        NvMat4(1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, tx, ty, tz, 1)
    }

    public static func scale(_ sx: Float, _ sy: Float, _ sz: Float = 1) -> NvMat4 {
        NvMat4(sx, 0, 0, 0, 0, sy, 0, 0, 0, 0, sz, 0, 0, 0, 0, 1)
    }

    public static func rotateX(_ deg: Float) -> NvMat4 {
        let r = deg * (Float.pi / 180), s = sin(r), c = cos(r)
        return NvMat4(1, 0, 0, 0, 0, c, s, 0, 0, -s, c, 0, 0, 0, 0, 1)
    }

    public static func rotateY(_ deg: Float) -> NvMat4 {
        let r = deg * (Float.pi / 180), s = sin(r), c = cos(r)
        return NvMat4(c, 0, -s, 0, 0, 1, 0, 0, s, 0, c, 0, 0, 0, 0, 1)
    }

    public static func rotateZ(_ deg: Float) -> NvMat4 {
        let r = deg * (Float.pi / 180), s = sin(r), c = cos(r)
        return NvMat4(c, s, 0, 0, -s, c, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1)
    }

    public static func perspective(_ d: Float) -> NvMat4 {
        guard d.isFinite && d > 1e-6 else { return .identity }
        return NvMat4(1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, -1 / d, 0, 0, 0, 1)
    }

    public static func perspectiveAbout(_ d: Float, cx: Float, cy: Float) -> NvMat4 {
        guard d.isFinite && d > 1e-6 else { return .identity }
        return translation(cx, cy) * perspective(d) * translation(-cx, -cy)
    }

    public static func * (a: NvMat4, b: NvMat4) -> NvMat4 {
        let l = a.m, r = b.m
        func col(_ b0: Float, _ b1: Float, _ b2: Float, _ b3: Float) -> (Float, Float, Float, Float) {
            (
                l.0 * b0 + l.4 * b1 + l.8 * b2 + l.12 * b3,
                l.1 * b0 + l.5 * b1 + l.9 * b2 + l.13 * b3,
                l.2 * b0 + l.6 * b1 + l.10 * b2 + l.14 * b3,
                l.3 * b0 + l.7 * b1 + l.11 * b2 + l.15 * b3
            )
        }
        let c0 = col(r.0, r.1, r.2, r.3)
        let c1 = col(r.4, r.5, r.6, r.7)
        let c2 = col(r.8, r.9, r.10, r.11)
        let c3 = col(r.12, r.13, r.14, r.15)
        return NvMat4(c0.0, c0.1, c0.2, c0.3, c1.0, c1.1, c1.2, c1.3,
                      c2.0, c2.1, c2.2, c2.3, c3.0, c3.1, c3.2, c3.3)
    }

    public func flattenZ() -> NvMat4 {
        NvMat4(m.0, m.1, m.2, m.3, m.4, m.5, m.6, m.7, 0, 0, 0, 0, m.12, m.13, m.14, m.15)
    }

    public var isInvertible2D: Bool {
        let h00 = Double(m.0), h01 = Double(m.4), h02 = Double(m.12)
        let h10 = Double(m.1), h11 = Double(m.5), h12 = Double(m.13)
        let h20 = Double(m.3), h21 = Double(m.7), h22 = Double(m.15)
        let det = h00 * (h11 * h22 - h12 * h21) - h01 * (h10 * h22 - h12 * h20) + h02 * (h10 * h21 - h11 * h20)
        return det.isFinite && abs(det) >= 1e-10
    }

    public func isBackface(cx: Float, cy: Float) -> Bool {
        let wCenter = Double(m.3) * Double(cx) + Double(m.7) * Double(cy) + Double(m.15)
        if !wCenter.isFinite || wCenter <= 1e-6 { return true }
        let h00 = Double(m.0), h01 = Double(m.4), h02 = Double(m.12)
        let h10 = Double(m.1), h11 = Double(m.5), h12 = Double(m.13)
        let h20 = Double(m.3), h21 = Double(m.7), h22 = Double(m.15)
        let c22 = h00 * (h11 * h22 - h12 * h21) - h01 * (h10 * h22 - h12 * h20) + h02 * (h10 * h21 - h11 * h20)
        let s0 = Double(m.0) * Double(m.5) - Double(m.1) * Double(m.4)
        let s1 = Double(m.0) * Double(m.6) - Double(m.2) * Double(m.4)
        let s2 = Double(m.0) * Double(m.7) - Double(m.3) * Double(m.4)
        let s3 = Double(m.1) * Double(m.6) - Double(m.2) * Double(m.5)
        let s4 = Double(m.1) * Double(m.7) - Double(m.3) * Double(m.5)
        let s5 = Double(m.2) * Double(m.7) - Double(m.3) * Double(m.6)
        let c5 = Double(m.10) * Double(m.15) - Double(m.11) * Double(m.14)
        let c4 = Double(m.9) * Double(m.15) - Double(m.11) * Double(m.13)
        let c3 = Double(m.9) * Double(m.14) - Double(m.10) * Double(m.13)
        let c2 = Double(m.8) * Double(m.15) - Double(m.11) * Double(m.12)
        let c1 = Double(m.8) * Double(m.14) - Double(m.10) * Double(m.12)
        let c0 = Double(m.8) * Double(m.13) - Double(m.9) * Double(m.12)
        let det = s0 * c5 - s1 * c4 + s2 * c3 + s3 * c2 - s4 * c1 + s5 * c0
        if !det.isFinite || abs(det) < 1e-10 { return !c22.isFinite || c22 <= 1e-6 }
        let inv22 = c22 / det
        return !inv22.isFinite || inv22 <= 1e-6
    }
}

/// Reduces `deg` modulo `180°` into `(-90°, 90°]` and clamps to `[-89.9, 89.9]`.
public func nvSafeSkewDeg(_ deg: Float) -> Float {
    guard deg.isFinite, abs(deg) > 1e-6 else { return 0 }
    var r = deg.truncatingRemainder(dividingBy: 180)
    if r > 90 { r -= 180 } else if r < -90 { r += 180 }
    let c = min(max(r, -89.9), 89.9)
    return abs(c) <= 1e-6 ? 0 : c
}

/// Evaluates `tan(nvSafeSkewDeg(deg))` in radians, guaranteed strictly finite.
public func nvSafeSkewTan(_ deg: Float) -> Float {
    let d = nvSafeSkewDeg(deg)
    return d == 0 ? 0 : tan(d * (Float.pi / 180))
}

public extension NvMat4 {
    static func skewX(_ deg: Float) -> NvMat4 {
        NvMat4(1, 0, 0, 0, nvSafeSkewTan(deg), 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1)
    }

    static func skewY(_ deg: Float) -> NvMat4 {
        NvMat4(1, nvSafeSkewTan(deg), 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1)
    }
}

/// One node's sealed `nv.transform` row (identity when the node has none).
public struct NvTransform2D: Equatable, Hashable, Sendable {
    public var translateX: Float = 0, translateY: Float = 0
    public var scaleX: Float = 1, scaleY: Float = 1
    public var rotateDeg: Float = 0
    public var originX: Float = 0.5, originY: Float = 0.5
    public var rotateX: Float = 0, rotateY: Float = 0
    public var translateZ: Float = 0
    public var perspective: Float = 0
    public var perspectiveOriginX: Float = 0.5, perspectiveOriginY: Float = 0.5
    public var transformStyle: NvTransformStyle = .flat
    public var backfaceVisibility: NvBackfaceVisibility = .visible
    public var skewX: Float = 0, skewY: Float = 0

    public static let identity = NvTransform2D()

    public init(
        translateX: Float = 0, translateY: Float = 0, scaleX: Float = 1, scaleY: Float = 1,
        rotateDeg: Float = 0, originX: Float = 0.5, originY: Float = 0.5,
        rotateX: Float = 0, rotateY: Float = 0, translateZ: Float = 0,
        perspective: Float = 0, perspectiveOriginX: Float = 0.5, perspectiveOriginY: Float = 0.5,
        transformStyle: NvTransformStyle = .flat, backfaceVisibility: NvBackfaceVisibility = .visible,
        skewX: Float = 0, skewY: Float = 0
    ) {
        func fin(_ v: Float, _ fallback: Float) -> Float { v.isFinite ? v : fallback }
        self.translateX = fin(translateX, 0)
        self.translateY = fin(translateY, 0)
        self.scaleX = fin(scaleX, 1)
        self.scaleY = fin(scaleY, 1)
        self.rotateDeg = fin(rotateDeg, 0)
        self.originX = min(max(fin(originX, 0.5), 0), 1)
        self.originY = min(max(fin(originY, 0.5), 0), 1)
        self.rotateX = fin(rotateX, 0)
        self.rotateY = fin(rotateY, 0)
        self.translateZ = fin(translateZ, 0)
        let p = fin(perspective, 0)
        self.perspective = p > 1e-6 ? p : 0
        self.perspectiveOriginX = min(max(fin(perspectiveOriginX, 0.5), 0), 1)
        self.perspectiveOriginY = min(max(fin(perspectiveOriginY, 0.5), 0), 1)
        self.transformStyle = transformStyle
        self.backfaceVisibility = backfaceVisibility
        self.skewX = fin(skewX, 0)
        self.skewY = fin(skewY, 0)
    }

    /// Reads row `r` of the published `nv.transform` table, sealing non-finite values and
    /// clamping origins to `0...1`.
    public init(_ table: TableReader, row r: Int) {
        typealias T = NvTables.Transform
        let style = NvTransformStyle(rawValue: table.enumValue(r, T.transformStyle) ?? 0) ?? .flat
        let backface = NvBackfaceVisibility(rawValue: table.enumValue(r, T.backfaceVisibility) ?? 0) ?? .visible
        self.init(
            translateX: table.f32(r, T.translateX) ?? 0, translateY: table.f32(r, T.translateY) ?? 0,
            scaleX: table.f32(r, T.scaleX) ?? 1, scaleY: table.f32(r, T.scaleY) ?? 1,
            rotateDeg: table.f32(r, T.rotateDeg) ?? 0,
            originX: table.f32(r, T.originX) ?? 0.5, originY: table.f32(r, T.originY) ?? 0.5,
            rotateX: table.f32(r, T.rotateX) ?? 0, rotateY: table.f32(r, T.rotateY) ?? 0,
            translateZ: table.f32(r, T.translateZ) ?? 0,
            perspective: table.f32(r, T.perspective) ?? 0,
            perspectiveOriginX: table.f32(r, T.perspectiveOriginX) ?? 0.5,
            perspectiveOriginY: table.f32(r, T.perspectiveOriginY) ?? 0.5,
            transformStyle: style, backfaceVisibility: backface,
            skewX: table.f32(r, T.skewX) ?? 0, skewY: table.f32(r, T.skewY) ?? 0
        )
    }

    public var hasPerspective: Bool { perspective.isFinite && perspective > 1e-6 }
    public var hasTransformOps: Bool {
        abs(translateX) > 1e-6 || abs(translateY) > 1e-6 || abs(translateZ) > 1e-6
            || abs(scaleX - 1) > 1e-6 || abs(scaleY - 1) > 1e-6
            || abs(rotateDeg) > 1e-6 || abs(rotateX) > 1e-6 || abs(rotateY) > 1e-6
            || abs(nvSafeSkewDeg(skewX)) > 1e-6 || abs(nvSafeSkewDeg(skewY)) > 1e-6
    }
    public var has3D: Bool {
        abs(rotateX) > 1e-6 || abs(rotateY) > 1e-6 || abs(translateZ) > 1e-6
            || hasPerspective || transformStyle == .preserve3d || backfaceVisibility == .hidden
    }
    public var isIdentity: Bool {
        !hasTransformOps && !hasPerspective && transformStyle == .flat && backfaceVisibility == .visible
    }

    /// The 2D affine paint matrix for a `width` x `height` box whose top-left corner is `(x, y)`.
    public func matrix(x: Float = 0, y: Float = 0, width: Float, height: Float) -> NvAffine2D {
        let kx = nvSafeSkewTan(skewX), ky = nvSafeSkewTan(skewY)
        if abs(translateX) <= 1e-6 && abs(translateY) <= 1e-6 && abs(scaleX - 1) <= 1e-6
            && abs(scaleY - 1) <= 1e-6 && abs(rotateDeg) <= 1e-6 && kx == 0 && ky == 0 { return .identity }
        var sinR: Float = 0, cosR: Float = 1
        if abs(rotateDeg) > 1e-6 {
            let rad = rotateDeg * (Float.pi / 180)
            sinR = sin(rad); cosR = cos(rad)
        }
        let w = width.isFinite ? max(width, 0) : 0, h = height.isFinite ? max(height, 0) : 0
        let rx = x.isFinite ? x : 0, ry = y.isFinite ? y : 0
        let a0 = scaleX * cosR, b0 = scaleY * sinR, c0 = -scaleX * sinR, d0 = scaleY * cosR
        let s00 = 1 + kx * ky
        let a = a0 * s00 + c0 * ky, b = b0 * s00 + d0 * ky, c = a0 * kx + c0, d = b0 * kx + d0
        let ox = rx + originX * w, oy = ry + originY * h
        return NvAffine2D(a: a, b: b, c: c, d: d, tx: ox + translateX - (a * ox + c * oy), ty: oy + translateY - (b * ox + d * oy))
    }

    /// This node's own 4x4 projective paint matrix in surface coordinates for `(x, y, width, height)`.
    public func matrix3D(x: Float = 0, y: Float = 0, width: Float, height: Float) -> NvMat4 {
        guard hasTransformOps else { return .identity }
        if !has3D { return .fromAffine2D(matrix(x: x, y: y, width: width, height: height)) }
        let w = width.isFinite ? max(width, 0) : 0, h = height.isFinite ? max(height, 0) : 0
        let rx = x.isFinite ? x : 0, ry = y.isFinite ? y : 0
        let ox = rx + originX * w, oy = ry + originY * h
        var m = NvMat4.translation(ox, oy)
        if hasPerspective { m = m * .perspective(perspective) }
        if abs(translateX) > 1e-6 || abs(translateY) > 1e-6 || abs(translateZ) > 1e-6 {
            m = m * .translation(translateX, translateY, translateZ)
        }
        if abs(scaleX - 1) > 1e-6 || abs(scaleY - 1) > 1e-6 { m = m * .scale(scaleX, scaleY) }
        if abs(rotateDeg) > 1e-6 { m = m * .rotateZ(rotateDeg) }
        if abs(rotateX) > 1e-6 { m = m * .rotateX(rotateX) }
        if abs(rotateY) > 1e-6 { m = m * .rotateY(rotateY) }
        if abs(nvSafeSkewDeg(skewX)) > 1e-6 { m = m * .skewX(skewX) }
        if abs(nvSafeSkewDeg(skewY)) > 1e-6 { m = m * .skewY(skewY) }
        return m * .translation(-ox, -oy)
    }

    /// Child-only stage perspective matrix when `hasPerspective && !hasTransformOps`.
    public func childPerspectiveMatrix(x: Float = 0, y: Float = 0, width: Float, height: Float) -> NvMat4? {
        guard hasPerspective && !hasTransformOps else { return nil }
        let w = width.isFinite ? max(width, 0) : 0, h = height.isFinite ? max(height, 0) : 0
        let rx = x.isFinite ? x : 0, ry = y.isFinite ? y : 0
        return .perspectiveAbout(perspective, cx: rx + perspectiveOriginX * w, cy: ry + perspectiveOriginY * h)
    }
}
