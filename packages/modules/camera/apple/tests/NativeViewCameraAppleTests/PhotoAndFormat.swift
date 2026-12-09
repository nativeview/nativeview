import CameraHybridAbi
import CNvAbi
import CoreGraphics
import CoreVideo
import Foundation
import ImageIO
import NativeViewCameraApple
import NativeViewCameraAppleCore
import NativeViewHost
import UniformTypeIdentifiers
import XCTest

final class NativeViewCameraApplePhotoFormatTests: XCTestCase {
    private let rootSurface = NvSurfaceToken(surface_id: 0, reload_gen: 0)

    func testExifExtractionAndOrientationPreservingStripping() throws {
        // Build a 16x12 RGB CGImage and encode JPEG with Orientation=6 + EXIF + GPS + TIFF.
        let cs = CGColorSpaceCreateDeviceRGB()
        let ctx = try XCTUnwrap(CGContext(
            data: nil, width: 16, height: 12, bitsPerComponent: 8, bytesPerRow: 16 * 4,
            space: cs, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
        ))
        ctx.setFillColor(red: 0.2, green: 0.6, blue: 0.9, alpha: 1.0)
        ctx.fill(CGRect(x: 0, y: 0, width: 16, height: 12))
        let cgImg = try XCTUnwrap(ctx.makeImage())

        let jpegData = NSMutableData()
        let dst = try XCTUnwrap(CGImageDestinationCreateWithData(
            jpegData, UTType.jpeg.identifier as CFString, 1, nil
        ))
        let props: [CFString: Any] = [
            kCGImagePropertyOrientation: 6,
            kCGImagePropertyExifDictionary: [
                kCGImagePropertyExifISOSpeedRatings: [400],
                kCGImagePropertyExifExposureTime: 0.01,
                kCGImagePropertyExifFNumber: 1.8,
                kCGImagePropertyExifFocalLength: 26.0,
            ],
            kCGImagePropertyGPSDictionary: [
                kCGImagePropertyGPSLatitude: 37.7749,
                kCGImagePropertyGPSLongitude: 122.4194,
            ],
            kCGImagePropertyTIFFDictionary: [
                kCGImagePropertyTIFFMake: "TestCam",
                kCGImagePropertyTIFFOrientation: 6,
            ],
        ]
        CGImageDestinationAddImage(dst, cgImg, props as CFDictionary)
        XCTAssertTrue(CGImageDestinationFinalize(dst))

        // 1. Verify full EXIF + orientation extraction.
        var exif = NvCameraApplePhotoExif()
        let bytes = jpegData as Data
        bytes.withUnsafeBytes { raw in
            let ptr = raw.bindMemory(to: UInt8.self).baseAddress
            nv_camera_apple_extract_photo_exif(ptr, bytes.count, &exif)
        }
        XCTAssertEqual(exif.width, 16)
        XCTAssertEqual(exif.height, 12)
        XCTAssertTrue(exif.has_orientation)
        XCTAssertEqual(exif.orientation_deg, 90)
        XCTAssertEqual(exif.iso, 400.0, accuracy: 0.5)
        XCTAssertEqual(exif.exposure_duration_ns, 10_000_000)
        XCTAssertEqual(exif.aperture_f_number, 1.8, accuracy: 0.05)
        XCTAssertEqual(exif.focal_length_mm, 26.0, accuracy: 0.1)

        // 2. Strip EXIF/GPS/TIFF metadata and verify portrait orientation=6 survives intact.
        var strippedPtr: UnsafeMutablePointer<UInt8>?
        let strippedLen = bytes.withUnsafeBytes { raw in
            let ptr = raw.bindMemory(to: UInt8.self).baseAddress
            return nv_camera_apple_strip_exif_preserving_orientation(ptr, bytes.count, &strippedPtr)
        }
        defer { nv_camera_apple_free_bytes(strippedPtr) }
        XCTAssertGreaterThan(strippedLen, 0)
        let strippedData = Data(bytes: try XCTUnwrap(strippedPtr), count: strippedLen)

        let src = try XCTUnwrap(CGImageSourceCreateWithData(strippedData as CFData, nil))
        let outProps = try XCTUnwrap(CGImageSourceCopyPropertiesAtIndex(src, 0, nil) as? [CFString: Any])
        XCTAssertEqual(outProps[kCGImagePropertyOrientation] as? Int, 6, "portrait orientation must survive EXIF stripping")
        XCTAssertNil(outProps[kCGImagePropertyGPSDictionary], "GPS dictionary must be stripped")
        if let outExif = outProps[kCGImagePropertyExifDictionary] as? [CFString: Any] {
            XCTAssertNil(outExif[kCGImagePropertyExifISOSpeedRatings])
            XCTAssertNil(outExif[kCGImagePropertyExifExposureTime])
        }
        if let outTiff = outProps[kCGImagePropertyTIFFDictionary] as? [CFString: Any] {
            XCTAssertNil(outTiff[kCGImagePropertyTIFFMake], "TIFF camera make must be stripped")
        }

        var postExif = NvCameraApplePhotoExif()
        strippedData.withUnsafeBytes { raw in
            nv_camera_apple_extract_photo_exif(raw.bindMemory(to: UInt8.self).baseAddress, strippedData.count, &postExif)
        }
        XCTAssertTrue(postExif.has_orientation)
        XCTAssertEqual(postExif.orientation_deg, 90)
        XCTAssertEqual(postExif.iso, 0.0)
        XCTAssertEqual(postExif.exposure_duration_ns, 0)

        // 3. Plain JPEG without an HDR gain map takes the zero-copy fast path when preserve_exif=true.
        var passthroughPtr: UnsafeMutablePointer<UInt8>?
        let passthroughLen = bytes.withUnsafeBytes { raw in
            nv_camera_apple_sanitize_photo_data(
                raw.bindMemory(to: UInt8.self).baseAddress, bytes.count, true, true, 90, &passthroughPtr
            )
        }
        defer { nv_camera_apple_free_bytes(passthroughPtr) }
        XCTAssertEqual(passthroughLen, bytes.count)
        XCTAssertEqual(Data(bytes: try XCTUnwrap(passthroughPtr), count: passthroughLen), bytes)

        // 4. JPEG with an embedded HDRGainMap: verify stripping drops the gain map while preserving EXIF,
        //    and keeping it (strip_hdr_gain_map=false) preserves the gain map even when EXIF is stripped.
        let gainJpeg = NSMutableData()
        let gainDst = try XCTUnwrap(CGImageDestinationCreateWithData(gainJpeg, "public.jpeg" as CFString, 1, nil))
        CGImageDestinationAddImage(gainDst, cgImg, props as CFDictionary)
        let gainPixels = Data(repeating: 0xC0, count: 8 * 6)
        let gainMeta = CGImageMetadataCreateMutable()
        CGImageMetadataRegisterNamespaceForPrefix(
            gainMeta, "http://ns.apple.com/HDRGainMap/1.0/" as CFString, "HDRGainMap" as CFString, nil
        )
        let verTag = try XCTUnwrap(CGImageMetadataTagCreate(
            "http://ns.apple.com/HDRGainMap/1.0/" as CFString, "HDRGainMap" as CFString,
            "HDRGainMapVersion" as CFString, .default, NSNumber(value: 131072)
        ))
        CGImageMetadataSetTagWithPath(gainMeta, nil, "HDRGainMap:HDRGainMapVersion" as CFString, verTag)
        let gainAux: [CFString: Any] = [
            kCGImageAuxiliaryDataInfoData: gainPixels as CFData,
            kCGImageAuxiliaryDataInfoDataDescription: [
                kCGImagePropertyWidth: 8,
                kCGImagePropertyHeight: 6,
                kCGImagePropertyBytesPerRow: 8,
                kCGImagePropertyPixelFormat: kCVPixelFormatType_OneComponent8,
            ] as [CFString: Any],
            kCGImageAuxiliaryDataInfoMetadata: gainMeta,
        ]
        CGImageDestinationAddAuxiliaryDataInfo(gainDst, kCGImageAuxiliaryDataTypeHDRGainMap, gainAux as CFDictionary)
        XCTAssertTrue(CGImageDestinationFinalize(gainDst))
        let gainBytes = gainJpeg as Data
        let gainCheckSrc = try XCTUnwrap(CGImageSourceCreateWithData(gainBytes as CFData, nil))
        XCTAssertNotNil(
            CGImageSourceCopyAuxiliaryDataInfoAtIndex(gainCheckSrc, 0, kCGImageAuxiliaryDataTypeHDRGainMap),
            "test fixture must contain an embedded HDRGainMap"
        )

        // 4a. strip_hdr_gain_map=true, preserve_exif=true -> removes HDRGainMap, preserves EXIF & orientation.
        var noGainPtr: UnsafeMutablePointer<UInt8>?
        let noGainLen = gainBytes.withUnsafeBytes { raw in
            nv_camera_apple_sanitize_photo_data(
                raw.bindMemory(to: UInt8.self).baseAddress, gainBytes.count, true, true, 95, &noGainPtr
            )
        }
        defer { nv_camera_apple_free_bytes(noGainPtr) }
        XCTAssertGreaterThan(noGainLen, 0)
        let noGainData = Data(bytes: try XCTUnwrap(noGainPtr), count: noGainLen)
        let noGainSrc = try XCTUnwrap(CGImageSourceCreateWithData(noGainData as CFData, nil))
        XCTAssertNil(
            CGImageSourceCopyAuxiliaryDataInfoAtIndex(noGainSrc, 0, kCGImageAuxiliaryDataTypeHDRGainMap),
            "HDRGainMap must be stripped when strip_hdr_gain_map=true"
        )
        var noGainExif = NvCameraApplePhotoExif()
        noGainData.withUnsafeBytes { raw in
            nv_camera_apple_extract_photo_exif(raw.bindMemory(to: UInt8.self).baseAddress, noGainData.count, &noGainExif)
        }
        XCTAssertEqual(noGainExif.orientation_deg, 90)
        XCTAssertEqual(noGainExif.iso, 400.0, accuracy: 0.5)

        // 4b. strip_hdr_gain_map=false, preserve_exif=false -> strips EXIF while preserving HDRGainMap.
        var keepGainPtr: UnsafeMutablePointer<UInt8>?
        let keepGainLen = gainBytes.withUnsafeBytes { raw in
            nv_camera_apple_sanitize_photo_data(
                raw.bindMemory(to: UInt8.self).baseAddress, gainBytes.count, false, false, 95, &keepGainPtr
            )
        }
        defer { nv_camera_apple_free_bytes(keepGainPtr) }
        XCTAssertGreaterThan(keepGainLen, 0)
        let keepGainData = Data(bytes: try XCTUnwrap(keepGainPtr), count: keepGainLen)
        let keepGainSrc = try XCTUnwrap(CGImageSourceCreateWithData(keepGainData as CFData, nil))
        XCTAssertNotNil(
            CGImageSourceCopyAuxiliaryDataInfoAtIndex(keepGainSrc, 0, kCGImageAuxiliaryDataTypeHDRGainMap),
            "HDRGainMap must survive EXIF stripping when strip_hdr_gain_map=false"
        )
        var keepGainExif = NvCameraApplePhotoExif()
        keepGainData.withUnsafeBytes { raw in
            nv_camera_apple_extract_photo_exif(raw.bindMemory(to: UInt8.self).baseAddress, keepGainData.count, &keepGainExif)
        }
        XCTAssertEqual(keepGainExif.iso, 0.0)
        XCTAssertEqual(keepGainExif.orientation_deg, 90)
    }

