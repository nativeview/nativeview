import Foundation
import NativeViewHost
import NativeViewWidgetsProviderApple
import XCTest
#if canImport(SwiftUI)
import SwiftUI
#endif

/// Tests Dynamic Island inline root surface preservation and adaptive Lock Screen platter tinting.
final class LockScreenSurfaceTests: XCTestCase {
    private static func setText(_ b: TestWidgetSceneBuilder, node: Int, _ text: String) {
        let span = b.internText(text)
        b.setRow(
            node: node,
            key: NvTables.Text.key,
            words: NvTables.Text.words,
            defaults: NvTables.Text.defaults
        ) { r in
            TestWidgetSceneBuilder.setStr(&r, NvTables.Text.text, span: span)
        }
    }

    private static func lower(
        _ b: TestWidgetSceneBuilder,
        family: NvWidgetFamily
    ) throws -> NvWidgetScene {
        try b.withSceneReader { reader, resources in
            NvWidgetSceneLowerer().lower(reader: reader, family: family, resources: resources)
        }
    }

    #if canImport(SwiftUI)
    @MainActor
    func testDynamicIslandRetainsRootBackgroundBorderAndCornerRadiusInline() throws {
        let b = TestWidgetSceneBuilder()
        b.setRow(
            node: b.rootNode,
            key: NvTables.Visual.key,
            words: NvTables.Visual.words,
            defaults: NvTables.Visual.defaults
        ) { r in
            TestWidgetSceneBuilder.setField(&r, NvTables.Visual.background, raw: Rgba(r: 220, g: 38, b: 38, a: 255).packed)
            TestWidgetSceneBuilder.setField(&r, NvTables.Visual.borderColor, raw: Rgba(r: 56, g: 189, b: 248, a: 255).packed)
            TestWidgetSceneBuilder.setField(&r, NvTables.Visual.borderWidth, raw: Float(2).bitPattern)
            TestWidgetSceneBuilder.setField(&r, NvTables.Visual.borderRadius, raw: Float(10).bitPattern)
        }
        b.setRow(
            node: b.rootNode,
            key: NvTables.Layout.key,
            words: NvTables.Layout.words,
            defaults: NvTables.Layout.defaults
        ) { r in
            TestWidgetSceneBuilder.setField(&r, NvTables.Layout.paddingTop, raw: TestWidgetSceneBuilder.encodePoints(4))
            TestWidgetSceneBuilder.setField(&r, NvTables.Layout.paddingLeft, raw: TestWidgetSceneBuilder.encodePoints(8))
            TestWidgetSceneBuilder.setField(&r, NvTables.Layout.paddingBottom, raw: TestWidgetSceneBuilder.encodePoints(4))
            TestWidgetSceneBuilder.setField(&r, NvTables.Layout.paddingRight, raw: TestWidgetSceneBuilder.encodePoints(8))
        }
        let child = b.addChild(to: b.rootNode)
        Self.setText(b, node: child, "DI")

        for family in NvWidgetFamily.allDynamicIslandRegions {
            let scene = try Self.lower(b, family: family)
            XCTAssertNil(scene.rootBackground, "Dynamic Island slot \(family) must not strip root surface into rootBackground")
            let style = try XCTUnwrap(scene.root.nodeStyle)
            XCTAssertNotNil(style.background, "family \(family)")
            XCTAssertNotNil(style.borderColor, "family \(family)")
            XCTAssertEqual(style.borderWidth, 2, accuracy: 1e-4, "family \(family)")
            XCTAssertEqual(style.cornerRadius, 10, accuracy: 1e-4, "family \(family)")
            XCTAssertEqual(style.padding, NvWidgetEdgeInsets(top: 4, leading: 8, bottom: 4, trailing: 8), "family \(family)")
        }

        // Verify pixels render visibly even when `renderInlineContainerBackground` defaults to `false`.
        #if canImport(CoreGraphics)
        let compactScene = try Self.lower(b, family: .liveActivityDynamicIslandCompactLeading)
        let px = try VisualAndMotionTests.renderRGBA(NvWidgetRootView(scene: compactScene), width: 60, height: 30)
        var redFillPixels = 0
        for i in stride(from: 0, to: px.count, by: 4) {
            if px[i + 3] > 200 && px[i] > 170 && px[i + 1] < 80 && px[i + 2] < 80 {
                redFillPixels += 1
            }
        }
        XCTAssertGreaterThan(redFillPixels, 100, "Dynamic Island root background must render visibly")
        #endif
    }

