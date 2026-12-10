import Foundation
import NativeViewBlurApple
import NativeViewHost
import NativeViewWidgetsProviderApple
import XCTest
#if canImport(SwiftUI)
import SwiftUI
#endif

/// Tests Slice 2 Animated Live Activities lowering:
/// - `WidgetStyle` content/presence transitions, `monospacedDigit`, and clamped animation timing/curve
/// - Shared `NativeViewHost` decoders (`NvBackgroundFillView`, `NvBoxShadowsView`, `NvTransform2D`)
/// - Shared `NativeViewBlurApple` decoder (`NvBlurSurfaceProps`)
/// - Root & child surface hoisting, transparent wrapper preservation, CSS gradient angle math,
///   and SwiftUI rendering with `animationRev`.
final class VisualAndMotionTests: XCTestCase {
    private static func appendU32(_ bytes: inout [UInt8], _ value: UInt32) {
        bytes.append(UInt8(value & 0xFF))
        bytes.append(UInt8((value >> 8) & 0xFF))
        bytes.append(UInt8((value >> 16) & 0xFF))
        bytes.append(UInt8((value >> 24) & 0xFF))
    }

    private static func makeLinearGradientBytes(
        angleDeg: Float,
        stops: [(Float, Rgba)]
    ) -> [UInt8] {
        var bytes: [UInt8] = []
        appendU32(&bytes, 1) // tag = Linear
        appendU32(&bytes, angleDeg.bitPattern)
        appendU32(&bytes, UInt32(stops.count))
        for (offset, rgba) in stops {
            appendU32(&bytes, offset.bitPattern)
            appendU32(&bytes, rgba.packed)
        }
        return bytes
    }

    private static func makeRadialGradientBytes(
        cx: Float,
        cy: Float,
        radius: Float,
        stops: [(Float, Rgba)]
    ) -> [UInt8] {
        var bytes: [UInt8] = []
        appendU32(&bytes, 2) // tag = Radial
        appendU32(&bytes, cx.bitPattern)
        appendU32(&bytes, cy.bitPattern)
        appendU32(&bytes, radius.bitPattern)
        appendU32(&bytes, UInt32(stops.count))
        for (offset, rgba) in stops {
            appendU32(&bytes, offset.bitPattern)
            appendU32(&bytes, rgba.packed)
        }
        return bytes
    }

