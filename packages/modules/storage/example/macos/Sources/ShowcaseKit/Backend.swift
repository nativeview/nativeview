import Foundation
import NativeViewStorageApple

/// Real Apple persistence backends selectable in the showcase (zero mock stores).
public enum DriverMode: String, CaseIterable, Identifiable, Sendable {
    case userDefaultsSuite = "UserDefaults Suite"
    case fileDirectory = "Atomic Disk Dir"

    public var id: String { rawValue }
}

/// Manages real `AppleStorageHost` (`UserDefaults(suiteName:)`) and `AppleFileStorageHost`
/// instances bound to isolated suite/directory locations, with explicit reopen and teardown.
@MainActor
public final class StorageDriverPool {
    public let suiteName: String
    public let storageDirectory: URL

    private var userDefaultsHost: AppleStorageHost
    private var fileHost: AppleFileStorageHost

    public init(
        suiteName: String = StorageDriverPool.defaultSuiteName(),
        storageDirectory: URL = StorageDriverPool.defaultStorageDirectory()
    ) throws {
        self.suiteName = suiteName
        self.storageDirectory = storageDirectory.standardizedFileURL
        self.userDefaultsHost = try AppleStorageHost(suiteName: suiteName)
        self.fileHost = AppleFileStorageHost(rootDirectory: self.storageDirectory)
    }

    public func store(for mode: DriverMode) -> any StorageStore {
        switch mode {
        case .userDefaultsSuite:
            return userDefaultsHost
        case .fileDirectory:
            return fileHost
        }
    }

    /// Reinstantiates fresh host instances against the exact same persistent suite/directory
    /// to verify real cross-reload durability.
    public func reopen() throws {
        self.userDefaultsHost = try AppleStorageHost(suiteName: suiteName)
        self.fileHost = AppleFileStorageHost(rootDirectory: storageDirectory)
    }

    /// Removes the isolated `UserDefaults` domain and on-disk storage directory.
    public func teardownIsolatedStorage() {
        userDefaultsHost.removePersistentDomain()
        fileHost.removeAllData()
    }

    public nonisolated static func defaultSuiteName() -> String {
        "io.github.nativeview.storage.showcase"
    }

    public nonisolated static func defaultStorageDirectory() -> URL {
        let base = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first
            ?? FileManager.default.temporaryDirectory
        return base.appendingPathComponent("NativeViewStorageShowcase", isDirectory: true)
    }

    public nonisolated static func makeEphemeralTestLocation(tag: String = UUID().uuidString) -> (suiteName: String, directory: URL) {
        let suite = "io.github.nativeview.storage.showcase.test.\(tag)"
        let dir = FileManager.default.temporaryDirectory
            .appendingPathComponent("nv-storage-showcase-test-\(tag)", isDirectory: true)
        return (suite, dir)
    }
}
