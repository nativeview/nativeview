import CNvAbi
import CoreGraphics
import Darwin
import Foundation
import NativeViewHost
import NativeViewHostAbi
import SwiftUI
import XCTest
@testable import NativeViewWatchOS

final class WatchOSBorderCornerJoinAndStripeTests: XCTestCase {
    override func tearDown() {
        NvBoxShape.resetBindings()
        MockRuntime.shared.reset()
        super.tearDown()
    }

    private func bindLiveRuntimeOrSkip() throws {
        if NvBoxShape.isAvailable { return }
        guard let path = ProcessInfo.processInfo.environment["NV_RUNTIME_LIB"], !path.isEmpty else {
            throw XCTSkip("NV_RUNTIME_LIB unset")
        }
        guard let lib = dlopen(path, RTLD_NOW | RTLD_LOCAL) else {
            XCTFail("dlopen(\(path)) failed")
            return
        }
        XCTAssertTrue(NvBoxShape.bind(libraryHandle: lib))
    }

    private func rgbaPixel(in image: CGImage, x: Int, y: Int) -> (r: UInt8, g: UInt8, b: UInt8, a: UInt8) {
        var pixel: [UInt8] = [0, 0, 0, 0]
        let cs = CGColorSpaceCreateDeviceRGB()
        guard let ctx = CGContext(
            data: &pixel, width: 1, height: 1, bitsPerComponent: 8, bytesPerRow: 4,
            space: cs, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
        ) else {
            XCTFail("failed to allocate 1x1 CGContext")
            return (0, 0, 0, 0)
        }
        ctx.draw(image, in: CGRect(x: -x, y: -(image.height - 1 - y), width: image.width, height: image.height))
        return (pixel[0], pixel[1], pixel[2], pixel[3])
    }

    private func encodeU32(_ words: [UInt32]) -> [UInt8] {
        var out: [UInt8] = []
        out.reserveCapacity(words.count * 4)
        for v in words {
            out.append(UInt8(v & 0xFF))
            out.append(UInt8((v >> 8) & 0xFF))
            out.append(UInt8((v >> 16) & 0xFF))
            out.append(UInt8((v >> 24) & 0xFF))
        }
        return out
    }

    private func encodeSidesBorders(
        widthMask: UInt32 = 0, colorMask: UInt32 = 0,
        widths: (Float, Float, Float, Float) = (0, 0, 0, 0),
        colors: (UInt32, UInt32, UInt32, UInt32) = (0, 0, 0, 0)
    ) -> [UInt8] {
        let flags = ((widthMask & 0x0F) << nvBoxBordersSideWidthShift)
            | ((colorMask & 0x0F) << nvBoxBordersSideColorShift)
        return encodeU32([
            flags,
            widths.0.bitPattern, widths.1.bitPattern, widths.2.bitPattern, widths.3.bitPattern,
            colors.0, colors.1, colors.2, colors.3,
        ])
    }

    private func encodeStripeOnly(side: UInt32, widthPx: Float, rgba: UInt32) -> [UInt8] {
        let wh = UInt32((widthPx * 100.0).rounded())
        let meta = (side & nvBoxBordersStripeSideMask)
            | (nvBoxBordersStripeSemNone << nvBoxBordersStripeSemShift)
            | ((wh & nvBoxBordersStripeWidthMask) << nvBoxBordersStripeWidthShift)
        return encodeU32([0, rgba, meta])
    }

    @MainActor
    private func renderScene(store: NvSceneStore, width: CGFloat, height: CGFloat, scale: CGFloat = 1) throws -> CGImage {
        let canvas = Canvas { ctx, _ in
            NvSceneRenderer.draw(store: store, into: &ctx, displayScale: scale)
        }.frame(width: width, height: height)
        let renderer = ImageRenderer(content: canvas)
        renderer.scale = scale
        return try XCTUnwrap(renderer.cgImage, "SwiftUI ImageRenderer produced CGImage")
    }

