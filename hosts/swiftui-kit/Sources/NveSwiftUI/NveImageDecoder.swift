import CoreGraphics
import Foundation
import ImageIO
import NveHost

/// OS memory-pressure severity mapped across Apple platforms (`DispatchSourceMemoryPressure`,
/// `UIApplication.didReceiveMemoryWarningNotification`, and `didEnterBackgroundNotification`).
public enum NveMemoryPressureLevel: UInt8, Equatable, Sendable {
    case moderate = 1
    case background = 2
    case critical = 3
}

/// Decoded `CGImage` paired with its natural pixel dimensions and quantized decode bucket so
/// `ImageFit.scaleDown` / `.none_` always evaluate against natural size even when downsampled.
public struct NveDecodedImage: Sendable {
    public let image: CGImage
    public let naturalSize: CGSize
    public let bucketPx: Int
    public let isNaturalSize: Bool

    public var byteCount: Int {
        max(1, image.bytesPerRow * image.height)
    }

    public init(image: CGImage, naturalSize: CGSize, bucketPx: Int, isNaturalSize: Bool) {
        self.image = image
        self.naturalSize = naturalSize
        self.bucketPx = bucketPx
        self.isNaturalSize = isNaturalSize
    }
}

/// Computed image placement geometry for a destination frame and natural image pixel size.
public struct NveImagePlacement: Equatable, Sendable {
    /// Cropped region in image pixel coordinates.
    public let sourceRect: CGRect
    /// Visible destination rectangle clamped within the target bounds.
    public let destRect: CGRect
    /// Unclipped draw rectangle for rendering the full `CGImage` inside a clipped `GraphicsContext`.
    public let drawRect: CGRect

    /// Placement for `nve.image.fit` (`NveImageFit`, CSS `object-fit`).
    public static func compute(
        destination: CGRect,
        imageSize: CGSize,
        fit: NveImageFit
    ) -> NveImagePlacement? {
        guard destination.width > 0,
              destination.height > 0,
              imageSize.width > 0,
              imageSize.height > 0
        else {
            return nil
        }

        let iw = imageSize.width
        let ih = imageSize.height
        let dw = destination.width
        let dh = destination.height
        let resolved: NveImageFit = fit == .scaleDown ? (iw > dw || ih > dh ? .contain : .none_) : fit

        switch resolved {
        case .fill:
            return NveImagePlacement(
                sourceRect: CGRect(x: 0, y: 0, width: iw, height: ih),
                destRect: destination,
                drawRect: destination
            )

        case .contain:
            let scale = min(dw / iw, dh / ih)
            let outW = max(0, iw * scale)
            let outH = max(0, ih * scale)
            let fitted = CGRect(
                x: destination.minX + (dw - outW) * 0.5,
                y: destination.minY + (dh - outH) * 0.5,
                width: outW,
                height: outH
            )
            return NveImagePlacement(
                sourceRect: CGRect(x: 0, y: 0, width: iw, height: ih),
                destRect: fitted,
                drawRect: fitted
            )

        case .cover:
            let scale = max(dw / iw, dh / ih)
            let srcW = min(max(0, dw / scale), iw)
            let srcH = min(max(0, dh / scale), ih)
            let scaledW = iw * scale
            let scaledH = ih * scale
            let drawRect = CGRect(
                x: destination.minX + (dw - scaledW) * 0.5,
                y: destination.minY + (dh - scaledH) * 0.5,
                width: scaledW,
                height: scaledH
            )
            return NveImagePlacement(
                sourceRect: CGRect(
                    x: (iw - srcW) * 0.5,
                    y: (ih - srcH) * 0.5,
                    width: srcW,
                    height: srcH
                ),
                destRect: destination,
                drawRect: drawRect
            )

        case .none_, .scaleDown:
            let unclippedX = destination.minX + (dw - iw) * 0.5
            let unclippedY = destination.minY + (dh - ih) * 0.5
            let clipX0 = max(unclippedX, destination.minX)
            let clipY0 = max(unclippedY, destination.minY)
            let clipX1 = min(unclippedX + iw, destination.maxX)
            let clipY1 = min(unclippedY + ih, destination.maxY)
            let visW = clipX1 - clipX0
            let visH = clipY1 - clipY0
            guard visW > 0, visH > 0 else { return nil }
            return NveImagePlacement(
                sourceRect: CGRect(
                    x: min(max(0, clipX0 - unclippedX), iw),
                    y: min(max(0, clipY0 - unclippedY), ih),
                    width: min(visW, iw),
                    height: min(visH, ih)
                ),
                destRect: CGRect(x: clipX0, y: clipY0, width: visW, height: visH),
                drawRect: CGRect(x: unclippedX, y: unclippedY, width: iw, height: ih)
            )
        }
    }
}

