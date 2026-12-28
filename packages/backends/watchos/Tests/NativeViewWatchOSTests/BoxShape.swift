import CNvAbi
import CoreGraphics
import Darwin
import Foundation
import NativeViewHost
import NativeViewHostAbi
import SwiftUI
import XCTest
@testable import NativeViewWatchOS

/// Encodes the 180° check-badge cutout card (`BoxShape::rect(r).cutout(TopLeft, Cutout::circle(24).gap(4).hug_deg(180))`).
private func makeCheckBadge180Bytes(radius r: Float = 16.0) -> [UInt8] {
    let c = r * Float(2.0).squareRoot()
    let verts: [(Float, Float, Float, Float)] = [
        (0, 0, 0, c),
        (0, c, 0, 2 * c),
        (0, 2 * c, 0, c),
        (0, c, 0, 0),
        (1, 0, 0, 0),
        (1, 0, 1, 0),
        (0, 0, 1, 0),
    ]
    var out: [UInt8] = []
    out.reserveCapacity((2 + verts.count * 6) * 4)
    func putU32(_ v: UInt32) {
        out.append(UInt8(v & 0xFF))
        out.append(UInt8((v >> 8) & 0xFF))
        out.append(UInt8((v >> 16) & 0xFF))
        out.append(UInt8((v >> 24) & 0xFF))
    }
    func putF32(_ f: Float) { putU32(f.bitPattern) }
    putU32(2) // TAG_ROUNDED_POLYGON
    putU32(UInt32(verts.count))
    for (xp, xpx, yp, ypx) in verts {
        putF32(xp); putF32(xpx)
        putF32(yp); putF32(ypx)
        putF32(r); putF32(0)
    }
    return out
}

final class SwiftUIBoxShapeTests: XCTestCase {
    override func tearDown() {
        NvBoxShape.resetBindings()
        MockRuntime.shared.reset()
        super.tearDown()
    }

    private func bindLiveRuntimeOrSkip() throws {
        if NvBoxShape.isAvailable { return }
        guard let path = ProcessInfo.processInfo.environment["NV_RUNTIME_LIB"], !path.isEmpty else {
            throw XCTSkip("NV_RUNTIME_LIB unset: build `nativeview-runtime-cdylib` and export NV_RUNTIME_LIB")
        }
        guard let lib = dlopen(path, RTLD_NOW | RTLD_LOCAL) else {
            let reason = dlerror().map { String(cString: $0) } ?? "unknown"
            XCTFail("dlopen(\(path)) failed: \(reason)")
            return
        }
        XCTAssertTrue(NvBoxShape.bind(libraryHandle: lib), "libnv_runtime exports nv_box_shape_* symbols")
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
        // CGImage origin is bottom-left in CGContext; shift so top-left (x, y) lands at (0, 0).
        ctx.draw(image, in: CGRect(x: -x, y: -(image.height - 1 - y), width: image.width, height: image.height))
        return (pixel[0], pixel[1], pixel[2], pixel[3])
    }

