import CNvAbi
import Foundation
import NativeViewHost
import NativeViewLinkingApple
import ShowcaseKit
import XCTest

@MainActor
final class LinkingShowcaseControllerTests: XCTestCase {
    func testInMemoryPresetsCanOpenAndOpenUrl() {
        let memory = InMemoryLinkingHost()
        let controller = LinkingShowcaseController(mode: .inMemory, memoryHost: memory)

        for preset in UrlPreset.all {
            controller.selectPreset(preset)
            controller.checkCanOpenUrl(preset.url)
            XCTAssertEqual(controller.lastCanOpenResult, true, "Expected \(preset.url) allowed")
            XCTAssertNil(controller.lastError)

            controller.openUrl(preset.url)
            XCTAssertNil(controller.lastError)
        }

        XCTAssertEqual(controller.openedCount, UrlPreset.all.count)
        XCTAssertEqual(memory.openedUrls, UrlPreset.all.map(\.url))

        // Unregistered custom scheme fails cleanly with I/O Error and never records an open.
        let unregistered = "nv-unregistered-xyz://open"
        controller.checkCanOpenUrl(unregistered)
        XCTAssertEqual(controller.lastCanOpenResult, false)
        XCTAssertNil(controller.lastError)

        controller.openUrl(unregistered)
        XCTAssertTrue(controller.lastError?.contains("I/O Error") == true)
        XCTAssertEqual(controller.openedCount, UrlPreset.all.count)
    }

    func testAllPolicyValidationRejectionProbes() {
        let memory = InMemoryLinkingHost()
        let controller = LinkingShowcaseController(mode: .inMemory, memoryHost: memory)

        for probe in InvalidUrlProbe.allCases {
            controller.runInvalidUrlProbe(probe)
            XCTAssertNotNil(
                controller.validationError,
                "Expected structured validationError for \(probe.rawValue)"
            )
            XCTAssertTrue(
                controller.lastError?.contains("Invalid Argument") == true,
                "Expected Invalid Argument for \(probe.rawValue), got \(String(describing: controller.lastError))"
            )
        }

        XCTAssertEqual(controller.openedCount, 0)
        XCTAssertTrue(memory.openedUrls.isEmpty)
    }

    func testOversizeProbeEventDetailIsBounded() throws {
        let memory = InMemoryLinkingHost()
        let controller = LinkingShowcaseController(mode: .inMemory, memoryHost: memory)

        let oversizeUrl = InvalidUrlProbe.oversizeUrl.makeUrl()
        let expectedByteCount = oversizeUrl.utf8.count
        XCTAssertGreaterThan(expectedByteCount, LinkingPolicyLimits.maxUrlBytes)

        controller.runInvalidUrlProbe(.oversizeUrl)

        let entry = try XCTUnwrap(controller.events.first)
        XCTAssertEqual(entry.action, "openUrl")
        XCTAssertEqual(entry.outcome, .rejected)
        let suffix = "… (\(expectedByteCount) B)"
        XCTAssertTrue(
            entry.detail.hasSuffix(suffix),
            "Expected truncated detail ending with '\(suffix)', got '\(entry.detail)'"
        )
        XCTAssertLessThanOrEqual(entry.detail.utf8.count, LinkingShowcaseController.maxEventDetailBytes)
        XCTAssertTrue(entry.detail.hasPrefix("https://example.com/"))

        // Near-boundary 260-byte input must never exceed maxEventDetailBytes once the suffix is appended.
        let nearBoundaryPrefix = "https://example.com/"
        let nearBoundaryUrl = nearBoundaryPrefix + String(repeating: "a", count: 260 - nearBoundaryPrefix.utf8.count)
        XCTAssertEqual(nearBoundaryUrl.utf8.count, 260)
        controller.openUrl(nearBoundaryUrl)
        let nearBoundaryEntry = try XCTUnwrap(controller.events.first)
        XCTAssertTrue(nearBoundaryEntry.detail.hasSuffix("… (260 B)"))
        XCTAssertLessThanOrEqual(nearBoundaryEntry.detail.utf8.count, LinkingShowcaseController.maxEventDetailBytes)

        // Short URLs remain untruncated.
        let shortUrl = "https://nativeview.org/docs"
        controller.openUrl(shortUrl)
        let shortEntry = try XCTUnwrap(controller.events.first)
        XCTAssertEqual(shortEntry.detail, shortUrl)

        // Multi-byte UTF-8 payloads truncate on character boundaries without exceeding the byte cap.
        let multibyteUrl = "nvdemo://item/" + String(repeating: "é", count: 200)
        let multibyteBytes = multibyteUrl.utf8.count
        controller.simulateIncomingDeepLink(multibyteUrl, targetSurface: 0)
        let multibyteEntry = try XCTUnwrap(controller.events.first)
        let multibyteFullDetail = "\(multibyteUrl) [target=0]"
        let multibyteSuffix = "… (\(multibyteFullDetail.utf8.count) B)"
        XCTAssertGreaterThan(multibyteBytes, LinkingShowcaseController.maxEventDetailBytes)
        XCTAssertTrue(multibyteEntry.detail.hasSuffix(multibyteSuffix))
        XCTAssertLessThanOrEqual(
            multibyteEntry.detail.utf8.count,
            LinkingShowcaseController.maxEventDetailBytes
        )
    }

