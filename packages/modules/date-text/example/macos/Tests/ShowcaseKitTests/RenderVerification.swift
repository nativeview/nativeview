import CoreGraphics
import Foundation
import NativeViewDateTextApple
import NativeViewDateTextSwiftUI
import NativeViewHost
import NativeViewSwiftUI
@testable import ShowcaseKit
import SwiftUI
import XCTest

private func rgbaBuffer(of cgImage: CGImage) -> [UInt8] {
    let w = cgImage.width
    let h = cgImage.height
    var data = [UInt8](repeating: 0, count: w * h * 4)
    let colorSpace = CGColorSpace(name: CGColorSpace.sRGB)!
    let bitmapInfo = CGImageAlphaInfo.premultipliedLast.rawValue | CGBitmapInfo.byteOrder32Big.rawValue
    data.withUnsafeMutableBytes { buf in
        let ctx = CGContext(
            data: buf.baseAddress,
            width: w,
            height: h,
            bitsPerComponent: 8,
            bytesPerRow: w * 4,
            space: colorSpace,
            bitmapInfo: bitmapInfo
        )!
        ctx.draw(cgImage, in: CGRect(x: 0, y: 0, width: w, height: h))
    }
    return data
}

private func diffPixels(_ a: [UInt8], _ b: [UInt8]) -> Int {
    precondition(a.count == b.count)
    var diff = 0
    for i in stride(from: 0, to: a.count, by: 4) {
        if abs(Int(a[i]) - Int(b[i])) > 3
            || abs(Int(a[i + 1]) - Int(b[i + 1])) > 3
            || abs(Int(a[i + 2]) - Int(b[i + 2])) > 3
        {
            diff += 1
        }
    }
    return diff
}

private func countPixelsMatching(
    _ rgba: [UInt8],
    _ pred: (UInt8, UInt8, UInt8, UInt8) -> Bool
) -> Int {
    var count = 0
    for i in stride(from: 0, to: rgba.count, by: 4) {
        if pred(rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]) {
            count += 1
        }
    }
    return count
}

private func isStageCyan(_ r: UInt8, _ g: UInt8, _ b: UInt8, _ a: UInt8) -> Bool {
    a > 200 && b > 170 && g > 130 && r < 120
}

@MainActor
private func renderStage(_ bridge: DateTextShowcaseSceneBridge, size: CGSize) throws -> [UInt8] {
    let view = Canvas { ctx, _ in
        NvSceneRenderer.draw(store: bridge.controller.store, into: &ctx, displayScale: 1.0)
    }
    .frame(width: size.width, height: size.height)
    let renderer = ImageRenderer(content: view)
    renderer.scale = 1.0
    let cg = try XCTUnwrap(renderer.cgImage)
    XCTAssertEqual(cg.width, Int(size.width))
    XCTAssertEqual(cg.height, Int(size.height))
    return rgbaBuffer(of: cg)
}

