import Foundation
import NativeViewUpdaterApple
import NativeViewUpdaterDirect

// #region quickstart
func runUpdateCycle(_ updater: UpdaterClient) async throws {
    // Confirm the current release booted cleanly.
    _ = try updater.markHealthy()

    let options = UpdateCheckOptions(
        channel: "stable",
        force: false,
        includeOta: true,
        includeNative: true,
        allowPrerelease: false
    )

    guard let update = try await updater.check(options) else { return }
    _ = try await updater.download(update.updateId)
    _ = try await updater.apply(updateId: update.updateId, mode: .onNextRestart)
}
// #endregion quickstart

// #region events
func watchUpdateEvents(_ updater: UpdaterClient) async throws {
    async let progressLoop: Void = {
        for try await item in updater.updateProgress {
            let p = item.progress
            print("Downloading \(p.updateId): \(p.bytesDownloaded) bytes")
        }
    }()

    async let rollbackLoop: Void = {
        for try await item in updater.slotRolledBack {
            print("Rolled back to \(item.slot.slotName): \(item.reason)")
        }
    }()

    _ = try await (progressLoop, rollbackLoop)
}
// #endregion events
