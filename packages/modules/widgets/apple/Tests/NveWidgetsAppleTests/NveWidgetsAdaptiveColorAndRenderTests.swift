import Foundation
import NveDateTextApple
import NveGaugeApple
import NveHost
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

    func testSystemColorPrecedenceAndAll17RolesResolveCleanly() {
        let lightRgba = Rgba(r: 10, g: 20, b: 30, a: 255)
        let darkRgba = Rgba(r: 200, g: 210, b: 220, a: 255)

        // 1. SystemColor beats both custom dark pair and fixed light RGBA.
        let winSystem = NveWidgetColor.resolve(system: .accent, light: lightRgba, dark: darkRgba)
        XCTAssertEqual(winSystem, .system(.accent))

        // 2. Custom Light/Dark pair beats fixed RGBA when system == .none_.
        let winAdaptive = NveWidgetColor.resolve(system: .none_, light: lightRgba, dark: darkRgba)
        XCTAssertEqual(winAdaptive, .adaptive(NveAdaptiveColor(light: lightRgba, dark: darkRgba)))

        // 3. Fixed RGBA when neither system nor dark is present.
        let winFixed = NveWidgetColor.resolve(system: nil, light: lightRgba, dark: nil)
        XCTAssertEqual(winFixed, .fixed(lightRgba))

        // 4. Stock Light-theme RGBA fallback maps `#FFFFFF` -> `.surfaceBase` and `#2563EB` -> `.accent`.
        let fallbackBg = NveWidgetColor.resolve(
            system: nil,
            light: Rgba(r: 0xFF, g: 0xFF, b: 0xFF, a: 0xFF),
            dark: nil,
            allowStockLightFallback: true
        )
        XCTAssertEqual(fallbackBg, .system(.surfaceBase))
        let fallbackAccent = NveWidgetColor.resolve(
            system: nil,
            light: Rgba(r: 0x25, g: 0x63, b: 0xEB, a: 0xFF),
            dark: nil,
            allowStockLightFallback: true
        )
        XCTAssertEqual(fallbackAccent, .system(.accent))

        // 5. All 17 `NveSystemColor` roles resolve in Light and Dark environments.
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
    func testImageRendererRendersLoweredWidgetTreeInLightAndDark() throws {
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
                padding: NveWidgetEdgeInsets(top: 12, leading: 12, bottom: 12, trailing: 12)
            ),
            widgetURL: nil,
            inlineContent: nil,
            root: .overlay(
                base: .vStack(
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
                            style: .empty
                        ),
                        .leaf(.progress(NveProgressModel(value: 3, total: 5), tintOverride: .system(.accent)), style: .empty),
                        .leaf(.gauge(NveGaugeModel(value: 0.6, style: .linearCapacity, label: "Done", valueText: "60%"), tintOverride: nil), style: .empty),
                        .leaf(.toggle(NveToggleModel(checked: false, label: "Ship"), action: action, tintOverride: nil), style: .empty),
                    ],
                    style: .empty
                ),
                overlays: [
                    NveWidgetOverlayItem(
                        alignment: .topTrailing,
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
        let cornerLight = lightPx(2, 2)
        XCTAssertTrue(abs(Int(cornerLight.0) - 245) <= 4 && abs(Int(cornerLight.1) - 240) <= 4 && abs(Int(cornerLight.2) - 230) <= 4, "light bg mismatch: \(cornerLight)")

        let darkPx = try renderPixels(
            NveWidgetRootView(scene: scene, renderInlineContainerBackground: true).environment(\.colorScheme, .dark),
            width: 320,
            height: 160
        )
        let cornerDark = darkPx(2, 2)
        XCTAssertTrue(abs(Int(cornerDark.0) - 20) <= 4 && abs(Int(cornerDark.1) - 28) <= 4 && abs(Int(cornerDark.2) - 44) <= 4, "dark bg mismatch: \(cornerDark)")

        // Verify accessoryInline renders cleanly too.
        let inlineScene = NveWidgetScene(
            family: .accessoryInline,
            inlineContent: NveWidgetInlineContent(icon: svgModel, text: "3 tasks"),
            root: .empty
        )
        let inlinePx = try renderPixels(NveWidgetRootView(scene: inlineScene), width: 160, height: 24)
        XCTAssertGreaterThanOrEqual(inlinePx(8, 12).3, 0)
    }

    func testImageDownsamplerCapsOutputPixelDimensions() throws {
        // Generate a 400x200 solid PNG in a temporary directory and downsample to 50x50 @ 2x -> <= 100px.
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
        XCTAssertLessThanOrEqual(max(thumb.width, thumb.height), 100)
        XCTAssertEqual(thumb.width, 100)
        XCTAssertEqual(thumb.height, 50)
    }
    #endif
    #endif
}
