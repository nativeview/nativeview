import CNvAbi
import NativeViewHost
import XCTest

final class DisplayCornersTests: XCTestCase {
    func testEncodeMatchesCAbiLayoutAndSanitizes() {
        XCTAssertEqual(Int(nvWindowDisplayCornersBytes), MemoryLayout<CNvAbi.NvDisplayCornerRadii>.size)
        XCTAssertEqual(nvEventWindowDisplayCorners, UInt32(NV_EVENT_WINDOW_DISPLAY_CORNERS))

        let corners = DisplayCornerRadii(topLeft: 55, topRight: 55, bottomRight: 0, bottomLeft: 0, continuous: true)
        let bytes = NvDisplayCorners.encode(corners)
        XCTAssertEqual(bytes.count, Int(nvWindowDisplayCornersBytes))

        var reader = WireReader(bytes)
        XCTAssertEqual(try reader.readF32(), 55)
        XCTAssertEqual(try reader.readF32(), 55)
        XCTAssertEqual(try reader.readF32(), 0)
        XCTAssertEqual(try reader.readF32(), 0)
        XCTAssertEqual(try reader.readU32(), 1)
        XCTAssertEqual(reader.remaining, 0)

        let dirty = DisplayCornerRadii(
            topLeft: .nan, topRight: -12, bottomRight: .infinity, bottomLeft: -0.0, continuous: false
        )
        let cleanBytes = NvDisplayCorners.encode(dirty)
        XCTAssertEqual(cleanBytes, [UInt8](repeating: 0, count: 20))
    }

    func testMaskForSurfaceAppliesEdgeFlushTolerance() {
        let win = DisplayCornerRadii.uniform(55, continuous: true)

        // Full-window surface keeps all 4 corners.
        XCTAssertEqual(
            NvDisplayCorners.maskForSurface(win, windowWidth: 400, windowHeight: 800,
                                            surfaceX: 0, surfaceY: 0, surfaceWidth: 400, surfaceHeight: 800),
            win
        )

        // Standard titlebar-inset macOS surface keeps only bottom corners.
        let macWin = DisplayCornerRadii.uniform(16, continuous: true)
        XCTAssertEqual(
            NvDisplayCorners.maskForSurface(macWin, windowWidth: 800, windowHeight: 600,
                                            surfaceX: 0, surfaceY: 28, surfaceWidth: 800, surfaceHeight: 572),
            DisplayCornerRadii(topLeft: 0, topRight: 0, bottomRight: 16, bottomLeft: 16, continuous: true)
        )

        // Left half Split View keeps TL and BL.
        XCTAssertEqual(
            NvDisplayCorners.maskForSurface(win, windowWidth: 1000, windowHeight: 800,
                                            surfaceX: 0, surfaceY: 0, surfaceWidth: 495, surfaceHeight: 800),
            DisplayCornerRadii(topLeft: 55, topRight: 0, bottomRight: 0, bottomLeft: 55, continuous: true)
        )

        // Tolerance 1.0 pt inclusive vs > 1.0 pt exclusive.
        XCTAssertEqual(
            NvDisplayCorners.maskForSurface(win, windowWidth: 400, windowHeight: 800,
                                            surfaceX: 1.0, surfaceY: 1.0, surfaceWidth: 398.0, surfaceHeight: 798.0),
            win
        )
        XCTAssertEqual(
            NvDisplayCorners.maskForSurface(win, windowWidth: 400, windowHeight: 800,
                                            surfaceX: 1.5, surfaceY: 1.5, surfaceWidth: 397.0, surfaceHeight: 797.0),
            .zero
        )

        // Invalid dimensions, off-screen / dragged-past-bottom surfaces, and finite-sum overflows yield zeros.
        XCTAssertEqual(
            NvDisplayCorners.maskForSurface(win, windowWidth: 0, windowHeight: 800,
                                            surfaceX: 0, surfaceY: 0, surfaceWidth: 400, surfaceHeight: 800),
            .zero
        )
        XCTAssertEqual(
            NvDisplayCorners.maskForSurface(win, windowWidth: 400, windowHeight: .nan,
                                            surfaceX: 0, surfaceY: 0, surfaceWidth: 400, surfaceHeight: 800),
            .zero
        )
        XCTAssertEqual(
            NvDisplayCorners.maskForSurface(win, windowWidth: 393, windowHeight: 852,
                                            surfaceX: 0, surfaceY: 400, surfaceWidth: 393, surfaceHeight: 852),
            .zero
        )
        XCTAssertEqual(
            NvDisplayCorners.maskForSurface(win, windowWidth: 393, windowHeight: 852,
                                            surfaceX: -200, surfaceY: 0, surfaceWidth: 393, surfaceHeight: 852),
            .zero
        )
        XCTAssertEqual(
            NvDisplayCorners.maskForSurface(win, windowWidth: 393, windowHeight: 852,
                                            surfaceX: .greatestFiniteMagnitude, surfaceY: 0,
                                            surfaceWidth: .greatestFiniteMagnitude, surfaceHeight: 852),
            .zero
        )
    }

