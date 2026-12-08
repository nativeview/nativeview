import AppKit
import NativeViewAdaptivePaintApple
import NativeViewHost
@testable import ShowcaseKit
import SwiftUI
import XCTest

final class AdaptivePaintShowcaseTests: XCTestCase {
    func testAdaptivePaintSchemaMetadataAndRowRoundTrip() {
        XCTAssertEqual(NvAdaptivePaintTables.all.count, 1)
        XCTAssertEqual(NvAdaptivePaintTables.all[0].name, "nv.adaptive_paint")
        XCTAssertEqual(NvAdaptivePaintTables.AdaptivePaint.words, 4)
        XCTAssertFalse(NvAdaptivePaintTables.AdaptivePaint.dense)
        XCTAssertEqual(NvAdaptivePaintTables.AdaptivePaint.defaults, [0, 0, 0, 0])
        XCTAssertEqual(NvAdaptivePaintTables.Values.SystemColor.allCases.count, 17)
        XCTAssertEqual(NvAdaptivePaintTables.Values.SemanticTone.allCases.count, 6)

        let darkBg = Rgba(r: 24, g: 24, b: 27, a: 255)
        let darkFg = Rgba(r: 248, g: 250, b: 252, a: 255)
        let darkBorder = Rgba(r: 63, g: 63, b: 70, a: 255)

        let row = AdaptivePaintRow(
            bgSystem: .surfaceElevated,
            fgSystem: .labelPrimary,
            borderSystem: .borderStrong,
            bgTone: .emphasis,
            fgTone: .accent,
            darkBg: darkBg,
            darkFg: darkFg,
            darkBorder: darkBorder
        )

        XCTAssertEqual(row.words.count, NvAdaptivePaintTables.AdaptivePaint.words)
        XCTAssertEqual(row.bgSystem, .surfaceElevated)
        XCTAssertEqual(row.fgSystem, .labelPrimary)
        XCTAssertEqual(row.borderSystem, .borderStrong)
        XCTAssertEqual(row.bgTone, .emphasis)
        XCTAssertEqual(row.fgTone, .accent)
        XCTAssertEqual(row.darkBg, darkBg)
        XCTAssertEqual(row.darkFg, darkFg)
        XCTAssertEqual(row.darkBorder, darkBorder)

        let emptyRow = AdaptivePaintRow()
        XCTAssertEqual(emptyRow.words, NvAdaptivePaintTables.AdaptivePaint.defaults)
        XCTAssertNil(emptyRow.darkBg)
        XCTAssertNil(emptyRow.darkFg)
        XCTAssertNil(emptyRow.darkBorder)
    }

