import CNvAbi
import Darwin
import Foundation
import NativeViewHost
import XCTest

@testable import NativeViewLinkingApple

private func locateNvRuntimeDylib() -> String? {
    if let env = ProcessInfo.processInfo.environment["NV_RUNTIME_LIB"],
       !env.isEmpty,
       FileManager.default.fileExists(atPath: env)
    {
        return env
    }
    var dir = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
    for _ in 0..<8 {
        for profile in ["debug", "release"] {
            let candidate = dir.appendingPathComponent("target/\(profile)/libnv_runtime.dylib").path
            if FileManager.default.fileExists(atPath: candidate) {
                return candidate
            }
        }
        dir.deleteLastPathComponent()
    }
    return nil
}

/// The Swift leaf against the generated `nativeview_linking::contract` conformance vectors, plus the
/// enqueue-before-emit ordering of `AppleLinkingHost.handleIncomingUrl`.
final class LinkingContractTests: XCTestCase {
    override func setUpWithError() throws {
        try super.setUpWithError()
        if !AppleLinkingHost.isRuntimeBound {
            if let path = locateNvRuntimeDylib() {
                XCTAssertTrue(AppleLinkingHost.bindRuntime(libraryPath: path))
            }
        }
    }

    private func requireRuntimeBound() throws {
        if !AppleLinkingHost.isRuntimeBound {
            throw XCTSkip("libnv_runtime.dylib not found; set NV_RUNTIME_LIB or run `cargo build -p nativeview-runtime-cdylib`")
        }
    }

    func testValidationVectors() {
        for (i, (input, expected)) in LinkingContract.validationVectors.enumerated() {
            XCTAssertEqual(validateLinkingUrl(input), expected, "validation vector \(i)")
        }
    }

    func testQueueScript() throws {
        try requireRuntimeBound()
        XCTAssertEqual(AppleLinkingHost.maxPendingUrls, NvDeepLinkPolicy.maxPendingUrls)
        let q = LinkingQueue()
        for (i, step) in LinkingContract.queueScript.enumerated() {
            switch step {
            case let .enqueue(target, url, accepted):
                XCTAssertEqual(q.enqueue(url, target: target), accepted, "step \(i)")
            case let .enqueueLaunch(target, url, accepted):
                XCTAssertEqual(q.enqueueLaunch(url, target: target), accepted, "step \(i)")
            case let .take(surface, expected):
                XCTAssertEqual(q.take(surface: surface), expected, "step \(i)")
            case let .discard(surface):
                q.discard(surface: surface)
            }
        }
        XCTAssertEqual(q.count, 0)
    }

    /// A consumer draining from inside the sink callback already sees the URL; the wake-up is
    /// payload-free and broadcast (routing lives in the queue).
    func testHandleIncomingUrlEnqueuesBeforeEmitting() throws {
        try requireRuntimeBound()
        final class Probe {
            let host = AppleLinkingHost()
            var drained: [String] = []
            var targets: [UInt32] = []
            var payloadLens: [Int] = []
        }
        let probe = Probe()
        let ctx = Unmanaged.passUnretained(probe).toOpaque()
        let emit: NvDirectEventSinkFn = { ctx, target, _, _, _, _, len in
            let p = Unmanaged<Probe>.fromOpaque(ctx!).takeUnretainedValue()
            p.targets.append(target.surface_id)
            p.payloadLens.append(Int(len))
            // The woken surface 3 drains its own and the broadcast entries.
            if let url = try? p.host.takePendingUrl(surface: NvSurfaceToken(surface_id: 3, reload_gen: 1)) {
                p.drained.append(url)
            }
            return 0
        }

        // Unbound: queued silently, drained on the next bind.
        XCTAssertEqual(probe.host.handleIncomingUrl("nv://before-bind"), 0)
        probe.host.setEventSink(NvDirectEventSink(sink_ctx: ctx, emit_fn: emit))
        XCTAssertEqual(try probe.host.takePendingUrl(surface: NvSurfaceToken(surface_id: 9, reload_gen: 0)), "nv://before-bind")

        XCTAssertEqual(probe.host.handleIncomingUrl(" nv://inside-sink\n", target: NvSurfaceToken(surface_id: 3, reload_gen: 1)), 0)
        XCTAssertEqual(probe.drained, ["nv://inside-sink"])
        XCTAssertEqual(probe.targets, [0])
        XCTAssertEqual(probe.payloadLens, [0])

        // Rejected input neither queues nor wakes.
        XCTAssertNotEqual(probe.host.handleIncomingUrl("not a url"), 0)
        XCTAssertEqual(probe.targets.count, 1)

        // A destroyed surface's targeted entries are dropped; broadcast ones survive.
        probe.host.setEventSink(NvDirectEventSink(sink_ctx: nil, emit_fn: nil))
        probe.host.handleIncomingUrl("nv://dead", target: NvSurfaceToken(surface_id: 5, reload_gen: 0))
        probe.host.handleIncomingUrl("nv://keep")
        probe.host.discardSurface(5)
        XCTAssertEqual(try probe.host.takePendingUrl(surface: NvSurfaceToken(surface_id: 5, reload_gen: 0)), "nv://keep")
        XCTAssertNil(try probe.host.takePendingUrl(surface: NvSurfaceToken(surface_id: 5, reload_gen: 0)))
    }

