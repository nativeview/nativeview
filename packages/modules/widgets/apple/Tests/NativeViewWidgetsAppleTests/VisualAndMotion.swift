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
    #if canImport(CoreGraphics)
    @MainActor
    internal static func renderRGBA<V: View>(_ view: V, width: Int, height: Int) throws -> [UInt8] {
        let renderer = ImageRenderer(content: view.frame(width: CGFloat(width), height: CGFloat(height)))
        renderer.scale = 1
        let cgImage = try XCTUnwrap(renderer.cgImage)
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
        ctx.draw(cgImage, in: CGRect(x: 0, y: 0, width: width, height: height))
        return px
    }

    private static func pixel(_ px: [UInt8], width: Int, x: Int, y: Int) -> (r: UInt8, g: UInt8, b: UInt8, a: UInt8) {
        let i = (y * width + x) * 4
        return (px[i], px[i + 1], px[i + 2], px[i + 3])
    }
    #endif

    @MainActor
    func testDiagonalRectangularLinearAndEllipticalRadialGradients() throws {
        // 45 deg on a 1x1 square hits bottom-left (0, 1) -> top-right (1, 0).
        let sq45 = nvWidgetLinearGradientUnitPoints(angleDeg: 45, size: CGSize(width: 1, height: 1))
        XCTAssertEqual(sq45.start.x, 0.0, accuracy: 1e-4)
        XCTAssertEqual(sq45.start.y, 1.0, accuracy: 1e-4)
        XCTAssertEqual(sq45.end.x, 1.0, accuracy: 1e-4)
        XCTAssertEqual(sq45.end.y, 0.0, accuracy: 1e-4)

        // 45 deg on 200x100 rectangle: halfLen = 75*sqrt(2) -> (25, 125) to (175, -25) -> (0.125, 1.25) to (0.875, -0.25).
        let rect45 = nvWidgetLinearGradientUnitPoints(angleDeg: 45, size: CGSize(width: 200, height: 100))
        XCTAssertEqual(rect45.start.x, 0.125, accuracy: 1e-4)
        XCTAssertEqual(rect45.start.y, 1.25, accuracy: 1e-4)
        XCTAssertEqual(rect45.end.x, 0.875, accuracy: 1e-4)
        XCTAssertEqual(rect45.end.y, -0.25, accuracy: 1e-4)

        // Non-finite angle sanitizes to 180 deg (top -> bottom); zero size stays finite.
        let nanPts = nvWidgetLinearGradientUnitPoints(angleDeg: .nan, size: .zero)
        XCTAssertEqual(nanPts.start.x, 0.5, accuracy: 1e-4)
        XCTAssertEqual(nanPts.start.y, 0.0, accuracy: 1e-4)
        XCTAssertEqual(nanPts.end.x, 0.5, accuracy: 1e-4)
        XCTAssertEqual(nanPts.end.y, 1.0, accuracy: 1e-4)

        // Elliptical radial geometry matches core/tables/src/paint.rs: rx = r*w*0.5, ry = r*h*0.5.
        let rg = nvWidgetRadialGradientGeometry(centerX: 0.25, centerY: 0.75, radius: 0.8, size: CGSize(width: 200, height: 100))
        XCTAssertEqual(rg.rx, 80, accuracy: 1e-4)
        XCTAssertEqual(rg.ry, 40, accuracy: 1e-4)
        XCTAssertEqual(rg.scaleX, 1.0, accuracy: 1e-4)
        XCTAssertEqual(rg.scaleY, 0.5, accuracy: 1e-4)

        #if canImport(CoreGraphics)
        // Pixel check: 200x100 elliptical radial (r=0.6 -> rx=60, ry=30); (145,50) is inside (red), (100,95) is outside (blue).
        let radialScene = NvWidgetScene(
            family: .liveActivityDynamicIslandExpandedBottom,
            root: .vStack(
                alignment: .center, spacing: 0, children: [], overlays: [],
                style: NvWidgetNodeStyle(
                    backgroundFill: .radial(centerX: 0.5, centerY: 0.5, radius: 0.6, stops: [
                        NvGradientStop(offset: 0.0, color: Rgba(r: 240, g: 20, b: 20, a: 255)),
                        NvGradientStop(offset: 0.98, color: Rgba(r: 240, g: 20, b: 20, a: 255)),
                        NvGradientStop(offset: 1.0, color: Rgba(r: 20, g: 40, b: 240, a: 255)),
                    ]),
                    size: NvWidgetSizeConstraint(width: 200, height: 100)
                )
            )
        )
        let px = try Self.renderRGBA(NvWidgetRootView(scene: radialScene), width: 200, height: 100)
        let insideX = Self.pixel(px, width: 200, x: 145, y: 50)
        let outsideY = Self.pixel(px, width: 200, x: 100, y: 95)
        XCTAssertGreaterThan(insideX.r, 180)
        XCTAssertLessThan(insideX.b, 80)
        XCTAssertGreaterThan(outsideY.b, 180, "Elliptical ry=30 must put (100,95) outside gradient")
        XCTAssertLessThan(outsideY.r, 80)
        #endif
    }

    @MainActor
    func testBlurIntensityZeroShadowStackingSpreadAndInlineRootBgFalse() throws {
        // >3 outer shadows keep CSS stacking order (index 0 last -> paints on top) without truncation.
        let five = (0..<5).map { i in
            NvBoxShadow(offsetX: Float(i), offsetY: 0, blurRadius: 0, spreadRadius: Float(i + 1), color: Rgba(r: 255, g: 0, b: 0, a: 255))
        } + [
            NvBoxShadow(offsetX: 0, offsetY: 0, blurRadius: 2, spreadRadius: 0, color: Rgba(r: 0, g: 0, b: 0, a: 255), inset: true),
            NvBoxShadow(offsetX: 0, offsetY: 0, blurRadius: 2, spreadRadius: 0, color: Rgba(r: 0, g: 0, b: 0, a: 0)),
        ]
        let ordered = nvWidgetOrderedOuterShadows(five)
        XCTAssertEqual(ordered.map(\.offsetX), [4, 3, 2, 1, 0])

        // Root card hoisting strips boxShadows so stripped container never shadows child text.
        let b = TestWidgetSceneBuilder()
        let shadowId = b.addResource(kind: NvBoxShadowsView.resourceKind, bytes: Self.makeBoxShadowBytes([five[0]]))
        b.setRow(node: b.rootNode, key: NvTables.Visual.key, words: NvTables.Visual.words, defaults: NvTables.Visual.defaults) { r in
            TestWidgetSceneBuilder.setField(&r, NvTables.Visual.background, raw: Rgba(r: 20, g: 30, b: 40, a: 255).packed)
            TestWidgetSceneBuilder.setField(&r, NvTables.Visual.borderRadius, raw: Float(12).bitPattern)
            TestWidgetSceneBuilder.setField(&r, NvTables.Visual.boxShadows, raw: shadowId)
        }
        let t = b.addChild(to: b.rootNode)
        Self.setText(b, node: t, "Card")
        let loweredCard = try Self.lower(b, family: .systemMedium)
        XCTAssertEqual(loweredCard.root.nodeStyle?.boxShadows ?? [], [])

        #if canImport(CoreGraphics)
        // Blur intensity == 0 skips Material; tint still renders at its own alpha.
        let zeroBlur = NvWidgetScene(
            family: .liveActivityDynamicIslandExpandedBottom,
            root: .vStack(alignment: .center, spacing: 0, children: [], overlays: [], style: NvWidgetNodeStyle(
                blurSurface: NvBlurSurfaceProps(material: .thick, intensity: 0, tint: nil),
                size: NvWidgetSizeConstraint(width: 24, height: 24)
            ))
        )
        let zeroBlurPx = Self.pixel(try Self.renderRGBA(NvWidgetRootView(scene: zeroBlur), width: 24, height: 24), width: 24, x: 12, y: 12)
        XCTAssertEqual(zeroBlurPx.a, 0, "intensity == 0 without tint must render transparent")

        let tintOnlyBlur = NvWidgetScene(
            family: .liveActivityDynamicIslandExpandedBottom,
            root: .vStack(alignment: .center, spacing: 0, children: [], overlays: [], style: NvWidgetNodeStyle(
                blurSurface: NvBlurSurfaceProps(material: .thick, intensity: 0, tint: Rgba(r: 0, g: 220, b: 0, a: 255)),
                size: NvWidgetSizeConstraint(width: 24, height: 24)
            ))
        )
        let tintPx = Self.pixel(try Self.renderRGBA(NvWidgetRootView(scene: tintOnlyBlur), width: 24, height: 24), width: 24, x: 12, y: 12)
        XCTAssertGreaterThan(tintPx.g, 180, "tint alpha must not be multiplied by blur.intensity")

        // Box shadow spread & CSS stacking order: index 0 (red, spread 6) paints over index 1 (blue, spread 12).
        let shadowScene = NvWidgetScene(
            family: .liveActivityDynamicIslandExpandedBottom,
            root: .vStack(alignment: .center, spacing: 0, children: [], overlays: [], style: NvWidgetNodeStyle(
                background: .fixed(Rgba(r: 255, g: 255, b: 255, a: 255)),
                boxShadows: [
                    NvBoxShadow(offsetX: 0, offsetY: 0, blurRadius: 0, spreadRadius: 6, color: Rgba(r: 255, g: 0, b: 0, a: 255)),
                    NvBoxShadow(offsetX: 0, offsetY: 0, blurRadius: 0, spreadRadius: 12, color: Rgba(r: 0, g: 0, b: 255, a: 255)),
                ],
                size: NvWidgetSizeConstraint(width: 40, height: 40)
            ))
        )
        let sPx = try Self.renderRGBA(NvWidgetRootView(scene: shadowScene), width: 100, height: 100)
        XCTAssertGreaterThan(Self.pixel(sPx, width: 100, x: 50, y: 50).g, 200)
        let innerRing = Self.pixel(sPx, width: 100, x: 73, y: 50)
        let outerRing = Self.pixel(sPx, width: 100, x: 79, y: 50)
        XCTAssertGreaterThan(innerRing.r, 200, "CSS shadow[0] must paint on top within spread 6")
        XCTAssertLessThan(innerRing.b, 50)
        XCTAssertGreaterThan(outerRing.b, 200, "CSS shadow[1] must extend to spread 12 behind shadow[0]")
        XCTAssertEqual(Self.pixel(sPx, width: 100, x: 92, y: 50).a, 0)

        // renderInlineContainerBackground: false omits inline Lock Screen fill; true paints it.
        let lockScene = NvWidgetScene(
            family: .liveActivityLockScreen,
            rootBackground: NvWidgetRootBackground(background: .fixed(Rgba(r: 220, g: 30, b: 30, a: 255))),
            root: .vStack(
                alignment: .center, spacing: 0,
                children: [.text("42", textStyle: .default, style: NvWidgetNodeStyle(presenceTransition: .opacity, nodeKey: 7))],
                overlays: [NvWidgetOverlayItem(
                    alignment: .topTrailing,
                    node: .text("!", textStyle: .default, style: NvWidgetNodeStyle(presenceTransition: .scale, nodeKey: 8))
                )],
                style: NvWidgetNodeStyle(
                    size: NvWidgetSizeConstraint(fillWidth: true, fillHeight: true),
                    monospacedDigit: true,
                    presenceTransition: .scale,
                    animDurationMs: 300,
                    nodeKey: 1
                )
            )
        )
        let noInline = Self.pixel(
            try Self.renderRGBA(NvWidgetRootView(scene: lockScene, renderInlineContainerBackground: false, animationRev: 2), width: 40, height: 40),
            width: 40, x: 2, y: 2
        )
        let withInline = Self.pixel(
            try Self.renderRGBA(NvWidgetRootView(scene: lockScene, renderInlineContainerBackground: true, animationRev: 2), width: 40, height: 40),
            width: 40, x: 2, y: 2
        )
        XCTAssertEqual(noInline.a, 0)
        XCTAssertGreaterThan(withInline.r, 180)
        _ = NvWidgetRootView(scene: loweredCard, renderInlineContainerBackground: false, animationRev: 1).body
        for ct in [
            NvWidgetsTables.Values.WidgetContentTransition.default_, .identity, .interpolate,
            .numericText, .numericTextCountdown, .opacity,
        ] {
            _ = nvWidgetContentTransition(ct)
        }
        for pt in [
            NvWidgetsTables.Values.WidgetPresenceTransition.default_, .identity, .opacity, .scale,
            .moveLeading, .moveTrailing, .moveTop, .moveBottom, .pushLeading, .pushTrailing, .blurReplace,
        ] {
            _ = nvWidgetPresenceTransition(pt)
        }
        #endif
    }
    #endif
}
