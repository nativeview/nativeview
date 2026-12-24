import CNvAbi
import Foundation
import NativeViewFilesystemApple
import NativeViewHost

/// Active host backend selected in the Apple filesystem showcase (macOS & iOS).
public enum FilesystemBackendMode: String, CaseIterable, Identifiable, Sendable {
    case appleHost = "Apple Host"
    case mockDriver = "Simulated Picker"

    public var id: String { rawValue }
}

/// Curated file/directory picker configuration preset.
public struct PickerPreset: Identifiable, Equatable, Sendable {
    public let id: String
    public let label: String
    public let title: String
    public let allowMultiple: Bool
    public let pickDirectories: Bool
    public let filters: [FileFilter]

    public func makeOptions(initialDir: String?) -> FilePickerOptions {
        FilePickerOptions(
            title: title,
            initialDir: initialDir,
            filters: filters,
            allowMultiple: allowMultiple,
            pickDirectories: pickDirectories
        )
    }

    public static let all: [PickerPreset] = [
        PickerPreset(
            id: "preset-single-doc",
            label: "Single Document",
            title: "Open Document",
            allowMultiple: false,
            pickDirectories: false,
            filters: [FileFilter(name: "Documents", extensions: ["txt", "md", "json"])]
        ),
        PickerPreset(
            id: "preset-multi-images",
            label: "Multiple Images",
            title: "Import Images",
            allowMultiple: true,
            pickDirectories: false,
            filters: [FileFilter(name: "Images", extensions: ["png", "jpg", "webp"])]
        ),
        PickerPreset(
            id: "preset-directory",
            label: "Select Directory",
            title: "Choose Workspace Folder",
            allowMultiple: false,
            pickDirectories: true,
            filters: []
        ),
    ]
}

/// Deterministic `FilesystemProvider` driver for tests and non-blocking picker demos.
/// Delegates `standardPath` to a configurable map or real `AppleFilesystemHost`, while
/// serving `pickFiles` / `saveFile` / `cancel` without ever presenting modal AppKit panels.
public final class MockFilesystemHost: FilesystemProvider, @unchecked Sendable {
    public typealias PickHandler = @Sendable (FilePickerOptions, UInt64) -> Result<[String], DirectError>?
    public typealias SaveHandler = @Sendable (SaveFileOptions, UInt64) -> Result<String?, DirectError>?

    private let lock = NSLock()
    private let fallbackHost: AppleFilesystemHost?
    private var pathOverrides: [StandardPathKind: String]
    private var defaultPickedPaths: [String]
    private var defaultSavedPath: String?
    private var pickHandler: PickHandler?
    private var saveHandler: SaveHandler?
    private var pendingPickCompletions: [UInt64: @Sendable (Result<[String], DirectError>) -> Void] = [:]
    private var pendingSaveCompletions: [UInt64: @Sendable (Result<String?, DirectError>) -> Void] = [:]
    private var cancelledIds: [UInt64] = []
    private var recordedPickOptions: [FilePickerOptions] = []
    private var recordedSaveOptions: [SaveFileOptions] = []

    public init(
        pathOverrides: [StandardPathKind: String] = [:],
        delegateStandardPathsToApple: Bool = true,
        defaultPickedPaths: [String] = ["/tmp/sample-document.txt"],
        defaultSavedPath: String? = "/tmp/exported-snapshot.txt",
        pickHandler: PickHandler? = nil,
        saveHandler: SaveHandler? = nil
    ) {
        self.pathOverrides = pathOverrides
        self.fallbackHost = delegateStandardPathsToApple ? AppleFilesystemHost() : nil
        self.defaultPickedPaths = defaultPickedPaths
        self.defaultSavedPath = defaultSavedPath
        self.pickHandler = pickHandler
        self.saveHandler = saveHandler
    }

    public var lastPickOptions: FilePickerOptions? {
        lock.withLock { recordedPickOptions.last }
    }