/// Quantized half-octave buckets and ImageIO thumbnail decoding helpers shared by `NveImageCache`.
public enum NveImageDecoder {
    public static let maxImageDimension: Int = 16_384
    public static let maxRawRgbaBytes: Int = 64 * 1024 * 1024
    public static let smallIconNaturalThresholdPx: Int = NveImageCachePolicy.smallIconNaturalThresholdPx
    public static let syncInlineDecodeMaxBytes: Int = NveImageCachePolicy.syncInlineDecodeMaxBytes
    public static let decodeBuckets: [Int] = NveImageCachePolicy.imageDecodeBuckets

    /// Rounds `px` up to the nearest half-octave bucket (`0` means natural/uncapped resolution).
    public static func quantizeBucket(_ px: Int) -> Int {
        guard px > 0 else { return 0 }
        for b in decodeBuckets where px <= b { return b }
        return 0
    }

    /// Computes aspect-aware quantized target bucket for `naturalSize` drawn into `targetSizePx`.
    /// Largest bucket `<= bucket` (`0` = natural size) whose decoded RGBA buffer fits `maxBytes`,
    /// so a source is never decoded into an image the cache must reject. Falls back to the smallest.
    public static func clampBucketToBudget(naturalSize: CGSize, bucket: Int, maxBytes: Int) -> Int {
        let nw = Double(naturalSize.width)
        let nh = Double(naturalSize.height)
        let natMax = max(nw, nh)
        guard natMax > 0 else { return bucket }
        func bytes(_ b: Int) -> Double {
            if b == 0 || Double(b) >= natMax { return nw * nh * 4 }
            let scale = Double(b) / natMax
            return (nw * scale).rounded(.up) * (nh * scale).rounded(.up) * 4
        }
        if bytes(bucket) <= Double(maxBytes) { return bucket }
        for b in decodeBuckets.reversed() where (bucket == 0 || b < bucket) && Double(b) < natMax {
            if bytes(b) <= Double(maxBytes) { return b }
        }
        return decodeBuckets[0]
    }

    public static func computeBucket(
        naturalSize: CGSize,
        targetSizePx: CGSize,
        fit: NveImageFit
    ) -> Int {
        let nw = naturalSize.width
        let nh = naturalSize.height
        guard nw > 0, nh > 0 else { return 0 }
        let natMax = max(nw, nh)
        if natMax <= CGFloat(smallIconNaturalThresholdPx) || fit == .none_ {
            return 0
        }
        guard targetSizePx.width > 0, targetSizePx.height > 0 else {
            return 0
        }
        let sx = targetSizePx.width / nw
        let sy = targetSizePx.height / nh
        let scale: CGFloat
        switch fit {
        case .cover, .fill: scale = max(sx, sy)
        case .contain, .scaleDown: scale = min(sx, sy)
        case .none_: return 0
        }
        if !scale.isFinite || scale >= 1.0 {
            return 0
        }
        let needed = Int(ceil(max(1.0, natMax * scale)))
        if needed >= Int(ceil(natMax)) {
            return 0
        }
        return quantizeBucket(needed)
    }

    /// Parsed base64 `data:` URI (`<mime>[;width=W][;height=H];base64,<payload>`).
    private struct DataUri {
        let mime: String
        let rawW: Int?
        let rawH: Int?
        let data: Data
    }

