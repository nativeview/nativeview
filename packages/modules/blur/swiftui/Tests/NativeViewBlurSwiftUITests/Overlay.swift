import CNvAbi
import CoreGraphics
import Foundation
import NativeViewBlurApple
import NativeViewBlurAppleCore
import NativeViewBlurSwiftUI
import NativeViewHost
import NativeViewSwiftUI
import NativeViewSwiftUITestSupport
import SwiftUI
import XCTest

#if os(macOS)
import AppKit
#endif

private func putBlurRow(
    _ d: NvSwiftUISceneDouble,
    node: NodeId,
    material: UInt32,
    intensity: Float,
    tint: UInt32? = nil
) {
    d.edit(
        NvBlurTables.BlurSurface.key,
        words: NvBlurTables.BlurSurface.words,
        sparse: true,
        defaults: NvBlurTables.BlurSurface.defaults,
        node,
        primary: true
    ) { w in
        NvSwiftUISceneDouble.put(&w, NvBlurTables.BlurSurface.material, material)
        NvSwiftUISceneDouble.put(&w, NvBlurTables.BlurSurface.intensity, intensity.bitPattern)
        if let tint {
            NvSwiftUISceneDouble.put(&w, NvBlurTables.BlurSurface.tint, tint)
        } else {
            let f = NvBlurTables.BlurSurface.tint
            w[Int(f.word)] &= ~(UInt32(1) << f.shift)
            w[Int(f.valWord)] = 0
        }
    }
}

#if os(macOS)
@MainActor
private func findBlurViews(in root: NSView) -> [NvAppleBlurSurfaceView] {
    var out: [NvAppleBlurSurfaceView] = []
    if let blur = root as? NvAppleBlurSurfaceView {
        out.append(blur)
    }
    for sub in root.subviews {
        out.append(contentsOf: findBlurViews(in: sub))
    }
    return out
}

@MainActor
private func pumpRunLoop(_ seconds: TimeInterval = 0.05) {
    RunLoop.main.run(until: Date(timeIntervalSinceNow: seconds))
}

@MainActor
private func renderOffscreen(_ view: NSView) throws -> NSBitmapImageRep {
    let size = view.bounds.size
    let rep = try XCTUnwrap(
        NSBitmapImageRep(
            bitmapDataPlanes: nil,
            pixelsWide: Int(size.width),
            pixelsHigh: Int(size.height),
            bitsPerSample: 8,
            samplesPerPixel: 4,
            hasAlpha: true,
            isPlanar: false,
            colorSpaceName: .deviceRGB,
            bytesPerRow: 0,
            bitsPerPixel: 0
        )
    )
    rep.size = size
    view.cacheDisplay(in: view.bounds, to: rep)
    return rep
}

@MainActor
private func srgbColor(_ rep: NSBitmapImageRep, x: Int, y: Int) throws -> NSColor {
    let raw = try XCTUnwrap(rep.colorAt(x: x, y: y))
    return try XCTUnwrap(raw.usingColorSpace(.sRGB))
}
#endif

final class BlurSwiftUITests: XCTestCase {
    private var d: NvSwiftUISceneDouble { NvSwiftUISceneDouble.shared }

    override func setUp() {
        super.setUp()
        NvSwiftUISceneDouble.shared.reset()
    }

    func testSwiftUIMaterialMappingCoversAllSixTiers() {
        XCTAssertEqual(NvBlurMaterial.allCases.count, 6)
        for mat in NvBlurMaterial.allCases {
            _ = mat.swiftUIMaterial
        }
    }

