/// Pure-Swift media fit placement, dimension scaling, and sampling helpers matching `nve-media-fit` (Rust).
public enum NveResolvedSampling: Sendable, Equatable {
    case nearest
    case linear
    case trilinear
    case cubic
}

/// Resolves semantic `NveImageSampling` intent into a concrete sampling mode given whether the draw
/// is an exact 1:1 pixel copy (`isExact`) or downscaling (`isMinifying`).
public func resolveSamplingMode(
    _ sampling: NveImageSampling,
    isExact: Bool,
    isMinifying: Bool
) -> NveResolvedSampling {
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

public struct NveImagePlacement: Sendable, Equatable {
    public let srcX: Float
    public let srcY: Float
    public let srcW: Float
    public let srcH: Float
    public let dstX: Float
    public let dstY: Float
    public let dstW: Float
    public let dstH: Float

    public init(
        srcX: Float, srcY: Float, srcW: Float, srcH: Float,
        dstX: Float, dstY: Float, dstW: Float, dstH: Float
    ) {
        self.srcX = srcX
        self.srcY = srcY
        self.srcW = srcW
        self.srcH = srcH
        self.dstX = dstX
        self.dstY = dstY
        self.dstW = dstW
        self.dstH = dstH
    }

    private var allFinite: Bool {
        srcX.isFinite && srcY.isFinite && srcW.isFinite && srcH.isFinite &&
        dstX.isFinite && dstY.isFinite && dstW.isFinite && dstH.isFinite
    }

    private static func clamp(_ v: Float, _ lo: Float, _ hi: Float) -> Float {
        min(max(v, lo), hi)
    }

    /// Computes exact source crop and destination rect for rendering an `(imgW, imgH)` image into
    /// `(dstX, dstY, dstW, dstH)` under `fit`. Returns `nil` for invalid or overflowing inputs.
    public static func compute(
        dstX: Float,
        dstY: Float,
        dstW: Float,
        dstH: Float,
        imgW: UInt32,
        imgH: UInt32,
        fit: NveImageFit
    ) -> NveImagePlacement? {
        guard dstX.isFinite, dstY.isFinite, dstW.isFinite, dstH.isFinite,
              dstW > 0, dstH > 0, imgW > 0, imgH > 0 else {
            return nil
        }
        let iw = Float(imgW)
        let ih = Float(imgH)
        let effectiveFit: NveImageFit
        if fit == .scaleDown {
            effectiveFit = (iw > dstW || ih > dstH) ? .contain : .none_
        } else {
            effectiveFit = fit
        }

        let placement: NveImagePlacement
        switch effectiveFit {
        case .fill:
            placement = NveImagePlacement(
                srcX: 0, srcY: 0, srcW: iw, srcH: ih,
                dstX: dstX, dstY: dstY, dstW: dstW, dstH: dstH
            )
        case .contain:
            let scale = min(dstW / iw, dstH / ih)
            let outW = max(Float(0), iw * scale)
            let outH = max(Float(0), ih * scale)
            placement = NveImagePlacement(
                srcX: 0, srcY: 0, srcW: iw, srcH: ih,
                dstX: dstX + (dstW - outW) * 0.5,
                dstY: dstY + (dstH - outH) * 0.5,
                dstW: outW,
                dstH: outH
            )
        case .cover:
            let scale = max(dstW / iw, dstH / ih)
            let srcW = clamp(dstW / scale, 0, iw)
            let srcH = clamp(dstH / scale, 0, ih)
            placement = NveImagePlacement(
                srcX: (iw - srcW) * 0.5,
                srcY: (ih - srcH) * 0.5,
                srcW: srcW,
                srcH: srcH,
                dstX: dstX,
                dstY: dstY,
                dstW: dstW,
                dstH: dstH
            )
        case .none_, .scaleDown:
            let unclippedX = dstX + (dstW - iw) * 0.5
            let unclippedY = dstY + (dstH - ih) * 0.5
            let clipX0 = max(unclippedX, dstX)
            let clipY0 = max(unclippedY, dstY)
            let clipX1 = min(unclippedX + iw, dstX + dstW)
            let clipY1 = min(unclippedY + ih, dstY + dstH)
            let visW = clipX1 - clipX0
            let visH = clipY1 - clipY0
            guard visW > 0, visH > 0, visW.isFinite, visH.isFinite else {
                return nil
            }
            placement = NveImagePlacement(
                srcX: clamp(clipX0 - unclippedX, 0, iw),
                srcY: clamp(clipY0 - unclippedY, 0, ih),
                srcW: min(visW, iw),
                srcH: min(visH, ih),
                dstX: clipX0,
                dstY: clipY0,
                dstW: visW,
                dstH: visH
            )
        }
        return placement.allFinite ? placement : nil
    }

    /// Computes source crop and destination rect for a downscaled `(decW, decH)` texture whose
    /// original natural size is `(natW, natH)`.
    public static func computeScaled(
        dstX: Float,
        dstY: Float,
        dstW: Float,
        dstH: Float,
        natW: UInt32,
        natH: UInt32,
        decW: UInt32,
        decH: UInt32,
        fit: NveImageFit
    ) -> NveImagePlacement? {
        guard decW > 0, decH > 0,
              let base = compute(dstX: dstX, dstY: dstY, dstW: dstW, dstH: dstH, imgW: natW, imgH: natH, fit: fit) else {
            return nil
        }
        if decW == natW && decH == natH {
            return base
        }
        let sx = Float(decW) / Float(natW)
        let sy = Float(decH) / Float(natH)
        let dw = Float(decW)
        let dh = Float(decH)
        let srcX = clamp(base.srcX * sx, 0, dw)
        let srcY = clamp(base.srcY * sy, 0, dh)
        let srcW = clamp(base.srcW * sx, 0, dw - srcX)
        let srcH = clamp(base.srcH * sy, 0, dh - srcY)
        let scaled = NveImagePlacement(
            srcX: srcX, srcY: srcY, srcW: srcW, srcH: srcH,
            dstX: base.dstX, dstY: base.dstY, dstW: base.dstW, dstH: base.dstH
        )
        return scaled.allFinite ? scaled : nil
    }

    public static func unclippedDestRect(
        dstW: Float, dstH: Float, natW: Float, natH: Float, fit: NveImageFit
    ) -> (x: Float, y: Float, w: Float, h: Float)? {
        guard dstW.isFinite, dstH.isFinite, natW.isFinite, natH.isFinite,
              dstW > 0, dstH > 0, natW > 0, natH > 0 else {
            return nil
        }
        let w: Float
        let h: Float
        switch fit {
        case .fill:
            w = dstW
            h = dstH
        case .contain:
            let s = min(dstW / natW, dstH / natH)
            w = natW * s
            h = natH * s
        case .cover:
            let s = max(dstW / natW, dstH / natH)
            w = natW * s
            h = natH * s
        case .none_:
            w = natW
            h = natH
        case .scaleDown:
            let s = min(min(dstW / natW, dstH / natH), 1.0)
            w = natW * s
            h = natH * s
        }
        let x = (dstW - w) * 0.5
        let y = (dstH - h) * 0.5
        guard x.isFinite, y.isFinite, w.isFinite, h.isFinite else { return nil }
        return (x, y, w, h)
    }
}