    func testInboundDeepLinkQueueInitialUrlPollOverflowAndDiscard() {
        let memory = InMemoryLinkingHost()
        let controller = LinkingShowcaseController(
            mode: .inMemory,
            memoryHost: memory,
            initialUrl: "  nvdemo://launch/cold-start  "
        )

        XCTAssertEqual(controller.initialUrl, "nvdemo://launch/cold-start")
        XCTAssertEqual(controller.wakeCount, 1)

        // Duplicate launch replay while undrained must not duplicate the entry.
        controller.simulateInitialUrl("nvdemo://launch/cold-start")
        XCTAssertEqual(controller.takeNextDeepLink(), "nvdemo://launch/cold-start")
        XCTAssertNil(controller.takeNextDeepLink())

        // Surface targeting: surface #2 entry is skipped by surface #1 and dropped on discardSurface(2).
        controller.simulateIncomingDeepLink("nvdemo://for-surface-2", targetSurface: 2)
        controller.simulateIncomingDeepLink("nvdemo://broadcast-1", targetSurface: 0)
        controller.simulateIncomingDeepLink("nvdemo://for-surface-1", targetSurface: 1)
        controller.discardSurface(2)

        let polled = controller.pollDeepLinks()
        XCTAssertEqual(polled, ["nvdemo://broadcast-1", "nvdemo://for-surface-1"])
        XCTAssertEqual(controller.lastDrainedUrl, "nvdemo://for-surface-1")
        XCTAssertTrue(controller.pollDeepLinks().isEmpty)

        // Overflow eviction respects NvDeepLinkPolicy.maxPendingUrls.
        let total = LinkingPolicyLimits.maxQueueDepth + 3
        for idx in 0..<total {
            controller.simulateIncomingDeepLink("nvdemo://burst/\(idx)", targetSurface: 0)
        }
        let burst = controller.pollDeepLinks()
        XCTAssertEqual(burst.count, LinkingPolicyLimits.maxQueueDepth)
        XCTAssertEqual(burst.first, "nvdemo://burst/3")
        XCTAssertEqual(burst.last, "nvdemo://burst/\(total - 1)")

        // Invalid inbound URL is rejected and does not fire wake-up.
        let wakesBefore = controller.wakeCount
        controller.simulateIncomingDeepLink("not a valid url", targetSurface: 0)
        XCTAssertTrue(controller.lastError?.contains("Invalid Argument") == true)
        XCTAssertEqual(controller.wakeCount, wakesBefore)
    }