    func testRawPlusJpegSiblingPathResolutionAndHeifFallbackExtension() throws {
        func resolve(_ req: String?, fmt: UInt8, heif: Bool) -> (String, String) {
            var mainBuf = [CChar](repeating: 0, count: 512)
            var rawBuf = [CChar](repeating: 0, count: 512)
            if let req {
                req.withCString { cReq in
                    nv_camera_apple_resolve_photo_paths(cReq, fmt, heif, &mainBuf, mainBuf.count, &rawBuf, rawBuf.count)
                }
            } else {
                nv_camera_apple_resolve_photo_paths(nil, fmt, heif, &mainBuf, mainBuf.count, &rawBuf, rawBuf.count)
            }
            let mainStr = mainBuf.withUnsafeBufferPointer { String(cString: $0.baseAddress!) }
            let rawStr = rawBuf.withUnsafeBufferPointer { String(cString: $0.baseAddress!) }
            return (mainStr, rawStr)
        }

        // Standard .jpg input -> .jpg + .dng
        let p1 = resolve("/tmp/shot.jpg", fmt: UInt8(NV_HYBRID_PHOTO_CAPTURE_FORMAT_RAW_PLUS_JPEG), heif: false)
        XCTAssertEqual(p1.0, "/tmp/shot.jpg")
        XCTAssertEqual(p1.1, "/tmp/shot.dng")

        // .dng input -> distinct .jpg + .dng (never collides!)
        let p2 = resolve("/tmp/shot.dng", fmt: UInt8(NV_HYBRID_PHOTO_CAPTURE_FORMAT_RAW_PLUS_JPEG), heif: false)
        XCTAssertEqual(p2.0, "/tmp/shot.jpg")
        XCTAssertEqual(p2.1, "/tmp/shot.dng")
        XCTAssertNotEqual(p2.0, p2.1)

        // Extensionless input -> distinct .jpg + .dng
        let p3 = resolve("/tmp/shot", fmt: UInt8(NV_HYBRID_PHOTO_CAPTURE_FORMAT_RAW_PLUS_JPEG), heif: false)
        XCTAssertEqual(p3.0, "/tmp/shot.jpg")
        XCTAssertEqual(p3.1, "/tmp/shot.dng")

        // Empty path -> single shared UUID stem for RAW+JPEG
        let p4 = resolve(nil, fmt: UInt8(NV_HYBRID_PHOTO_CAPTURE_FORMAT_RAW_PLUS_JPEG), heif: false)
        XCTAssertTrue(p4.0.hasSuffix(".jpg"))
        XCTAssertTrue(p4.1.hasSuffix(".dng"))
        XCTAssertEqual(
            (p4.0 as NSString).deletingPathExtension,
            (p4.1 as NSString).deletingPathExtension,
            "RAW+JPEG auto-generated paths must share ONE UUID stem"
        )

        // HEIF fallback to JPEG must emit .jpg, not .heic; true HEIF emits .heic.
        let pHeifFallback = resolve(nil, fmt: UInt8(NV_HYBRID_PHOTO_CAPTURE_FORMAT_HEIF), heif: false)
        XCTAssertTrue(pHeifFallback.0.hasSuffix(".jpg"))
        let pHeifActual = resolve(nil, fmt: UInt8(NV_HYBRID_PHOTO_CAPTURE_FORMAT_HEIF), heif: true)
        XCTAssertTrue(pHeifActual.0.hasSuffix(".heic"))

        // Bare relative filename must resolve to cwd volume instead of returning false.
        var relBytes: UInt64 = 0
        XCTAssertTrue("relative_out.mp4".withCString {
            nv_camera_apple_volume_available_bytes_checked($0, &relBytes)
        })
        XCTAssertGreaterThan(relBytes, 0)
        var emptyBytes: UInt64 = 123
        XCTAssertFalse("".withCString {
            nv_camera_apple_volume_available_bytes_checked($0, &emptyBytes)
        })
        XCTAssertEqual(emptyBytes, 0)
    }