    @MainActor
    func testFlatClipDefaultZeroHornsVsFollowCurveOptOut() throws {
        let leftRed = encodeSidesBorders(
            widthMask: 1 << 3, colorMask: 1 << 3,
            widths: (0, 0, 0, 4), colors: (0, 0, 0, SceneBuilder.rgba(255, 0, 0))
        )
        let mock = MockRuntime.shared
        mock.reset()
        let root = mock.scene.node(rect: CGRect(x: 0, y: 0, width: 120, height: 80))
        let box = mock.scene.node(parent: root, rect: CGRect(x: 10, y: 10, width: 100, height: 60))
        mock.scene.setChildren(root, [box])
        mock.resources[1] = leftRed
        mock.resourceKinds[1] = NvBoxBordersView.resourceKind.value
        mock.scene.visual(root) { SceneBuilder.put(&$0, NvTables.Visual.background, SceneBuilder.rgba(255, 255, 255)) }
        mock.scene.visual(box) { row in
            SceneBuilder.put(&row, NvTables.Visual.background, SceneBuilder.rgba(230, 230, 230))
            SceneBuilder.put(&row, NvTables.Visual.borderRadius, Float(16.0))
            SceneBuilder.put(&row, NvTables.Visual.boxBorders, UInt32(1))
        }

        let session = try NvRuntimeSession(api: MockRuntime.api, size: CGSize(width: 120, height: 80))
        let store = NvSceneStore(session: session)
        store.sync()

        let flatJoin = store.withTables { t -> (NvBorderCornerJoin, Bool) in
            let idx = t.scene.index(of: box)!
            return (t.borderCornerJoin(idx), t.resolvedBoxBorders(idx).isFlatClippedSide(3))
        }
        XCTAssertEqual(flatJoin?.0, .flatClip)
        XCTAssertEqual(flatJoin?.1, true)

        let flatImg = try renderScene(store: store, width: 120, height: 80, scale: 1)
        let leftPx = rgbaPixel(in: flatImg, x: 12, y: 40)
        XCTAssertGreaterThan(leftPx.r, 200, "FlatClip left band must be red, got \(leftPx)")
        XCTAssertLessThan(leftPx.g, 50)
        var hornCount = 0
        for x in 5...18 {
            for y in 0...16 {
                let p = rgbaPixel(in: flatImg, x: 10 + x, y: 10 + y)
                if p.r > 180 && p.g < 80 && p.b < 80 { hornCount += 1 }
            }
        }
        XCTAssertEqual(hornCount, 0, "FlatClip 1-sided rounded border must have ZERO corner horn pixels")

        // Now opt out with `BorderCornerJoin.followCurve`.
        mock.scene.visual(box) { row in
            SceneBuilder.put(&row, NvTables.Visual.background, SceneBuilder.rgba(230, 230, 230))
            SceneBuilder.put(&row, NvTables.Visual.borderRadius, Float(16.0))
            SceneBuilder.put(&row, NvTables.Visual.borderCornerJoin, NvBorderCornerJoin.followCurve.rawValue)
            SceneBuilder.put(&row, NvTables.Visual.boxBorders, UInt32(1))
        }
        store.sync()

        let followState = store.withTables { t -> (NvBorderCornerJoin, Bool, Bool) in
            let idx = t.scene.index(of: box)!
            let rb = t.resolvedBoxBorders(idx)
            return (t.borderCornerJoin(idx), rb.followCurve, rb.isFlatClippedSide(3))
        }
        XCTAssertEqual(followState?.0, .followCurve)
        XCTAssertEqual(followState?.1, true)
        XCTAssertEqual(followState?.2, false)

        let followImg = try renderScene(store: store, width: 120, height: 80, scale: 1)
        let arcPx = rgbaPixel(in: followImg, x: 16, y: 15)
        XCTAssertGreaterThan(arcPx.r, 180, "FollowCurve must render curved corner arc at (6,5), got \(arcPx)")
        XCTAssertLessThan(arcPx.g, 80)

        // Opposite-sided default FlatClip (top red + bottom blue): ZERO vertical corner horns.
        let topBot = encodeSidesBorders(
            widthMask: (1 << 0) | (1 << 2), colorMask: (1 << 0) | (1 << 2),
            widths: (4, 0, 4, 0),
            colors: (SceneBuilder.rgba(255, 0, 0), 0, SceneBuilder.rgba(0, 0, 255), 0)
        )
        mock.resources[10] = topBot
        mock.resourceKinds[10] = NvBoxBordersView.resourceKind.value
        mock.scene.visual(box) { row in
            SceneBuilder.put(&row, NvTables.Visual.background, SceneBuilder.rgba(230, 230, 230))
            SceneBuilder.put(&row, NvTables.Visual.borderRadius, Float(16.0))
            SceneBuilder.put(&row, NvTables.Visual.borderCornerJoin, NvBorderCornerJoin.flatClip.rawValue)
            SceneBuilder.put(&row, NvTables.Visual.boxBorders, UInt32(10))
        }
        store.sync()
        let oppImg = try renderScene(store: store, width: 120, height: 80, scale: 1)
        XCTAssertGreaterThan(rgbaPixel(in: oppImg, x: 60, y: 12).r, 200, "opposite FlatClip top band red")
        XCTAssertGreaterThan(rgbaPixel(in: oppImg, x: 60, y: 67).b, 200, "opposite FlatClip bottom band blue")
        var oppHorns = 0
        for x in 0...16 {
            for y in 5...18 {
                let pt = rgbaPixel(in: oppImg, x: 10 + x, y: 10 + y)
                let pb = rgbaPixel(in: oppImg, x: 10 + x, y: 10 + 59 - y)
                if (pt.r > 180 && pt.g < 80) || (pt.b > 180 && pt.g < 80)
                    || (pb.r > 180 && pb.g < 80) || (pb.b > 180 && pb.g < 80)
                {
                    oppHorns += 1
                }
            }
        }
        XCTAssertEqual(oppHorns, 0, "opposite FlatClip must have ZERO corner horns outside top/bottom bands")
    }

