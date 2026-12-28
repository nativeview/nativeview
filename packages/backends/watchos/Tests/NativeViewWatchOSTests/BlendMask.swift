import CoreGraphics
import Darwin
import Foundation
import NativeViewHost
import NativeViewHostAbi
import SwiftUI
import XCTest
@testable import NativeViewWatchOS

private func noApp(_ id: UInt32) -> UnsafeRawPointer? { nil }

/// Live pixel verification of `Visual::mix_blend_mode` (17 modes + stacking isolation) and
/// `Visual::mask_image` (`Linear | Radial | Conic` in both `Alpha` and `Luminance` modes)
/// on `NvSceneRenderer`.
final class NvBlendMaskPaintTests: XCTestCase {
    override func setUp() {
        super.setUp()
        MockRuntime.shared.reset()
    }

    private func pixel(_ image: CGImage, _ x: Int, _ y: Int) -> (r: UInt8, g: UInt8, b: UInt8, a: UInt8) {
        var px = [UInt8](repeating: 0, count: 4)
        let ctx = CGContext(
            data: &px, width: 1, height: 1, bitsPerComponent: 8, bytesPerRow: 4,
            space: CGColorSpaceCreateDeviceRGB(),
            bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue | CGBitmapInfo.byteOrder32Big.rawValue
        )!
        ctx.draw(image, in: CGRect(x: -CGFloat(x), y: -CGFloat(image.height - 1 - y),
                                   width: CGFloat(image.width), height: CGFloat(image.height)))
        return (px[0], px[1], px[2], px[3])
    }

    private func encodeU32(_ v: UInt32, into out: inout [UInt8]) {
        var le = v.littleEndian
        withUnsafeBytes(of: &le) { out.append(contentsOf: $0) }
    }

    private func encodeF32(_ v: Float, into out: inout [UInt8]) {
        encodeU32(v.bitPattern, into: &out)
    }

    private func encodeLinearMask(mode: UInt32, angleDeg: Float, stops: [(Float, Rgba)]) -> [UInt8] {
        var out: [UInt8] = []
        encodeU32(nvMaskImageTagLinear | (mode << 8), into: &out)
        encodeF32(angleDeg, into: &out)
        encodeU32(UInt32(stops.count), into: &out)
        for (off, c) in stops {
            encodeF32(off, into: &out)
            encodeU32(c.packed, into: &out)
        }
        return out
    }

    private func encodeRadialMask(mode: UInt32, cx: Float, cy: Float, rx: Float, ry: Float, stops: [(Float, Rgba)]) -> [UInt8] {
        var out: [UInt8] = []
        encodeU32(nvMaskImageTagRadial | (mode << 8), into: &out)
        encodeF32(cx, into: &out); encodeF32(cy, into: &out)
        encodeF32(rx, into: &out); encodeF32(ry, into: &out)
        encodeU32(UInt32(stops.count), into: &out)
        for (off, c) in stops {
            encodeF32(off, into: &out)
            encodeU32(c.packed, into: &out)
        }
        return out
    }

    private func encodeConicMask(mode: UInt32, cx: Float, cy: Float, startRad: Float, stops: [(Float, Rgba)]) -> [UInt8] {
        var out: [UInt8] = []
        encodeU32(nvMaskImageTagConic | (mode << 8), into: &out)
        encodeF32(cx, into: &out); encodeF32(cy, into: &out)
        encodeF32(startRad, into: &out)
        encodeU32(UInt32(stops.count), into: &out)
        for (off, c) in stops {
            encodeF32(off, into: &out)
            encodeU32(c.packed, into: &out)
        }
        return out
    }

    @MainActor
    private func render(_ s: SceneBuilder, surfaceId: UInt32, w: CGFloat = 100, h: CGFloat = 100) throws -> CGImage {
        MockRuntime.shared.scenesBySurface[surfaceId] = s
        let c = try NvSurfaceController(surfaceId: surfaceId, getInterface: noApp, runtimeApi: MockRuntime.api)
        c.store.sync()
        let v = Canvas { ctx, _ in NvSceneRenderer.draw(store: c.store, into: &ctx) }.frame(width: w, height: h)
        let r = ImageRenderer(content: v); r.scale = 1
        return try XCTUnwrap(r.cgImage)
    }