    public var lastSaveOptions: SaveFileOptions? {
        lock.withLock { recordedSaveOptions.last }
    }

    public var cancelledRequestIds: [UInt64] {
        lock.withLock { cancelledIds }
    }

    public func setDefaultPickedPaths(_ paths: [String]) {
        lock.withLock { defaultPickedPaths = paths }
    }

    public func setDefaultSavedPath(_ path: String?) {
        lock.withLock { defaultSavedPath = path }
    }

    public func setPickHandler(_ handler: PickHandler?) {
        lock.withLock { pickHandler = handler }
    }

    public func setSaveHandler(_ handler: SaveHandler?) {
        lock.withLock { saveHandler = handler }
    }

    public func capabilities(surface: NvSurfaceToken) throws -> FilesystemCapabilities {
        if let fallbackHost {
            return try fallbackHost.capabilities(surface: surface)
        }
        return FilesystemCapabilities(
            supportsAppStorage: true,
            supportsUserDirs: true,
            supportsPickFiles: true,
            supportsPickDirectories: true,
            supportsSaveInPlace: true,
            supportsFileIo: true,
            supportsPersistableGrants: true,
            supportsRawPaths: true
        )
    }

    public func standardPath(surface: NvSurfaceToken, kind: StandardPathKind) throws -> String {
        if let override = lock.withLock({ pathOverrides[kind] }) {
            return override
        }
        if let fallbackHost {
            return try fallbackHost.standardPath(surface: surface, kind: kind)
        }
        throw DirectError.status(ModStatus.notFound.rawValue)
    }

    public func pickFiles(
        surface: NvSurfaceToken,
        requestId: UInt64,
        opts: FilePickerOptions,
        completion: @escaping @Sendable (Result<[String], DirectError>) -> Void
    ) {
        _ = surface
        let (handler, fallbackPaths): (PickHandler?, [String]) = lock.withLock {
            recordedPickOptions.append(opts)
            return (pickHandler, defaultPickedPaths)
        }

        if let handler {
            if let immediate = handler(opts, requestId) {
                completion(immediate)
            } else {
                // Keep request pending until explicitly completed or cancelled via `cancel(...)`.
                lock.withLock {
                    pendingPickCompletions[requestId] = completion
                }
            }
            return
        }

        let resolved: [String]
        if opts.pickDirectories {
            resolved = [opts.initialDir ?? fallbackPaths.first ?? "/tmp"]
        } else if opts.allowMultiple {
            resolved = fallbackPaths
        } else {
            resolved = fallbackPaths.first.map { [$0] } ?? []
        }
        completion(.success(resolved))
    }

    public func saveFile(
        surface: NvSurfaceToken,
        requestId: UInt64,
        opts: SaveFileOptions,
        completion: @escaping @Sendable (Result<String?, DirectError>) -> Void
    ) {
        _ = surface
        let (handler, fallbackPath): (SaveHandler?, String?) = lock.withLock {
            recordedSaveOptions.append(opts)
            return (saveHandler, defaultSavedPath)
        }

        if let handler {
            if let immediate = handler(opts, requestId) {
                completion(immediate)
            } else {
                lock.withLock {
                    pendingSaveCompletions[requestId] = completion
                }
            }
            return
        }

        if let dir = opts.initialDir, let name = opts.defaultName, !dir.isEmpty, !name.isEmpty {
            let trimmed = dir.hasSuffix("/") ? String(dir.dropLast()) : dir
            completion(.success("\(trimmed)/\(name)"))
        } else {
            completion(.success(fallbackPath))
        }
    }

    public func readFile(
        surface: NvSurfaceToken,
        requestId: UInt64,
        uri: String,
        completion: @escaping @Sendable (Result<[UInt8], DirectError>) -> Void
    ) {
        if let fallbackHost {
            fallbackHost.readFile(surface: surface, requestId: requestId, uri: uri, completion: completion)
            return
        }
        completion(.failure(.status(ModStatus.unsupported.rawValue)))
    }