final class RenderVerificationTests: XCTestCase {
    func testFormattingAndStateTransitionsMatchRustSpec() {
        let refEpoch = DateTextEpochPreset.leapDay2024.epochS
        XCTAssertEqual(formatIso8601Utc(refEpoch), "2024-02-29T14:05:09Z")
        XCTAssertEqual(formatIso8601Utc(DateTextEpochPreset.solstice2030.epochS), "2030-06-21T12:00:00Z")
        XCTAssertEqual(formatIso8601Utc(DateTextEpochPreset.pre1970.epochS), "1969-12-31T23:59:59Z")

        let expectedPast: [(NvDateTextTables.Values.DateTextMode, String)] = [
            (.timer, "45:00"),
            (.boundedCountdown, "0:00"),
            (.relative, "45m"),
            (.offset, "-45m"),
            (.time, "13:20"),
            (.date, "2024-02-29"),
        ]
        for (mode, want) in expectedPast {
            let cfg = DateTextShowcaseConfig(mode: mode, preset: .recentPast, anchorEpochS: refEpoch)
            XCTAssertEqual(cfg.referencePreview(), want, "mode \(mode)")
        }

        var cfg = DateTextShowcaseConfig(mode: .offset, preset: .soonFuture, anchorEpochS: refEpoch)
        XCTAssertEqual(cfg.referencePreview(), "+2m 30s")
        XCTAssertEqual(cfg.iso8601Label, "2024-02-29T14:07:39Z")
        XCTAssertTrue(cfg.isTimeVarying)

        cfg.nudge(by: dateTextNudgeStepS)
        XCTAssertEqual(cfg.nudgeS, 60)
        XCTAssertEqual(cfg.referencePreview(), "+3m 30s")

        cfg.selectPreset(.elapsedStopwatch)
        XCTAssertEqual(cfg.nudgeS, 0, "selectPreset must reset nudgeS")
        cfg.mode = .timer
        XCTAssertEqual(cfg.referencePreview(), "1:01:05")
        XCTAssertEqual(cfg.iso8601Label, "2024-02-29T13:04:04Z")

        cfg.selectPreset(.unsetFallback)
        XCTAssertEqual(cfg.referencePreview(), "<no deadline>")
        XCTAssertEqual(cfg.iso8601Label, "none")
        XCTAssertFalse(cfg.isTimeVarying)

        cfg.selectEpoch(.pre1970)
        cfg.selectPreset(.recentPast)
        cfg.mode = .date
        XCTAssertEqual(cfg.primaryModel.targetEpochS, -2_701)
        XCTAssertEqual(cfg.referencePreview(), "1969-12-31")
        XCTAssertFalse(cfg.isTimeVarying)
    }

    @MainActor
    func testAllSixModesRenderDistinctNonBlankPixels() throws {
        let refEpoch = DateTextEpochPreset.leapDay2024.epochS
        let size = CGSize(width: 400, height: 96)
        let bridge = try DateTextShowcaseSceneBridge(
            initialConfig: DateTextShowcaseConfig(mode: .timer, preset: .recentPast, anchorEpochS: refEpoch),
            stageSize: size,
            fixedNowEpochS: refEpoch,
            cornerRadius: 0
        )

        var frames: [NvDateTextTables.Values.DateTextMode: [UInt8]] = [:]
        for mode in orderedDateTextModes {
            bridge.update(
                config: DateTextShowcaseConfig(mode: mode, preset: .recentPast, anchorEpochS: refEpoch),
                stageSize: size,
                cornerRadius: 0
            )
            let rgba = try renderStage(bridge, size: size)
            let cyanGlyphPixels = countPixelsMatching(rgba, isStageCyan)
            XCTAssertGreaterThan(
                cyanGlyphPixels,
                50,
                "mode \(mode.showcaseLabel) must paint non-blank cyan glyph pixels via inherited Typography"
            )
            frames[mode] = rgba
        }

        for i in 0 ..< orderedDateTextModes.count {
            for j in (i + 1) ..< orderedDateTextModes.count {
                let a = orderedDateTextModes[i]
                let b = orderedDateTextModes[j]
                XCTAssertGreaterThan(
                    diffPixels(frames[a]!, frames[b]!),
                    40,
                    "modes \(a.showcaseLabel) and \(b.showcaseLabel) must produce distinct glyph pixels"
                )
            }
        }
    }