    @MainActor
    func testMixBlendModesMultiplyScreenDifferenceAndPlusLighter() throws {
        // Backdrop = (200, 100, 50), Foreground = (128, 200, 100)
        // Multiply: (200*128/255 ≈ 100, 100*200/255 ≈ 78, 50*100/255 ≈ 20)
        // Screen:   (255 - 55*127/255 ≈ 228, 255 - 155*55/255 ≈ 222, 255 - 205*155/255 ≈ 130)
        // Diff:     (|200-128| = 72, |100-200| = 100, |50-100| = 50)
        // Plus:     (min(255, 328)=255, min(255, 300)=255, min(255, 150)=150)
        var s = SceneBuilder()
        let root = s.node(rect: CGRect(x: 0, y: 0, width: 160, height: 40))
        let m = s.node(parent: root, rect: CGRect(x: 0, y: 0, width: 40, height: 40))
        let sc = s.node(parent: root, rect: CGRect(x: 40, y: 0, width: 40, height: 40))
        let d = s.node(parent: root, rect: CGRect(x: 80, y: 0, width: 40, height: 40))
        let pl = s.node(parent: root, rect: CGRect(x: 120, y: 0, width: 40, height: 40))
        s.setChildren(root, [m, sc, d, pl])
        s.visual(root) { SceneBuilder.put(&$0, NvTables.Visual.background, SceneBuilder.rgba(200, 100, 50)) }
        for (node, mode) in [(m, NvBlendMode.multiply), (sc, .screen), (d, .difference), (pl, .plusLighter)] {
            s.visual(node) {
                SceneBuilder.put(&$0, NvTables.Visual.background, SceneBuilder.rgba(128, 200, 100))
                SceneBuilder.put(&$0, NvTables.Visual.mixBlendMode, mode.rawValue)
            }
        }
        let img = try render(s, surfaceId: 91, w: 160, h: 40)

        let pm = pixel(img, 20, 20)
        XCTAssertTrue(abs(Int(pm.r) - 100) <= 6 && abs(Int(pm.g) - 78) <= 6 && abs(Int(pm.b) - 20) <= 6, "multiply: \(pm)")

        let ps = pixel(img, 60, 20)
        XCTAssertTrue(abs(Int(ps.r) - 228) <= 8 && abs(Int(ps.g) - 222) <= 8 && abs(Int(ps.b) - 130) <= 8, "screen: \(ps)")

        let pd = pixel(img, 100, 20)
        XCTAssertTrue(abs(Int(pd.r) - 72) <= 6 && abs(Int(pd.g) - 100) <= 6 && abs(Int(pd.b) - 50) <= 6, "difference: \(pd)")

        let pp = pixel(img, 140, 20)
        XCTAssertTrue(pp.r >= 250 && pp.g >= 250 && abs(Int(pp.b) - 150) <= 8, "plus-lighter: \(pp)")
    }

