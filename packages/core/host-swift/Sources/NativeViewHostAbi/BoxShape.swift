import CNvAbi
import Foundation
import NativeViewHost
#if canImport(CoreGraphics)
import CoreGraphics
#endif
#if canImport(Darwin)
import Darwin
#elseif canImport(Glibc)
import Glibc
#endif

/// Path verb tag matching `NV_PATH_VERB_*` in `packages/core/runtime/src/c_api/box_shape.rs`.
public enum NvPathVerb: UInt8, Equatable, Sendable {
    case moveTo = 0
    case lineTo = 1
    case cubicTo = 2
    case close = 3
}

/// Decoded path command emitted by `NvBoxShape.resolve(...)`.
public enum NvPathCommand: Equatable, Sendable {
    case moveTo(x: Float, y: Float)
    case lineTo(x: Float, y: Float)
    case cubicTo(c1x: Float, c1y: Float, c2x: Float, c2y: Float, x: Float, y: Float)
    case close
}

/// C ABI signature of `nv_box_shape_resolve` exported by `libnv_runtime`.
public typealias NvBoxShapeResolveFn = @convention(c) (
    UnsafePointer<UInt8>?, UInt32,
    Float, Float, Float, Float, Float,
    UnsafeMutablePointer<UInt8>?, UInt32,
    UnsafeMutablePointer<Float>?, UInt32,
    UnsafeMutablePointer<UInt32>?, UnsafeMutablePointer<UInt32>?
) -> UInt8

/// C ABI signature of `nv_box_shape_contains_point` exported by `libnv_runtime`.
public typealias NvBoxShapeContainsPointFn = @convention(c) (
    UnsafePointer<UInt8>?, UInt32,
    Float, Float, Float, Float
) -> UInt8

/// Reusable heap scratch buffers for resolving large custom `nv.res.box_shape` paths (> 128 verbs)
/// without repeated allocations across frames.
public struct NvBoxShapeScratch: Sendable {
    fileprivate var verbs: [UInt8] = []
    fileprivate var coords: [Float] = []

    public init() {}
}

/// Zero-allocation Swift bridge to `libnv_runtime`'s single-source `nv_box_shape_resolve` and
/// `nv_box_shape_contains_point` C ABI (`nv.res.box_shape`).
///
/// Uses fixed inline stack storage (128 verbs / 512 floats, matching `nv::host::resolve_box_shape`)
/// for common shapes so steady-state rendering and hit-testing perform zero heap allocations.
public enum NvBoxShape {
    public static let resourceKind: Key64 = NvTables.Visual.borderShapeResourceKind

    private static let stackVerbCap: UInt32 = 128
    private static let stackCoordCap: UInt32 = 512

    // Fixed-size value-type stack buffers guarantee zero mallocs on the fast path.
    private struct InlineU8x16 {
        var v: (UInt8, UInt8, UInt8, UInt8, UInt8, UInt8, UInt8, UInt8,
                UInt8, UInt8, UInt8, UInt8, UInt8, UInt8, UInt8, UInt8) = (
            0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0
        )
    }

    private struct InlineVerbs128 {
        var b: (InlineU8x16, InlineU8x16, InlineU8x16, InlineU8x16,
                InlineU8x16, InlineU8x16, InlineU8x16, InlineU8x16) = (
            InlineU8x16(), InlineU8x16(), InlineU8x16(), InlineU8x16(),
            InlineU8x16(), InlineU8x16(), InlineU8x16(), InlineU8x16()
        )
    }

    private struct InlineF32x16 {
        var v: (Float, Float, Float, Float, Float, Float, Float, Float,
                Float, Float, Float, Float, Float, Float, Float, Float) = (
            0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0
        )
    }

    private struct InlineF32x64 {
        var b: (InlineF32x16, InlineF32x16, InlineF32x16, InlineF32x16) = (
            InlineF32x16(), InlineF32x16(), InlineF32x16(), InlineF32x16()
        )
    }

    private struct InlineCoords512 {
        var b: (InlineF32x64, InlineF32x64, InlineF32x64, InlineF32x64,
                InlineF32x64, InlineF32x64, InlineF32x64, InlineF32x64) = (
            InlineF32x64(), InlineF32x64(), InlineF32x64(), InlineF32x64(),
            InlineF32x64(), InlineF32x64(), InlineF32x64(), InlineF32x64()
        )
    }

    private struct SymbolTable: Sendable {
        var resolve: NvBoxShapeResolveFn?
        var containsPoint: NvBoxShapeContainsPointFn?
        var explicitOverride = false
    }

