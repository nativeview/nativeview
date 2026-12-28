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

/// Pure-Swift mirror of `NvDisplayCornerRadii` (logical point radii + continuous squircle flag).
public struct DisplayCornerRadii: Equatable, Hashable, Sendable {
    public var topLeft: Float
    public var topRight: Float
    public var bottomRight: Float
    public var bottomLeft: Float
    public var continuous: Bool

    public static let zero = DisplayCornerRadii(
        topLeft: 0, topRight: 0, bottomRight: 0, bottomLeft: 0, continuous: false
    )

    public init(topLeft: Float, topRight: Float, bottomRight: Float, bottomLeft: Float, continuous: Bool) {
        self.topLeft = topLeft
        self.topRight = topRight
        self.bottomRight = bottomRight
        self.bottomLeft = bottomLeft
        self.continuous = continuous
    }

    public static func uniform(_ radius: Float, continuous: Bool) -> DisplayCornerRadii {
        DisplayCornerRadii(
            topLeft: radius, topRight: radius, bottomRight: radius, bottomLeft: radius, continuous: continuous
        )
    }

    @inline(__always)
    private static func cleanRadius(_ r: Float) -> Float { (r.isFinite && r > 0) ? r : 0 }

    /// Clamps non-finite, negative, or `-0.0` radii to `+0.0`.
    public func sanitized() -> DisplayCornerRadii {
        DisplayCornerRadii(
            topLeft: Self.cleanRadius(topLeft),
            topRight: Self.cleanRadius(topRight),
            bottomRight: Self.cleanRadius(bottomRight),
            bottomLeft: Self.cleanRadius(bottomLeft),
            continuous: continuous
        )
    }

    /// Encodes into the canonical 20-byte little-endian `NV_EVENT_WINDOW_DISPLAY_CORNERS` payload.
    public func encode() -> [UInt8] {
        NvDisplayCorners.encode(self)
    }
}

/// Shared encoding, surface masking, and Apple hardware corner-radius inference helpers
/// (Swift twin of `nv::host::*_display_corners*` in `nv/host/environment.hpp`).
public enum NvDisplayCorners {
    /// Canonical 20-byte little-endian `NV_EVENT_WINDOW_DISPLAY_CORNERS` payload.
    public static func encode(_ corners: DisplayCornerRadii) -> [UInt8] {
        let c = corners.sanitized()
        var writer = WireWriter(capacity: Int(nvWindowDisplayCornersBytes))
        writer.putF32(c.topLeft)
        writer.putF32(c.topRight)
        writer.putF32(c.bottomRight)
        writer.putF32(c.bottomLeft)
        writer.putU32(c.continuous ? 1 : 0)
        return writer.bytes
    }

    /// Masks window/screen corner radii onto a surface rect within `(windowWidth, windowHeight)`
    /// (top-left logical coordinates, `1.0` pt flush tolerance, checking finite right/bottom sums).
    public static func maskForSurface(
        _ win: DisplayCornerRadii,
        windowWidth: Float,
        windowHeight: Float,
        surfaceX: Float,
        surfaceY: Float,
        surfaceWidth: Float,
        surfaceHeight: Float
    ) -> DisplayCornerRadii {
        guard windowWidth.isFinite, windowHeight.isFinite,
              surfaceX.isFinite, surfaceY.isFinite,
              surfaceWidth.isFinite, surfaceHeight.isFinite,
              windowWidth > 0, windowHeight > 0, surfaceWidth > 0, surfaceHeight > 0
        else { return .zero }
        let right = surfaceX + surfaceWidth
        let bottom = surfaceY + surfaceHeight
        guard right.isFinite, bottom.isFinite else { return .zero }
        let clean = win.sanitized()
        let tol: Float = 1.0
        let flushLeft = abs(surfaceX) <= tol
        let flushTop = abs(surfaceY) <= tol
        let flushRight = abs(right - windowWidth) <= tol
        let flushBottom = abs(bottom - windowHeight) <= tol
        let tl = (flushLeft && flushTop) ? clean.topLeft : 0
        let tr = (flushRight && flushTop) ? clean.topRight : 0
        let br = (flushRight && flushBottom) ? clean.bottomRight : 0
        let bl = (flushLeft && flushBottom) ? clean.bottomLeft : 0
        let any = tl > 0 || tr > 0 || br > 0 || bl > 0
        return DisplayCornerRadii(
            topLeft: tl, topRight: tr, bottomRight: br, bottomLeft: bl,
            continuous: any && clean.continuous
        )
    }

    /// Physical display corner radii for Apple Watch logical screen dimensions (points at `@2x`),
    /// backed by `NvDisplayCornersPolicy.appleWatchCornerTable`.
    public static func inferAppleWatch(width: Float, height: Float) -> DisplayCornerRadii {
        guard width.isFinite, height.isFinite, width > 0, height > 0 else { return .zero }
        let s = min(width, height), l = max(width, height)
        let table = NvDisplayCornersPolicy.appleWatchCornerTable
        var i = 0
        while i + 2 < table.count {
            let sw = Float(table[i]) / 10.0, lh = Float(table[i + 1]) / 10.0
            if abs(s - sw) <= 1.0 && abs(l - lh) <= 1.0 {
                let r = Float(table[i + 2]) / 100.0
                return .uniform(r, continuous: r > 0)
            }
            i += 3
        }
        return .zero
    }