    @MainActor
    func testPresetsEpochsIncludingPre1970AndNudgesMutatePixelsDeterministically() throws {
        let refEpoch = DateTextEpochPreset.leapDay2024.epochS
        let size = CGSize(width: 400, height: 96)
        let bridge = try DateTextShowcaseSceneBridge(
            initialConfig: DateTextShowcaseConfig(mode: .boundedCountdown, preset: .soonFuture, anchorEpochS: refEpoch),
            stageSize: size,
            fixedNowEpochS: refEpoch,
            cornerRadius: 0
        )

        // 1. All 5 timestamp presets produce distinct non-blank pixels (using .timer so ElapsedStopwatch is distinct too).
        var presetFrames: [DateTextTimestampPreset: [UInt8]] = [:]
        for preset in DateTextTimestampPreset.allCases {
            bridge.update(
                config: DateTextShowcaseConfig(mode: .timer, preset: preset, anchorEpochS: refEpoch),
                stageSize: size,
                cornerRadius: 0
            )
            let rgba = try renderStage(bridge, size: size)
            XCTAssertGreaterThan(countPixelsMatching(rgba, isStageCyan), 50, "preset \(preset.label) must paint glyphs")
            presetFrames[preset] = rgba
        }
        let allPresets = DateTextTimestampPreset.allCases
        for i in 0 ..< allPresets.count {
            for j in (i + 1) ..< allPresets.count {
                let a = allPresets[i]
                let b = allPresets[j]
                XCTAssertGreaterThan(
                    diffPixels(presetFrames[a]!, presetFrames[b]!),
                    40,
                    "presets \(a.label) and \(b.label) must render distinct glyph pixels"
                )
            }
        }

        // 2. All 3 UTC reference epochs (including pre-1970 negative Unix timestamp) render distinct UTC dates.
        var epochFrames: [DateTextEpochPreset: [UInt8]] = [:]
        for epoch in DateTextEpochPreset.allCases {
            let cfg = DateTextShowcaseConfig(mode: .date, preset: .recentPast, anchorEpochS: epoch.epochS)
            bridge.update(config: cfg, stageSize: size, cornerRadius: 0)
            if epoch == .pre1970 {
                try bridge.controller.session.withScene { reader in
                    let decoded = try XCTUnwrap(NvDateTextModel.decode(reader: reader, node: 2))
                    XCTAssertEqual(decoded.targetEpochS, -2_701, "Pre1970 RecentPast must encode negative i64 targetEpochS")
                    XCTAssertEqual(decoded.formattedText(at: refEpoch), "1969-12-31")
                }
            }
            let rgba = try renderStage(bridge, size: size)
            XCTAssertGreaterThan(countPixelsMatching(rgba, isStageCyan), 80, "epoch \(epoch.label) must paint date glyphs")
            epochFrames[epoch] = rgba
        }
        let allEpochs = DateTextEpochPreset.allCases
        for i in 0 ..< allEpochs.count {
            for j in (i + 1) ..< allEpochs.count {
                let a = allEpochs[i]
                let b = allEpochs[j]
                XCTAssertGreaterThan(
                    diffPixels(epochFrames[a]!, epochFrames[b]!),
                    40,
                    "epochs \(a.label) and \(b.label) must render distinct date pixels"
                )
            }
        }

        // 3. Target nudges (-60s / +60s / Reset) mutate pixels and restore exact initial frame on reset.
        var nudgeConfig = DateTextShowcaseConfig(mode: .boundedCountdown, preset: .soonFuture, anchorEpochS: refEpoch)
        bridge.update(config: nudgeConfig, stageSize: size, cornerRadius: 0)
        let baseline = try renderStage(bridge, size: size)

        nudgeConfig.nudge(by: dateTextNudgeStepS)
        bridge.update(config: nudgeConfig, stageSize: size, cornerRadius: 0)
        let nudgedPlus = try renderStage(bridge, size: size)
        XCTAssertGreaterThan(diffPixels(baseline, nudgedPlus), 25, "+60s nudge must mutate rendered glyph pixels")

        nudgeConfig.nudge(by: -dateTextNudgeStepS * 2)
        bridge.update(config: nudgeConfig, stageSize: size, cornerRadius: 0)
        let nudgedMinus = try renderStage(bridge, size: size)
        XCTAssertGreaterThan(diffPixels(baseline, nudgedMinus), 25, "-60s nudge must mutate rendered glyph pixels")
        XCTAssertGreaterThan(diffPixels(nudgedPlus, nudgedMinus), 25, "+60s and -60s nudges must differ")

        nudgeConfig.resetNudge()
        bridge.update(config: nudgeConfig, stageSize: size, cornerRadius: 0)
        let reset = try renderStage(bridge, size: size)
        XCTAssertEqual(diffPixels(baseline, reset), 0, "Reset nudge must restore exact baseline pixels")
    }

