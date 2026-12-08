import AppKit
import CoreGraphics
import NativeViewBlurApple
import NativeViewBlurAppleCore
import NativeViewBlurSwiftUI
import NativeViewHost
import NativeViewSwiftUI
import ShowcaseUI
import SwiftUI
import XCTest

@MainActor
private func findViews<T: NSView>(_ type: T.Type, in root: NSView) -> [T] {
    var result: [T] = []
    if let match = root as? T {
        result.append(match)
    }
    for child in root.subviews {
        result.append(contentsOf: findViews(type, in: child))
    }
    return result
}

private func pumpRunLoop(_ seconds: TimeInterval = 0.04) {
    RunLoop.main.run(until: Date().addingTimeInterval(seconds))
}

final class OverlayMappingTests: XCTestCase {
    @MainActor
    func testAllSixMaterialsMapThroughBlurOverlayComponentAndMountVisualEffectView() throws {
        let _ = NSApplication.shared
        XCTAssertEqual(ShowcaseMaterials.all.count, 6)
        XCTAssertEqual(Set(ShowcaseMaterials.all).count, 6)

        let expectedAppKit: [(NvBlurMaterial, NSVisualEffectView.Material)] = [
            (.ultraThin, .underPageBackground),
            (.thin, .popover),
            (.regular, .sidebar),
            (.thick, .headerView),
            (.chrome, .titlebar),
            (.systemMaterial, .contentBackground),
        ]

        let bridge = try BlurShowcaseSceneBridge()
        let hosting = NSHostingView(rootView: NvSceneCanvasView(controller: bridge.controller))
        hosting.frame = CGRect(origin: .zero, size: ShowcaseBackdrop.stageSize)
        let window = NSWindow(
            contentRect: NSRect(origin: .zero, size: ShowcaseBackdrop.stageSize),
            styleMask: [.titled],
            backing: .buffered,
            defer: false
        )
        window.contentView = hosting
        defer { window.contentView = nil }

        hosting.layoutSubtreeIfNeeded()
        pumpRunLoop(0.06)

        for (material, expected) in expectedAppKit {
            _ = material.swiftUIMaterial
            var config = BlurShowcaseConfig(material: material, intensity: 1.0, tint: .clear, cornerCurve: .continuous)
            bridge.update(config: config)
            hosting.layoutSubtreeIfNeeded()
            pumpRunLoop(0.03)

            let desc = try XCTUnwrap(bridge.currentDescriptor, "descriptor missing for \(material)")
            XCTAssertEqual(desc.props.material, material)
            XCTAssertGreaterThan(desc.frame.width, 0)
            XCTAssertGreaterThan(desc.frame.height, 0)
            XCTAssertTrue(desc.hasForegroundContent)

            let anyDesc = NvAnyOverlayDescriptor(
                id: desc.id,
                tableKey: bridge.overlayComponent.tableKey,
                frame: desc.frame,
                visibleClip: desc.visibleClip,
                opacity: 1.0,
                payload: desc
            )
            let mountedView = bridge.overlayComponent.makeView(descriptor: anyDesc, controller: bridge.controller)
            XCTAssertNotNil(mountedView)

            let blurViews = findViews(NvAppleBlurSurfaceView.self, in: hosting)
            XCTAssertEqual(blurViews.count, 1, "expected 1 live NSVisualEffectView for \(material)")
            let blurView = try XCTUnwrap(blurViews.first)
            XCTAssertEqual(blurView.material, expected, "unexpected AppKit material for \(material)")
            XCTAssertGreaterThan(blurView.bounds.width, 0)
            XCTAssertGreaterThan(blurView.bounds.height, 0)

            config.material = ShowcaseMaterials.next(after: material)
            XCTAssertNotEqual(config.material, material)
        }
    }

    @MainActor
    func testIntensityClampingAndSanitizationMatchRustSpec() throws {
        let cases: [(raw: Float, expected: Float)] = [
            (-0.75, 0.0),
            (0.0, 0.0),
            (0.25, 0.25),
            (0.6, 0.6),
            (1.0, 1.0),
            (2.5, 1.0),
            (.nan, 1.0),
            (.infinity, 1.0),
            (-.infinity, 1.0),
        ]

        let bridge = try BlurShowcaseSceneBridge()
        for entry in cases {
            let config = BlurShowcaseConfig(material: .thick, intensity: entry.raw, tint: .clear)
            XCTAssertEqual(config.sanitizedProps.intensity, entry.expected, accuracy: 1e-6)
            XCTAssertEqual(config.effectiveBlurPx, 24.0 * entry.expected, accuracy: 1e-4)

            bridge.update(config: config)
            let desc = try XCTUnwrap(bridge.currentDescriptor)
            XCTAssertEqual(desc.props.intensity, entry.expected, accuracy: 1e-5)
        }
    }