    @MainActor
    func testCheckBadge180CutoutRendersCutoutBorderShadowOutlineAndClipsChildren() throws {
        try bindLiveRuntimeOrSkip()
        let r: Float = 16.0
        let c = CGFloat(r * Float(2.0).squareRoot())
        let shapeBytes = makeCheckBadge180Bytes(radius: r)
        let shadowsBytes = NvBoxShadowsView.encode([
            NvBoxShadow(offsetX: 0, offsetY: 12, blurRadius: 4, spreadRadius: 0, color: Rgba(r: 0, g: 0, b: 0, a: 200), inset: false),
            NvBoxShadow(offsetX: 0, offsetY: 0, blurRadius: 4, spreadRadius: 1, color: Rgba(r: 255, g: 255, b: 255, a: 140), inset: true),
        ])

        let mock = MockRuntime.shared
        mock.reset()
        let root = mock.scene.node(rect: CGRect(x: 0, y: 0, width: 300, height: 180))
        let card = mock.scene.node(parent: root, rect: CGRect(x: 30, y: 20, width: 240, height: 120))
        // Child deliberately spans the entire card including the top-left cutout to prove `clipsChildren` clips to `innerPath`.
        let child = mock.scene.node(parent: card, rect: CGRect(x: 30, y: 20, width: 240, height: 120))
        mock.scene.setChildren(root, [card])
        mock.scene.setChildren(card, [child])

        mock.resources[10] = shapeBytes
        mock.resourceKinds[10] = NvBoxShape.resourceKind.value
        mock.resources[11] = shadowsBytes
        mock.resourceKinds[11] = NvBoxShadowsView.resourceKind.value

        mock.scene.visual(card) { row in
            SceneBuilder.put(&row, NvTables.Visual.background, SceneBuilder.rgba(30, 120, 240))
            SceneBuilder.put(&row, NvTables.Visual.borderColor, SceneBuilder.rgba(255, 30, 30))
            SceneBuilder.put(&row, NvTables.Visual.borderWidth, Float(4.0))
            SceneBuilder.put(&row, NvTables.Visual.borderShape, UInt32(10))
            SceneBuilder.put(&row, NvTables.Visual.boxShadows, UInt32(11))
            SceneBuilder.put(&row, NvTables.Visual.overflowX, NvOverflow.hidden.rawValue)
            SceneBuilder.put(&row, NvTables.Visual.overflowY, NvOverflow.hidden.rawValue)
            SceneBuilder.put(&row, NvTables.Visual.outlineColor, SceneBuilder.rgba(20, 210, 60))
            SceneBuilder.put(&row, NvTables.Visual.outlineWidth, Float(3.0))
            SceneBuilder.put(&row, NvTables.Visual.outlineOffset, Float(5.0))
        }
        mock.scene.visual(child) { row in
            SceneBuilder.put(&row, NvTables.Visual.background, SceneBuilder.rgba(30, 120, 240))
        }

        let session = try NvRuntimeSession(api: MockRuntime.api, size: CGSize(width: 300, height: 180))
        let store = NvSceneStore(session: session)
        store.sync()

        // 1. Hit-testing: cutout misses, card body hits.
        let hitResults = store.withTables { t -> (Bool, Bool, Bool) in
            guard let cardIdx = t.scene.index(of: card) else { return (true, false, true) }
            return (
                store.nodeShapeContains(t, cardIdx, at: CGPoint(x: 30 + c, y: 20 + c)),
                store.nodeShapeContains(t, cardIdx, at: CGPoint(x: 30 + 140, y: 20 + 60)),
                store.nodeShapeContains(t, cardIdx, at: CGPoint(x: 30 + 239, y: 20 + 119))
            )
        }
        XCTAssertEqual(hitResults?.0, false, "center of 180° badge cutout must miss card")
        XCTAssertEqual(hitResults?.1, true, "interior of card must hit")
        XCTAssertEqual(hitResults?.2, false, "rounded bottom-right corner outside arc must miss")

        // 2. Render to real bitmap via SwiftUI ImageRenderer and verify pixels.
        let canvas = Canvas { ctx, _ in
            NvSceneRenderer.draw(store: store, into: &ctx, displayScale: 1)
        }.frame(width: 300, height: 180)
        let renderer = ImageRenderer(content: canvas)
        renderer.scale = 1
        let cgImage: CGImage = try XCTUnwrap(renderer.cgImage, "SwiftUI ImageRenderer produced CGImage")

        // Inside top-left 180° cutout (30 + 6, 20 + 6): background, border, and child are all excluded.
        let cutoutPx = rgbaPixel(in: cgImage, x: 36, y: 26)
        XCTAssertLessThan(cutoutPx.a, 40, "cutout interior should stay clear of card fill/border/child, got \(cutoutPx)")

        // Center of card (30 + 140, 20 + 60): blue fill.
        let centerPx = rgbaPixel(in: cgImage, x: 170, y: 80)
        XCTAssertGreaterThan(centerPx.b, 180, "card interior must render blue fill, got \(centerPx)")
        XCTAssertEqual(centerPx.a, 255)

        // Inner border along top edge (x = 150, y = 21 — inside 4px border band): red border.
        let borderPx = rgbaPixel(in: cgImage, x: 150, y: 21)
        XCTAssertGreaterThan(borderPx.r, 180, "top edge must render red inner border, got \(borderPx)")
        XCTAssertLessThan(borderPx.b, 80, "top border must not be overwritten by blue child, got \(borderPx)")

        // Focus outline above top edge (y = 20 - 5 - 1.5 ≈ 13..14, x = 150): green outline.
        let outlinePx = rgbaPixel(in: cgImage, x: 150, y: 13)
        XCTAssertGreaterThan(outlinePx.g, 140, "focus outline above card must render green, got \(outlinePx)")

        // Outer drop shadow below bottom edge (card bottom = 140, offsetY = 12 -> y = 149, x = 150).
        let shadowPx = rgbaPixel(in: cgImage, x: 150, y: 149)
        XCTAssertGreaterThan(shadowPx.a, 40, "outer drop shadow must render below card, got \(shadowPx)")
    }