    @MainActor
    func testNativeSwiftUIDateTextViewRendersNonBlankOutputsAcrossModes() throws {
        let refEpoch = DateTextEpochPreset.leapDay2024.epochS
        let size = CGSize(width: 280, height: 64)
        var frames: [NvDateTextTables.Values.DateTextMode: [UInt8]] = [:]

        for mode in orderedDateTextModes {
            let cfg = DateTextShowcaseConfig(mode: mode, preset: .recentPast, anchorEpochS: refEpoch)
            let view = ZStack {
                Color.black
                NvDateTextView(model: cfg.primaryModel)
                    .font(.system(size: 24, weight: .bold).monospacedDigit())
                    .foregroundStyle(.white)
            }
            .frame(width: size.width, height: size.height)

            let renderer = ImageRenderer(content: view)
            renderer.scale = 1.0
            let cg = try XCTUnwrap(renderer.cgImage, "NvDateTextView must render for \(mode)")
            let rgba = rgbaBuffer(of: cg)
            let lit = countPixelsMatching(rgba) { r, g, b, a in a > 200 && (r > 30 || g > 30 || b > 30) }
            XCTAssertGreaterThan(lit, 30, "NvDateTextView \(mode.showcaseLabel) must paint non-blank pixels")
            frames[mode] = rgba
        }

        // Static date vs static time vs clamped countdown (0:00) vs fallback must differ clearly.
        XCTAssertGreaterThan(diffPixels(frames[.date]!, frames[.time]!), 40)
        XCTAssertGreaterThan(diffPixels(frames[.date]!, frames[.boundedCountdown]!), 40)
        XCTAssertGreaterThan(diffPixels(frames[.time]!, frames[.boundedCountdown]!), 40)
    }

    @MainActor
    func testOverlappingBorrowsReclaimSupersededSnapshotsAndShowcaseViewRenders() throws {
        let refEpoch = DateTextEpochPreset.leapDay2024.epochS
        let bridge = try DateTextShowcaseSceneBridge(
            initialConfig: DateTextShowcaseConfig(mode: .boundedCountdown, preset: .soonFuture, anchorEpochS: refEpoch),
            stageSize: CGSize(width: 400, height: 96),
            fixedNowEpochS: refEpoch,
            cornerRadius: 0
        )
        XCTAssertEqual(bridge.state.activeBorrowCountForTesting, 0)

        try bridge.controller.session.withScene { borrowed in
            XCTAssertEqual(bridge.state.activeBorrowCountForTesting, 1)
            let initialFrame = borrowed.frameId
            weak var intermediateSnapshot: AnyObject?
            for (idx, mode) in orderedDateTextModes.enumerated() {
                bridge.update(
                    config: DateTextShowcaseConfig(mode: mode, preset: .recentPast, anchorEpochS: DateTextEpochPreset.pre1970.epochS),
                    stageSize: CGSize(width: 440, height: 112)
                )
                if idx == 0 {
                    intermediateSnapshot = bridge.state.publishedSnapshotForTesting
                    XCTAssertNotNil(intermediateSnapshot)
                }
            }
            XCTAssertNil(
                intermediateSnapshot,
                "Superseded intermediate snapshots must be reclaimed immediately rather than retained unboundedly"
            )
            XCTAssertEqual(borrowed.frameId, initialFrame)
            let decoded = try XCTUnwrap(NvDateTextModel.decode(reader: borrowed, node: 2))
            XCTAssertEqual(decoded.mode, .boundedCountdown)
            XCTAssertEqual(decoded.targetEpochS, refEpoch + 150)
        }
        XCTAssertEqual(bridge.state.activeBorrowCountForTesting, 0)

        let viewRenderer = ImageRenderer(
            content: DateTextShowcaseView(
                initialConfig: DateTextShowcaseConfig(mode: .offset, preset: .soonFuture, anchorEpochS: refEpoch),
                fixedNowEpochS: refEpoch
            )
            .frame(width: 820, height: 680)
        )
        viewRenderer.scale = 1.0
        let cg = try XCTUnwrap(viewRenderer.cgImage)
        XCTAssertGreaterThan(cg.width, 0)
        XCTAssertGreaterThan(cg.height, 0)
    }
}
