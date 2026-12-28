#if os(macOS)
import AppKit
import CNvAbi
import NativeViewAppSceneApple
import XCTest

final class DockProgressTests: XCTestCase {
    @MainActor
    func testWorkerUpdatesRunOnMainAndCannotReviveAfterShutdown() async throws {
        let tile = NSApplication.shared.dockTile
        let previous = tile.contentView
        let host = NvAppSceneAppleHost()
        defer { host.shutdown() }
        try await Task.detached {
            let surface = NvSurfaceToken(surface_id: 0, reload_gen: 0)
            for value: UInt8 in 0...80 {
                try host.setAppProgress(surface: surface, progress: .normal(value))
            }
            try host.setAppProgress(surface: surface, progress: .warning(42))
        }.value
        // Both the progress callback and the barrier below run on the serial main queue.
        await withCheckedContinuation { done in DispatchQueue.main.async { done.resume() } }
        let bar = try XCTUnwrap(tile.contentView?.subviews.compactMap { $0 as? NSProgressIndicator }.first)
        XCTAssertEqual(bar.doubleValue, 42)
        host.shutdown()
        try host.setAppProgress(surface: NvSurfaceToken(surface_id: 0, reload_gen: 0), progress: .indeterminate)
        XCTAssertTrue(tile.contentView === previous)
    }

    @MainActor
    func testProgressReusesIndicatorAndRestoresContent() throws {
        let tile = NSApplication.shared.dockTile
        let previous = tile.contentView
        let custom = NSView(frame: NSRect(origin: .zero, size: tile.size))
        tile.contentView = custom
        defer {
            tile.contentView = previous
            tile.display()
        }
        let host = NvAppSceneAppleHost()
        defer { host.shutdown() }
        let token = NvSurfaceToken(surface_id: 0, reload_gen: 0)
        try host.setAppProgress(surface: token, progress: .normal(255))
        let indicator = try XCTUnwrap(tile.contentView?.subviews.compactMap { $0 as? NSProgressIndicator }.first)
        XCTAssertEqual(indicator.doubleValue, 100)
        XCTAssertFalse(indicator.isIndeterminate)
        try host.setAppProgress(surface: token, progress: .indeterminate)
        XCTAssertTrue(indicator.isIndeterminate)
        try host.setAppProgress(surface: token, progress: .error(0))
        XCTAssertFalse(indicator.isIndeterminate)
        XCTAssertEqual(indicator.doubleValue, 0)
        try host.setAppProgress(surface: token, progress: .warning(42))
        XCTAssertEqual(indicator.doubleValue, 42)
        try host.setAppProgress(surface: token, progress: .clear)
        XCTAssertTrue(tile.contentView === custom)
        let window = try host.openSurface(surface: token, spec: SurfaceOpenSpec(
            surfaceKey: "work", initialBounds: ScreenRect(x: 0, y: 0, width: 400, height: 300)))
        try host.setAppProgress(surface: token, progress: .error(40))
        try host.closeSurface(surface: token, surfaceId: window, force: false)
        try host.respondCloseRequest(surface: token, surfaceId: window, allow: false)
        XCTAssertFalse(tile.contentView === custom)
        try host.closeSurface(surface: token, surfaceId: window, force: true)
        XCTAssertTrue(tile.contentView === custom)
        try host.setAppProgress(surface: token, progress: .indeterminate)
        host.shutdown()
        XCTAssertTrue(tile.contentView === custom)
    }
}
#endif