    public func writeFile(
        surface: NvSurfaceToken,
        requestId: UInt64,
        uri: String,
        data: [UInt8],
        completion: @escaping @Sendable (Result<Void, DirectError>) -> Void
    ) {
        if let fallbackHost {
            fallbackHost.writeFile(surface: surface, requestId: requestId, uri: uri, data: data, completion: completion)
            return
        }
        completion(.failure(.status(ModStatus.unsupported.rawValue)))
    }

    public func deleteFile(
        surface: NvSurfaceToken,
        requestId: UInt64,
        uri: String,
        completion: @escaping @Sendable (Result<Void, DirectError>) -> Void
    ) {
        if let fallbackHost {
            fallbackHost.deleteFile(surface: surface, requestId: requestId, uri: uri, completion: completion)
            return
        }
        completion(.failure(.status(ModStatus.unsupported.rawValue)))
    }

    public func persistGrant(
        surface: NvSurfaceToken,
        requestId: UInt64,
        uri: String,
        mode: AccessMode,
        completion: @escaping @Sendable (Result<String, DirectError>) -> Void
    ) {
        if let fallbackHost {
            fallbackHost.persistGrant(surface: surface, requestId: requestId, uri: uri, mode: mode, completion: completion)
            return
        }
        completion(.failure(.status(ModStatus.unsupported.rawValue)))
    }

    public func resolveGrant(
        surface: NvSurfaceToken,
        requestId: UInt64,
        token: String,
        completion: @escaping @Sendable (Result<String, DirectError>) -> Void
    ) {
        if let fallbackHost {
            fallbackHost.resolveGrant(surface: surface, requestId: requestId, token: token, completion: completion)
            return
        }
        completion(.failure(.status(ModStatus.unsupported.rawValue)))
    }

    public func checkGrant(
        surface: NvSurfaceToken,
        requestId: UInt64,
        uri: String,
        mode: AccessMode,
        completion: @escaping @Sendable (Result<GrantState, DirectError>) -> Void
    ) {
        if let fallbackHost {
            fallbackHost.checkGrant(surface: surface, requestId: requestId, uri: uri, mode: mode, completion: completion)
            return
        }
        completion(.success(.unsupported))
    }

    public func requestGrant(
        surface: NvSurfaceToken,
        requestId: UInt64,
        uri: String,
        mode: AccessMode,
        completion: @escaping @Sendable (Result<GrantState, DirectError>) -> Void
    ) {
        if let fallbackHost {
            fallbackHost.requestGrant(surface: surface, requestId: requestId, uri: uri, mode: mode, completion: completion)
            return
        }
        completion(.success(.unsupported))
    }

    public func releaseGrant(
        surface: NvSurfaceToken,
        requestId: UInt64,
        token: String,
        completion: @escaping @Sendable (Result<Void, DirectError>) -> Void
    ) {
        if let fallbackHost {
            fallbackHost.releaseGrant(surface: surface, requestId: requestId, token: token, completion: completion)
            return
        }
        completion(.failure(.status(ModStatus.unsupported.rawValue)))
    }

    public func cancel(surface: NvSurfaceToken, requestId: UInt64) {
        _ = surface
        let (pickCb, saveCb): (
            (@Sendable (Result<[String], DirectError>) -> Void)?,
            (@Sendable (Result<String?, DirectError>) -> Void)?
        ) = lock.withLock {
            cancelledIds.append(requestId)
            return (
                pendingPickCompletions.removeValue(forKey: requestId),
                pendingSaveCompletions.removeValue(forKey: requestId)
            )
        }
        pickCb?(.failure(.status(ModStatus.cancelled.rawValue)))
        saveCb?(.failure(.status(ModStatus.cancelled.rawValue)))
    }
}