    @MainActor
    func testTintTogglingProducesDistinctDescriptorsMatchingRustPresets() throws {
        let bridge = try BlurShowcaseSceneBridge()
        var packedTints: [UInt32?] = []

        for tint in ShowcaseTint.allCases {
            let config = BlurShowcaseConfig(material: .regular, intensity: 0.85, tint: tint)
            bridge.update(config: config)
            let desc = try XCTUnwrap(bridge.currentDescriptor)
            XCTAssertEqual(desc.props.tint, tint.rgba, "tint mismatch for \(tint)")
            packedTints.append(desc.props.tint?.packed)
        }

        XCTAssertNil(packedTints[0], "clear preset must carry nil tint")
        XCTAssertEqual(packedTints[1], Rgba.pack(241, 245, 249, 46))
        XCTAssertEqual(packedTints[2], Rgba.pack(49, 46, 129, 112))
        XCTAssertEqual(packedTints[3], Rgba.pack(217, 119, 6, 84))
        XCTAssertEqual(Set(packedTints.compactMap { $0 }).count, 3, "non-clear tint presets must be distinct")
    }

    @MainActor
    func testCornerCurveAndRadiusClampingPropagateToDescriptor() throws {
        let bridge = try BlurShowcaseSceneBridge()

        let circularConfig = BlurShowcaseConfig(
            material: .chrome,
            intensity: 1.0,
            tint: .frostedLight,
            cornerCurve: .circular,
            cornerRadius: 24
        )
        bridge.update(config: circularConfig)
        let circularDesc = try XCTUnwrap(bridge.currentDescriptor)
        XCTAssertFalse(circularDesc.continuousCorners)
        XCTAssertEqual(circularDesc.cornerRadius, 24, accuracy: 1e-4)

        let continuousConfig = BlurShowcaseConfig(
            material: .chrome,
            intensity: 1.0,
            tint: .frostedLight,
            cornerCurve: .continuous,
            cornerRadius: 999
        )
        bridge.update(config: continuousConfig)
        let continuousDesc = try XCTUnwrap(bridge.currentDescriptor)
        XCTAssertTrue(continuousDesc.continuousCorners)
        XCTAssertEqual(
            continuousDesc.cornerRadius,
            min(continuousDesc.frame.width, continuousDesc.frame.height) * 0.5,
            accuracy: 1e-4
        )
        XCTAssertNotEqual(circularDesc, continuousDesc)

        // Direct descriptor helper also clamps corner radius on empty bounds to 0.
        let emptyDesc = continuousConfig.descriptor(frame: .zero)
        XCTAssertEqual(emptyDesc.cornerRadius, 0, accuracy: 1e-6)
    }

    @MainActor
    func testShowcaseViewRendersNonEmptyOffscreenSnapshot() throws {
        let renderer = ImageRenderer(
            content: BlurShowcaseView(
                initialConfig: BlurShowcaseConfig(
                    material: .regular,
                    intensity: 0.8,
                    tint: .deepIndigo,
                    cornerCurve: .continuous,
                    cornerRadius: 20
                )
            )
            .frame(width: 740, height: 600)
        )
        renderer.scale = 1.0
        let cgImage = try XCTUnwrap(renderer.cgImage)
        XCTAssertGreaterThan(cgImage.width, 0)
        XCTAssertGreaterThan(cgImage.height, 0)
    }