    func testLockScreenStyleUsesAdaptiveColorSchemeAndInlineGradientsOrBorders() throws {
        let light = Rgba(r: 240, g: 245, b: 255, a: 255)
        let dark = Rgba(r: 15, g: 23, b: 42, a: 255)
        let adaptiveScene = NvWidgetScene(
            family: .liveActivityLockScreen,
            rootBackground: NvWidgetRootBackground(
                background: .adaptive(NvAdaptiveColor(light: light, dark: dark))
            ),
            root: .empty
        )
        XCTAssertFalse(NvLiveActivityLockScreenStyle.usesInlineRootBackground(for: adaptiveScene))

        let lightTint = try XCTUnwrap(NvLiveActivityLockScreenStyle.backgroundTint(for: adaptiveScene, colorScheme: .light))
        let darkTint = try XCTUnwrap(NvLiveActivityLockScreenStyle.backgroundTint(for: adaptiveScene, colorScheme: .dark))
        var lightEnv = EnvironmentValues()
        lightEnv.colorScheme = .light
        var darkEnv = EnvironmentValues()
        darkEnv.colorScheme = .dark
        let resolvedLight = lightTint.resolve(in: lightEnv)
        let resolvedDark = darkTint.resolve(in: darkEnv)
        XCTAssertEqual(resolvedLight.red, Float(240) / 255.0, accuracy: 1e-2)
        XCTAssertEqual(resolvedDark.red, Float(15) / 255.0, accuracy: 1e-2)
        XCTAssertNotEqual(resolvedLight, resolvedDark, "Lock Screen adaptive tint must not hardcode .dark")

        // Linear gradient -> inline root background + .clear platter tint.
        let gradScene = NvWidgetScene(
            family: .liveActivityLockScreen,
            rootBackground: NvWidgetRootBackground(
                backgroundFill: .linear(
                    angleDeg: 90,
                    stops: [
                        NvGradientStop(offset: 0, color: Rgba(r: 10, g: 20, b: 30, a: 255)),
                        NvGradientStop(offset: 1, color: Rgba(r: 200, g: 40, b: 80, a: 255)),
                    ]
                )
            ),
            root: .empty
        )
        XCTAssertTrue(NvLiveActivityLockScreenStyle.usesInlineRootBackground(for: gradScene))
        XCTAssertEqual(NvLiveActivityLockScreenStyle.backgroundTint(for: gradScene, colorScheme: .dark), .clear)

        // Solid fill + border -> inline root background + .clear platter tint.
        let borderedCard = NvWidgetScene(
            family: .liveActivityLockScreen,
            rootBackground: NvWidgetRootBackground(
                background: .fixed(dark),
                borderColor: .fixed(light),
                borderWidth: 1.5,
                cornerRadius: 16
            ),
            root: .empty
        )
        XCTAssertTrue(NvLiveActivityLockScreenStyle.usesInlineRootBackground(for: borderedCard))
        XCTAssertEqual(NvLiveActivityLockScreenStyle.backgroundTint(for: borderedCard, colorScheme: .light), .clear)

        // Border-only (no fill) -> inline root background + nil tint (preserves system platter).
        let borderOnly = NvWidgetScene(
            family: .liveActivityLockScreen,
            rootBackground: NvWidgetRootBackground(
                borderColor: .fixed(light),
                borderWidth: 1
            ),
            root: .empty
        )
        XCTAssertTrue(NvLiveActivityLockScreenStyle.usesInlineRootBackground(for: borderOnly))
        XCTAssertNil(NvLiveActivityLockScreenStyle.backgroundTint(for: borderOnly, colorScheme: .light))
    }
    #endif
}