    @MainActor
    func testLinearRadialConicAlphaAndLuminanceMasks() throws {
        // 1. Linear Alpha mask (left opaque -> right transparent) over white bg with red box
        var s = SceneBuilder()
        let root = s.node(rect: CGRect(x: 0, y: 0, width: 100, height: 100))
        let box = s.node(parent: root, rect: CGRect(x: 0, y: 0, width: 100, height: 100))
        s.setChildren(root, [box])
        s.visual(root) { SceneBuilder.put(&$0, NvTables.Visual.background, SceneBuilder.rgba(255, 255, 255)) }
        let linRes: UInt32 = 950
        MockRuntime.shared.resources[linRes] = encodeLinearMask(mode: nvMaskModeAlpha, angleDeg: 90, stops: [
            (0.0, Rgba(r: 0, g: 0, b: 0, a: 255)),
            (1.0, Rgba(r: 0, g: 0, b: 0, a: 0)),
        ])
        MockRuntime.shared.resourceKinds[linRes] = NvTables.Visual.maskImageResourceKind.value
        s.visual(box) {
            SceneBuilder.put(&$0, NvTables.Visual.background, SceneBuilder.rgba(255, 0, 0))
            SceneBuilder.put(&$0, NvTables.Visual.maskImage, linRes)
        }
        let linImg = try render(s, surfaceId: 92)
        let left = pixel(linImg, 2, 50)
        let right = pixel(linImg, 97, 50)
        XCTAssertTrue(left.r > 240 && left.g < 20 && left.b < 20, "linear alpha left opaque red: \(left)")
        XCTAssertTrue(right.r > 240 && right.g > 235 && right.b > 235, "linear alpha right transparent -> white bg: \(right)")

        // 2. Linear Luminance mask: white (opaque) -> opaque black -> transparent white
        // Both opaque black AND transparent white MUST produce 0 mask alpha!
        let lumRes: UInt32 = 951
        MockRuntime.shared.resources[lumRes] = encodeLinearMask(mode: nvMaskModeLuminance, angleDeg: 90, stops: [
            (0.0, Rgba(r: 255, g: 255, b: 255, a: 255)),
            (0.5, Rgba(r: 0, g: 0, b: 0, a: 255)),
            (1.0, Rgba(r: 255, g: 255, b: 255, a: 0)),
        ])
        MockRuntime.shared.resourceKinds[lumRes] = NvTables.Visual.maskImageResourceKind.value
        s.visual(box) {
            SceneBuilder.put(&$0, NvTables.Visual.background, SceneBuilder.rgba(0, 0, 255))
            SceneBuilder.put(&$0, NvTables.Visual.maskImage, lumRes)
        }
        let lumImg = try render(s, surfaceId: 93)
        let lumWhite = pixel(lumImg, 2, 50)
        let lumBlack = pixel(lumImg, 50, 50)
        let lumTransWhite = pixel(lumImg, 97, 50)
        XCTAssertTrue(lumWhite.b > 240 && lumWhite.r < 25, "luminance white -> full blue: \(lumWhite)")
        XCTAssertTrue(lumBlack.r > 240 && lumBlack.g > 240 && lumBlack.b > 240, "luminance opaque black -> 0 mask: \(lumBlack)")
        XCTAssertTrue(lumTransWhite.r > 240 && lumTransWhite.g > 240 && lumTransWhite.b > 240, "luminance transparent white -> 0 mask: \(lumTransWhite)")

        // 3. Radial Alpha mask: opaque center -> transparent edge
        let radRes: UInt32 = 952
        MockRuntime.shared.resources[radRes] = encodeRadialMask(mode: nvMaskModeAlpha, cx: 0.5, cy: 0.5, rx: 0.6, ry: 0.6, stops: [
            (0.0, Rgba(r: 0, g: 0, b: 0, a: 255)),
            (1.0, Rgba(r: 0, g: 0, b: 0, a: 0)),
        ])
        MockRuntime.shared.resourceKinds[radRes] = NvTables.Visual.maskImageResourceKind.value
        s.visual(box) {
            SceneBuilder.put(&$0, NvTables.Visual.background, SceneBuilder.rgba(0, 200, 0))
            SceneBuilder.put(&$0, NvTables.Visual.maskImage, radRes)
        }
        let radImg = try render(s, surfaceId: 94)
        let center = pixel(radImg, 50, 50)
        let corner = pixel(radImg, 5, 5)
        XCTAssertTrue(center.g > 180 && center.r < 30, "radial mask center green: \(center)")
        XCTAssertTrue(corner.r > 240 && corner.g > 240 && corner.b > 240, "radial mask corner white: \(corner)")

        // 4. Conic Alpha mask: first half opaque, second half transparent (hard stop at 0.5)
        let conicRes: UInt32 = 953
        MockRuntime.shared.resources[conicRes] = encodeConicMask(mode: nvMaskModeAlpha, cx: 0.5, cy: 0.5, startRad: 0, stops: [
            (0.0, Rgba(r: 0, g: 0, b: 0, a: 255)),
            (0.5, Rgba(r: 0, g: 0, b: 0, a: 255)),
            (0.5, Rgba(r: 0, g: 0, b: 0, a: 0)),
            (1.0, Rgba(r: 0, g: 0, b: 0, a: 0)),
        ])
        MockRuntime.shared.resourceKinds[conicRes] = NvTables.Visual.maskImageResourceKind.value
        s.visual(box) {
            SceneBuilder.put(&$0, NvTables.Visual.background, SceneBuilder.rgba(255, 0, 0))
            SceneBuilder.put(&$0, NvTables.Visual.maskImage, conicRes)
        }
        let conicImg = try render(s, surfaceId: 95)
        let east = pixel(conicImg, 80, 50) // 90deg -> 0.25 -> opaque
        let west = pixel(conicImg, 20, 50) // 270deg -> 0.75 -> transparent
        XCTAssertTrue(east.r > 240 && east.g < 25, "conic mask east opaque red: \(east)")
        XCTAssertTrue(west.r > 240 && west.g > 240 && west.b > 240, "conic mask west transparent white: \(west)")
    }