    func testCollapsedBorderInnerPathIsEmptyNotOuterPath() throws {
        try bindLiveRuntimeOrSkip()
        let capsule: [UInt8] = [3, 0, 0, 0] // TAG_CAPSULE
        let rect = CGRect(x: 10, y: 10, width: 40, height: 20)
        try capsule.withUnsafeBytes { raw in
            let outer = try XCTUnwrap(NvShapePaint.boxShapePath(raw, in: rect, inset: 0))
            // A 4px border leaves a 32x12 padding capsule.
            let inner = NvShapePaint.boxShapeInnerPath(raw, outer: outer, in: rect, borderWidth: 4)
            XCTAssertEqual(inner.boundingRect.width, 32, accuracy: 0.01)
            XCTAssertEqual(inner.boundingRect.height, 12, accuracy: 0.01)
            // A 12px border collapses the 20px-tall capsule: children clip to nothing.
            XCTAssertTrue(NvShapePaint.boxShapeInnerPath(raw, outer: outer, in: rect, borderWidth: 12).isEmpty)
            // No border: the padding box is the border box.
            XCTAssertEqual(NvShapePaint.boxShapeInnerPath(raw, outer: outer, in: rect, borderWidth: 0), outer)
        }
    }

    func testScrollTargetHitTestingRespectsConcaveBorderShapeCutout() throws {
        try bindLiveRuntimeOrSkip()
        let r: Float = 16.0
        let c = CGFloat(r * Float(2.0).squareRoot())
        let shapeBytes = makeCheckBadge180Bytes(radius: r)

        let mock = MockRuntime.shared
        mock.reset()
        let root = mock.scene.node(rect: CGRect(x: 0, y: 0, width: 300, height: 200))
        let scroller = mock.scene.node(parent: root, rect: CGRect(x: 20, y: 20, width: 240, height: 120))
        mock.scene.setChildren(root, [scroller])
        mock.resources[20] = shapeBytes
        mock.resourceKinds[20] = NvBoxShape.resourceKind.value
        mock.scene.visual(scroller) { row in
            SceneBuilder.put(&row, NvTables.Visual.borderShape, UInt32(20))
        }
        mock.scene.sparse(NvTables.Scroll.key, words: NvTables.Scroll.words, defaults: NvTables.Scroll.defaults, scroller, primary: true)

        let session = try NvRuntimeSession(api: MockRuntime.api, size: CGSize(width: 300, height: 200))
        let store = NvSceneStore(session: session)
        store.sync()

        XCTAssertNil(store.scrollTarget(at: CGPoint(x: 20 + c, y: 20 + c)), "cutout center must not hit scroll container")
        XCTAssertEqual(store.scrollTarget(at: CGPoint(x: 20 + 140, y: 20 + 60)), scroller, "card interior must hit scroll container")
    }