    @MainActor
    func testSpinnerRecipeCurvedTopArcAndTransparentTrack() throws {
        let topBlue = encodeSidesBorders(colorMask: 1 << 0, colors: (SceneBuilder.rgba(0, 0, 255), 0, 0, 0))
        let mock = MockRuntime.shared
        mock.reset()
        let root = mock.scene.node(rect: CGRect(x: 0, y: 0, width: 80, height: 80))
        let spin = mock.scene.node(parent: root, rect: CGRect(x: 10, y: 10, width: 60, height: 60))
        mock.scene.setChildren(root, [spin])
        mock.resources[2] = topBlue
        mock.resourceKinds[2] = NvBoxBordersView.resourceKind.value
        mock.scene.visual(root) { SceneBuilder.put(&$0, NvTables.Visual.background, SceneBuilder.rgba(255, 255, 255)) }
        mock.scene.visual(spin) { row in
            SceneBuilder.put(&row, NvTables.Visual.background, SceneBuilder.rgba(255, 255, 255))
            SceneBuilder.put(&row, NvTables.Visual.borderRadius, Float(9999.0))
            SceneBuilder.put(&row, NvTables.Visual.borderWidth, Float(2.0))
            SceneBuilder.put(&row, NvTables.Visual.borderColor, SceneBuilder.rgba(128, 128, 128))
            SceneBuilder.put(&row, NvTables.Visual.boxBorders, UInt32(2))
        }

        let session = try NvRuntimeSession(api: MockRuntime.api, size: CGSize(width: 80, height: 80))
        let store = NvSceneStore(session: session)
        store.sync()

        let img = try renderScene(store: store, width: 80, height: 80, scale: 2)
        // At 2x scale: center (80,80), mid-ring radius = 58px.
        for deg in stride(from: -36, through: 36, by: 6) {
            let rad = Double(deg) * .pi / 180.0
            let px = Int((80.0 + 58.0 * sin(rad)).rounded())
            let py = Int((80.0 - 58.0 * cos(rad)).rounded())
            let c = rgbaPixel(in: img, x: px, y: py)
            XCTAssertGreaterThan(c.b, 170, "SpinnerRecipe top arc at \(deg)deg must be blue, got \(c)")
            XCTAssertLessThan(c.r, 80, "SpinnerRecipe top arc at \(deg)deg must not bleed red, got \(c)")
        }
        let botPx = rgbaPixel(in: img, x: 80, y: 138)
        XCTAssertTrue(botPx.r > 90 && botPx.r < 170 && abs(Int(botPx.r) - Int(botPx.b)) < 25,
                      "SpinnerRecipe bottom track must be gray, got \(botPx)")

        // Transparent track: `border-2 border-transparent border-t-blue` still curves cleanly.
        mock.scene.visual(spin) { row in
            SceneBuilder.put(&row, NvTables.Visual.background, SceneBuilder.rgba(255, 255, 255))
            SceneBuilder.put(&row, NvTables.Visual.borderRadius, Float(9999.0))
            SceneBuilder.put(&row, NvTables.Visual.borderWidth, Float(2.0))
            SceneBuilder.put(&row, NvTables.Visual.borderColor, SceneBuilder.rgba(0, 0, 0, 0))
            SceneBuilder.put(&row, NvTables.Visual.boxBorders, UInt32(2))
        }
        store.sync()
        let tImg = try renderScene(store: store, width: 80, height: 80, scale: 2)
        let leftArc = rgbaPixel(in: tImg, x: 51, y: 30)
        let rightArc = rgbaPixel(in: tImg, x: 109, y: 30)
        XCTAssertGreaterThan(leftArc.b, 170, "transparent-track SpinnerRecipe must curve at -30deg, got \(leftArc)")
        XCTAssertGreaterThan(rightArc.b, 170, "transparent-track SpinnerRecipe must curve at +30deg, got \(rightArc)")
        let tBot = rgbaPixel(in: tImg, x: 80, y: 138)
        XCTAssertGreaterThan(tBot.r, 235, "transparent-track bottom must stay white, got \(tBot)")
    }