    private static let symbols = NvLockedState<SymbolTable>(SymbolTable())

    private static var defaultDlHandle: UnsafeMutableRawPointer? {
        #if canImport(Darwin)
        UnsafeMutableRawPointer(bitPattern: -2) // RTLD_DEFAULT
        #else
        nil
        #endif
    }

    /// Explicitly binds C ABI pointers (e.g. from a dynamically `dlopen`ed `libnv_runtime`).
    public static func bind(resolve: NvBoxShapeResolveFn?, containsPoint: NvBoxShapeContainsPointFn?) {
        symbols.withLock {
            $0.resolve = resolve
            $0.containsPoint = containsPoint
            $0.explicitOverride = (resolve != nil || containsPoint != nil)
        }
    }

    /// Resolves and binds `nv_box_shape_resolve` and `nv_box_shape_contains_point` from `libraryHandle`.
    @discardableResult
    public static func bind(libraryHandle: UnsafeMutableRawPointer?) -> Bool {
        guard let handle = libraryHandle,
              let rSym = dlsym(handle, "nv_box_shape_resolve"),
              let cSym = dlsym(handle, "nv_box_shape_contains_point")
        else { return false }
        bind(
            resolve: unsafeBitCast(rSym, to: NvBoxShapeResolveFn.self),
            containsPoint: unsafeBitCast(cSym, to: NvBoxShapeContainsPointFn.self)
        )
        return true
    }

    /// Clears explicit overrides so subsequent calls look up `RTLD_DEFAULT` symbols dynamically.
    public static func resetBindings() {
        symbols.withLock {
            $0.resolve = nil
            $0.containsPoint = nil
            $0.explicitOverride = false
        }
    }

    private static func resolveSymbols() -> (NvBoxShapeResolveFn?, NvBoxShapeContainsPointFn?) {
        symbols.withLock { table in
            if table.explicitOverride || (table.resolve != nil && table.containsPoint != nil) {
                return (table.resolve, table.containsPoint)
            }
            if table.resolve == nil, let sym = dlsym(defaultDlHandle, "nv_box_shape_resolve") {
                table.resolve = unsafeBitCast(sym, to: NvBoxShapeResolveFn.self)
            }
            if table.containsPoint == nil, let sym = dlsym(defaultDlHandle, "nv_box_shape_contains_point") {
                table.containsPoint = unsafeBitCast(sym, to: NvBoxShapeContainsPointFn.self)
            }
            return (table.resolve, table.containsPoint)
        }
    }

    /// `true` when both `nv_box_shape_resolve` and `nv_box_shape_contains_point` are available.
    public static var isAvailable: Bool {
        let (r, c) = resolveSymbols()
        return r != nil && c != nil
    }

    /// Wire tag for `BoxShape::Path` with `ShapeFillRule::NonZero` (CSS `clip-path: path(...)` default).
    public static let tagPathNonZero: UInt32 = 8

    @inline(__always)
    private static func tag(_ bytes: UnsafeRawBufferPointer) -> UInt32 {
        guard bytes.count >= 4, (bytes.count & 3) == 0 else { return 0 }
        return UInt32(bytes[0])
            | (UInt32(bytes[1]) << 8)
            | (UInt32(bytes[2]) << 16)
            | (UInt32(bytes[3]) << 24)
    }

    /// Fast check whether `bytes` carries a non-`None` `nv.res.box_shape` payload (tag != 0).
    @inline(__always)
    public static func isActive(_ bytes: UnsafeRawBufferPointer) -> Bool {
        tag(bytes) != 0
    }

    /// Fast check whether `bytes` carries a non-`None` `nv.res.box_shape` payload (tag != 0).
    @inline(__always)
    public static func isActive(_ bytes: [UInt8]) -> Bool {
        bytes.withUnsafeBytes { isActive($0) }
    }

    /// Returns `true` when `bytes` encodes a `BoxShape::Path` using the `NonZero` winding fill rule.
    @inline(__always)
    public static func isNonZeroFillRule(_ bytes: UnsafeRawBufferPointer) -> Bool {
        tag(bytes) == tagPathNonZero
    }

    /// Returns `true` when `bytes` encodes a `BoxShape::Path` using the `NonZero` winding fill rule.
    @inline(__always)
    public static func isNonZeroFillRule(_ bytes: [UInt8]) -> Bool {
        bytes.withUnsafeBytes { isNonZeroFillRule($0) }
    }

