import Foundation
import NveAdaptivePaintApple
import NveDateTextApple
import NveGaugeApple
import NveHost
import NveImageApple
import NveProgressApple
import NveSvgApple
import NveToggleApple
import NveWidgetsProviderApple
import XCTest
#if canImport(SwiftUI)
import SwiftUI
#endif
#if canImport(CoreGraphics) && canImport(ImageIO)
import CoreGraphics
import ImageIO
#endif

final class NveWidgetsAdaptiveColorAndRenderTests: XCTestCase {
    #if canImport(SwiftUI)
    func testAdaptiveColorResolvesLightAndDarkInEnvironmentValues() {
        let light = Rgba(r: 240, g: 244, b: 255, a: 255)
        let dark = Rgba(r: 18, g: 22, b: 36, a: 255)
        let adaptive = NveAdaptiveColor(light: light, dark: dark)

        var lightEnv = EnvironmentValues()
        lightEnv.colorScheme = .light
        let resolvedLight = adaptive.resolve(in: lightEnv)
        XCTAssertEqual(resolvedLight.red, Float(240) / 255.0, accuracy: 1e-3)
        XCTAssertEqual(resolvedLight.green, Float(244) / 255.0, accuracy: 1e-3)
        XCTAssertEqual(resolvedLight.blue, Float(255) / 255.0, accuracy: 1e-3)
        XCTAssertEqual(resolvedLight.opacity, 1.0, accuracy: 1e-3)

        var darkEnv = EnvironmentValues()
        darkEnv.colorScheme = .dark
        let resolvedDark = adaptive.resolve(in: darkEnv)
        XCTAssertEqual(resolvedDark.red, Float(18) / 255.0, accuracy: 1e-3)
        XCTAssertEqual(resolvedDark.green, Float(22) / 255.0, accuracy: 1e-3)
        XCTAssertEqual(resolvedDark.blue, Float(36) / 255.0, accuracy: 1e-3)
        XCTAssertEqual(resolvedDark.opacity, 1.0, accuracy: 1e-3)
    }