    func testAllSystemColorsResolveAndAdaptAcrossAppearances() throws {
        XCTAssertNil(AdaptivePaintResolver.resolveSystemColor(.none_, appearance: .light))
        XCTAssertNil(AdaptivePaintResolver.resolveSystemColor(.none_, appearance: .dark))

        for role in ShowcaseModel.activeSystemRoles {
            let light = try XCTUnwrap(
                AdaptivePaintResolver.resolveSystemColor(role, appearance: .light),
                "\(role) must resolve in Light (.aqua)"
            )
            let dark = try XCTUnwrap(
                AdaptivePaintResolver.resolveSystemColor(role, appearance: .dark),
                "\(role) must resolve in Dark (.darkAqua)"
            )
            XCTAssertGreaterThan(light.a, 0, "\(role) light alpha must be non-zero")
            XCTAssertGreaterThan(dark.a, 0, "\(role) dark alpha must be non-zero")
        }

        // Semantic surfaces and labels must exhibit measurable RGB divergence between Light & Dark.
        let adaptiveRoles: [NvSystemColor] = [
            .surfaceCanvas,
            .surfaceBase,
            .surfaceElevated,
            .surfaceSubtle,
            .labelPrimary,
            .labelSecondary,
            .labelTertiary,
            .borderSubtle,
            .borderStrong,
        ]
        for role in adaptiveRoles {
            let light = try XCTUnwrap(AdaptivePaintResolver.resolveSystemColor(role, appearance: .light))
            let dark = try XCTUnwrap(AdaptivePaintResolver.resolveSystemColor(role, appearance: .dark))
            let distance = AdaptivePaintResolver.rgbDistance(light, dark)
            XCTAssertGreaterThan(
                distance,
                40,
                "\(role) must measurably diverge between Light (\(light)) and Dark (\(dark)); delta=\(distance)"
            )
        }

        // Verify expected luminance polarity: surfaceBase brighter in Light, labelPrimary darker in Light.
        let lightSurface = try XCTUnwrap(AdaptivePaintResolver.resolveSystemColor(.surfaceBase, appearance: .light))
        let darkSurface = try XCTUnwrap(AdaptivePaintResolver.resolveSystemColor(.surfaceBase, appearance: .dark))
        XCTAssertGreaterThan(
            Int(lightSurface.r) + Int(lightSurface.g) + Int(lightSurface.b),
            Int(darkSurface.r) + Int(darkSurface.g) + Int(darkSurface.b)
        )

        let lightLabel = try XCTUnwrap(AdaptivePaintResolver.resolveSystemColor(.labelPrimary, appearance: .light))
        let darkLabel = try XCTUnwrap(AdaptivePaintResolver.resolveSystemColor(.labelPrimary, appearance: .dark))
        XCTAssertLessThan(
            Int(lightLabel.r) + Int(lightLabel.g) + Int(lightLabel.b),
            Int(darkLabel.r) + Int(darkLabel.g) + Int(darkLabel.b)
        )
    }

    func testResolveCGColorFallbackConvertsWideGamutAndGrayscaleToSRGB() throws {
        let p3 = try XCTUnwrap(CGColorSpace(name: CGColorSpace.displayP3))
        let p3Color = try XCTUnwrap(CGColor(colorSpace: p3, components: [0.2, 0.6, 0.8, 0.5]))
        let resolvedP3 = try XCTUnwrap(AdaptivePaintResolver.resolveCGColor(p3Color))
        XCTAssertGreaterThan(resolvedP3.a, 120)
        XCTAssertLessThan(resolvedP3.a, 136)
        XCTAssertGreaterThan(resolvedP3.b, resolvedP3.r)
        XCTAssertGreaterThan(resolvedP3.g, resolvedP3.r)

        let gray = try XCTUnwrap(CGColorSpace(name: CGColorSpace.genericGrayGamma2_2))
        let grayColor = try XCTUnwrap(CGColor(colorSpace: gray, components: [0.5, 0.75]))
        let resolvedGray = try XCTUnwrap(AdaptivePaintResolver.resolveCGColor(grayColor))
        XCTAssertEqual(resolvedGray.r, resolvedGray.g)
        XCTAssertEqual(resolvedGray.g, resolvedGray.b)
        XCTAssertGreaterThan(resolvedGray.r, 100)
        XCTAssertGreaterThan(resolvedGray.a, 185)
        XCTAssertLessThan(resolvedGray.a, 198)
    }