    @MainActor
    func testEdgeStripeWithUniformBorderAndRtlStart() throws {
        let startStripe = encodeStripeOnly(side: nvEdgeStripeSideStart, widthPx: 4.0, rgba: SceneBuilder.rgba(0, 64, 255))
        let mock = MockRuntime.shared
        mock.reset()
        let root = mock.scene.node(rect: CGRect(x: 0, y: 0, width: 120, height: 80))
        let card = mock.scene.node(parent: root, rect: CGRect(x: 10, y: 10, width: 100, height: 60))
        mock.scene.setChildren(root, [card])
        mock.resources[3] = startStripe
        mock.resourceKinds[3] = NvBoxBordersView.resourceKind.value
        mock.scene.visual(root) { SceneBuilder.put(&$0, NvTables.Visual.background, SceneBuilder.rgba(255, 255, 255)) }
        mock.scene.visual(card) { row in
            SceneBuilder.put(&row, NvTables.Visual.background, SceneBuilder.rgba(245, 245, 245))
            SceneBuilder.put(&row, NvTables.Visual.borderRadius, Float(12.0))
            SceneBuilder.put(&row, NvTables.Visual.borderWidth, Float(1.0))
            SceneBuilder.put(&row, NvTables.Visual.borderColor, SceneBuilder.rgba(64, 64, 64))
            SceneBuilder.put(&row, NvTables.Visual.boxBorders, UInt32(3))
        }

        let session = try NvRuntimeSession(api: MockRuntime.api, size: CGSize(width: 120, height: 80))
        let store = NvSceneStore(session: session)
        store.sync()

        let ltrImg = try renderScene(store: store, width: 120, height: 80, scale: 2)
        // At 2x scale: card is (20..220, 20..140); 1pt border is r in [22,24]; 4pt stripe is x=22..29.
        let borderPx = rgbaPixel(in: ltrImg, x: 20, y: 80)
        let stripePx = rgbaPixel(in: ltrImg, x: 25, y: 80)
        let cornerInPx = rgbaPixel(in: ltrImg, x: 28, y: 32)
        let cornerBorderPx = rgbaPixel(in: ltrImg, x: 27, y: 27)
        let cornerOutPx = rgbaPixel(in: ltrImg, x: 26, y: 26)
        let pastStripePx = rgbaPixel(in: ltrImg, x: 36, y: 26)
        XCTAssertLessThan(borderPx.b, 120, "LTR 1px outer border must stay dark gray, got \(borderPx)")
        XCTAssertGreaterThan(stripePx.b, 200, "LTR 4px padding-box stripe must be blue, got \(stripePx)")
        XCTAssertGreaterThan(cornerInPx.b, 200, "LTR stripe must tuck cleanly inside inner corner, got \(cornerInPx)")
        XCTAssertLessThan(cornerBorderPx.b, 130, "LTR stripe must not bleed into outer 1px border corner, got \(cornerBorderPx)")
        XCTAssertGreaterThan(cornerOutPx.r, 220, "LTR stripe must not bleed outside outer rounded corner, got \(cornerOutPx)")
        XCTAssertGreaterThan(pastStripePx.r, 220, "LTR stripe must not leave corner horn past width, got \(pastStripePx)")

        // Switch card to RTL via Layout.direction -> stripe-s-4 flips to physical Right!
        mock.scene.edit(NvTables.Layout.key, words: NvTables.Layout.words, sparse: false, defaults: NvTables.Layout.defaults, card) { row in
            SceneBuilder.put(&row, NvTables.Layout.direction, NvDirection.rtl.rawValue)
        }
        store.sync()
        let rtlImg = try renderScene(store: store, width: 120, height: 80, scale: 2)
        let rightBorderPx = rgbaPixel(in: rtlImg, x: 219, y: 80)
        let rightStripePx = rgbaPixel(in: rtlImg, x: 214, y: 80)
        let leftBgPx = rgbaPixel(in: rtlImg, x: 25, y: 80)
        XCTAssertLessThan(rightBorderPx.b, 120, "RTL 1px outer right border must stay dark gray, got \(rightBorderPx)")
        XCTAssertGreaterThan(rightStripePx.b, 200, "RTL stripe-s-4 must paint flush on right side, got \(rightStripePx)")
        XCTAssertGreaterThan(leftBgPx.r, 220, "RTL left padding edge must remain background, got \(leftBgPx)")
    }