    @inline(__always)
    private static func dispatch(
        verbs: UnsafePointer<UInt8>, verbCount: Int,
        coords: UnsafePointer<Float>, coordCount: Int,
        into sink: (NvPathCommand) -> Void
    ) {
        var ci = 0
        for vi in 0..<verbCount {
            switch verbs[vi] {
            case NvPathVerb.moveTo.rawValue:
                guard ci + 2 <= coordCount else { return }
                sink(.moveTo(x: coords[ci], y: coords[ci + 1]))
                ci += 2
            case NvPathVerb.lineTo.rawValue:
                guard ci + 2 <= coordCount else { return }
                sink(.lineTo(x: coords[ci], y: coords[ci + 1]))
                ci += 2
            case NvPathVerb.cubicTo.rawValue:
                guard ci + 6 <= coordCount else { return }
                sink(.cubicTo(
                    c1x: coords[ci], c1y: coords[ci + 1],
                    c2x: coords[ci + 2], c2y: coords[ci + 3],
                    x: coords[ci + 4], y: coords[ci + 5]
                ))
                ci += 6
            case NvPathVerb.close.rawValue:
                sink(.close)
            default:
                break
            }
        }
    }

    /// Zero-copy overload resolving borrowed `nv.res.box_shape` bytes anchored at
    /// `(x, y, width, height)` with signed concentric `inset`.
    @discardableResult
    public static func resolve(
        bytes: UnsafeRawBufferPointer,
        x: Float,
        y: Float,
        width: Float,
        height: Float,
        inset: Float = 0,
        scratch: UnsafeMutablePointer<NvBoxShapeScratch>? = nil,
        into sink: (NvPathCommand) -> Void
    ) -> Bool {
        guard !bytes.isEmpty,
              let rawBase = bytes.baseAddress,
              let resolveFn = resolveSymbols().0
        else { return false }
        let base = rawBase.assumingMemoryBound(to: UInt8.self)
        let len = UInt32(bytes.count)
        var verbsStorage = InlineVerbs128()
        var coordsStorage = InlineCoords512()
        var verbCount: UInt32 = 0
        var coordCount: UInt32 = 0

        let status: UInt8 = withUnsafeMutableBytes(of: &verbsStorage) { vRaw in
            withUnsafeMutableBytes(of: &coordsStorage) { cRaw in
                let vPtr = vRaw.bindMemory(to: UInt8.self).baseAddress!
                let cPtr = cRaw.bindMemory(to: Float.self).baseAddress!
                let s = resolveFn(
                    base, len, x, y, width, height, inset,
                    vPtr, stackVerbCap, cPtr, stackCoordCap,
                    &verbCount, &coordCount
                )
                if s == 1, verbCount > 0 {
                    dispatch(
                        verbs: vPtr, verbCount: Int(verbCount),
                        coords: cPtr, coordCount: Int(coordCount),
                        into: sink
                    )
                }
                return s
            }
        }

        if status == 1 { return verbCount > 0 }
        guard status == 2, verbCount > 0 else { return false }

        let needV = Int(verbCount)
        let needC = Int(coordCount)
        if let scratch {
            if scratch.pointee.verbs.count < needV { scratch.pointee.verbs = [UInt8](repeating: 0, count: needV) }
            if scratch.pointee.coords.count < needC { scratch.pointee.coords = [Float](repeating: 0, count: needC) }
            return retryResolve(
                resolveFn: resolveFn, base: base, len: len,
                x: x, y: y, width: width, height: height, inset: inset,
                verbs: &scratch.pointee.verbs, coords: &scratch.pointee.coords,
                into: sink
            )
        } else {
            var heapVerbs = [UInt8](repeating: 0, count: needV)
            var heapCoords = [Float](repeating: 0, count: needC)
            return retryResolve(
                resolveFn: resolveFn, base: base, len: len,
                x: x, y: y, width: width, height: height, inset: inset,
                verbs: &heapVerbs, coords: &heapCoords,
                into: sink
            )
        }
    }

    /// Resolves validated flat `nv.res.box_shape` bytes anchored at `(x, y, width, height)` with
    /// signed concentric `inset` (`> 0` shrinks inward, `< 0` expands outward) and invokes `sink`
    /// for each path command. Returns `true` when valid and non-empty.
    @discardableResult
    public static func resolve(
        bytes: [UInt8],
        x: Float,
        y: Float,
        width: Float,
        height: Float,
        inset: Float = 0,
        scratch: UnsafeMutablePointer<NvBoxShapeScratch>? = nil,
        into sink: (NvPathCommand) -> Void
    ) -> Bool {
        bytes.withUnsafeBytes {
            resolve(
                bytes: $0,
                x: x, y: y, width: width, height: height,
                inset: inset, scratch: scratch, into: sink
            )
        }
    }