    @MainActor
    func testThreeTierPrecedenceAndModelTransitions() throws {
        let lightFallback = Rgba(r: 250, g: 240, b: 230, a: 255)
        let darkOverride = Rgba(r: 16, g: 24, b: 48, a: 255)

        // Tier 1: SystemColor overrides both explicit dark pair and light fallback.
        let tier1Light = AdaptivePaintResolver.resolveChannel(
            systemRole: .surfaceBase,
            darkOverride: darkOverride,
            lightFallback: lightFallback,
            appearance: .light
        )
        let tier1Dark = AdaptivePaintResolver.resolveChannel(
            systemRole: .surfaceBase,
            darkOverride: darkOverride,
            lightFallback: lightFallback,
            appearance: .dark
        )
        XCTAssertEqual(tier1Light.tier, .systemColor)
        XCTAssertEqual(tier1Dark.tier, .systemColor)
        XCTAssertEqual(tier1Light.rgba, AdaptivePaintResolver.resolveSystemColor(.surfaceBase, appearance: .light))
        XCTAssertEqual(tier1Dark.rgba, AdaptivePaintResolver.resolveSystemColor(.surfaceBase, appearance: .dark))
        XCTAssertNotEqual(tier1Dark.rgba, darkOverride)
        XCTAssertNotEqual(tier1Light.rgba, lightFallback)

        // Tier 2: Explicit Light/Dark pair switches exactly between lightFallback and darkOverride.
        let tier2Light = AdaptivePaintResolver.resolveChannel(
            systemRole: .none_,
            darkOverride: darkOverride,
            lightFallback: lightFallback,
            appearance: .light
        )
        let tier2Dark = AdaptivePaintResolver.resolveChannel(
            systemRole: .none_,
            darkOverride: darkOverride,
            lightFallback: lightFallback,
            appearance: .dark
        )
        XCTAssertEqual(tier2Light.tier, .explicitPair)
        XCTAssertEqual(tier2Dark.tier, .explicitPair)
        XCTAssertEqual(tier2Light.rgba, lightFallback)
        XCTAssertEqual(tier2Dark.rgba, darkOverride)

        // Tier 3: Fixed RGBA stays byte-identical across Light and Dark.
        let tier3Light = AdaptivePaintResolver.resolveChannel(
            systemRole: .none_,
            darkOverride: nil,
            lightFallback: lightFallback,
            appearance: .light
        )
        let tier3Dark = AdaptivePaintResolver.resolveChannel(
            systemRole: .none_,
            darkOverride: nil,
            lightFallback: lightFallback,
            appearance: .dark
        )
        XCTAssertEqual(tier3Light.tier, .fixedRgba)
        XCTAssertEqual(tier3Dark.tier, .fixedRgba)
        XCTAssertEqual(tier3Light.rgba, lightFallback)
        XCTAssertEqual(tier3Dark.rgba, lightFallback)

        // ShowcaseModel interactive transitions & gallery swatches.
        let model = ShowcaseModel()
        XCTAssertEqual(model.swatches.count, 16)
        XCTAssertEqual(model.resolvedSurface.background.tier, .systemColor)

        model.tierMode = .explicitPair
        model.bgTone = .good
        model.appearance = .light
        XCTAssertEqual(model.resolvedSurface.background.rgba, model.lightBg)
        XCTAssertEqual(model.resolvedSurface.bgTone, .good)

        model.appearance = .dark
        XCTAssertEqual(model.resolvedSurface.background.rgba, model.darkBg)

        model.tierMode = .fixedRgba
        XCTAssertEqual(model.encodedRow.words, NvAdaptivePaintTables.AdaptivePaint.defaults)
        XCTAssertEqual(model.resolvedSurface.background.rgba, model.lightBg)
        model.appearance = .light
        XCTAssertEqual(model.resolvedSurface.background.rgba, model.lightBg)

        // Clicking a swatch jumps back to Tier 1 and targets the right channel.
        model.selectSwatch(.danger)
        XCTAssertEqual(model.tierMode, .systemColor)
        XCTAssertEqual(model.bgSystemRole, .danger)
        XCTAssertEqual(model.resolvedSurface.background.systemRole, .danger)

        model.selectSwatch(.labelSecondary)
        XCTAssertEqual(model.fgSystemRole, .labelSecondary)

        model.selectSwatch(.borderStrong)
        XCTAssertEqual(model.borderSystemRole, .borderStrong)
    }