    func testApplePixelFormatRangePreservationMaxPhotoDimsAndFormatNegotiation() throws {
        // 1. Native YUV pixel format selection preserves 420v vs 420f and 10-bit HDR (never forces 420f).
        let f420v = UInt32(kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange)
        let f420f = UInt32(kCVPixelFormatType_420YpCbCr8BiPlanarFullRange)
        let fx420 = UInt32(kCVPixelFormatType_420YpCbCr10BiPlanarVideoRange)
        let f2vuy = UInt32(kCVPixelFormatType_422YpCbCr8)
        let fBgra = UInt32(kCVPixelFormatType_32BGRA)
        let availAll: [UInt32] = [fBgra, f420v, f420f, fx420]
        availAll.withUnsafeBufferPointer { buf in
            XCTAssertEqual(nv_camera_apple_pick_video_pixel_format(f420v, false, buf.baseAddress, buf.count), f420v)
            XCTAssertEqual(nv_camera_apple_pick_video_pixel_format(f420f, false, buf.baseAddress, buf.count), f420f)
            XCTAssertEqual(nv_camera_apple_pick_video_pixel_format(fx420, true, buf.baseAddress, buf.count), fx420)
            XCTAssertEqual(nv_camera_apple_pick_video_pixel_format(f2vuy, false, buf.baseAddress, buf.count), f420v)
        }
        let availBgraOnly: [UInt32] = [fBgra]
        availBgraOnly.withUnsafeBufferPointer { buf in
            XCTAssertEqual(nv_camera_apple_pick_video_pixel_format(f420v, false, buf.baseAddress, buf.count), fBgra)
        }

        // 2. Max photo dimensions snap to largest supported tier <= requested (or smallest if all exceed).
        let tiers: [NvHybridCameraDimensions] = [
            NvHybridCameraDimensions(width: 1920, height: 1080),
            NvHybridCameraDimensions(width: 3024, height: 2268),
            NvHybridCameraDimensions(width: 4032, height: 3024),
        ]
        tiers.withUnsafeBufferPointer { buf in
            let r1 = nv_camera_apple_resolve_max_photo_dims(
                buf.baseAddress, buf.count, true, NvHybridCameraDimensions(width: 3500, height: 2500), 0, 0
            )
            XCTAssertEqual(r1.width, 3024)
            XCTAssertEqual(r1.height, 2268)
            let r2 = nv_camera_apple_resolve_max_photo_dims(
                buf.baseAddress, buf.count, false, NvHybridCameraDimensions(width: 0, height: 0), 0, 0
            )
            XCTAssertEqual(r2.width, 4032)
            XCTAssertEqual(r2.height, 3024)
            let r3 = nv_camera_apple_resolve_max_photo_dims(
                buf.baseAddress, buf.count, true, NvHybridCameraDimensions(width: 640, height: 480), 0, 0
            )
            XCTAssertEqual(r3.width, 1920)
            XCTAssertEqual(r3.height, 1080)

            // 2b. Live capture-time photo dim validation against activeFormat + photoOutput.maxPhotoDimensions.
            let mExact = nv_camera_apple_match_live_photo_dims(
                buf.baseAddress, buf.count,
                NvHybridCameraDimensions(width: 4032, height: 3024),
                NvHybridCameraDimensions(width: 3024, height: 2268)
            )
            XCTAssertEqual(mExact.width, 3024)
            XCTAssertEqual(mExact.height, 2268)

            // Smaller desired than all tiers clamps to smallest tier <= outputMax.
            let mSmall = nv_camera_apple_match_live_photo_dims(
                buf.baseAddress, buf.count,
                NvHybridCameraDimensions(width: 4032, height: 3024),
                NvHybridCameraDimensions(width: 640, height: 480)
            )
            XCTAssertEqual(mSmall.width, 1920)
            XCTAssertEqual(mSmall.height, 1080)

            // Unconfigured outputMax (0x0) must return 0x0 (never exceed photoOutput.maxPhotoDimensions).
            let mZeroOut = nv_camera_apple_match_live_photo_dims(
                buf.baseAddress, buf.count,
                NvHybridCameraDimensions(width: 0, height: 0),
                NvHybridCameraDimensions(width: 1920, height: 1080)
            )
            XCTAssertEqual(mZeroOut.width, 0)
            XCTAssertEqual(mZeroOut.height, 0)

            // Unspecified desiredMax (0x0) picks largest live tier <= outputMax.
            let mNoDesired = nv_camera_apple_match_live_photo_dims(
                buf.baseAddress, buf.count,
                NvHybridCameraDimensions(width: 3024, height: 2268),
                NvHybridCameraDimensions(width: 0, height: 0)
            )
            XCTAssertEqual(mNoDesired.width, 3024)
            XCTAssertEqual(mNoDesired.height, 2268)

            // Non-monotonic aspect-ratio intersection (cap = min(1920,2560) x min(1440,1080) = 1920x1080).
            let mIntersect = nv_camera_apple_match_live_photo_dims(
                buf.baseAddress, buf.count,
                NvHybridCameraDimensions(width: 1920, height: 1440),
                NvHybridCameraDimensions(width: 2560, height: 1080)
            )
            XCTAssertEqual(mIntersect.width, 1920)
            XCTAssertEqual(mIntersect.height, 1080)
        }
        // Nil / empty / all-zero live_supported return 0x0.
        let mNil = nv_camera_apple_match_live_photo_dims(
            nil, 0,
            NvHybridCameraDimensions(width: 1920, height: 1080),
            NvHybridCameraDimensions(width: 1920, height: 1080)
        )
        XCTAssertEqual(mNil.width, 0)
        XCTAssertEqual(mNil.height, 0)
        let allZero: [NvHybridCameraDimensions] = [NvHybridCameraDimensions(width: 0, height: 0)]
        allZero.withUnsafeBufferPointer { buf in
            let mZeroEntry = nv_camera_apple_match_live_photo_dims(
                buf.baseAddress, buf.count,
                NvHybridCameraDimensions(width: 1920, height: 1080),
                NvHybridCameraDimensions(width: 1920, height: 1080)
            )
            XCTAssertEqual(mZeroEntry.width, 0)
            XCTAssertEqual(mZeroEntry.height, 0)
        }
        // Stale larger photoOutput.maxPhotoDimensions (1920x1440) after macOS format drift to 1920x1080
        // must snap to the live supported member (1920x1080) instead of crashing AVFoundation.
        let driftedDown: [NvHybridCameraDimensions] = [
            NvHybridCameraDimensions(width: 1920, height: 1080),
        ]
        driftedDown.withUnsafeBufferPointer { buf in
            let mDown = nv_camera_apple_match_live_photo_dims(
                buf.baseAddress, buf.count,
                NvHybridCameraDimensions(width: 1920, height: 1440),
                NvHybridCameraDimensions(width: 1920, height: 1440)
            )
            XCTAssertEqual(mDown.width, 1920)
            XCTAssertEqual(mDown.height, 1080)
        }
        // Reverse drift (live format 1920x1440 exceeds stale photoOutput.maxPhotoDimensions 1920x1080)
        // must return 0x0 so caller leaves settings.maxPhotoDimensions unset.
        let driftedUp: [NvHybridCameraDimensions] = [
            NvHybridCameraDimensions(width: 1920, height: 1440),
        ]
        driftedUp.withUnsafeBufferPointer { buf in
            let mUp = nv_camera_apple_match_live_photo_dims(
                buf.baseAddress, buf.count,
                NvHybridCameraDimensions(width: 1920, height: 1080),
                NvHybridCameraDimensions(width: 1920, height: 1080)
            )
            XCTAssertEqual(mUp.width, 0)
            XCTAssertEqual(mUp.height, 0)
        }

        // 3. Format candidate ranking prefers native YUV420 (420v/420f) > 2vuy > dmb1 and maximizes area.
        let cands: [NvCameraAppleFormatCandidate] = [
            NvCameraAppleFormatCandidate(
                video_width: 1920, video_height: 1080, photo_width: 1920, photo_height: 1080,
                min_fps: 15, max_fps: 30, fourcc: f2vuy,
                is_video_hdr: false, is_multi_cam_supported: true,
                supported_photo_dims: nil, supported_photo_dims_len: 0
            ),
            NvCameraAppleFormatCandidate(
                video_width: 1920, video_height: 1080, photo_width: 4032, photo_height: 3024,
                min_fps: 15, max_fps: 30, fourcc: f420v,
                is_video_hdr: false, is_multi_cam_supported: true,
                supported_photo_dims: nil, supported_photo_dims_len: 0
            ),
            NvCameraAppleFormatCandidate(
                video_width: 3840, video_height: 2160, photo_width: 4032, photo_height: 3024,
                min_fps: 24, max_fps: 60, fourcc: fx420,
                is_video_hdr: true, is_multi_cam_supported: false,
                supported_photo_dims: nil, supported_photo_dims_len: 0
            ),
        ]
        cands.withUnsafeBufferPointer { buf in
            // Unconstrained SDR prefers 8-bit native 420v (index 1) over 10-bit x420 (index 2) and 2vuy (index 0).
            XCTAssertEqual(
                nv_camera_apple_select_format_candidate(buf.baseAddress, buf.count, false, false, 0, nil, 0),
                1
            )
            // HDR selects 10-bit x420 4K60 (index 2).
            XCTAssertEqual(
                nv_camera_apple_select_format_candidate(buf.baseAddress, buf.count, false, true, 0, nil, 0),
                2
            )
            // Multi-cam hard filter excludes index 2 and picks native 420v (index 1) over 2vuy (index 0).
            XCTAssertEqual(
                nv_camera_apple_select_format_candidate(buf.baseAddress, buf.count, true, false, 0, nil, 0),
                1
            )
        }

        // 4. Fractional FPS clamping (29.97 UVC/Continuity camera: 30.0 -> 1001/30000, never crashes).
        var dv: Int64 = 0
        var ds: Int32 = 0
        nv_camera_apple_clamp_frame_duration(30.0, 1001, 30000, 1001, 15000, &dv, &ds)
        XCTAssertEqual(dv, 1001)
        XCTAssertEqual(ds, 30000)
        nv_camera_apple_clamp_frame_duration(12.0, 1001, 30000, 1001, 15000, &dv, &ds)
        XCTAssertEqual(dv, 1001)
        XCTAssertEqual(ds, 15000)
        nv_camera_apple_clamp_frame_duration(24.0, 1001, 30000, 1001, 15000, &dv, &ds)
        XCTAssertEqual(dv, 1)
        XCTAssertEqual(ds, 24)

        // 5. Zero max_photo_dimensions in open_session & configure_session, and quality > 100 -> InvalidArg.
        let host = AppleCameraHost()
        let ops = host.opsPointer.pointee
        let badCfg = CameraSessionConfig(
            deviceId: "", position: .back, lensKind: .wide, formatId: nil, constraints: [],
            enablePhoto: true, enableVideo: true, enableAudio: false, enableFrameProcessor: false,
            targetFps: 30, zoom: 1, torch: .off, stabilization: .off, active: true,
            enableHdr: false, enableMultiCam: false,
            photoQualityPrioritization: .balanced,
            maxPhotoDimensions: CameraDimensions(width: 0, height: 1080)
        )
        var cw = WireWriter()
        try badCfg.encodeWire(into: &cw)
        let openReply = CameraTestAsyncReplyBox()
        let openRc = cw.bytes.withUnsafeBufferPointer { buf in
            ops.open_session(
                ops.host_ctx, rootSurface, 901, buf.baseAddress, buf.count,
                cameraTestCollectAsync, Unmanaged.passUnretained(openReply).toOpaque()
            )
        }
        XCTAssertEqual(openRc, ModStatus.ok.rawValue)
        XCTAssertEqual(openReply.status, ModStatus.invalidArg.rawValue)

        let reconfReply = CameraTestAsyncReplyBox()
        let reconfRc = cw.bytes.withUnsafeBufferPointer { buf in
            ops.configure_session(
                ops.host_ctx, rootSurface, 903, 1, buf.baseAddress, buf.count,
                cameraTestCollectAsync, Unmanaged.passUnretained(reconfReply).toOpaque()
            )
        }
        XCTAssertEqual(reconfRc, ModStatus.ok.rawValue)
        XCTAssertEqual(reconfReply.status, ModStatus.invalidArg.rawValue)

        let badPhoto = PhotoCaptureOptions(
            flash: .off, quality: 101, enableHdr: false, enableShutterSound: false,
            outputPath: nil, format: .jpeg, preserveExif: true
        )
        var pw = WireWriter()
        try badPhoto.encodeWire(into: &pw)
        let photoReply = CameraTestAsyncReplyBox()
        let photoRc = pw.bytes.withUnsafeBufferPointer { buf in
            ops.take_photo(
                ops.host_ctx, rootSurface, 902, 1, buf.baseAddress, buf.count,
                cameraTestCollectAsync, Unmanaged.passUnretained(photoReply).toOpaque()
            )
        }
        XCTAssertEqual(photoRc, ModStatus.ok.rawValue)
        XCTAssertEqual(photoReply.status, ModStatus.invalidArg.rawValue)
    }

