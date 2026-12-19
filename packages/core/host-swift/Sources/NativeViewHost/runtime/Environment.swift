/// Encoding of the `NV_EVENT_WINDOW_HOST_ENVIRONMENT` push every host sends on `NV_SERVICE_WINDOW`:
/// which toolkit it renders with (`NV_HOST_TOOLKIT_*`) and which node tables it realizes. Controls
/// with an OS-native leaf choose it only when the host declares that leaf's table; the runtime
/// replays the latest report to every app it attaches, so hosts send it after registering their
/// components and again whenever the set changes (Swift twin of `nv/host/environment.hpp`).
public enum NvHostEnvironment {
    /// Little-endian payload for `toolkit` and `tableKeys`: the `u32` toolkit, the `u32` key count,
    /// then each `u64` key (keys past `NV_HOST_ENVIRONMENT_MAX_TABLES` are dropped).
    public static func encode(toolkit: UInt32, tableKeys: [Key64]) -> [UInt8] {
        let count = min(tableKeys.count, Int(nvHostEnvironmentMaxTables))
        var writer = WireWriter(capacity: Int(nvHostEnvironmentHeaderBytes) + count * 8)
        writer.putU32(toolkit)
        writer.putU32(UInt32(count))
        for key in tableKeys.prefix(count) { writer.putU64(key.value) }
        return writer.bytes
    }
}

/// One hardware display cutout bounding rectangle in window-local logical points.
public struct NvDisplayCutoutRectValue: Equatable, Sendable {
    public let x: Float
    public let y: Float
    public let width: Float
    public let height: Float
    public let cornerRadius: Float
    public let kind: UInt8
    public let edge: UInt8

    public init(x: Float, y: Float, width: Float, height: Float, cornerRadius: Float, kind: UInt8, edge: UInt8) {
        self.x = x; self.y = y; self.width = width; self.height = height
        self.cornerRadius = cornerRadius; self.kind = kind; self.edge = edge
    }
}

/// Canonical `NV_EVENT_WINDOW_DISPLAY_CUTOUT` encoder and Apple (iOS / macOS) cutout geometry helper.
public enum NvDisplayCutout {
    private static func nonNeg(_ v: Float) -> Float { v.isFinite && v > 0 ? v : 0 }

    /// Encodes a canonical little-endian `NV_EVENT_WINDOW_DISPLAY_CUTOUT` payload (`20 + n * 24` bytes).
    public static func encode(
        safeTop: Float = 0, safeRight: Float = 0, safeBottom: Float = 0, safeLeft: Float = 0,
        kind: UInt8 = UInt8(nvDisplayCutoutKindNone), flags: UInt16 = 0,
        rects: [NvDisplayCutoutRectValue] = []
    ) -> [UInt8] {
        let valid = rects.filter { nonNeg($0.width) > 0 && nonNeg($0.height) > 0 }
            .prefix(Int(nvDisplayCutoutMaxRects))
        let effKind = (kind == UInt8(nvDisplayCutoutKindNone) && !valid.isEmpty) ? valid[valid.startIndex].kind : kind
        var w = WireWriter(capacity: Int(nvDisplayCutoutHeaderBytes) + valid.count * Int(nvDisplayCutoutRectBytes))
        w.putU32(nonNeg(safeTop).bitPattern)
        w.putU32(nonNeg(safeRight).bitPattern)
        w.putU32(nonNeg(safeBottom).bitPattern)
        w.putU32(nonNeg(safeLeft).bitPattern)
        w.putU8(effKind)
        w.putU8(UInt8(valid.count))
        w.putU16(flags)
        for r in valid {
            w.putU32(nonNeg(r.x).bitPattern)
            w.putU32(nonNeg(r.y).bitPattern)
            w.putU32(nonNeg(r.width).bitPattern)
            w.putU32(nonNeg(r.height).bitPattern)
            w.putU32(nonNeg(r.cornerRadius).bitPattern)
            w.putU8(r.kind)
            w.putU8(r.edge)
            w.putU16(0)
        }
        return w.bytes
    }