    @MainActor
    func testLiveAppKitHostingViewRendersStage() throws {
        _ = NSApplication.shared

        let size = NSSize(width: 860, height: 620)
        let model = ShowcaseModel()
        let host = NSHostingView(rootView: StageView(model: model))
        host.frame = NSRect(origin: .zero, size: size)

        let window = NSWindow(
            contentRect: NSRect(origin: .zero, size: size),
            styleMask: [.borderless],
            backing: .buffered,
            defer: false
        )
        window.contentView = host
        defer { window.contentView = nil }

        func rasterize(_ appearance: ShowcaseAppearance) throws -> [UInt8] {
            model.appearance = appearance
            window.appearance = appearance.nsAppearance
            host.appearance = appearance.nsAppearance
            host.rootView = StageView(model: model)
            host.layoutSubtreeIfNeeded()
            window.displayIfNeeded()

            XCTAssertGreaterThanOrEqual(host.fittingSize.width, 820)
            XCTAssertGreaterThanOrEqual(host.fittingSize.height, 580)

            let rep = try XCTUnwrap(
                host.bitmapImageRepForCachingDisplay(in: host.bounds),
                "bitmapImageRepForCachingDisplay must return a bitmap for \(appearance)"
            )
            host.cacheDisplay(in: host.bounds, to: rep)

            let cgImage = try XCTUnwrap(rep.cgImage, "cached bitmap must produce a CGImage for \(appearance)")
            let width = cgImage.width
            let height = cgImage.height
            XCTAssertGreaterThan(width, 0)
            XCTAssertGreaterThan(height, 0)

            let srgb = try XCTUnwrap(CGColorSpace(name: CGColorSpace.sRGB))
            var rgba = [UInt8](repeating: 0, count: width * height * 4)
            let context = try XCTUnwrap(
                CGContext(
                    data: &rgba,
                    width: width,
                    height: height,
                    bitsPerComponent: 8,
                    bytesPerRow: width * 4,
                    space: srgb,
                    bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
                )
            )
            context.draw(cgImage, in: CGRect(x: 0, y: 0, width: width, height: height))
            return rgba
        }

        let lightPixels = try rasterize(.light)
        let darkPixels = try rasterize(.dark)
        XCTAssertEqual(lightPixels.count, darkPixels.count)
        guard lightPixels.count == darkPixels.count else { return }

        func distinctPixelCount(_ pixels: [UInt8]) -> Int {
            var unique = Set<UInt32>()
            for i in stride(from: 0, to: pixels.count, by: 4) {
                let packed =
                    UInt32(pixels[i])
                    | (UInt32(pixels[i + 1]) << 8)
                    | (UInt32(pixels[i + 2]) << 16)
                    | (UInt32(pixels[i + 3]) << 24)
                unique.insert(packed)
            }
            return unique.count
        }

        let lightDistinct = distinctPixelCount(lightPixels)
        let darkDistinct = distinctPixelCount(darkPixels)
        XCTAssertGreaterThan(
            lightDistinct,
            20,
            "Light StageView render must be non-uniform (found \(lightDistinct) distinct colors)"
        )
        XCTAssertGreaterThan(
            darkDistinct,
            20,
            "Dark StageView render must be non-uniform (found \(darkDistinct) distinct colors)"
        )

        var differingPixels = 0
        var totalChannelDelta = 0
        let pixelCount = lightPixels.count / 4
        for i in stride(from: 0, to: lightPixels.count, by: 4) {
            let dr = abs(Int(lightPixels[i]) - Int(darkPixels[i]))
            let dg = abs(Int(lightPixels[i + 1]) - Int(darkPixels[i + 1]))
            let db = abs(Int(lightPixels[i + 2]) - Int(darkPixels[i + 2]))
            let delta = dr + dg + db
            totalChannelDelta += delta
            if delta > 15 {
                differingPixels += 1
            }
        }
        let differingRatio = Double(differingPixels) / Double(max(1, pixelCount))
        let meanChannelDelta = Double(totalChannelDelta) / Double(max(1, pixelCount))
        XCTAssertGreaterThan(
            differingRatio,
            0.15,
            "Light and Dark StageView renders must diverge across a meaningful fraction of pixels (ratio=\(differingRatio))"
        )
        XCTAssertGreaterThan(
            meanChannelDelta,
            20.0,
            "Light and Dark StageView renders must exhibit measurable RGB divergence (meanDelta=\(meanChannelDelta))"
        )
    }
}
