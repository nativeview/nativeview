/// Pure-Swift media fit placement, dimension scaling, and sampling helpers matching `nativeview-media-fit` (Rust).
public enum NvResolvedSampling: Sendable, Equatable {
    case nearest
    case linear
    case trilinear
    case cubic
}

/// Resolves semantic `NvImageSampling` intent into a concrete sampling mode given whether the draw
/// is an exact 1:1 pixel copy (`isExact`) or downscaling (`isMinifying`).
public func resolveSamplingMode(
    _ sampling: NvImageSampling,
    isExact: Bool,
    isMinifying: Bool
) -> NvResolvedSampling {
    switch sampling {
    case .nearest:
        return .nearest
    case .linear:
        return .linear
    case .auto:
        if isExact { return .nearest }
        if isMinifying { return .trilinear }
        return .linear
    case .high:
        if isExact { return .nearest }
        if isMinifying { return .trilinear }
        return .cubic
    }
}

/// Computes aspect-preserving target dimensions for scaling `(natW, natH)` down to `maxEdge`
/// (never upscaling; `maxEdge == 0` returns `(natW, natH)`).
public func computeScaledDimensions(
    natW: UInt32,
    natH: UInt32,
    maxEdge: UInt32
) -> (width: UInt32, height: UInt32) {
    if maxEdge == 0 || natW == 0 || natH == 0 {
        return (natW, natH)
    }
    let natMax = max(natW, natH)
    if natMax <= maxEdge {
        return (natW, natH)
    }
    if natW >= natH {
        let scaledH = (UInt64(natH) * UInt64(maxEdge) + UInt64(natW / 2)) / UInt64(natW)
        return (maxEdge, scaledH == 0 ? 1 : UInt32(scaledH))
    } else {
        let scaledW = (UInt64(natW) * UInt64(maxEdge) + UInt64(natH / 2)) / UInt64(natH)
        return (scaledW == 0 ? 1 : UInt32(scaledW), maxEdge)
    }
}

/// Alignment fractions of fitted content in its box (CSS `object-position`; mirror of Rust `ObjectPosition`).
public struct NvObjectPosition: Sendable, Equatable {
    public var x: Float
    public var y: Float

    public static let center = NvObjectPosition(x: 0.5, y: 0.5)

    public init(x: Float, y: Float) {
        self.x = x
        self.y = y
    }

    /// `self` with non-finite components centered.
    public var sanitized: NvObjectPosition {
        NvObjectPosition(x: x.isFinite ? x : 0.5, y: y.isFinite ? y : 0.5)
    }
}

/// Framed part of the content as fractions of its natural size (CSS `object-view-box`; mirror of Rust `ViewBox`).
public struct NvViewBox: Sendable, Equatable {
    public var x: Float
    public var y: Float
    public var w: Float
    public var h: Float

    public static let full = NvViewBox(x: 0, y: 0, w: 1, h: 1)

    public init(x: Float, y: Float, w: Float, h: Float) {
        self.x = x
        self.y = y
        self.w = w
        self.h = h
    }

    private var isFinite: Bool { x.isFinite && y.isFinite && w.isFinite && h.isFinite }

    /// Whether `self` frames the whole content (exactly `full`, or any non-finite component).
    public var isFull: Bool { self == .full || !isFinite }

    /// Framed pixel rect of `(natW, natH)` content; `nil` when it frames nothing.
    public func resolve(natW: Float, natH: Float) -> (x: Float, y: Float, w: Float, h: Float)? {
        let vb = isFinite ? self : .full
        let r = (x: vb.x * natW, y: vb.y * natH, w: vb.w * natW, h: vb.h * natH)
        guard r.x.isFinite, r.y.isFinite, r.w.isFinite, r.h.isFinite, r.w > 0, r.h > 0 else { return nil }
        return r
    }

    /// Decoder target so the framed part fills `(dstW, dstH)` at full resolution.
    public func decodeTarget(dstW: Float, dstH: Float) -> (w: Float, h: Float) {
        if isFull || !(w > 0 && h > 0) { return (dstW, dstH) }
        return (dstW / min(w, 1), dstH / min(h, 1))
    }
}

/// Fit + position + view box (mirror of Rust `Framing`).
public struct NvFraming: Sendable, Equatable {
    public var fit: NvImageFit
    public var position: NvObjectPosition
    public var viewBox: NvViewBox

    public init(fit: NvImageFit, position: NvObjectPosition = .center, viewBox: NvViewBox = .full) {
        self.fit = fit
        self.position = position
        self.viewBox = viewBox
    }

    /// Whole content, centered: expressible by a platform's built-in scale mode alone.
    public var isPlain: Bool { viewBox.isFull && position.sanitized == .center }

    func fittedSize(boxW: Float, boxH: Float, contentW cw: Float, contentH ch: Float) -> (w: Float, h: Float) {
        switch fit {
        case .fill: return (boxW, boxH)
        case .contain:
            let s = min(boxW / cw, boxH / ch)
            return (cw * s, ch * s)
        case .cover:
            let s = max(boxW / cw, boxH / ch)
            return (cw * s, ch * s)
        case .none_: return (cw, ch)
        case .scaleDown:
            let s = min(min(boxW / cw, boxH / ch), 1)
            return (cw * s, ch * s)
        }
    }
}