    private static func makeBoxShadowBytes(_ shadows: [NvBoxShadow]) -> [UInt8] {
        var bytes: [UInt8] = []
        appendU32(&bytes, UInt32(shadows.count))
        for s in shadows {
            appendU32(&bytes, s.offsetX.bitPattern)
            appendU32(&bytes, s.offsetY.bitPattern)
            appendU32(&bytes, s.blurRadius.bitPattern)
            appendU32(&bytes, s.spreadRadius.bitPattern)
            appendU32(&bytes, s.color.packed)
            appendU32(&bytes, s.inset ? 1 : 0)
        }
        return bytes
    }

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
        family: NvWidgetFamily = .liveActivityLockScreen
    ) throws -> NvWidgetScene {
        try b.withSceneReader { reader, resources in
            NvWidgetSceneLowerer().lower(reader: reader, family: family, resources: resources)
        }
    }

    func testWidgetStyleTransitionsMonospacedAndClampedAnimationDecode() throws {
        let b = TestWidgetSceneBuilder()
        let textNode = b.addChild(to: b.rootNode)
        Self.setText(b, node: textNode, "04:59")
        b.setRow(
            node: textNode,
            key: NvWidgetsTables.WidgetStyle.key,
            words: NvWidgetsTables.WidgetStyle.words,
            defaults: NvWidgetsTables.WidgetStyle.defaults
        ) { r in
            TestWidgetSceneBuilder.setField(
                &r,
                NvWidgetsTables.WidgetStyle.styleFlags,
                raw: NvWidgetStyleFlags.accentable | NvWidgetStyleFlags.monospacedDigit
            )
            TestWidgetSceneBuilder.setField(
                &r,
                NvWidgetsTables.WidgetStyle.contentTransition,
                raw: NvWidgetsTables.Values.WidgetContentTransition.numericTextCountdown.rawValue
            )
            TestWidgetSceneBuilder.setField(
                &r,
                NvWidgetsTables.WidgetStyle.presenceTransition,
                raw: NvWidgetsTables.Values.WidgetPresenceTransition.blurReplace.rawValue
            )
            TestWidgetSceneBuilder.setField(
                &r,
                NvWidgetsTables.WidgetStyle.animDurationMs,
                raw: 4_500 // exceeds Apple's 2000ms cap; must clamp to 2000
            )
            TestWidgetSceneBuilder.setField(
                &r,
                NvWidgetsTables.WidgetStyle.animCurve,
                raw: NvWidgetsTables.Values.WidgetAnimCurve.springSnappy.rawValue
            )
            TestWidgetSceneBuilder.setU64(&r, NvWidgetsTables.WidgetStyle.nodeKey, value: 0x1122_3344)
        }

        let scene = try Self.lower(b, family: .liveActivityLockScreen)
        guard case let .text(text, _, style) = scene.root else {
            return XCTFail("Expected single text node, got \(scene.root)")
        }
        XCTAssertEqual(text, "04:59")
        XCTAssertTrue(style.accentable)
        XCTAssertTrue(style.monospacedDigit)
        XCTAssertEqual(style.contentTransition, .numericTextCountdown)
        XCTAssertEqual(style.presenceTransition, .blurReplace)
        XCTAssertEqual(style.animDurationMs, 2_000)
        XCTAssertEqual(style.animCurve, .springSnappy)
        XCTAssertEqual(style.nodeKey, 0x1122_3344)
    }

    func testRichVisualsDecodeOnRootAndChildContainers() throws {
        let b = TestWidgetSceneBuilder()
        let rootGradBytes = Self.makeLinearGradientBytes(
            angleDeg: 135,
            stops: [
                (0.0, Rgba(r: 15, g: 23, b: 42, a: 255)),
                (1.0, Rgba(r: 30, g: 58, b: 138, a: 255)),
            ]
        )
        let rootGradId = b.addResource(kind: NvBackgroundFillView.resourceKind, bytes: rootGradBytes)

        let childRadialBytes = Self.makeRadialGradientBytes(
            cx: 0.5,
            cy: 0.5,
            radius: 0.9,
            stops: [
                (0.0, Rgba(r: 96, g: 165, b: 250, a: 255)),
                (1.0, Rgba(r: 37, g: 99, b: 235, a: 180)),
            ]
        )
        let childRadialId = b.addResource(kind: NvBackgroundFillView.resourceKind, bytes: childRadialBytes)

        let shadow = NvBoxShadow(
            offsetX: 0,
            offsetY: 4,
            blurRadius: 12,
            spreadRadius: 0,
            color: Rgba(r: 0, g: 0, b: 0, a: 96),
            inset: false
        )
        let shadowId = b.addResource(
            kind: NvBoxShadowsView.resourceKind,
            bytes: Self.makeBoxShadowBytes([shadow])
        )

        // Root has linear gradient + blur surface -> both hoist into rootBackground.
        b.setRow(
            node: b.rootNode,
            key: NvTables.Visual.key,
            words: NvTables.Visual.words,
            defaults: NvTables.Visual.defaults
        ) { r in
            TestWidgetSceneBuilder.setField(&r, NvTables.Visual.backgroundFill, raw: rootGradId)
        }
        b.setRow(
            node: b.rootNode,
            key: NvBlurTables.BlurSurface.key,
            words: NvBlurTables.BlurSurface.words,
            defaults: NvBlurTables.BlurSurface.defaults
        ) { r in
            TestWidgetSceneBuilder.setField(
                &r,
                NvBlurTables.BlurSurface.material,
                raw: NvBlurMaterial.ultraThin.rawValue
            )
            TestWidgetSceneBuilder.setField(&r, NvBlurTables.BlurSurface.intensity, raw: Float(0.75).bitPattern)
        }

        // Child badge has radial gradient + box shadow + non-identity transform.
        let badge = b.addChild(to: b.rootNode)
        let label = b.addChild(to: badge)
        Self.setText(b, node: label, "LIVE")
        b.setRow(
            node: badge,
            key: NvTables.Visual.key,
            words: NvTables.Visual.words,
            defaults: NvTables.Visual.defaults
        ) { r in
            TestWidgetSceneBuilder.setField(&r, NvTables.Visual.backgroundFill, raw: childRadialId)
            TestWidgetSceneBuilder.setField(&r, NvTables.Visual.boxShadows, raw: shadowId)
            TestWidgetSceneBuilder.setField(&r, NvTables.Visual.borderRadius, raw: Float(12).bitPattern)
        }
        b.setRow(
            node: badge,
            key: NvTables.Transform.key,
            words: NvTables.Transform.words,
            defaults: NvTables.Transform.defaults
        ) { r in
            TestWidgetSceneBuilder.setField(&r, NvTables.Transform.translateX, raw: Float(6).bitPattern)
            TestWidgetSceneBuilder.setField(&r, NvTables.Transform.translateY, raw: Float(-2).bitPattern)
            TestWidgetSceneBuilder.setField(&r, NvTables.Transform.scaleX, raw: Float(1.05).bitPattern)
            TestWidgetSceneBuilder.setField(&r, NvTables.Transform.scaleY, raw: Float(1.05).bitPattern)
            TestWidgetSceneBuilder.setField(&r, NvTables.Transform.rotateDeg, raw: Float(-4).bitPattern)
        }

        // Second child has an identity transform which must normalize to nil.
        let plain = b.addChild(to: b.rootNode)
        Self.setText(b, node: plain, "Plain")
        b.setRow(
            node: plain,
            key: NvTables.Transform.key,
            words: NvTables.Transform.words,
            defaults: NvTables.Transform.defaults
        ) { _ in }

        let scene = try Self.lower(b, family: .liveActivityLockScreen)
        let rootBg = try XCTUnwrap(scene.rootBackground)
        XCTAssertTrue(rootBg.hasVisibleSurface)
        if case let .linear(angleDeg, stops) = rootBg.backgroundFill {
            XCTAssertEqual(angleDeg, 135, accuracy: 0.001)
            XCTAssertEqual(stops.count, 2)
        } else {
            XCTFail("Expected hoisted linear gradient on rootBackground, got \(String(describing: rootBg.backgroundFill))")
        }
        XCTAssertEqual(rootBg.blurSurface?.material, .ultraThin)
        XCTAssertEqual(rootBg.blurSurface?.intensity ?? 0, 0.75, accuracy: 0.001)

        guard case let .vStack(_, _, children, _, rootStrippedStyle) = scene.root else {
            return XCTFail("Expected root vStack, got \(scene.root)")
        }
        XCTAssertNil(rootStrippedStyle.backgroundFill)
        XCTAssertNil(rootStrippedStyle.blurSurface)
        XCTAssertEqual(children.count, 2)

        guard case let .vStack(_, _, _, _, badgeStyle) = children[0] else {
            return XCTFail("Expected badge container, got \(children[0])")
        }
        if case let .radial(cx, cy, radius, stops) = badgeStyle.backgroundFill {
            XCTAssertEqual(cx, 0.5, accuracy: 0.001)
            XCTAssertEqual(cy, 0.5, accuracy: 0.001)
            XCTAssertEqual(radius, 0.9, accuracy: 0.001)
            XCTAssertEqual(stops.count, 2)
        } else {
            XCTFail("Expected radial gradient on child badge, got \(String(describing: badgeStyle.backgroundFill))")
        }
        XCTAssertEqual(badgeStyle.boxShadows, [shadow])
        XCTAssertEqual(badgeStyle.transform?.translateX ?? 0, 6, accuracy: 0.001)
        XCTAssertEqual(badgeStyle.transform?.translateY ?? 0, -2, accuracy: 0.001)
        XCTAssertEqual(badgeStyle.transform?.scaleX ?? 0, 1.05, accuracy: 0.001)
        XCTAssertEqual(badgeStyle.transform?.rotateDeg ?? 0, -4, accuracy: 0.001)

        guard case let .text(_, _, plainStyle) = children[1] else {
            return XCTFail("Expected plain text child, got \(children[1])")
        }
        XCTAssertNil(plainStyle.transform)
    }

    func testTransparentWrapperRespectsRichVisualAndMotionFields() {
        XCTAssertTrue(NvWidgetNodeStyle.empty.isTransparentWrapper)
        XCTAssertFalse(NvWidgetNodeStyle(monospacedDigit: true).isTransparentWrapper)
        XCTAssertFalse(NvWidgetNodeStyle(contentTransition: .numericText).isTransparentWrapper)
        XCTAssertFalse(NvWidgetNodeStyle(presenceTransition: .pushLeading).isTransparentWrapper)
        XCTAssertFalse(NvWidgetNodeStyle(animDurationMs: 250).isTransparentWrapper)
        XCTAssertFalse(NvWidgetNodeStyle(animCurve: .springBouncy).isTransparentWrapper)
        XCTAssertFalse(NvWidgetNodeStyle(transform: NvTransform2D(translateX: 4)).isTransparentWrapper)
        XCTAssertFalse(NvWidgetNodeStyle(blurSurface: NvBlurSurfaceProps(material: .thin)).isTransparentWrapper)
        XCTAssertFalse(
            NvWidgetNodeStyle(
                backgroundFill: .solid(Rgba(r: 255, g: 0, b: 0, a: 255))
            ).isTransparentWrapper
        )
        XCTAssertFalse(
            NvWidgetNodeStyle(
                boxShadows: [NvBoxShadow(offsetX: 0, offsetY: 2, blurRadius: 4, spreadRadius: 0, color: Rgba(r: 0, g: 0, b: 0, a: 64))]
            ).isTransparentWrapper
        )
    }

    @MainActor
    func testAnimationDurationClampingAndGradientAngleConvention() {
        XCTAssertEqual(nvWidgetEffectiveAnimationDurationSec(durationMs: 0), 0.35, accuracy: 0.0001)
        XCTAssertEqual(nvWidgetEffectiveAnimationDurationSec(durationMs: 400), 0.4, accuracy: 0.0001)
        XCTAssertEqual(nvWidgetEffectiveAnimationDurationSec(durationMs: 2_000), 2.0, accuracy: 0.0001)
        XCTAssertEqual(nvWidgetEffectiveAnimationDurationSec(durationMs: 9_999), 2.0, accuracy: 0.0001)

        #if canImport(SwiftUI)
        XCTAssertNil(nvWidgetResolveAnimation(durationMs: 0, curve: .default_))
        XCTAssertNotNil(nvWidgetResolveAnimation(durationMs: 300, curve: .default_))
        for curve in [
            NvWidgetsTables.Values.WidgetAnimCurve.linear,
            .easeIn,
            .easeOut,
            .easeInOut,
            .springSnappy,
            .springGentle,
            .springBouncy,
        ] {
            XCTAssertNotNil(nvWidgetResolveAnimation(durationMs: 0, curve: curve))
            XCTAssertNotNil(nvWidgetResolveAnimation(durationMs: 600, curve: curve))
        }

        // CSS 0deg points bottom -> top.
        let deg0 = nvWidgetLinearGradientUnitPoints(angleDeg: 0)
        XCTAssertEqual(deg0.start.x, 0.5, accuracy: 0.001)
        XCTAssertEqual(deg0.start.y, 1.0, accuracy: 0.001)
        XCTAssertEqual(deg0.end.x, 0.5, accuracy: 0.001)
        XCTAssertEqual(deg0.end.y, 0.0, accuracy: 0.001)

        // CSS 90deg points left -> right.
        let deg90 = nvWidgetLinearGradientUnitPoints(angleDeg: 90)
        XCTAssertEqual(deg90.start.x, 0.0, accuracy: 0.001)
        XCTAssertEqual(deg90.start.y, 0.5, accuracy: 0.001)
        XCTAssertEqual(deg90.end.x, 1.0, accuracy: 0.001)
        XCTAssertEqual(deg90.end.y, 0.5, accuracy: 0.001)

        // CSS 180deg points top -> bottom.
        let deg180 = nvWidgetLinearGradientUnitPoints(angleDeg: 180)
        XCTAssertEqual(deg180.start.x, 0.5, accuracy: 0.001)
        XCTAssertEqual(deg180.start.y, 0.0, accuracy: 0.001)
        XCTAssertEqual(deg180.end.x, 0.5, accuracy: 0.001)
        XCTAssertEqual(deg180.end.y, 1.0, accuracy: 0.001)

        // Verify concrete SwiftUI view instantiation with all rich visual & motion modifiers.
        let scene = NvWidgetScene(
            family: .liveActivityLockScreen,
            rootBackground: NvWidgetRootBackground(
                backgroundFill: .linear(
                    angleDeg: 90,
                    stops: [
                        NvGradientStop(offset: 0, color: Rgba(r: 10, g: 20, b: 30, a: 255)),
                        NvGradientStop(offset: 1, color: Rgba(r: 40, g: 50, b: 60, a: 255)),
                    ]
                ),
                blurSurface: NvBlurSurfaceProps(material: .regular, intensity: 0.8)
            ),
            root: .vStack(
                alignment: .leading,
                spacing: 6,
                children: [
                    .text(
                        "12:34",
                        textStyle: .default,
                        style: NvWidgetNodeStyle(
                            monospacedDigit: true,
                            contentTransition: .numericTextCountdown,
                            presenceTransition: .blurReplace,
                            animDurationMs: 450,
                            animCurve: .springSnappy,
                            nodeKey: 0xAA01
                        )
                    ),
                    .vStack(
                        alignment: .center,
                        spacing: 0,
                        children: [.text("Badge", textStyle: .default, style: .empty)],
                        overlays: [],
                        style: NvWidgetNodeStyle(
                            backgroundFill: .radial(
                                centerX: 0.5,
                                centerY: 0.5,
                                radius: 1.0,
                                stops: [
                                    NvGradientStop(offset: 0, color: Rgba(r: 255, g: 120, b: 40, a: 255)),
                                    NvGradientStop(offset: 1, color: Rgba(r: 220, g: 40, b: 40, a: 255)),
                                ]
                            ),
                            boxShadows: [
                                NvBoxShadow(
                                    offsetX: 0,
                                    offsetY: 2,
                                    blurRadius: 8,
                                    spreadRadius: 0,
                                    color: Rgba(r: 0, g: 0, b: 0, a: 80)
                                ),
                            ],
                            transform: NvTransform2D(translateX: 2, translateY: -1, scaleX: 1.02, scaleY: 1.02, rotateDeg: 2),
                            cornerRadius: 10,
                            presenceTransition: .pushLeading,
                            nodeKey: 0xAA02
                        )
                    ),
                ],
                overlays: [],
                style: NvWidgetNodeStyle(animDurationMs: 350, animCurve: .easeInOut)
            )
        )
        let view = NvWidgetRootView(scene: scene, renderInlineContainerBackground: true, animationRev: 7)
        _ = view.body
        #endif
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
        let renderer = ImageRenderer(
            content: NvWidgetRootView(scene: compactScene)
                .frame(width: 60, height: 30)
        )
        renderer.scale = 1
        let cgImage = try XCTUnwrap(renderer.cgImage)
        var px = [UInt8](repeating: 0, count: 60 * 30 * 4)
        let ctx = try XCTUnwrap(CGContext(
            data: &px,
            width: 60,
            height: 30,
            bitsPerComponent: 8,
            bytesPerRow: 60 * 4,
            space: CGColorSpace(name: CGColorSpace.sRGB)!,
            bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue | CGBitmapInfo.byteOrder32Big.rawValue
        ))
        ctx.draw(cgImage, in: CGRect(x: 0, y: 0, width: 60, height: 30))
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