    /// Physical display corner radii fallback for iPhone/iPad logical screen dimensions, backed by
    /// `NvDisplayCornersPolicy`. Pass `max(sa.top, max(sa.left, sa.right))` as `safeTop` (or pass
    /// `safeLeft`/`safeRight`) so landscape iPhone 12/13 mini (`375x812@3`) reports `44pt`
    /// consistently with portrait; preserves landscape orientation for iPhone Duo cover (`466x678`).
    public static func inferApplePhoneOrPad(
        width: Float, height: Float, scale: Float, safeTop: Float, isPad: Bool,
        safeBottom: Float = 0, safeLeft: Float = 0, safeRight: Float = 0
    ) -> DisplayCornerRadii {
        guard width.isFinite, height.isFinite, width > 0, height > 0 else { return .zero }
        let s = min(width, height), l = max(width, height)
        func match(_ sw: Float, _ lh: Float) -> Bool { abs(s - sw) <= 1.0 && abs(l - lh) <= 1.0 }
        let top = (safeTop.isFinite && safeTop > 0) ? safeTop : 0
        let left = (safeLeft.isFinite && safeLeft > 0) ? safeLeft : 0
        let right = (safeRight.isFinite && safeRight > 0) ? safeRight : 0
        let bot = (safeBottom.isFinite && safeBottom > 0) ? safeBottom : 0
        let notchInset = max(top, max(left, right))
        let platform = NvDisplayCornersPolicy.platformWindowCornersX100
        if isPad {
            let classicSquare = match(768, 1024) || match(810, 1080) || match(834, 1112)
                || (match(1024, 1366) && bot < 15 && notchInset < 24)
            let hasSafe = notchInset > 0 || bot > 0
            let minShort = Float(platform[1])
            let r: Float = (s >= minShort && !classicSquare && hasSafe) ? Float(platform[0]) / 100.0 : 0
            return .uniform(r, continuous: r > 0)
        }
        let duo = NvDisplayCornersPolicy.iphoneDuoCoverSpec
        if match(Float(duo[0]), Float(duo[1])) {
            let hinge = Float(duo[2]) / 100.0
            let outer = Float(duo[3]) / 100.0
            if width > height {
                return DisplayCornerRadii(topLeft: outer, topRight: outer, bottomRight: hinge, bottomLeft: hinge, continuous: true)
            }
            return DisplayCornerRadii(topLeft: hinge, topRight: outer, bottomRight: outer, bottomLeft: hinge, continuous: true)
        }
        let mini = NvDisplayCornersPolicy.iphoneMiniSpec
        if match(Float(mini[0]), Float(mini[1])) && notchInset > Float(mini[2]) {
            let r = Float(mini[3]) / 100.0
            return .uniform(r, continuous: r > 0)
        }
        let table = NvDisplayCornersPolicy.iphoneCornerTable
        var i = 0
        while i + 2 < table.count {
            if match(Float(table[i]), Float(table[i + 1])) {
                var rx100 = table[i + 2]
                // 414x896@3x (XS Max / 11 Pro Max) uses the X/11 Pro corner radius (375x812 entry).
                if table[i] == 414 && table[i + 1] == 896 && scale.isFinite && scale >= 2.5 {
                    var j = 0
                    while j + 2 < table.count {
                        if table[j] == mini[0] && table[j + 1] == mini[1] {
                            rx100 = table[j + 2]
                            break
                        }
                        j += 3
                    }
                }
                let r = Float(rx100) / 100.0
                return .uniform(r, continuous: r > 0)
            }
            i += 3
        }
        return .zero
    }

    /// macOS window corner radii from window style, theme-frame layer radius, and OS major version,
    /// backed by `NvDisplayCornersPolicy.platformWindowCornersX100`.
    public static func inferMacWindow(
        isFullScreen: Bool, isBorderless: Bool, isTitled: Bool, layerCornerRadius: Float, osMajorVersion: Int
    ) -> DisplayCornerRadii {
        guard !isFullScreen else { return .zero }
        let platform = NvDisplayCornersPolicy.platformWindowCornersX100
        let r: Float
        if layerCornerRadius.isFinite && layerCornerRadius > 0 {
            r = layerCornerRadius
        } else if !isBorderless || isTitled {
            if osMajorVersion >= 26 { r = Float(platform[2]) / 100.0 }
            else if osMajorVersion >= 11 { r = Float(platform[3]) / 100.0 }
            else { r = 0 }
        } else {
            r = 0
        }
        return .uniform(r, continuous: r > 0)
    }
}