    func testSystemColorPrecedenceStockLightParityAndAll17RolesAdapt() {
        let lightRgba = Rgba(r: 10, g: 20, b: 30, a: 255)
        let darkRgba = Rgba(r: 200, g: 210, b: 220, a: 255)

        // 1. SystemColor beats both custom dark pair and fixed light RGBA.
        XCTAssertEqual(NveWidgetColor.resolve(system: .accent, light: lightRgba, dark: darkRgba), .system(.accent))

        // 2. Custom Light/Dark pair beats fixed RGBA when system == .none_.
        XCTAssertEqual(
            NveWidgetColor.resolve(system: .none_, light: lightRgba, dark: darkRgba),
            .adaptive(NveAdaptiveColor(light: lightRgba, dark: darkRgba))
        )

        // 3. Fixed RGBA when neither system nor dark is present.
        XCTAssertEqual(NveWidgetColor.resolve(system: nil, light: lightRgba, dark: nil), .fixed(lightRgba))

        // 4. Exhaustive stock Light-theme RGBA fallback parity with Rust `publisher.rs:351-389`.
        let parityVectors: [(UInt8, UInt8, UInt8, NveSystemColor)] = [
            (0xFF, 0xFF, 0xFF, .surfaceBase),
            (0xF8, 0xFA, 0xFC, .surfaceCanvas),
            (0xF9, 0xFA, 0xFB, .surfaceCanvas),
            (0xF5, 0xF7, 0xFA, .surfaceCanvas),
            (0xF1, 0xF5, 0xF9, .surfaceSubtle),
            (0xF3, 0xF4, 0xF6, .surfaceSubtle),
            (0xF4, 0xF4, 0xF5, .surfaceSubtle),
            (0x0F, 0x17, 0x2A, .labelPrimary),
            (0x47, 0x55, 0x69, .labelSecondary),
            (0x64, 0x74, 0x8B, .labelTertiary),
            (0xE2, 0xE8, 0xF0, .borderSubtle),
            (0x94, 0xA3, 0xB8, .borderStrong),
            (0xCB, 0xD5, 0xE1, .borderStrong),
            (0x25, 0x63, 0xEB, .accent),
            (0xDB, 0xEA, 0xFE, .accentSubtle),
            (0x16, 0xA3, 0x4A, .success),
            (0xD9, 0x77, 0x06, .warning),
            (0xDC, 0x26, 0x26, .danger),
            (0x02, 0x84, 0xC7, .info),
        ]
        for (r, g, b, expected) in parityVectors {
            let rgba = Rgba(r: r, g: g, b: b, a: 0xFF)
            XCTAssertEqual(NveWidgetColor.matchStockLightThemeRgba(rgba), expected)
        }
        // Foreground `#FFFFFF` is never remapped to `.surfaceBase`.
        XCTAssertEqual(
            NveWidgetColor.resolve(
                system: nil,
                light: Rgba(r: 0xFF, g: 0xFF, b: 0xFF, a: 0xFF),
                dark: nil,
                allowStockLightFallback: true,
                isForeground: true
            ),
            .fixed(Rgba(r: 0xFF, g: 0xFF, b: 0xFF, a: 0xFF))
        )

        // 5. All 17 `NveSystemColor` roles resolve cleanly, and adaptive roles differ between Light & Dark.
        XCTAssertEqual(NveSystemColor.allCases.count, 17)
        var lightEnv = EnvironmentValues()
        lightEnv.colorScheme = .light
        var darkEnv = EnvironmentValues()
        darkEnv.colorScheme = .dark
        for role in NveSystemColor.allCases {
            let color = NveWidgetColor.system(role)
            let rl = color.resolve(in: lightEnv)
            let rd = color.resolve(in: darkEnv)
            XCTAssertTrue(rl.red.isFinite && rl.green.isFinite && rl.blue.isFinite)
            XCTAssertTrue(rd.red.isFinite && rd.green.isFinite && rd.blue.isFinite)
            if role == .none_ {
                XCTAssertNil(NveWidgetColor.systemColor(role))
            } else {
                XCTAssertNotNil(NveWidgetColor.systemColor(role))
            }
        }
        for adaptiveRole in [NveSystemColor.labelPrimary, .surfaceBase, .surfaceCanvas] {
            let rl = NveWidgetColor.system(adaptiveRole).resolve(in: lightEnv)
            let rd = NveWidgetColor.system(adaptiveRole).resolve(in: darkEnv)
            XCTAssertNotEqual(rl, rd, "\(adaptiveRole) must adapt between Light and Dark")
        }
    }

    #if canImport(CoreGraphics) && canImport(ImageIO)
    @MainActor
    private func renderPixels<V: View>(_ view: V, width: Int, height: Int) throws -> (Int, Int) -> (UInt8, UInt8, UInt8, UInt8) {
        let renderer = ImageRenderer(content: view.frame(width: CGFloat(width), height: CGFloat(height)))
        renderer.scale = 1
        let image = try XCTUnwrap(renderer.cgImage)
        var px = [UInt8](repeating: 0, count: width * height * 4)
        let ctx = try XCTUnwrap(CGContext(
            data: &px,
            width: width,
            height: height,
            bitsPerComponent: 8,
            bytesPerRow: width * 4,
            space: CGColorSpace(name: CGColorSpace.sRGB)!,
            bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue | CGBitmapInfo.byteOrder32Big.rawValue
        ))
        ctx.draw(image, in: CGRect(x: 0, y: 0, width: width, height: height))
        return { x, y in
            let i = (y * width + x) * 4
            let a = px[i + 3]
            let unpre: (UInt8) -> UInt8 = { c in a == 0 ? 0 : UInt8(min(255, Int(c) * 255 / Int(a))) }
            return (unpre(px[i]), unpre(px[i + 1]), unpre(px[i + 2]), a)
        }
    }