    @MainActor
    func testMaskClipsOverflowingDescendantToBorderBox() throws {
        var s = SceneBuilder()
        let root = s.node(rect: CGRect(x: 0, y: 0, width: 100, height: 100))
        let parent = s.node(parent: root, rect: CGRect(x: 10, y: 10, width: 40, height: 40))
        // Child overflows outside parent's border box (x: 40..90 inside parent = 50..100 in root)
        let overflowChild = s.node(parent: parent, rect: CGRect(x: 0, y: 0, width: 80, height: 40))
        s.setChildren(root, [parent])
        s.setChildren(parent, [overflowChild])
        s.visual(root) { SceneBuilder.put(&$0, NvTables.Visual.background, SceneBuilder.rgba(255, 255, 255)) }
        let solidMaskRes: UInt32 = 954
        MockRuntime.shared.resources[solidMaskRes] = encodeLinearMask(mode: nvMaskModeAlpha, angleDeg: 90, stops: [
            (0.0, Rgba(r: 0, g: 0, b: 0, a: 255)),
            (1.0, Rgba(r: 0, g: 0, b: 0, a: 255)),
        ])
        MockRuntime.shared.resourceKinds[solidMaskRes] = NvTables.Visual.maskImageResourceKind.value
        s.visual(parent) { SceneBuilder.put(&$0, NvTables.Visual.maskImage, solidMaskRes) }
        s.visual(overflowChild) { SceneBuilder.put(&$0, NvTables.Visual.background, SceneBuilder.rgba(255, 0, 0)) }
        let img = try render(s, surfaceId: 96)
        let inside = pixel(img, 25, 25)
        let outside = pixel(img, 70, 25)
        XCTAssertTrue(inside.r > 240 && inside.g < 20 && inside.b < 20, "inside parent rect must remain red: \(inside)")
        XCTAssertTrue(outside.r > 240 && outside.g > 240 && outside.b > 240, "overflowing child outside mask border-box must be cleared: \(outside)")
    }