    @MainActor
    func testLinearGradientFillOnBorderShapeRespectsCutout() throws {
        try bindLiveRuntimeOrSkip()
        let shapeBytes = makeCheckBadge180Bytes(radius: 16.0)
        // Encode a 90deg left-to-right linear gradient from red (left) to green (right).
        var gradBytes: [UInt8] = []
        func putU32(_ v: UInt32) {
            gradBytes.append(UInt8(v & 0xFF)); gradBytes.append(UInt8((v >> 8) & 0xFF))
            gradBytes.append(UInt8((v >> 16) & 0xFF)); gradBytes.append(UInt8((v >> 24) & 0xFF))
        }
        putU32(1) // linear tag
        putU32(Float(90.0).bitPattern)
        putU32(2) // 2 stops
        putU32(Float(0.0).bitPattern); putU32(SceneBuilder.rgba(255, 0, 0))
        putU32(Float(1.0).bitPattern); putU32(SceneBuilder.rgba(0, 255, 0))

        let mock = MockRuntime.shared
        mock.reset()
        let root = mock.scene.node(rect: CGRect(x: 0, y: 0, width: 260, height: 140))
        let card = mock.scene.node(parent: root, rect: CGRect(x: 10, y: 10, width: 240, height: 120))
        mock.scene.setChildren(root, [card])
        mock.resources[30] = shapeBytes
        mock.resourceKinds[30] = NvBoxShape.resourceKind.value
        mock.resources[31] = gradBytes
        mock.resourceKinds[31] = NvBackgroundFillView.resourceKind.value
        mock.scene.visual(card) { row in
            SceneBuilder.put(&row, NvTables.Visual.borderShape, UInt32(30))
            SceneBuilder.put(&row, NvTables.Visual.backgroundFill, UInt32(31))
        }

        let session = try NvRuntimeSession(api: MockRuntime.api, size: CGSize(width: 260, height: 140))
        let store = NvSceneStore(session: session)
        store.sync()

        let canvas = Canvas { ctx, _ in
            NvSceneRenderer.draw(store: store, into: &ctx, displayScale: 1)
        }.frame(width: 260, height: 140)
        let renderer = ImageRenderer(content: canvas)
        renderer.scale = 1
        let cgImage: CGImage = try XCTUnwrap(renderer.cgImage)

        let cutout = rgbaPixel(in: cgImage, x: 16, y: 16)
        XCTAssertLessThan(cutout.a, 20, "cutout must stay transparent under gradient fill, got \(cutout)")
        let leftPx = rgbaPixel(in: cgImage, x: 25, y: 100)
        let rightPx = rgbaPixel(in: cgImage, x: 230, y: 60)
        XCTAssertGreaterThan(leftPx.r, leftPx.g, "left side of 90deg gradient must be red-dominant, got \(leftPx)")
        XCTAssertGreaterThan(rightPx.g, rightPx.r, "right side of 90deg gradient must be green-dominant, got \(rightPx)")
    }

    @MainActor
    func testScalarContinuousRadiusPaintsOuterAndInsetBoxShadowsAndCustomDash() throws {
        let shadowsBytes = NvBoxShadowsView.encode([
            NvBoxShadow(offsetX: 0, offsetY: 12, blurRadius: 4, spreadRadius: 0, color: Rgba(r: 0, g: 0, b: 0, a: 220), inset: false),
            NvBoxShadow(offsetX: 0, offsetY: 6, blurRadius: 0, spreadRadius: 2, color: Rgba(r: 255, g: 0, b: 0, a: 255), inset: true),
        ])
        var dashBytes: [UInt8] = []
        func putU32(_ v: UInt32) {
            dashBytes.append(UInt8(v & 0xFF)); dashBytes.append(UInt8((v >> 8) & 0xFF))
            dashBytes.append(UInt8((v >> 16) & 0xFF)); dashBytes.append(UInt8((v >> 24) & 0xFF))
        }
        putU32(0) // dash-only flags
        putU32(Float(12).bitPattern)
        putU32(Float(8).bitPattern)
        putU32(nvStrokeCapRound | (nvDashAlignEven << nvBoxBordersDashAlignShift))

        let mock = MockRuntime.shared
        mock.reset()
        let root = mock.scene.node(rect: CGRect(x: 0, y: 0, width: 200, height: 160))
        let card = mock.scene.node(parent: root, rect: CGRect(x: 30, y: 20, width: 140, height: 100))
        mock.scene.setChildren(root, [card])
        mock.resources[40] = shadowsBytes
        mock.resourceKinds[40] = NvBoxShadowsView.resourceKind.value
        mock.resources[41] = dashBytes
        mock.resourceKinds[41] = NvBoxBordersView.resourceKind.value
        mock.scene.visual(root) { SceneBuilder.put(&$0, NvTables.Visual.background, SceneBuilder.rgba(255, 255, 255)) }
        mock.scene.visual(card) { row in
            SceneBuilder.put(&row, NvTables.Visual.background, SceneBuilder.rgba(240, 240, 245))
            SceneBuilder.put(&row, NvTables.Visual.borderRadius, Float(24.0))
            SceneBuilder.put(&row, NvTables.Visual.cornerCurve, NvCornerCurve.continuous.rawValue)
            SceneBuilder.put(&row, NvTables.Visual.borderWidth, Float(4.0))
            SceneBuilder.put(&row, NvTables.Visual.borderColor, SceneBuilder.rgba(0, 90, 220))
            SceneBuilder.put(&row, NvTables.Visual.borderStyle, NvBorderStyle.dashed.rawValue)
            SceneBuilder.put(&row, NvTables.Visual.boxBorders, UInt32(41))
            SceneBuilder.put(&row, NvTables.Visual.boxShadows, UInt32(40))
        }

        let session = try NvRuntimeSession(api: MockRuntime.api, size: CGSize(width: 200, height: 160))
        let store = NvSceneStore(session: session)
        store.sync()

        let canvas = Canvas { ctx, _ in
            NvSceneRenderer.draw(store: store, into: &ctx, displayScale: 1)
        }.frame(width: 200, height: 160)
        let renderer = ImageRenderer(content: canvas)
        renderer.scale = 1
        let cgImage: CGImage = try XCTUnwrap(renderer.cgImage)

        // Outer drop shadow below bottom edge (card bottom = 120, offsetY = 12 -> y = 128).
        let outerPx = rgbaPixel(in: cgImage, x: 100, y: 128)
        XCTAssertLessThan(outerPx.r, 200, "scalar continuous rrect must paint outer shadow below card, got \(outerPx)")

        // Inset red shadow band inside top padding edge (card top = 20, border = 4, offsetY = 6 + spread 2 -> y = 26).
        let insetPx = rgbaPixel(in: cgImage, x: 100, y: 26)
        XCTAssertGreaterThan(insetPx.r, 200, "scalar continuous rrect must paint inset shadow inside top padding box, got \(insetPx)")
        XCTAssertLessThan(insetPx.g, 60, "inset shadow must be red, got \(insetPx)")
    }