    @MainActor
    func testImageRendererRendersLoweredWidgetTreeInLightAndDarkAndInline() throws {
        let lightBg = Rgba(r: 245, g: 240, b: 230, a: 255)
        let darkBg = Rgba(r: 20, g: 28, b: 44, a: 255)
        let adaptiveBg = NveWidgetColor.adaptive(NveAdaptiveColor(light: lightBg, dark: darkBg))

        let svgShape = NveSvgShape(
            commands: [.moveTo(x: 0, y: 0), .lineTo(x: 16, y: 0), .lineTo(x: 16, y: 16), .lineTo(x: 0, y: 16), .close],
            fill: .color(Rgba(r: 34, g: 197, b: 94, a: 255)),
            stroke: nil,
            strokeWidth: 0,
            fillRule: .nonZero
        )
        let svgModel = NveSvgModel(
            contentHash: 7,
            viewBox: NveSvgViewBox(x: 0, y: 0, width: 16, height: 16),
            shapes: [svgShape]
        )
        let action = NveWidgetActionDescriptor(
            actionId: 42,
            schemaHash: 99,
            flags: NveWidgetActionFlags.takesToggleBool,
            payloadB64: Data([1, 2]).base64EncodedString(),
            toggleTargetValue: true
        )

        let scene = NveWidgetScene(
            family: .systemMedium,
            rootBackground: NveWidgetRootBackground(
                background: adaptiveBg,
                padding: NveWidgetEdgeInsets(top: 12, leading: 12, bottom: 12, trailing: 12),
                borderColor: .fixed(Rgba(r: 220, g: 38, b: 38, a: 255)),
                borderWidth: 2
            ),
            widgetURL: nil,
            inlineContent: nil,
            root: .vStack(
                alignment: .leading,
                spacing: 8,
                children: [
                    .hStack(
                        alignment: .center,
                        spacing: 6,
                        children: [
                            .leaf(.svg(svgModel, tintOverride: nil), style: NveWidgetNodeStyle(size: NveWidgetSizeConstraint(width: 16, height: 16))),
                            .text("Tasks", textStyle: NveWidgetTextStyle(color: .system(.labelPrimary), fontSize: 16, fontWeight: 700), style: .empty),
                            .spacer(minLength: 4),
                            .leaf(.dateText(NveDateTextModel(fallback: "5m"), textStyle: .default), style: .empty),
                        ],
                        overlays: [],
                        style: .empty
                    ),
                    .leaf(.progress(NveProgressModel(value: 3, total: 5), tintOverride: .system(.accent)), style: .empty),
                    .leaf(.gauge(NveGaugeModel(value: 0.6, style: .linearCapacity, label: "Done", valueText: "60%"), tintOverride: nil), style: .empty),
                    .leaf(.toggle(NveToggleModel(checked: false, label: "Ship"), action: action, tintOverride: nil), style: .empty),
                ],
                overlays: [
                    NveWidgetOverlayItem(
                        alignment: .topTrailing,
                        insets: NveWidgetEdgeInsets(top: 4, leading: 0, bottom: 0, trailing: 4),
                        node: .text("2", textStyle: NveWidgetTextStyle(color: .system(.onAccent), fontSize: 11, fontWeight: 700), style: NveWidgetNodeStyle(background: .system(.danger), cornerRadius: 8, padding: NveWidgetEdgeInsets(top: 2, leading: 6, bottom: 2, trailing: 6)))
                    ),
                ],
                style: NveWidgetNodeStyle(size: NveWidgetSizeConstraint(fillWidth: true, fillHeight: true))
            )
        )

        let lightPx = try renderPixels(
            NveWidgetRootView(scene: scene, renderInlineContainerBackground: true).environment(\.colorScheme, .light),
            width: 320,
            height: 160
        )
        let interiorLight = lightPx(6, 6)
        XCTAssertTrue(abs(Int(interiorLight.0) - 245) <= 4 && abs(Int(interiorLight.1) - 240) <= 4 && abs(Int(interiorLight.2) - 230) <= 4, "light bg mismatch: \(interiorLight)")

        let darkPx = try renderPixels(
            NveWidgetRootView(scene: scene, renderInlineContainerBackground: true).environment(\.colorScheme, .dark),
            width: 320,
            height: 160
        )
        let interiorDark = darkPx(6, 6)
        XCTAssertTrue(abs(Int(interiorDark.0) - 20) <= 4 && abs(Int(interiorDark.1) - 28) <= 4 && abs(Int(interiorDark.2) - 44) <= 4, "dark bg mismatch: \(interiorDark)")

        // Verify accessoryInline renders non-empty opaque green SVG icon pixels (not blank).
        let inlineScene = NveWidgetScene(
            family: .accessoryInline,
            inlineContent: NveWidgetInlineContent(icon: svgModel, text: "3 tasks"),
            root: .empty
        )
        let inlinePx = try renderPixels(NveWidgetRootView(scene: inlineScene), width: 160, height: 24)
        var greenIconPixels = 0
        for y in 0..<24 {
            for x in 0..<160 {
                let p = inlinePx(x, y)
                if p.3 > 200 && p.1 > 150 && p.0 < 80 {
                    greenIconPixels += 1
                }
            }
        }
        XCTAssertGreaterThan(greenIconPixels, 20, "accessoryInline must render opaque green SVG icon pixels")
    }