    /// Computes exact iOS iPhone Dynamic Island / Notch geometry from view bounds and safe-area insets.
    public static func encodeIOS(
        viewWidth: Float, viewHeight: Float,
        safeTop: Float, safeRight: Float, safeBottom: Float, safeLeft: Float,
        isPhone: Bool
    ) -> [UInt8] {
        guard isPhone, viewWidth > 0, viewHeight > 0 else { return encode() }
        let t = nonNeg(safeTop), r = nonNeg(safeRight), b = nonNeg(safeBottom), l = nonNeg(safeLeft)
        if t >= 54 {
            let pw: Float = 126, ph: Float = 37, py: Float = t >= 61 ? 14 : 11
            let px: Float = viewWidth > pw ? (viewWidth - pw) * 0.5 : 0
            let rect = NvDisplayCutoutRectValue(
                x: px, y: py, width: pw, height: ph, cornerRadius: ph * 0.5,
                kind: UInt8(nvDisplayCutoutKindDynamicIsland), edge: UInt8(nvDisplayCutoutEdgeTop))
            return encode(safeTop: t, kind: UInt8(nvDisplayCutoutKindDynamicIsland), rects: [rect])
        }
        if t >= 40, viewWidth <= 460 {
            let nw: Float = (t <= 44.5 && viewWidth <= 415) ? 209 : 162
            let nh: Float = t <= 44.5 ? 30 : 34
            let nx: Float = viewWidth > nw ? (viewWidth - nw) * 0.5 : 0
            let rect = NvDisplayCutoutRectValue(
                x: nx, y: 0, width: nw, height: nh, cornerRadius: 18,
                kind: UInt8(nvDisplayCutoutKindNotch), edge: UInt8(nvDisplayCutoutEdgeTop))
            return encode(safeTop: t, kind: UInt8(nvDisplayCutoutKindNotch), rects: [rect])
        }
        if (l >= 40 || r >= 40), viewHeight <= 460 {
            let onLeft = l >= r
            let inset = onLeft ? l : r
            let isIsland = inset >= 54
            let kind = UInt8(isIsland ? nvDisplayCutoutKindDynamicIsland : nvDisplayCutoutKindNotch)
            let edge = UInt8(onLeft ? nvDisplayCutoutEdgeLeft : nvDisplayCutoutEdgeRight)
            let thick: Float = isIsland ? 37 : 34, span: Float = isIsland ? 126 : 162
            let gap: Float = isIsland ? (inset >= 61 ? 14 : 11) : 0
            let rx: Float = onLeft ? gap : max(0, viewWidth - thick - gap)
            let ry: Float = viewHeight > span ? (viewHeight - span) * 0.5 : 0
            let rect = NvDisplayCutoutRectValue(
                x: rx, y: ry, width: thick, height: span, cornerRadius: isIsland ? thick * 0.5 : 18,
                kind: kind, edge: edge)
            return encode(
                safeRight: onLeft ? 0 : r, safeBottom: (b > 0 && l == 0 && r == 0) ? b : 0,
                safeLeft: onLeft ? l : 0, kind: kind, rects: [rect])
        }
        return encode()
    }

    /// Computes exact MacBook Pro camera notch overlap in flipped view-local coordinates from
    /// `NSScreen.auxiliaryTopLeftArea` / `auxiliaryTopRightArea` / `safeAreaInsets.top` (macOS 12+).
    public static func encodeMacOSNotch(
        screenMaxY: Float, auxLeftMaxX: Float, auxRightMinX: Float, auxHeight: Float,
        safeTop: Float, viewInScreenMinX: Float, viewInScreenMaxY: Float,
        viewWidth: Float, viewHeight: Float
    ) -> [UInt8] {
        let notchH = nonNeg(safeTop > 0 ? safeTop : auxHeight)
        let notchW = auxRightMinX - auxLeftMaxX
        guard notchH > 0, notchW > 0, viewWidth > 0, viewHeight > 0 else { return encode() }
        // Flipped top-left origin inside the view: screen `y = screenMaxY` maps to `viewInScreenMaxY - y`.
        let localX0 = max(0, auxLeftMaxX - viewInScreenMinX)
        let localX1 = min(viewWidth, auxRightMinX - viewInScreenMinX)
        let localY0 = max(0, viewInScreenMaxY - screenMaxY)
        let localY1 = min(viewHeight, viewInScreenMaxY - (screenMaxY - notchH))
        let w = localX1 - localX0, h = localY1 - localY0
        guard w > 0.5, h > 0.5 else { return encode() }
        let rect = NvDisplayCutoutRectValue(
            x: localX0, y: localY0, width: w, height: h, cornerRadius: min(10, h * 0.4),
            kind: UInt8(nvDisplayCutoutKindNotch), edge: UInt8(nvDisplayCutoutEdgeTop))
        return encode(safeTop: localY1, kind: UInt8(nvDisplayCutoutKindNotch), rects: [rect])
    }
}