    private static func parseDataUri(_ trimmed: String) -> DataUri? {
        guard trimmed.lowercased().hasPrefix("data:"), let commaIdx = trimmed.firstIndex(of: ",") else {
            return nil
        }
        let metaStart = trimmed.index(trimmed.startIndex, offsetBy: 5)
        guard metaStart < commaIdx else { return nil }
        let parts = trimmed[metaStart ..< commaIdx].split(separator: ";")
        guard let mimePart = parts.first else { return nil }
        var isBase64 = false
        var rawW: Int?
        var rawH: Int?
        for token in parts.dropFirst() {
            let p = token.trimmingCharacters(in: .whitespaces)
            if p.caseInsensitiveCompare("base64") == .orderedSame {
                isBase64 = true
            } else if let eq = p.firstIndex(of: "=") {
                let k = p[..<eq].trimmingCharacters(in: .whitespaces).lowercased()
                let v = p[p.index(after: eq)...].trimmingCharacters(in: .whitespaces)
                if k == "width" || k == "w" { rawW = Int(v) }
                else if k == "height" || k == "h" { rawH = Int(v) }
            }
        }
        let payload = String(trimmed[trimmed.index(after: commaIdx)...])
        guard isBase64,
              let data = Data(base64Encoded: payload, options: .ignoreUnknownCharacters),
              !data.isEmpty
        else { return nil }
        let mime = mimePart.trimmingCharacters(in: .whitespaces).lowercased()
        return DataUri(mime: mime, rawW: rawW, rawH: rawH, data: data)
    }

    /// `true` when `source` is a small inline `data:` asset (`<= 4 KiB` encoded AND `<= 256 px`
    /// natural max edge) safe to decode synchronously on first hit. `file://` I/O and tiny payloads
    /// declaring huge dimensions (e.g. a `< 4 KiB` solid `4000×3000` PNG) always decode off-thread.
    public static func isTinyInlineSource(_ source: String) -> Bool {
        let trimmed = source.trimmingCharacters(in: .whitespacesAndNewlines)
        guard trimmed.lowercased().hasPrefix("data:"),
              trimmed.utf8.count <= syncInlineDecodeMaxBytes * 4 / 3 + 64
        else { return false }
        guard let uri = parseDataUri(trimmed), uri.mime != "image/rgba" else { return true }
        return isTinyEncoded(uri.data)
    }

    /// `true` when encoded bytes are `<= 4 KiB` and their header declares `<= 256 px` max edge.
    public static func isTinyEncoded(_ data: Data) -> Bool {
        guard data.count <= syncInlineDecodeMaxBytes else { return false }
        let natural = encodedNaturalSize(data)  // `.zero` (undecodable) fails fast synchronously
        return max(natural.width, natural.height) <= CGFloat(smallIconNaturalThresholdPx)
    }

    /// Oriented natural pixel size read from the encoded header (no pixel decode); `.zero` if unreadable.
    public static func encodedNaturalSize(_ data: Data) -> CGSize {
        let opts: CFDictionary = [kCGImageSourceShouldCache: false] as CFDictionary
        guard let source = CGImageSourceCreateWithData(data as CFData, opts) else { return .zero }
        return imageProperties(of: source).natural
    }

    /// Decodes a `data:image/...;base64,...`, `data:image/rgba;...`, or `file://...` URI, using
    /// ImageIO `CGImageSourceCreateThumbnailAtIndex` whenever downscaling applies.
    public static func decode(
        from source: String,
        targetSizePx: CGSize = .zero,
        fit: NveImageFit = .contain,
        maxEdgePx: Int? = nil
    ) -> NveDecodedImage? {
        let trimmed = source.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return nil }
        let lower = trimmed.lowercased()

        if lower.hasPrefix("data:") {
            guard let uri = parseDataUri(trimmed) else { return nil }
            if uri.mime == "image/rgba" {
                guard let w = uri.rawW, let h = uri.rawH,
                      let cg = decodeRawRgba(data: uri.data, width: w, height: h)
                else { return nil }
                return NveDecodedImage(image: cg, naturalSize: CGSize(width: w, height: h), bucketPx: 0, isNaturalSize: true)
            }
            if uri.mime.hasPrefix("image/") {
                return decodeEncodedData(uri.data, targetSizePx: targetSizePx, fit: fit, maxEdgePx: maxEdgePx)
            }
            return nil
        }