/// Smallest visible extent `NvImagePlacement.compute` draws (mirror of Rust `MIN_VISIBLE`).
public let minVisible: Float = 1e-4

/// Where framed content lands in its box (mirror of Rust `ImagePlacement`): draw `src*` into
/// `dst*`, or the whole image into `image*` clipped to `dst*`.
public struct NvImagePlacement: Sendable, Equatable {
    public let srcX: Float
    public let srcY: Float
    public let srcW: Float
    public let srcH: Float
    public let dstX: Float
    public let dstY: Float
    public let dstW: Float
    public let dstH: Float
    public let imageX: Float
    public let imageY: Float
    public let imageW: Float
    public let imageH: Float

    public init(
        srcX: Float, srcY: Float, srcW: Float, srcH: Float,
        dstX: Float, dstY: Float, dstW: Float, dstH: Float,
        imageX: Float, imageY: Float, imageW: Float, imageH: Float
    ) {
        self.srcX = srcX
        self.srcY = srcY
        self.srcW = srcW
        self.srcH = srcH
        self.dstX = dstX
        self.dstY = dstY
        self.dstW = dstW
        self.dstH = dstH
        self.imageX = imageX
        self.imageY = imageY
        self.imageW = imageW
        self.imageH = imageH
    }

    private var allFinite: Bool {
        [srcX, srcY, srcW, srcH, dstX, dstY, dstW, dstH, imageX, imageY, imageW, imageH].allSatisfy(\.isFinite)
    }

    /// Frames an `(imgW, imgH)` image into `(dstX, dstY, dstW, dstH)` (mirror of Rust `compute_placement`).
    public static func compute(
        dstX: Float, dstY: Float, dstW: Float, dstH: Float,
        imgW: Float, imgH: Float,
        framing: NvFraming
    ) -> NvImagePlacement? {
        guard [dstX, dstY, dstW, dstH, imgW, imgH].allSatisfy(\.isFinite),
              dstW > 0, dstH > 0, imgW > 0, imgH > 0,
              let c = framing.viewBox.resolve(natW: imgW, natH: imgH) else {
            return nil
        }
        let (fw, fh) = framing.fittedSize(boxW: dstW, boxH: dstH, contentW: c.w, contentH: c.h)
        let pos = framing.position.sanitized
        let ux = dstX + (dstW - fw) * pos.x
        let uy = dstY + (dstH - fh) * pos.y
        let sx = fw / c.w
        let sy = fh / c.h
        let imageX = ux - c.x * sx
        let imageY = uy - c.y * sy
        let imageW = imgW * sx
        let imageH = imgH * sy
        let x0 = max(max(dstX, ux), imageX)
        let y0 = max(max(dstY, uy), imageY)
        let x1 = min(min(dstX + dstW, ux + fw), imageX + imageW)
        let y1 = min(min(dstY + dstH, uy + fh), imageY + imageH)
        let visW = x1 - x0
        let visH = y1 - y0
        guard visW > minVisible, visH > minVisible else { return nil }
        let srcX = min(max((x0 - imageX) / sx, 0), imgW)
        let srcY = min(max((y0 - imageY) / sy, 0), imgH)
        let p = NvImagePlacement(
            srcX: srcX, srcY: srcY,
            srcW: min(max(visW / sx, 0), imgW - srcX), srcH: min(max(visH / sy, 0), imgH - srcY),
            dstX: x0, dstY: y0, dstW: visW, dstH: visH,
            imageX: imageX, imageY: imageY, imageW: imageW, imageH: imageH
        )
        return p.allFinite && p.srcW > 0 && p.srcH > 0 ? p : nil
    }

    /// `compute` for a downscaled `(decW, decH)` texture of a `(natW, natH)` image: layout uses the
    /// natural size, `src*` decoded texture pixels.
    public static func computeScaled(
        dstX: Float, dstY: Float, dstW: Float, dstH: Float,
        natW: UInt32, natH: UInt32, decW: UInt32, decH: UInt32,
        framing: NvFraming
    ) -> NvImagePlacement? {
        guard decW > 0, decH > 0,
              let base = compute(dstX: dstX, dstY: dstY, dstW: dstW, dstH: dstH,
                                 imgW: Float(natW), imgH: Float(natH), framing: framing) else {
            return nil
        }
        if decW == natW && decH == natH { return base }
        let dw = Float(decW)
        let dh = Float(decH)
        let sx = dw / Float(natW)
        let sy = dh / Float(natH)
        let srcX = min(base.srcX * sx, dw)
        let srcY = min(base.srcY * sy, dh)
        return NvImagePlacement(
            srcX: srcX, srcY: srcY, srcW: min(base.srcW * sx, dw - srcX), srcH: min(base.srcH * sy, dh - srcY),
            dstX: base.dstX, dstY: base.dstY, dstW: base.dstW, dstH: base.dstH,
            imageX: base.imageX, imageY: base.imageY, imageW: base.imageW, imageH: base.imageH
        )
    }
}