    func testLiveAppleHostSafeProbesPolicyGuardAndInboundEventSink() throws {
        if !AppleLinkingHost.isRuntimeBound {
            if let env = ProcessInfo.processInfo.environment["NV_RUNTIME_LIB"],
               !env.isEmpty,
               FileManager.default.fileExists(atPath: env)
            {
                _ = AppleLinkingHost.bindRuntime(libraryPath: env)
            }
        }
        if !AppleLinkingHost.isRuntimeBound {
            var dir = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
            outer: for _ in 0..<9 {
                for profile in ["debug", "release"] {
                    let candidate = dir.appendingPathComponent("target/\(profile)/libnv_runtime.dylib").path
                    if FileManager.default.fileExists(atPath: candidate),
                       AppleLinkingHost.bindRuntime(libraryPath: candidate)
                    {
                        break outer
                    }
                }
                dir.deleteLastPathComponent()
            }
        }
        let apple = AppleLinkingHost()
        let controller = LinkingShowcaseController(mode: .appleHost, appleHost: apple)

        // LaunchServices pre-check on unregistered scheme returns false / I/O Error without modal alert.
        let unregistered = "nv-showcase-unregistered-xyz://open"
        controller.checkCanOpenUrl(unregistered)
        XCTAssertEqual(controller.lastCanOpenResult, false)
        XCTAssertNil(controller.lastError)

        controller.openUrl(unregistered)
        XCTAssertTrue(controller.lastError?.contains("I/O Error") == true)

        // Dangerous scheme probes are blocked before reaching NSWorkspace.openURL.
        controller.runInvalidUrlProbe(.blockedFile)
        XCTAssertEqual(controller.validationError, .blockedScheme("file"))
        XCTAssertTrue(controller.lastError?.contains("Invalid Argument") == true)

        controller.runInvalidUrlProbe(.blockedJavascript)
        XCTAssertEqual(controller.validationError, .blockedScheme("javascript"))
        XCTAssertTrue(controller.lastError?.contains("Invalid Argument") == true)

        // Contract-invalid probes hit real AppleLinkingHost and return Invalid Argument.
        controller.runInvalidUrlProbe(.oversizeUrl)
        XCTAssertTrue(controller.lastError?.contains("Invalid Argument") == true)

        controller.runInvalidUrlProbe(.embeddedNul)
        XCTAssertTrue(controller.lastError?.contains("Invalid Argument") == true)

        try XCTSkipUnless(
            AppleLinkingHost.isRuntimeBound,
            "libnv_runtime.dylib not found; set NV_RUNTIME_LIB or run `cargo build -p nativeview-runtime-cdylib`"
        )

        // Launch URL replay on real AppleLinkingHost deduplicates via deliverLaunchUrl (enqueueLaunch).
        controller.simulateInitialUrl("  nvdemo://apple-launch/1  ")
        controller.simulateInitialUrl("nvdemo://apple-launch/1")
        XCTAssertEqual(controller.initialUrl, "nvdemo://apple-launch/1")
        XCTAssertEqual(controller.takeNextDeepLink(), "nvdemo://apple-launch/1")
        XCTAssertNil(controller.takeNextDeepLink())

        // Inbound deep links enqueue on real AppleLinkingHost and wake through NvDirectEventSink.
        let wakesBeforeInbound = controller.wakeCount
        controller.simulateIncomingDeepLink("nvdemo://apple-other", targetSurface: 2)
        controller.simulateIncomingDeepLink("  nvdemo://apple-live/42 \n", targetSurface: 0)
        XCTAssertEqual(controller.wakeCount, wakesBeforeInbound + 2)

        controller.discardSurface(2)
        XCTAssertEqual(controller.pollDeepLinks(), ["nvdemo://apple-live/42"])
        XCTAssertTrue(controller.pollDeepLinks().isEmpty)

        // System `.onOpenURL` delivery enqueues broadcast on real AppleLinkingHost and wakes once.
        let wakesBeforeSystemOpen = controller.wakeCount
        let simUrl = try XCTUnwrap(URL(string: "nvdemo://item/42?src=sim"))
        controller.receiveSystemOpenUrl(simUrl)
        XCTAssertEqual(controller.wakeCount, wakesBeforeSystemOpen + 1)
        XCTAssertEqual(controller.takeNextDeepLink(), "nvdemo://item/42?src=sim")
        XCTAssertNil(controller.takeNextDeepLink())

        // Switching drivers preserves clean controller state.
        controller.switchMode(.inMemory)
        XCTAssertEqual(controller.mode, .inMemory)
        XCTAssertNil(controller.lastError)
    }
}
