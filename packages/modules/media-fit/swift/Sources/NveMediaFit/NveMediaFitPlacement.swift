/// Pure-Swift media fit placement helpers matching `nve-media-fit` (Rust).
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