        if lower.hasPrefix("file://") {
            let url: URL
            if let parsed = URL(string: trimmed), parsed.isFileURL {
                url = parsed
            } else {
                let rawPath = String(trimmed.dropFirst(7))
                url = URL(fileURLWithPath: rawPath.removingPercentEncoding ?? rawPath)
            }
            let opts: CFDictionary = [kCGImageSourceShouldCache: false] as CFDictionary
            guard let cgSource = CGImageSourceCreateWithURL(url as CFURL, opts) else { return nil }
            return decodeImageSource(cgSource, targetSizePx: targetSizePx, fit: fit, maxEdgePx: maxEdgePx)
        }

        return nil
    }

    public static func decodeEncodedData(
        _ data: Data,
        targetSizePx: CGSize = .zero,
        fit: NveImageFit = .contain,
        maxEdgePx: Int? = nil
    ) -> NveDecodedImage? {
        guard !data.isEmpty else { return nil }
        let opts: CFDictionary = [kCGImageSourceShouldCache: false] as CFDictionary
        guard let cgSource = CGImageSourceCreateWithData(data as CFData, opts) else { return nil }
        return decodeImageSource(cgSource, targetSizePx: targetSizePx, fit: fit, maxEdgePx: maxEdgePx)
    }

    private static func decodeImageSource(
        _ source: CGImageSource,
        targetSizePx: CGSize,
        fit: NveImageFit,
        maxEdgePx: Int?
    ) -> NveDecodedImage? {
        let (natural, orientation) = imageProperties(of: source)
        let natMax = Int(ceil(max(natural.width, natural.height)))
        let bucket: Int
        if let explicit = maxEdgePx {
            bucket = (natMax > 0 && natMax <= smallIconNaturalThresholdPx) ? 0 : quantizeBucket(explicit)
        } else if natural.width > 0 && natural.height > 0 {
            bucket = computeBucket(naturalSize: natural, targetSizePx: targetSizePx, fit: fit)
        } else {
            bucket = 0
        }

        let shouldDownscale = bucket > 0 && (natMax == 0 || bucket < natMax)
        if shouldDownscale {
            let thumbOpts: [CFString: Any] = [
                kCGImageSourceCreateThumbnailFromImageAlways: true,
                kCGImageSourceCreateThumbnailWithTransform: true,
                kCGImageSourceShouldCacheImmediately: true,
                kCGImageSourceThumbnailMaxPixelSize: bucket,
            ]
            if let thumb = CGImageSourceCreateThumbnailAtIndex(source, 0, thumbOpts as CFDictionary),
               thumb.width > 0, thumb.height > 0
            {
                let resolvedNat = natural.width > 0 && natural.height > 0
                    ? natural : CGSize(width: thumb.width, height: thumb.height)
                let isNat = thumb.width >= Int(resolvedNat.width) && thumb.height >= Int(resolvedNat.height)
                return NveDecodedImage(
                    image: thumb,
                    naturalSize: resolvedNat,
                    bucketPx: isNat ? 0 : bucket,
                    isNaturalSize: isNat
                )
            }
        }

        // `CGImageSourceCreateImageAtIndex` ignores EXIF orientation while `naturalSize` is already
        // transposed for orientations 5–8, so oriented sources take the transform-applying
        // thumbnail path at full natural size instead.
        let full: CGImage?
        if orientation != 1 && natMax > 0 {
            let orientedOpts: [CFString: Any] = [
                kCGImageSourceCreateThumbnailFromImageAlways: true,
                kCGImageSourceCreateThumbnailWithTransform: true,
                kCGImageSourceShouldCacheImmediately: true,
                kCGImageSourceThumbnailMaxPixelSize: natMax,
            ]
            full = CGImageSourceCreateThumbnailAtIndex(source, 0, orientedOpts as CFDictionary)
        } else {
            let fullOpts: [CFString: Any] = [kCGImageSourceShouldCacheImmediately: true]
            full = CGImageSourceCreateImageAtIndex(source, 0, fullOpts as CFDictionary)
        }
        guard let full, full.width > 0, full.height > 0 else { return nil }
        let resolvedNat = natural.width > 0 && natural.height > 0
            ? natural : CGSize(width: full.width, height: full.height)
        return NveDecodedImage(image: full, naturalSize: resolvedNat, bucketPx: 0, isNaturalSize: true)
    }

    /// Oriented natural pixel size (transposed for EXIF orientations 5–8) and EXIF orientation
    /// (`1` = up) read from the header without decoding pixels.
    private static func imageProperties(of source: CGImageSource) -> (natural: CGSize, orientation: Int) {
        guard let props = CGImageSourceCopyPropertiesAtIndex(source, 0, nil) as? [CFString: Any],
              let w = props[kCGImagePropertyPixelWidth] as? NSNumber,
              let h = props[kCGImagePropertyPixelHeight] as? NSNumber
        else { return (.zero, 1) }
        let width = CGFloat(w.doubleValue)
        let height = CGFloat(h.doubleValue)
        guard width > 0, height > 0 else { return (.zero, 1) }
        let orientation = (props[kCGImagePropertyOrientation] as? NSNumber)?.intValue ?? 1
        let natural = (5 ... 8).contains(orientation)
            ? CGSize(width: height, height: width) : CGSize(width: width, height: height)
        return (natural, (1 ... 8).contains(orientation) ? orientation : 1)
    }

    public static func decodeRawRgba(data: Data, width: Int, height: Int) -> CGImage? {
        guard width > 0, height > 0, width <= maxImageDimension, height <= maxImageDimension else { return nil }
        let (pixels, pOverflow) = width.multipliedReportingOverflow(by: height)
        guard !pOverflow else { return nil }
        let (expectedBytes, bOverflow) = pixels.multipliedReportingOverflow(by: 4)
        guard !bOverflow, expectedBytes <= maxRawRgbaBytes, data.count == expectedBytes else { return nil }
        guard let provider = CGDataProvider(data: data as CFData) else { return nil }
        let bitmapInfo = CGBitmapInfo(
            rawValue: CGBitmapInfo.byteOrder32Big.rawValue | CGImageAlphaInfo.last.rawValue
        )
        return CGImage(
            width: width, height: height, bitsPerComponent: 8, bitsPerPixel: 32,
            bytesPerRow: width * 4, space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: bitmapInfo,
            provider: provider, decode: nil, shouldInterpolate: true, intent: .defaultIntent
        )
    }
}