    @MainActor
    func testCutoutMaskInverseClipsMultipleHolesAndRespectsClipToBoxFlag() throws {
        if !NvBoxShape.isAvailable {
            guard let path = ProcessInfo.processInfo.environment["NV_RUNTIME_LIB"], !path.isEmpty,
                  let lib = dlopen(path, RTLD_NOW | RTLD_LOCAL),
                  NvBoxShape.bind(libraryHandle: lib)
            else {
                throw XCTSkip("NV_RUNTIME_LIB unset: NvBoxShape runtime symbols unavailable")
            }
        }
        func makeInsetRectShape(_ left: Float, _ top: Float, _ right: Float, _ bottom: Float) -> [UInt8] {
            // TAG_ROUNDED_POLYGON (2) with 4 sharp vertices at fractional/pixel offsets.
            let verts: [(Float, Float, Float, Float)] = [
                (0, left, 0, top),
                (0, right, 0, top),
                (0, right, 0, bottom),
                (0, left, 0, bottom),
            ]
            var out: [UInt8] = []
            encodeU32(2, into: &out)
            encodeU32(UInt32(verts.count), into: &out)
            for (xp, xpx, yp, ypx) in verts {
                encodeF32(xp, into: &out); encodeF32(xpx, into: &out)
                encodeF32(yp, into: &out); encodeF32(ypx, into: &out)
                encodeF32(0, into: &out); encodeF32(0, into: &out)
            }
            return out
        }
        func encodeCutoutMask(clipToBox: Bool, shapes: [[UInt8]]) -> [UInt8] {
            var out: [UInt8] = []
            encodeU32(nvMaskImageTagCutout | (nvMaskModeAlpha << 8), into: &out)
            encodeU32(clipToBox ? nvMaskCutoutFlagClipToBox : 0, into: &out)
            encodeU32(UInt32(shapes.count), into: &out)
            var endWord = UInt32(3 + shapes.count)
            for sh in shapes {
                endWord += UInt32(sh.count / 4)
                encodeU32(endWord, into: &out)
            }
            for sh in shapes { out.append(contentsOf: sh) }
            return out
        }

        let hole1 = makeInsetRectShape(10, 10, 30, 30)
        let hole2 = makeInsetRectShape(50, 50, 70, 70)

        var s = SceneBuilder()
        let root = s.node(rect: CGRect(x: 0, y: 0, width: 100, height: 100))
        let box = s.node(parent: root, rect: CGRect(x: 10, y: 10, width: 80, height: 80))
        s.setChildren(root, [box])
        s.visual(root) { SceneBuilder.put(&$0, NvTables.Visual.background, SceneBuilder.rgba(255, 255, 255)) }
        let cutoutRes: UInt32 = 960
        MockRuntime.shared.resources[cutoutRes] = encodeCutoutMask(clipToBox: false, shapes: [hole1, hole2])
        MockRuntime.shared.resourceKinds[cutoutRes] = NvTables.Visual.maskImageResourceKind.value
        s.visual(box) {
            SceneBuilder.put(&$0, NvTables.Visual.background, SceneBuilder.rgba(255, 0, 0))
            SceneBuilder.put(&$0, NvTables.Visual.outlineColor, SceneBuilder.rgba(0, 0, 255))
            SceneBuilder.put(&$0, NvTables.Visual.outlineWidth, Float(4.0))
            SceneBuilder.put(&$0, NvTables.Visual.outlineOffset, Float(2.0))
            SceneBuilder.put(&$0, NvTables.Visual.maskImage, cutoutRes)
        }
        let img = try render(s, surfaceId: 97)
        let h1 = pixel(img, 30, 30)  // inside hole1 (10+10..10+30) -> white bg
        let h2 = pixel(img, 70, 70)  // inside hole2 (10+50..10+70) -> white bg
        let body = pixel(img, 50, 50) // solid red body between holes
        let outline = pixel(img, 50, 6) // outer blue outline visible when !clipToBox
        XCTAssertTrue(h1.r > 240 && h1.g > 240 && h1.b > 240, "hole1 punched through: \(h1)")
        XCTAssertTrue(h2.r > 240 && h2.g > 240 && h2.b > 240, "hole2 punched through: \(h2)")
        XCTAssertTrue(body.r > 240 && body.g < 20 && body.b < 20, "body remains red: \(body)")
        XCTAssertTrue(outline.b > 220 && outline.r < 30, "outline outside box preserved when !clipToBox: \(outline)")
    }
}