    func testHeadlessTakeSnapshotCapturesLatestPixelBufferAndRejectsRaw() throws {
        let tmpDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("nv-cam-snap-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: tmpDir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: tmpDir) }

        let host = AppleCameraHost()
        let ops = host.opsPointer.pointee
        let surf = NvSurfaceToken(surface_id: 701, reload_gen: 1)
        let sid = nv_camera_apple_core_insert_headless_session(host.rawCore, surf)
        XCTAssertNotEqual(sid, 0)

        final class SnapReply: @unchecked Sendable {
            let sem = DispatchSemaphore(value: 0)
            var status: Int32 = -999
            var payload = Data()
        }
        let onDone: NvAsyncBytesDone = { ctx, _, s, ptr, len in
            guard let ctx else { return }
            let box = Unmanaged<SnapReply>.fromOpaque(ctx).takeUnretainedValue()
            box.status = s
            if let ptr, len > 0 { box.payload = Data(bytes: ptr, count: len) }
            box.sem.signal()
        }
        func invokeSnap(_ reqId: UInt64, _ opts: SnapshotOptions) throws -> SnapReply {
            var enc = WireWriter()
            try opts.encodeWire(into: &enc)
            let reply = SnapReply()
            let rc = enc.bytes.withUnsafeBufferPointer { buf in
                ops.take_snapshot(
                    ops.host_ctx, surf, reqId, sid, buf.baseAddress, buf.count, onDone,
                    Unmanaged.passUnretained(reply).toOpaque()
                )
            }
            XCTAssertEqual(rc, ModStatus.ok.rawValue)
            XCTAssertEqual(reply.sem.wait(timeout: .now() + 5), .success)
            return reply
        }

        // 1. Before first frame -> NOT_FOUND.
        let r0 = try invokeSnap(1, SnapshotOptions(quality: 0, outputPath: nil, format: .jpeg))
        XCTAssertEqual(r0.status, ModStatus.notFound.rawValue)

        // 2. RAW rejected with UNSUPPORTED.
        let rRaw = try invokeSnap(2, SnapshotOptions(quality: 85, outputPath: nil, format: .rawDng))
        XCTAssertEqual(rRaw.status, ModStatus.unsupported.rawValue)

        // 3. Emit NV12 frame -> JPEG snapshot succeeds with zero EXIF and valid SOI marker.
        let pb = try cameraTestMakeNv12PixelBuffer(width: 64, height: 48, luma: 180, cb: 110, cr: 145)
        XCTAssertEqual(host.emitPixelBuffer(sessionId: sid, pixelBuffer: pb, timestampNs: 55_000_000, rotationDeg: 90, mirrored: true), ModStatus.ok.rawValue)

        let jpgUrl = tmpDir.appendingPathComponent("swift_snap.jpg")
        let rOk = try invokeSnap(3, SnapshotOptions(quality: 85, outputPath: jpgUrl.path, format: .jpeg))
        XCTAssertEqual(rOk.status, ModStatus.ok.rawValue)
        var reader = WireReader([UInt8](rOk.payload))
        let photo = try CapturedPhoto.decodeWire(from: &reader)
        XCTAssertEqual(photo.filePath, jpgUrl.path)
        XCTAssertEqual(photo.width, 64)
        XCTAssertEqual(photo.height, 48)
        XCTAssertEqual(photo.orientationDeg, 90)
        XCTAssertTrue(photo.isMirrored)
        XCTAssertNil(photo.rawFilePath)
        XCTAssertEqual(photo.iso, 0)
        XCTAssertEqual(photo.exposureDurationNs, 0)
        let bytes = try Data(contentsOf: jpgUrl)
        XCTAssertGreaterThan(bytes.count, 100)
        XCTAssertEqual(bytes[0], 0xFF)
        XCTAssertEqual(bytes[1], 0xD8)

        XCTAssertEqual(ops.close_session(ops.host_ctx, surf, sid), ModStatus.ok.rawValue)
    }
}