    @MainActor
    func testPassiveCanvasFallbackPaintsTintedBlurAndClampsIntensity() throws {
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 200, height: 120))
        let blur = d.addNode(parent: root, rect: CGRect(x: 20, y: 20, width: 160, height: 80))
        d.setChildren(root, [blur])
        d.edit(NvTables.Visual.key, words: NvTables.Visual.words, sparse: false, defaults: NvTables.Visual.defaults, root) {
            NvSwiftUISceneDouble.put(&$0, NvTables.Visual.background, Rgba.pack(230, 30, 30))
        }
        d.edit(NvTables.Visual.key, words: NvTables.Visual.words, sparse: false, defaults: NvTables.Visual.defaults, blur) {
            NvSwiftUISceneDouble.put(&$0, NvTables.Visual.borderRadius, Float(16).bitPattern)
        }
        putBlurRow(d, node: blur, material: NvBlurMaterial.thick.rawValue, intensity: 0.9, tint: Rgba.pack(20, 70, 240, 160))

        let registry = NvSwiftUIComponentRegistry(overlays: [NvBlurSurfaceOverlayComponent()])
        let controller = try d.makeController(surfaceId: 90, components: registry)
        controller.store.sync()

        let descs = controller.store.blurSurfaces()
        XCTAssertEqual(descs.count, 1)
        XCTAssertEqual(descs[0].id, blur)
        XCTAssertEqual(descs[0].cornerRadius, 16, accuracy: 1e-4)
        XCTAssertEqual(descs[0].props.material, .thick)
        XCTAssertEqual(descs[0].props.intensity, 0.9, accuracy: 1e-4)
        XCTAssertEqual(descs[0].props.tint?.packed, Rgba.pack(20, 70, 240, 160))

        // Offscreen canvas snapshot renders the passive fallback path when overlay is not skipped.
        let cg = try XCTUnwrap(nvRenderScene(controller.store, width: 200, height: 120))
        let blueTinted = nvCountPixels(cg, in: CGRect(x: 40, y: 40, width: 100, height: 40)) { _, _, b, _ in b > 100 }
        XCTAssertGreaterThan(blueTinted, 1000, "passive fallback must paint tinted blur interior")
        let redOutside = nvCountPixels(cg, in: CGRect(x: 2, y: 2, width: 12, height: 12)) { r, _, b, _ in r > 180 && b < 60 }
        XCTAssertGreaterThan(redOutside, 100, "backdrop outside blur bounds stays red")
    }

    #if os(macOS)
    @MainActor
    func testLiveNSHostingViewMountsVisualEffectViewCompositesPixelsClipsRadiusAndDetaches() throws {
        let _ = NSApplication.shared

        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 400, height: 300))
        let backdrop = d.addNode(parent: root, rect: CGRect(x: 0, y: 0, width: 320, height: 220))
        let blurNode = d.addNode(parent: root, rect: CGRect(x: 20, y: 20, width: 240, height: 110))
        d.setChildren(root, [backdrop, blurNode])

        d.edit(NvTables.Visual.key, words: NvTables.Visual.words, sparse: false, defaults: NvTables.Visual.defaults, backdrop) {
            NvSwiftUISceneDouble.put(&$0, NvTables.Visual.background, Rgba.pack(230, 30, 30))
        }
        d.edit(NvTables.Visual.key, words: NvTables.Visual.words, sparse: false, defaults: NvTables.Visual.defaults, blurNode) {
            NvSwiftUISceneDouble.put(&$0, NvTables.Visual.borderRadius, Float(20).bitPattern)
            NvSwiftUISceneDouble.put(&$0, NvTables.Visual.opacity, Float(0.8).bitPattern)
        }
        putBlurRow(d, node: blurNode, material: NvBlurMaterial.ultraThin.rawValue, intensity: 0.75, tint: nil)

        let registry = NvSwiftUIComponentRegistry(overlays: [NvBlurSurfaceOverlayComponent()])
        let controller = try d.makeController(surfaceId: 91, components: registry)
        controller.store.sync()

        weak var weakBlurView: NvAppleBlurSurfaceView?

        try autoreleasepool {
            let hosting = NSHostingView(rootView: NvSceneCanvasView(controller: controller))
            hosting.frame = CGRect(x: 0, y: 0, width: 400, height: 300)
            let window = NSWindow(
                contentRect: NSRect(x: 0, y: 0, width: 400, height: 300),
                styleMask: [.titled],
                backing: .buffered,
                defer: false
            )
            window.contentView = hosting
            hosting.layoutSubtreeIfNeeded()
            pumpRunLoop(0.08)

            let blurViews = findBlurViews(in: hosting)
            XCTAssertEqual(blurViews.count, 1, "SwiftUI must mount exactly one live NSVisualEffectView")
            let blurView = try XCTUnwrap(blurViews.first)
            weakBlurView = blurView

            // 1. Verify initial NSVisualEffectView material, alpha (0.8 * 0.75 = 0.6), and corner radius.
            XCTAssertEqual(blurView.material, .underPageBackground)
            XCTAssertEqual(blurView.nvEffectiveAlpha, 0.6, accuracy: 1e-3)
            XCTAssertEqual(Double(blurView.alphaValue), 0.6, accuracy: 1e-3)
            XCTAssertEqual(blurView.nvBlurCornerRadius, 20.0, accuracy: 1e-3)
            XCTAssertEqual(blurView.layer?.masksToBounds, true)
            XCTAssertEqual(blurView.nvTintOverlayView?.layer?.cornerRadius ?? -1, 20.0, accuracy: 1e-3)

            // 2. Sweep all 6 BlurMaterial cases through live SwiftUI store sync and assert NSVisualEffectMaterial.
            let expectedMaterials: [(NvBlurMaterial, NSVisualEffectView.Material)] = [
                (.thin, .popover),
                (.regular, .sidebar),
                (.thick, .headerView),
                (.chrome, .titlebar),
                (.systemMaterial, .contentBackground),
                (.ultraThin, .underPageBackground),
            ]
            for (mat, expected) in expectedMaterials {
                putBlurRow(d, node: blurNode, material: mat.rawValue, intensity: 1.0, tint: nil)
                d.edit(NvTables.Visual.key, words: NvTables.Visual.words, sparse: false, defaults: NvTables.Visual.defaults, blurNode) {
                    NvSwiftUISceneDouble.put(&$0, NvTables.Visual.borderRadius, Float(20).bitPattern)
                    NvSwiftUISceneDouble.put(&$0, NvTables.Visual.opacity, Float(1.0).bitPattern)
                }
                d.frameId += 1
                controller.store.sync()
                hosting.layoutSubtreeIfNeeded()
                pumpRunLoop(0.03)
                XCTAssertEqual(blurView.material, expected, "material mismatch for \(mat)")
            }

            // 3. Render zero-tint vs semi-transparent blue tint offscreen pixels & verify rounded corner clip.
            putBlurRow(d, node: blurNode, material: NvBlurMaterial.regular.rawValue, intensity: 1.0, tint: nil)
            d.frameId += 1
            controller.store.sync()
            hosting.layoutSubtreeIfNeeded()
            pumpRunLoop(0.05)

            let repZeroTint = try renderOffscreen(hosting)
            let zeroInside = try srgbColor(repZeroTint, x: 60, y: 60)

            putBlurRow(
                d,
                node: blurNode,
                material: NvBlurMaterial.regular.rawValue,
                intensity: 1.0,
                tint: Rgba.pack(20, 60, 240, 128)
            )
            d.frameId += 1
            controller.store.sync()
            hosting.layoutSubtreeIfNeeded()
            pumpRunLoop(0.05)

            XCTAssertTrue(blurView.nvHasTint)
            XCTAssertEqual(blurView.nvTintRgba, Rgba.pack(20, 60, 240, 128))
            let repTinted = try renderOffscreen(hosting)
            let tintedInside = try srgbColor(repTinted, x: 60, y: 60)
            let outsideBackdrop = try srgbColor(repTinted, x: 10, y: 10)
            // Corner pixel (21, 21) lies inside (20,20,240,110) but outside the r=20 circle.
            let clippedCorner = try srgbColor(repTinted, x: 21, y: 21)

            XCTAssertEqual(blurView.nvBlurCornerRadius, 20.0, accuracy: 1e-3)
            XCTAssertNotNil(blurView.maskImage, "r=20 NSVisualEffectView must install stretchable maskImage")
            XCTAssertGreaterThan(
                tintedInside.blueComponent,
                zeroInside.blueComponent + 0.15,
                "semi-transparent blue tint must visibly shift rendered blur pixels"
            )
            XCTAssertLessThan(tintedInside.blueComponent, 0.95, "semi-transparent tint must blend, not go solid")
            XCTAssertGreaterThan(outsideBackdrop.redComponent, 0.70)
            XCTAssertLessThan(outsideBackdrop.blueComponent, 0.30)
            XCTAssertGreaterThan(clippedCorner.redComponent, 0.70, "r=20 rounded corner must clip tint/blur cleanly")
            XCTAssertLessThan(clippedCorner.blueComponent, 0.30, "r=20 rounded corner must not bleed blue tint")

            // 3b. Resetting border_radius to 0 removes corner mask so (21, 21) renders tinted blur.
            d.edit(NvTables.Visual.key, words: NvTables.Visual.words, sparse: false, defaults: NvTables.Visual.defaults, blurNode) {
                NvSwiftUISceneDouble.put(&$0, NvTables.Visual.borderRadius, Float(0).bitPattern)
                NvSwiftUISceneDouble.put(&$0, NvTables.Visual.opacity, Float(1.0).bitPattern)
            }
            d.frameId += 1
            controller.store.sync()
            hosting.layoutSubtreeIfNeeded()
            pumpRunLoop(0.05)
            XCTAssertEqual(blurView.nvBlurCornerRadius, 0.0, accuracy: 1e-3)
            XCTAssertNil(blurView.maskImage)
            let repSquare = try renderOffscreen(hosting)
            let squareCorner = try srgbColor(repSquare, x: 21, y: 21)
            XCTAssertGreaterThan(squareCorner.blueComponent, zeroInside.blueComponent + 0.15)

            // 4. Hidden visibility removes the blur overlay and reveals the red backdrop at (60, 60).
            d.edit(NvTables.Visual.key, words: NvTables.Visual.words, sparse: false, defaults: NvTables.Visual.defaults, blurNode) {
                NvSwiftUISceneDouble.put(&$0, NvTables.Visual.visibility, UInt32(NV_VISIBILITY_HIDDEN))
            }
            d.frameId += 1
            controller.store.sync()
            hosting.layoutSubtreeIfNeeded()
            pumpRunLoop(0.05)

            XCTAssertEqual(controller.store.blurSurfaces().count, 0)
            let repHidden = try renderOffscreen(hosting)
            let revealed = try srgbColor(repHidden, x: 60, y: 60)
            XCTAssertGreaterThan(revealed.redComponent, 0.70)
            XCTAssertLessThan(revealed.blueComponent, 0.30)

            // 5. Detach cleanup: removing the BlurSurface node unmounts `NSVisualEffectView`.
            d.setChildren(root, [backdrop])
            d.frameId += 1
            controller.store.sync()
            hosting.layoutSubtreeIfNeeded()
            pumpRunLoop(0.05)

            XCTAssertTrue(findBlurViews(in: hosting).isEmpty, "removed blur node must unmount NSVisualEffectView")
            XCTAssertNil(weakBlurView?.superview, "dismantled NSVisualEffectView must have nil superview")
            XCTAssertEqual(weakBlurView?.nvEffectiveAlpha ?? 0, 0, accuracy: 1e-4)

            window.contentView = nil
        }
        pumpRunLoop(0.05)
        XCTAssertNil(weakBlurView, "NSVisualEffectView must deallocate with zero retain cycles on detach")
    }
    #endif
}