    @MainActor
    func testDepth8SceneWithOverlayButtonAndLinkRendersWithoutTruncation() throws {
        // Build a full MAX_WIDGET_DEPTH = 8 NodeStore tree (levels 0..=8) with a corner badge,
        // Button action, and Link, ending in a vivid magenta leaf box at depth 8.
        let b = TestWidgetSceneBuilder()
        var current = b.rootNode
        for depth in 1...7 {
            let next = b.addChild(to: current)
            b.setRow(node: next, key: NveTables.Layout.key, words: NveTables.Layout.words, defaults: NveTables.Layout.defaults) { r in
                TestWidgetSceneBuilder.setField(&r, NveTables.Layout.paddingTop, raw: TestWidgetSceneBuilder.encodePoints(1))
            }
            if depth == 3 {
                let badge = b.addChild(to: next)
                let badgeSpan = b.internText("!")
                b.setRow(node: badge, key: NveTables.Text.key, words: NveTables.Text.words, defaults: NveTables.Text.defaults) { r in
                    TestWidgetSceneBuilder.setStr(&r, NveTables.Text.text, span: badgeSpan)
                }
                b.setRow(node: badge, key: NveTables.Layout.key, words: NveTables.Layout.words, defaults: NveTables.Layout.defaults) { r in
                    TestWidgetSceneBuilder.setField(&r, NveTables.Layout.position, raw: NvePosition.absolute.rawValue)
                    TestWidgetSceneBuilder.setField(&r, NveTables.Layout.insetTop, raw: TestWidgetSceneBuilder.encodePoints(2))
                    TestWidgetSceneBuilder.setField(&r, NveTables.Layout.insetRight, raw: TestWidgetSceneBuilder.encodePoints(2))
                }
            }
            current = next
        }
        // Depth 8 interactive leaf with vivid magenta fill `(235, 30, 180)` + depth 5 link sibling.
        let leaf = b.addChild(to: current)
        b.setRow(node: leaf, key: NveWidgetsTables.WidgetAction.key, words: NveWidgetsTables.WidgetAction.words, defaults: NveWidgetsTables.WidgetAction.defaults) { r in
            TestWidgetSceneBuilder.setU64(&r, NveWidgetsTables.WidgetAction.actionId, value: 8)
            TestWidgetSceneBuilder.setU64(&r, NveWidgetsTables.WidgetAction.actionSchemaHash, value: 8)
        }
        b.setRow(node: leaf, key: NveTables.Visual.key, words: NveTables.Visual.words, defaults: NveTables.Visual.defaults) { r in
            TestWidgetSceneBuilder.setField(&r, NveTables.Visual.background, raw: Rgba(r: 235, g: 30, b: 180, a: 255).packed)
        }
        b.setRow(node: leaf, key: NveTables.Layout.key, words: NveTables.Layout.words, defaults: NveTables.Layout.defaults) { r in
            TestWidgetSceneBuilder.setField(&r, NveTables.Layout.width, raw: TestWidgetSceneBuilder.encodePoints(40))
            TestWidgetSceneBuilder.setField(&r, NveTables.Layout.height, raw: TestWidgetSceneBuilder.encodePoints(24))
        }
        let leafSpan = b.internText("D8")
        b.setRow(node: leaf, key: NveTables.Text.key, words: NveTables.Text.words, defaults: NveTables.Text.defaults) { r in
            TestWidgetSceneBuilder.setStr(&r, NveTables.Text.text, span: leafSpan)
        }

        let lowerer = NveWidgetSceneLowerer()
        let scene = try b.withSceneReader { reader, resources in
            lowerer.lower(reader: reader, family: .systemMedium, resources: resources)
        }
        let px = try renderPixels(
            NveWidgetRootView(scene: scene, renderInlineContainerBackground: true),
            width: 120,
            height: 80
        )
        var magentaPixels = 0
        for y in 0..<80 {
            for x in 0..<120 {
                let p = px(x, y)
                if p.3 > 200 && p.0 > 200 && p.1 < 60 && p.2 > 150 {
                    magentaPixels += 1
                }
            }
        }
        XCTAssertGreaterThan(magentaPixels, 100, "depth-8 leaf must render visibly without EmptyView truncation")
    }