    /// Unregistered schemes must fail with `IO_ERROR` via LaunchServices pre-check instead of
    /// calling `[NSWorkspace openURL:]` and popping a modal Finder App Store dialog.
    func testOpenUnregisteredSchemeReturnsIoErrorWithoutAlert() throws {
        let host = AppleLinkingHost()
        let surf = NvSurfaceToken(surface_id: 1, reload_gen: 0)
        let bogus = "nv-bogus-scheme-no-popup-xyz://open"
        XCTAssertFalse(try host.canOpenUrl(surface: surf, url: bogus))
        XCTAssertThrowsError(try host.openUrl(surface: surf, url: bogus)) { err in
            guard case let DirectError.status(code) = err else {
                XCTFail("expected DirectError.status, got \(err)")
                return
            }
            XCTAssertEqual(code, ModStatus.ioError.rawValue)
        }
    }

    func testDeliverLaunchUrlDeduplicatesAndOutgoingValidationUsesCore() throws {
        try requireRuntimeBound()
        let host = AppleLinkingHost()
        let surf = NvSurfaceToken(surface_id: 1, reload_gen: 0)

        XCTAssertEqual(host.deliverLaunchUrl("  nv://launch/1  "), ModStatus.ok.rawValue)
        XCTAssertEqual(host.deliverLaunchUrl("nv://launch/1"), ModStatus.ok.rawValue)
        XCTAssertEqual(try host.takePendingUrl(surface: surf), "nv://launch/1")
        XCTAssertNil(try host.takePendingUrl(surface: surf))
        XCTAssertEqual(host.deliverLaunchUrl("not a url"), ModStatus.invalidArg.rawValue)

        XCTAssertEqual(validateOutgoingLinkingUrl("  https://nativeview.org/docs  "), .success("https://nativeview.org/docs"))
        XCTAssertEqual(validateOutgoingLinkingUrl("javascript:alert(1)"), .failure(.blockedScheme("javascript")))
        XCTAssertEqual(validateOutgoingLinkingUrl("file:///etc/passwd"), .failure(.blockedScheme("file")))
        XCTAssertEqual(validateOutgoingLinkingUrl(#"nvdemo://host\unc"#), .failure(.backslashBeforeQuery))
        XCTAssertEqual(validateOutgoingLinkingUrl("https://"), .failure(.missingAuthority(scheme: "https")))

        // Blocked schemes report `canOpenUrl == false` and fail `openUrl` with `INVALID_ARG`.
        XCTAssertFalse(try host.canOpenUrl(surface: surf, url: "javascript:alert(1)"))
        XCTAssertThrowsError(try host.openUrl(surface: surf, url: "javascript:alert(1)")) { err in
            guard case let DirectError.status(code) = err else {
                XCTFail("expected DirectError.status, got \(err)")
                return
            }
            XCTAssertEqual(code, ModStatus.invalidArg.rawValue)
        }
        // Unparseable NSURL (`ns_url == nil`, e.g. invalid IPv6 host) fails `canOpenUrl` with `INVALID_ARG`.
        XCTAssertThrowsError(try host.canOpenUrl(surface: surf, url: "https://[invalid")) { err in
            guard case let DirectError.status(code) = err else {
                XCTFail("expected DirectError.status, got \(err)")
                return
            }
            XCTAssertEqual(code, ModStatus.invalidArg.rawValue)
        }
    }

    /// `setEventSink(empty)` must drain in-flight emits on background threads and allow re-entrant detach.
    func testSetEventSinkDrainsInFlightEmitsAndAllowsReentrantDetach() throws {
        try requireRuntimeBound()
        final class SyncProbe: @unchecked Sendable {
            let host = AppleLinkingHost()
            let entered = DispatchSemaphore(value: 0)
            let release = DispatchSemaphore(value: 0)
            let lock = NSLock()
            var emitFinished = false
        }
        let probe = SyncProbe()
        let ctx = Unmanaged.passUnretained(probe).toOpaque()
        let emit: NvDirectEventSinkFn = { ctx, _, _, _, _, _, _ in
            let p = Unmanaged<SyncProbe>.fromOpaque(ctx!).takeUnretainedValue()
            p.entered.signal()
            p.release.wait()
            p.lock.withLock { p.emitFinished = true }
            return ModStatus.ok.rawValue
        }
        probe.host.setEventSink(NvDirectEventSink(sink_ctx: ctx, emit_fn: emit))

        let emitDone = expectation(description: "background emit completed")
        DispatchQueue.global().async {
            _ = probe.host.handleIncomingUrl("nv://in-flight")
            emitDone.fulfill()
        }
        XCTAssertEqual(probe.entered.wait(timeout: .now() + 2.0), .success)

        let detachDone = expectation(description: "setEventSink drained in-flight emit")
        DispatchQueue.global().async {
            probe.host.setEventSink(NvDirectEventSink(sink_ctx: nil, emit_fn: nil))
            let finished = probe.lock.withLock { probe.emitFinished }
            XCTAssertTrue(finished, "setEventSink must not return before in-flight emit finishes")
            detachDone.fulfill()
        }
        // Release the blocked emit; detach must observe emitFinished == true.
        probe.release.signal()
        wait(for: [emitDone, detachDone], timeout: 2.0)

        // Re-entrant detach from inside an emit callback must not deadlock.
        let reentrantDone = expectation(description: "re-entrant setEventSink completed")
        final class ReentrantBox: @unchecked Sendable {
            let host: AppleLinkingHost
            let exp: XCTestExpectation
            init(host: AppleLinkingHost, exp: XCTestExpectation) {
                self.host = host
                self.exp = exp
            }
        }
        let rbox = ReentrantBox(host: probe.host, exp: reentrantDone)
        let rctx = Unmanaged.passUnretained(rbox).toOpaque()
        let reentrantEmit: NvDirectEventSinkFn = { ctx, _, _, _, _, _, _ in
            let b = Unmanaged<ReentrantBox>.fromOpaque(ctx!).takeUnretainedValue()
            b.host.setEventSink(NvDirectEventSink(sink_ctx: nil, emit_fn: nil))
            b.exp.fulfill()
            return ModStatus.ok.rawValue
        }
        probe.host.setEventSink(NvDirectEventSink(sink_ctx: rctx, emit_fn: reentrantEmit))
        XCTAssertEqual(probe.host.handleIncomingUrl("nv://reentrant"), ModStatus.ok.rawValue)
        wait(for: [reentrantDone], timeout: 2.0)
    }

    /// Verifies that probing before `libnv_runtime` is bound never latches failure, that
    /// `RTLD_LOCAL` loads bind cleanly via both handle and symbol (`dladdr` + `RTLD_NOLOAD`), and
    /// that an `AppleLinkingHost` created before binding lazily activates once bound.
    func testRuntimeBindingDoesNotLatchFailureAndSupportsRtldLocal() throws {
        guard let path = locateNvRuntimeDylib() else {
            throw XCTSkip("libnv_runtime.dylib not found; set NV_RUNTIME_LIB or run `cargo build -p nativeview-runtime-cdylib`")
        }
        let savedEnv = ProcessInfo.processInfo.environment["NV_RUNTIME_LIB"]
        unsetenv("NV_RUNTIME_LIB")
        defer {
            if let savedEnv {
                setenv("NV_RUNTIME_LIB", savedEnv, 1)
            }
            _ = AppleLinkingHost.bindRuntime(libraryPath: path)
        }

        // Unbind and probe before binding: if libnv_runtime is not RTLD_GLOBAL, probing must not
        // latch failure and an early-constructed host must stay alive and return `.unsupported`.
        AppleLinkingHost.unbindRuntimeForTesting()
        let earlyHost = AppleLinkingHost()
        if !AppleLinkingHost.isRuntimeBound {
            XCTAssertEqual(earlyHost.handleIncomingUrl("nv://too-early"), ModStatus.unsupported.rawValue)
            XCTAssertNil(try earlyHost.takePendingUrl(surface: NvSurfaceToken(surface_id: 1, reload_gen: 0)))
        }

        // Load with RTLD_LOCAL (invisible to dlsym(RTLD_DEFAULT, ...)) and bind via handle.
        guard let dl = dlopen(path, RTLD_NOW | RTLD_LOCAL) else {
            XCTFail("dlopen(\(path), RTLD_LOCAL) failed")
            return
        }
        defer { dlclose(dl) }
        XCTAssertTrue(AppleLinkingHost.bindRuntime(handle: dl))
        XCTAssertTrue(AppleLinkingHost.isRuntimeBound)

        // The host constructed before binding lazily creates its Rust NvLinkingQueue now.
        let s1 = NvSurfaceToken(surface_id: 1, reload_gen: 0)
        XCTAssertEqual(earlyHost.deliverLaunchUrl("nv://after-handle-bind"), ModStatus.ok.rawValue)
        XCTAssertEqual(earlyHost.deliverLaunchUrl("nv://after-handle-bind"), ModStatus.ok.rawValue)
        XCTAssertEqual(try earlyHost.takePendingUrl(surface: s1), "nv://after-handle-bind")
        XCTAssertNil(try earlyHost.takePendingUrl(surface: s1))

        // Unbind again and bind via an arbitrary symbol address inside the RTLD_LOCAL library.
        AppleLinkingHost.unbindRuntimeForTesting()
        let sym = try XCTUnwrap(dlsym(dl, "nv_runtime_get_interface"))
        XCTAssertTrue(AppleLinkingHost.bindRuntime(symbol: sym))
        XCTAssertTrue(AppleLinkingHost.isRuntimeBound)
        XCTAssertEqual(earlyHost.handleIncomingUrl("nv://after-symbol-bind", target: s1), ModStatus.ok.rawValue)
        XCTAssertEqual(try earlyHost.takePendingUrl(surface: s1), "nv://after-symbol-bind")
    }
}