    @MainActor
    func testCornerCurveToggleUpdatesMountedBlurSurfaceLayerCurve() throws {
        let _ = NSApplication.shared

        let bridge = try BlurShowcaseSceneBridge(
            initialConfig: BlurShowcaseConfig(
                material: .regular,
                intensity: 1.0,
                tint: .deepIndigo,
                cornerCurve: .circular,
                cornerRadius: 24
            )
        )
        let hosting = NSHostingView(rootView: NvSceneCanvasView(controller: bridge.controller))
        hosting.frame = CGRect(origin: .zero, size: ShowcaseBackdrop.stageSize)
        let window = NSWindow(
            contentRect: NSRect(origin: .zero, size: ShowcaseBackdrop.stageSize),
            styleMask: [.titled],
            backing: .buffered,
            defer: false
        )
        window.contentView = hosting
        defer { window.contentView = nil }

        hosting.layoutSubtreeIfNeeded()
        pumpRunLoop(0.06)

        let blurView = try XCTUnwrap(findViews(NvAppleBlurSurfaceView.self, in: hosting).first)
        XCTAssertEqual(blurView.layer?.cornerCurve, .circular)
        XCTAssertEqual(blurView.nvTintOverlayView?.layer?.cornerCurve, .circular)

        bridge.update(
            config: BlurShowcaseConfig(
                material: .regular,
                intensity: 1.0,
                tint: .deepIndigo,
                cornerCurve: .continuous,
                cornerRadius: 24
            )
        )
        hosting.layoutSubtreeIfNeeded()
        pumpRunLoop(0.05)

        XCTAssertTrue(blurView.nvBlurContinuousCorners)
        XCTAssertEqual(blurView.layer?.cornerCurve, .continuous)
        XCTAssertEqual(blurView.nvTintOverlayView?.layer?.cornerCurve, .continuous)
    }

    @MainActor
    func testCompactStageWidthClampsCardCleanlyWithinNarrowViewport() throws {
        let bridge = try BlurShowcaseSceneBridge()
        let config = BlurShowcaseConfig()

        bridge.update(config: config, stageSize: CGSize(width: 240, height: 220))
        let narrowDesc = try XCTUnwrap(bridge.currentDescriptor)
        XCTAssertEqual(narrowDesc.frame.width, 220, accuracy: 1e-4)
        XCTAssertGreaterThanOrEqual(narrowDesc.frame.minX, 0)
        XCTAssertLessThanOrEqual(narrowDesc.frame.maxX, 240)

        bridge.update(config: config, stageSize: CGSize(width: 360, height: 240))
        let phoneDesc = try XCTUnwrap(bridge.currentDescriptor)
        XCTAssertEqual(phoneDesc.frame.width, 336, accuracy: 1e-4)
        XCTAssertEqual(phoneDesc.frame.minX, 12, accuracy: 1e-4)
    }

    @MainActor
    func testOverlappingSceneAcquireAndUpdateKeepsBorrowedSceneValidUntilRelease() throws {
        let bridge = try BlurShowcaseSceneBridge(
            initialConfig: BlurShowcaseConfig(material: .ultraThin, intensity: 0.5, tint: .clear)
        )
        XCTAssertEqual(bridge.activeBorrowCountForTesting, 0)
        XCTAssertEqual(bridge.retiredSnapshotCountForTesting, 0)

        try bridge.controller.session.withScene { borrowed in
            XCTAssertEqual(bridge.activeBorrowCountForTesting, 1)
            let firstFrameId = borrowed.frameId
            let initialRootRect = try XCTUnwrap(borrowed.rect(1))
            XCTAssertGreaterThan(borrowed.nodeCapacity, 1)

            // Publish multiple new frames while the first borrow is still live.
            for mat in ShowcaseMaterials.all {
                bridge.update(
                    config: BlurShowcaseConfig(material: mat, intensity: 0.95, tint: .deepIndigo),
                    stageSize: CGSize(width: 480, height: 260)
                )
            }

            XCTAssertEqual(bridge.activeBorrowCountForTesting, 1)
            XCTAssertGreaterThanOrEqual(bridge.retiredSnapshotCountForTesting, 1)

            // Borrowed slabs from the first snapshot must stay alive and intact until release.
            XCTAssertEqual(borrowed.frameId, firstFrameId)
            let postUpdateRect = try XCTUnwrap(borrowed.rect(1))
            XCTAssertEqual(postUpdateRect.width, initialRootRect.width, accuracy: 0.01)
            XCTAssertEqual(postUpdateRect.height, initialRootRect.height, accuracy: 0.01)
        }

        XCTAssertEqual(bridge.activeBorrowCountForTesting, 0)
        XCTAssertEqual(bridge.retiredSnapshotCountForTesting, 0)

        // Subsequent borrow observes the updated frame after all retired snapshots drained.
        try bridge.controller.session.withScene { latest in
            let latestRootRect = try XCTUnwrap(latest.rect(1))
            XCTAssertEqual(latestRootRect.width, 480, accuracy: 0.01)
            XCTAssertEqual(latestRootRect.height, 260, accuracy: 0.01)
        }
    }
}