    func testInferAppleWatchAndPhonePadAndMacTables() {
        XCTAssertEqual(NvDisplayCorners.inferAppleWatch(width: 205, height: 251), .uniform(46, continuous: true))
        XCTAssertEqual(NvDisplayCorners.inferAppleWatch(width: 208, height: 248), .uniform(49, continuous: true))
        XCTAssertEqual(NvDisplayCorners.inferAppleWatch(width: 198, height: 242), .uniform(43, continuous: true))
        XCTAssertEqual(NvDisplayCorners.inferAppleWatch(width: 187, height: 223), .uniform(45, continuous: true))
        XCTAssertEqual(NvDisplayCorners.inferAppleWatch(width: 176, height: 215), .uniform(40, continuous: true))
        XCTAssertEqual(NvDisplayCorners.inferAppleWatch(width: 184, height: 224), .uniform(38, continuous: true))
        XCTAssertEqual(NvDisplayCorners.inferAppleWatch(width: 162, height: 197), .uniform(34, continuous: true))
        XCTAssertEqual(NvDisplayCorners.inferAppleWatch(width: 156, height: 195), .zero)
        XCTAssertEqual(NvDisplayCorners.inferAppleWatch(width: 136, height: 170), .zero)
        XCTAssertEqual(NvDisplayCorners.inferAppleWatch(width: 0, height: 0), .zero)

        // iPhones & iPads (orientation-invariant + landscape mini + Duo cover & inner + 12.9" iPad Pro).
        XCTAssertEqual(NvDisplayCorners.inferApplePhoneOrPad(width: 874, height: 402, scale: 3, safeTop: 59, isPad: false), .uniform(62, continuous: true))
        XCTAssertEqual(NvDisplayCorners.inferApplePhoneOrPad(width: 393, height: 852, scale: 3, safeTop: 59, isPad: false), .uniform(55, continuous: true))
        XCTAssertEqual(NvDisplayCorners.inferApplePhoneOrPad(width: 428, height: 926, scale: 3, safeTop: 47, isPad: false), .uniform(53.33, continuous: true))
        XCTAssertEqual(NvDisplayCorners.inferApplePhoneOrPad(width: 390, height: 844, scale: 3, safeTop: 47, isPad: false), .uniform(47.33, continuous: true))
        XCTAssertEqual(NvDisplayCorners.inferApplePhoneOrPad(width: 375, height: 812, scale: 3, safeTop: 50, isPad: false), .uniform(44, continuous: true))
        XCTAssertEqual(NvDisplayCorners.inferApplePhoneOrPad(width: 812, height: 375, scale: 3, safeTop: 0, isPad: false, safeLeft: 50, safeRight: 50), .uniform(44, continuous: true))
        XCTAssertEqual(NvDisplayCorners.inferApplePhoneOrPad(width: 375, height: 812, scale: 3, safeTop: 44, isPad: false), .uniform(39, continuous: true))
        XCTAssertEqual(NvDisplayCorners.inferApplePhoneOrPad(width: 414, height: 896, scale: 3, safeTop: 44, isPad: false), .uniform(39, continuous: true))
        XCTAssertEqual(NvDisplayCorners.inferApplePhoneOrPad(width: 414, height: 896, scale: 2, safeTop: 48, isPad: false), .uniform(41.5, continuous: true))
        XCTAssertEqual(
            NvDisplayCorners.inferApplePhoneOrPad(width: 466, height: 678, scale: 3, safeTop: 0, isPad: false),
            DisplayCornerRadii(topLeft: 8, topRight: 56, bottomRight: 56, bottomLeft: 8, continuous: true)
        )
        XCTAssertEqual(
            NvDisplayCorners.inferApplePhoneOrPad(width: 678, height: 466, scale: 3, safeTop: 0, isPad: false),
            DisplayCornerRadii(topLeft: 56, topRight: 56, bottomRight: 8, bottomLeft: 8, continuous: true)
        )
        XCTAssertEqual(NvDisplayCorners.inferApplePhoneOrPad(width: 669, height: 951, scale: 3, safeTop: 0, isPad: false), .uniform(50, continuous: true))
        XCTAssertEqual(NvDisplayCorners.inferApplePhoneOrPad(width: 834, height: 1194, scale: 2, safeTop: 24, isPad: true), .uniform(18, continuous: true))
        XCTAssertEqual(NvDisplayCorners.inferApplePhoneOrPad(width: 1024, height: 1366, scale: 2, safeTop: 20, isPad: true, safeBottom: 0), .zero)
        XCTAssertEqual(NvDisplayCorners.inferApplePhoneOrPad(width: 1024, height: 1366, scale: 2, safeTop: 20, isPad: true, safeBottom: 20), .uniform(18, continuous: true))
        XCTAssertEqual(NvDisplayCorners.inferApplePhoneOrPad(width: 1024, height: 1366, scale: 2, safeTop: 24, isPad: true, safeBottom: 0), .uniform(18, continuous: true))
        XCTAssertEqual(NvDisplayCorners.inferApplePhoneOrPad(width: 768, height: 1024, scale: 2, safeTop: 20, isPad: true), .zero)

        // macOS windows.
        XCTAssertEqual(NvDisplayCorners.inferMacWindow(isFullScreen: true, isBorderless: false, isTitled: true, layerCornerRadius: 16, osMajorVersion: 26), .zero)
        XCTAssertEqual(NvDisplayCorners.inferMacWindow(isFullScreen: false, isBorderless: true, isTitled: false, layerCornerRadius: 0, osMajorVersion: 26), .zero)
        XCTAssertEqual(NvDisplayCorners.inferMacWindow(isFullScreen: false, isBorderless: true, isTitled: false, layerCornerRadius: 12, osMajorVersion: 15), .uniform(12, continuous: true))
        XCTAssertEqual(NvDisplayCorners.inferMacWindow(isFullScreen: false, isBorderless: false, isTitled: true, layerCornerRadius: 0, osMajorVersion: 26), .uniform(16, continuous: true))
        XCTAssertEqual(NvDisplayCorners.inferMacWindow(isFullScreen: false, isBorderless: false, isTitled: true, layerCornerRadius: 0, osMajorVersion: 15), .uniform(10, continuous: true))
        XCTAssertEqual(NvDisplayCorners.inferMacWindow(isFullScreen: false, isBorderless: false, isTitled: true, layerCornerRadius: 0, osMajorVersion: 10), .zero)
    }
}