    private static func retryResolve(
        resolveFn: NvBoxShapeResolveFn,
        base: UnsafePointer<UInt8>, len: UInt32,
        x: Float, y: Float, width: Float, height: Float, inset: Float,
        verbs: inout [UInt8], coords: inout [Float],
        into sink: (NvPathCommand) -> Void
    ) -> Bool {
        var finalV: UInt32 = 0
        var finalC: UInt32 = 0
        let vCap = UInt32(verbs.count)
        let cCap = UInt32(coords.count)
        return verbs.withUnsafeMutableBufferPointer { vBuf in
            coords.withUnsafeMutableBufferPointer { cBuf in
                let retry = resolveFn(
                    base, len, x, y, width, height, inset,
                    vBuf.baseAddress, vCap, cBuf.baseAddress, cCap,
                    &finalV, &finalC
                )
                guard retry == 1, finalV > 0, let vPtr = vBuf.baseAddress, let cPtr = cBuf.baseAddress else {
                    return false
                }
                dispatch(
                    verbs: vPtr, verbCount: Int(finalV),
                    coords: cPtr, coordCount: Int(finalC),
                    into: sink
                )
                return true
            }
        }
    }

    /// Zero-copy overload evaluating whether local point `(x, y)` lies within borrowed `bytes`.
    public static func containsPoint(
        bytes: UnsafeRawBufferPointer,
        x: Float,
        y: Float,
        width: Float,
        height: Float
    ) -> Bool {
        guard !bytes.isEmpty,
              let rawBase = bytes.baseAddress,
              let containsFn = resolveSymbols().1
        else { return false }
        let base = rawBase.assumingMemoryBound(to: UInt8.self)
        return containsFn(base, UInt32(bytes.count), x, y, width, height) != 0
    }

    /// Evaluates whether local point `(x, y)` inside `(0..width, 0..height)` lies within `bytes`.
    /// Calls `libnv_runtime`'s `nv_box_shape_contains_point` with zero heap allocations.
    public static func containsPoint(
        bytes: [UInt8],
        x: Float,
        y: Float,
        width: Float,
        height: Float
    ) -> Bool {
        bytes.withUnsafeBytes {
            containsPoint(bytes: $0, x: x, y: y, width: width, height: height)
        }
    }

    #if canImport(CoreGraphics)
    /// Zero-copy convenience `CGRect` overload of ``resolve(bytes:x:y:width:height:inset:scratch:into:)``.
    @discardableResult
    public static func resolve(
        bytes: UnsafeRawBufferPointer,
        in rect: CGRect,
        inset: CGFloat = 0,
        scratch: UnsafeMutablePointer<NvBoxShapeScratch>? = nil,
        into sink: (NvPathCommand) -> Void
    ) -> Bool {
        resolve(
            bytes: bytes,
            x: Float(rect.origin.x), y: Float(rect.origin.y),
            width: Float(rect.size.width), height: Float(rect.size.height),
            inset: Float(inset),
            scratch: scratch,
            into: sink
        )
    }

    /// Convenience `CGRect` overload of ``resolve(bytes:x:y:width:height:inset:scratch:into:)``.
    @discardableResult
    public static func resolve(
        bytes: [UInt8],
        in rect: CGRect,
        inset: CGFloat = 0,
        scratch: UnsafeMutablePointer<NvBoxShapeScratch>? = nil,
        into sink: (NvPathCommand) -> Void
    ) -> Bool {
        bytes.withUnsafeBytes {
            resolve(bytes: $0, in: rect, inset: inset, scratch: scratch, into: sink)
        }
    }

    /// Zero-copy convenience `CGPoint` / `CGSize` overload of ``containsPoint(bytes:x:y:width:height:)``.
    public static func containsPoint(bytes: UnsafeRawBufferPointer, point: CGPoint, size: CGSize) -> Bool {
        containsPoint(
            bytes: bytes,
            x: Float(point.x), y: Float(point.y),
            width: Float(size.width), height: Float(size.height)
        )
    }

    /// Convenience `CGPoint` / `CGSize` overload of ``containsPoint(bytes:x:y:width:height:)``.
    public static func containsPoint(bytes: [UInt8], point: CGPoint, size: CGSize) -> Bool {
        bytes.withUnsafeBytes {
            containsPoint(bytes: $0, point: point, size: size)
        }
    }
    #endif
}