    private func makeStarPathBytes(nonZero: Bool) -> [UInt8] {
        var out: [UInt8] = []
        func putU32(_ v: UInt32) {
            out.append(UInt8(v & 0xFF)); out.append(UInt8((v >> 8) & 0xFF))
            out.append(UInt8((v >> 16) & 0xFF)); out.append(UInt8((v >> 24) & 0xFF))
        }
        func putF32(_ f: Float) { putU32(f.bitPattern) }
        putU32(nonZero ? NvBoxShape.tagPathNonZero : 7)
        putU32(6)
        let pts: [(Float, Float)] = [(50, 0), (80, 100), (0, 38), (100, 38), (20, 100)]
        for (idx, pt) in pts.enumerated() {
            putU32(idx == 0 ? 0 : 1)
            putF32(0); putF32(pt.0)
            putF32(0); putF32(pt.1)
        }
        putU32(4) // CMD_CLOSE
        return out
    }

    @MainActor
    func testSvgPathEvenOddVsNonZeroOverflowClipBackdropAndOverlayChildren() throws {
        try bindLiveRuntimeOrSkip()
        let nzBytes = makeStarPathBytes(nonZero: true)
        let eoBytes = makeStarPathBytes(nonZero: false)

        // 1. Overflow child clip (`borderShape` + `overflow: hidden`) honors EvenOdd vs NonZero.
        let mock = MockRuntime.shared
        mock.reset()
        let root = mock.scene.node(rect: CGRect(x: 0, y: 0, width: 220, height: 120))
        let nzBox = mock.scene.node(parent: root, rect: CGRect(x: 10, y: 10, width: 100, height: 100))
        let nzChild = mock.scene.node(parent: nzBox, rect: CGRect(x: 10, y: 10, width: 100, height: 100))
        let eoBox = mock.scene.node(parent: root, rect: CGRect(x: 110, y: 10, width: 100, height: 100))
        let eoChild = mock.scene.node(parent: eoBox, rect: CGRect(x: 110, y: 10, width: 100, height: 100))
        mock.scene.setChildren(root, [nzBox, eoBox])
        mock.scene.setChildren(nzBox, [nzChild])
        mock.scene.setChildren(eoBox, [eoChild])
        mock.resources[50] = nzBytes; mock.resourceKinds[50] = NvBoxShape.resourceKind.value
        mock.resources[51] = eoBytes; mock.resourceKinds[51] = NvBoxShape.resourceKind.value
        mock.scene.visual(nzBox) { row in
            SceneBuilder.put(&row, NvTables.Visual.borderShape, UInt32(50))
            SceneBuilder.put(&row, NvTables.Visual.overflowX, NvOverflow.hidden.rawValue)
            SceneBuilder.put(&row, NvTables.Visual.overflowY, NvOverflow.hidden.rawValue)
        }
        mock.scene.visual(nzChild) { SceneBuilder.put(&$0, NvTables.Visual.background, SceneBuilder.rgba(255, 0, 0)) }
        mock.scene.visual(eoBox) { row in
            SceneBuilder.put(&row, NvTables.Visual.borderShape, UInt32(51))
            SceneBuilder.put(&row, NvTables.Visual.overflowX, NvOverflow.hidden.rawValue)
            SceneBuilder.put(&row, NvTables.Visual.overflowY, NvOverflow.hidden.rawValue)
        }
        mock.scene.visual(eoChild) { SceneBuilder.put(&$0, NvTables.Visual.background, SceneBuilder.rgba(0, 0, 255)) }

        let session = try NvRuntimeSession(api: MockRuntime.api, size: CGSize(width: 220, height: 120))
        let store = NvSceneStore(session: session)
        store.sync()

        let canvas = Canvas { ctx, _ in NvSceneRenderer.draw(store: store, into: &ctx, displayScale: 1) }
            .frame(width: 220, height: 120)
        let renderer = ImageRenderer(content: canvas)
        renderer.scale = 1
        let cgImage: CGImage = try XCTUnwrap(renderer.cgImage)

        // Center (50, 52) is winding 2: painted for NonZero, transparent hole for EvenOdd.
        let nzCenter = rgbaPixel(in: cgImage, x: 60, y: 62)
        let eoCenter = rgbaPixel(in: cgImage, x: 160, y: 62)
        let eoArm = rgbaPixel(in: cgImage, x: 160, y: 30)
        XCTAssertGreaterThan(nzCenter.r, 200, "NonZero overflow clip must keep star center filled, got \(nzCenter)")
        XCTAssertLessThan(eoCenter.a, 20, "EvenOdd overflow clip must leave star center hollow, got \(eoCenter)")
        XCTAssertGreaterThan(eoArm.b, 200, "EvenOdd overflow clip must fill star arm, got \(eoArm)")

        // 2. `drawOverlayChildren` honors `clip-path` and EvenOdd fill rule.
        mock.reset()
        let oRoot = mock.scene.node(rect: CGRect(x: 0, y: 0, width: 100, height: 100))
        let oHost = mock.scene.node(parent: oRoot, rect: CGRect(x: 0, y: 0, width: 100, height: 100))
        let oChild = mock.scene.node(parent: oHost, rect: CGRect(x: 0, y: 0, width: 100, height: 100))
        mock.scene.setChildren(oRoot, [oHost])
        mock.scene.setChildren(oHost, [oChild])
        mock.resources[52] = eoBytes; mock.resourceKinds[52] = NvBoxShape.resourceKind.value
        mock.scene.visual(oHost) { SceneBuilder.put(&$0, NvTables.Visual.clipPath, UInt32(52)) }
        mock.scene.visual(oChild) { SceneBuilder.put(&$0, NvTables.Visual.background, SceneBuilder.rgba(0, 200, 0)) }
        let oSession = try NvRuntimeSession(api: MockRuntime.api, size: CGSize(width: 100, height: 100))
        let oStore = NvSceneStore(session: oSession)
        oStore.sync()
        let oCanvas = Canvas { ctx, _ in
            NvSceneRenderer.drawOverlayChildren(of: oHost, store: oStore, displayScale: 1, into: &ctx)
        }.frame(width: 100, height: 100)
        let oRenderer = ImageRenderer(content: oCanvas)
        oRenderer.scale = 1
        let oImage: CGImage = try XCTUnwrap(oRenderer.cgImage)
        XCTAssertLessThan(rgbaPixel(in: oImage, x: 50, y: 52).a, 20, "drawOverlayChildren must honor EvenOdd clip-path center hole")
        XCTAssertLessThan(rgbaPixel(in: oImage, x: 5, y: 5).a, 20, "drawOverlayChildren must clip outside star")
        XCTAssertGreaterThan(rgbaPixel(in: oImage, x: 50, y: 20).g, 180, "drawOverlayChildren must paint inside star arm")
    }
}