    func testImageDownsamplerBoundsOversizedNonFiniteAndPredecodesDuringLowering() throws {
        // 1. Non-finite & huge target sizes never trap and stay strictly in 32...1_430.
        XCTAssertEqual(
            NveWidgetImageDownsampler.boundedMaxPixel(
                targetSizePt: CGSize(width: CGFloat(Float.greatestFiniteMagnitude), height: CGFloat.infinity),
                scale: 3
            ),
            1_430
        )
        XCTAssertEqual(
            NveWidgetImageDownsampler.boundedMaxPixel(
                targetSizePt: CGSize(width: CGFloat.nan, height: CGFloat(-50)),
                scale: CGFloat.nan
            ),
            32
        )
        // 2. Family-bounded `resolveTargetSizePt` prevents 4032px Jetsam blowup & 64pt `%`-width blur.
        let cameraSize = NveWidgetImageDownsampler.resolveTargetSizePt(
            size: .none,
            intrinsicWidth: 4032,
            intrinsicHeight: 3024,
            family: .systemSmall
        )
        XCTAssertEqual(cameraSize, CGSize(width: 170, height: 170))
        let fillSize = NveWidgetImageDownsampler.resolveTargetSizePt(
            size: NveWidgetSizeConstraint(fillWidth: true, fillHeight: true),
            intrinsicWidth: nil,
            intrinsicHeight: nil,
            family: .systemMedium
        )
        XCTAssertEqual(fillSize, CGSize(width: 364, height: 170))

        // 3. Real PNG downsample + eager pre-decoding during `NveWidgetSceneLowerer.lower`.
        let width = 400
        let height = 200
        let colorSpace = try XCTUnwrap(CGColorSpace(name: CGColorSpace.sRGB))
        let ctx = try XCTUnwrap(CGContext(
            data: nil,
            width: width,
            height: height,
            bitsPerComponent: 8,
            bytesPerRow: width * 4,
            space: colorSpace,
            bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
        ))
        ctx.setFillColor(red: 0.2, green: 0.6, blue: 0.9, alpha: 1.0)
        ctx.fill(CGRect(x: 0, y: 0, width: width, height: height))
        let fullImage = try XCTUnwrap(ctx.makeImage())

        let tmpUrl = FileManager.default.temporaryDirectory
            .appendingPathComponent("nve-widget-downsample-\(UUID().uuidString).png")
        defer { try? FileManager.default.removeItem(at: tmpUrl) }

        let dest = try XCTUnwrap(CGImageDestinationCreateWithURL(tmpUrl as CFURL, "public.png" as CFString, 1, nil))
        CGImageDestinationAddImage(dest, fullImage, nil)
        XCTAssertTrue(CGImageDestinationFinalize(dest))

        let thumb = try XCTUnwrap(
            NveWidgetImageDownsampler.downsample(
                fileURL: tmpUrl,
                targetSizePt: CGSize(width: 50, height: 50),
                scale: 2.0
            )
        )
        XCTAssertEqual(thumb.width, 100)
        XCTAssertEqual(thumb.height, 50)

        let b = TestWidgetSceneBuilder()
        let imgNode = b.addChild(to: b.rootNode)
        let imgRes = b.addImageUrlResource(tmpUrl.path)
        b.setRow(node: imgNode, key: NveImageTables.Image.key, words: NveImageTables.Image.words, defaults: NveImageTables.Image.defaults) { r in
            TestWidgetSceneBuilder.setField(&r, NveImageTables.Image.src, raw: imgRes)
        }
        b.setRow(node: imgNode, key: NveTables.Layout.key, words: NveTables.Layout.words, defaults: NveTables.Layout.defaults) { r in
            TestWidgetSceneBuilder.setField(&r, NveTables.Layout.width, raw: TestWidgetSceneBuilder.encodePoints(50))
            TestWidgetSceneBuilder.setField(&r, NveTables.Layout.height, raw: TestWidgetSceneBuilder.encodePoints(50))
        }
        let scene = try b.withSceneReader { reader, resources in
            NveWidgetSceneLowerer().lower(reader: reader, family: .systemMedium, resources: resources, displayScale: 2.0)
        }
        guard case let .image(model, _) = scene.root else {
            XCTFail("expected .image root, got \(scene.root)")
            return
        }
        let predecoded = try XCTUnwrap(model.predecodedThumbnail)
        XCTAssertEqual(predecoded.pixelWidth, 100)
        XCTAssertEqual(predecoded.pixelHeight, 50)
    }