/// Decoded `nve.res.image_src` resource (`ImageSrc` `FlatResource` 4-byte-aligned word encoding).
public enum NveImageSource: Equatable, Sendable {
    case url(String)
    case encoded([UInt8])

    /// `FlatResource` layout: `u32 tag` (`0` = URL, `1` = encoded bytes) | `u32 byte_len` | payload
    /// zero-padded to a 4-byte boundary.
    public init?(resourceBytes b: [UInt8]) {
        guard b.count >= 8, (b.count & 3) == 0 else { return nil }
        let tag = UInt32(b[0]) | UInt32(b[1]) << 8 | UInt32(b[2]) << 16 | UInt32(b[3]) << 24
        let len = UInt32(b[4]) | UInt32(b[5]) << 8 | UInt32(b[6]) << 16 | UInt32(b[7]) << 24
        let maxLen: UInt32
        switch tag {
        case 0: maxLen = 256 * 1024
        case 1: maxLen = 32 * 1024 * 1024
        default: return nil
        }
        guard len <= maxLen else { return nil }
        let lenInt = Int(len)
        let padded = (lenInt + 3) & ~3
        guard padded == b.count - 8 else { return nil }
        for i in (8 + lenInt)..<b.count where b[i] != 0 { return nil }
        let payload = Array(b[8..<(8 + lenInt)])
        switch tag {
        case 0:
            guard let s = String(bytes: payload, encoding: .utf8) else { return nil }
            self = .url(s)
        case 1: self = .encoded(payload)
        default: return nil
        }
    }
}