    @MainActor
    func testEdgeStripeAndFlatClipOnBoxShapeInsetAndContinuousSquircle() throws {
        try bindLiveRuntimeOrSkip()
        let fi = Float(10.0).bitPattern
        let fr = Float(12.0).bitPattern
        let insetShape = encodeU32([
            6, // TAG_INSET
            0, fi, 0, fi, 0, fi, 0, fi,
            0, fr, 0, 0, 0, fr, 0, 0, 0, fr, 0, 0, 0, fr, 0, 0,
        ])
        let startStripe = encodeStripeOnly(side: nvEdgeStripeSideStart, widthPx: 4.0, rgba: SceneBuilder.rgba(0, 64, 255))

        let mock = MockRuntime.shared
        mock.reset()
        let root = mock.scene.node(rect: CGRect(x: 0, y: 0, width: 120, height: 100))
        let box = mock.scene.node(parent: root, rect: CGRect(x: 10, y: 10, width: 100, height: 80))
        mock.scene.setChildren(root, [box])
        mock.resources[20] = insetShape
        mock.resourceKinds[20] = NvBoxShape.resourceKind.value
        mock.resources[21] = startStripe
        mock.resourceKinds[21] = NvBoxBordersView.resourceKind.value
        mock.scene.visual(root) { SceneBuilder.put(&$0, NvTables.Visual.background, SceneBuilder.rgba(255, 255, 255)) }
        mock.scene.visual(box) { row in
            SceneBuilder.put(&row, NvTables.Visual.background, SceneBuilder.rgba(245, 245, 245))
            SceneBuilder.put(&row, NvTables.Visual.borderShape, UInt32(20))
            SceneBuilder.put(&row, NvTables.Visual.borderWidth, Float(2.0))
            SceneBuilder.put(&row, NvTables.Visual.borderColor, SceneBuilder.rgba(64, 64, 64))
            SceneBuilder.put(&row, NvTables.Visual.boxBorders, UInt32(21))
        }

        let session = try NvRuntimeSession(api: MockRuntime.api, size: CGSize(width: 120, height: 100))
        let store = NvSceneStore(session: session)
        store.sync()

        let img = try renderScene(store: store, width: 120, height: 100, scale: 1)
        // Inset shape starts at x = 10 + 10 = 20; 2px border is x=20..21; 4px stripe is x=22..25.
        XCTAssertGreaterThan(rgbaPixel(in: img, x: 14, y: 50).r, 235, "outside BoxShape::Inset margin stays white")
        XCTAssertLessThan(rgbaPixel(in: img, x: 20, y: 50).b, 120, "BoxShape::Inset 2px border visible")
        XCTAssertGreaterThan(rgbaPixel(in: img, x: 23, y: 50).b, 200, "BoxShape::Inset stripe anchored inside inset border")

        // Continuous squircle borderless EdgeStripe: flush to outer squircle contour.
        mock.scene.visual(box) { row in
            SceneBuilder.put(&row, NvTables.Visual.background, SceneBuilder.rgba(245, 245, 245))
            SceneBuilder.put(&row, NvTables.Visual.borderRadius, Float(16.0))
            SceneBuilder.put(&row, NvTables.Visual.cornerCurve, NvCornerCurve.continuous.rawValue)
            SceneBuilder.put(&row, NvTables.Visual.boxBorders, UInt32(21))
        }
        store.sync()
        let sqImg = try renderScene(store: store, width: 120, height: 100, scale: 1)
        XCTAssertGreaterThan(rgbaPixel(in: sqImg, x: 12, y: 50).b, 200, "borderless continuous squircle stripe paints flush at left")
        XCTAssertGreaterThan(rgbaPixel(in: sqImg, x: 11, y: 11).r, 235, "borderless continuous squircle clips outer corner")
        XCTAssertGreaterThan(rgbaPixel(in: sqImg, x: 20, y: 14).r, 220, "borderless continuous squircle stripe has no corner horn")
    }
}