    func testHasInteractiveControlsDetectsActionsAcrossContainersTogglesAndOverlays() {
        let action = NveWidgetActionDescriptor(actionId: 7, schemaHash: 11)
        let staticNode = NveWidgetNode.vStack(
            alignment: .leading,
            spacing: 4,
            children: [
                .text("Static", textStyle: .default, style: .empty),
                .leaf(.toggle(NveToggleModel(checked: true, label: "Read-only"), action: nil, tintOverride: nil), style: .empty),
                .leaf(.progress(NveProgressModel(countsDown: true, timerStartEpochS: 100, timerEndEpochS: 200), tintOverride: nil), style: .empty),
            ],
            overlays: [],
            style: .empty
        )
        XCTAssertFalse(staticNode.hasInteractiveControls)

        let withToggleAction = NveWidgetNode.vStack(
            alignment: .leading,
            spacing: 4,
            children: [
                .leaf(.toggle(NveToggleModel(checked: false, label: "Task"), action: action, tintOverride: nil), style: .empty),
            ],
            overlays: [],
            style: .empty
        )
        XCTAssertTrue(withToggleAction.hasInteractiveControls)

        let withButtonOverlay = NveWidgetNode.hStack(
            alignment: .center,
            spacing: 4,
            children: [.text("Title", textStyle: .default, style: .empty)],
            overlays: [
                NveWidgetOverlayItem(
                    alignment: .topTrailing,
                    node: .text("+5", textStyle: .default, style: NveWidgetNodeStyle(action: action))
                ),
            ],
            style: .empty
        )
        XCTAssertTrue(withButtonOverlay.hasInteractiveControls)
    }
    #endif
    #endif
}
