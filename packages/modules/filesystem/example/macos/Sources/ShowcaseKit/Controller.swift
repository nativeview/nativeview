import CNvAbi
import Foundation
import NativeViewFilesystemApple
import NativeViewHost

/// Sequenced entry in the showcase live operation log.
public struct OperationLogEntry: Identifiable, Equatable, Sendable {
    public let id: Int
    public let summary: String
    public let isError: Bool

    public init(id: Int, summary: String, isError: Bool = false) {
        self.id = id
        self.summary = summary
        self.isError = isError
    }
}

/// Testable SwiftUI controller driving the Apple filesystem showcase (macOS & iOS) over `FilesystemProvider`
/// and an isolated temporary `SandboxWorkspace`.
@MainActor
public final class FilesystemShowcaseController: ObservableObject {
    @Published public var mode: FilesystemBackendMode
    @Published public var selectedPathKind: StandardPathKind = .documents
    @Published public var draftFileName: String = "notes/demo.txt"
    @Published public var draftFileContent: String = "Hello from NativeViewFilesystemApple!\n"
    @Published public var draftDirectoryName: String = "archive"
    @Published public var draftSaveName: String = "export.txt"

    @Published public private(set) var standardPaths: [StandardPathKind: String] = [:]
    @Published public private(set) var standardPathNotes: [StandardPathKind: String] = [:]
    @Published public private(set) var lastResolvedPath: String?
    @Published public private(set) var pickedPaths: [String] = []
    @Published public private(set) var savedPath: String?
    @Published public private(set) var pendingRequestId: UInt64?
    @Published public private(set) var workspaceEntries: [WorkspaceEntry] = []
    @Published public private(set) var selectedFilePath: String?
    @Published public private(set) var selectedFileContent: String?
    @Published public private(set) var selectedEntryStat: WorkspaceEntry?
    @Published public private(set) var lastOperation: String = "Ready"
    @Published public private(set) var lastError: String?
    @Published public private(set) var validationErrors: [String] = []
    @Published public private(set) var operationCount: Int = 0
    @Published public private(set) var operationLog: [OperationLogEntry] = []

    public let sandbox: SandboxWorkspace

    private let ownsSandbox: Bool
    private let surface = NvSurfaceToken(surface_id: 1, reload_gen: 1)
    private let appleHost: any FilesystemProvider
    private let mockHost: MockFilesystemHost
    private var activeHost: any FilesystemProvider
    private var activeClient: FilesystemClient
    private var nextRequestId: UInt64 = 1
    private var nextLogId: Int = 1

    public init(
        host: (any FilesystemProvider)? = nil,
        mode: FilesystemBackendMode = .appleHost,
        appleHost: (any FilesystemProvider)? = nil,
        mockHost: MockFilesystemHost? = nil,
        sandbox: SandboxWorkspace? = nil
    ) {
        let resolvedSandbox: SandboxWorkspace
        let ownsResolvedSandbox: Bool
        var initError: String?
        if let sandbox {
            resolvedSandbox = sandbox
            ownsResolvedSandbox = false
        } else {
            ownsResolvedSandbox = true
            do {
                resolvedSandbox = try SandboxWorkspace()
                try? resolvedSandbox.seedSamples()
            } catch {
                resolvedSandbox = SandboxWorkspace(uncreatedFallbackPrefix: "nv-fs-showcase")
                initError = formatFilesystemError(error)
            }
        }
        self.sandbox = resolvedSandbox
        self.ownsSandbox = ownsResolvedSandbox

        let resolvedApple = appleHost ?? AppleFilesystemHost()
        let resolvedMock = mockHost ?? MockFilesystemHost(
            defaultPickedPaths: [
                "\(resolvedSandbox.rootPath)/welcome.txt",
                "\(resolvedSandbox.rootPath)/notes/checklist.md",
            ],
            defaultSavedPath: "\(resolvedSandbox.rootPath)/export.txt"
        )
        self.appleHost = resolvedApple
        self.mockHost = resolvedMock
        self.mode = mode
        if let host {
            self.activeHost = host
            self.activeClient = FilesystemClient(provider: host, surface: surface)
        } else {
            let initialHost: any FilesystemProvider = mode == .appleHost ? resolvedApple : resolvedMock
            self.activeHost = initialHost
            self.activeClient = FilesystemClient(provider: initialHost, surface: surface)
        }
        if let initError {
            self.lastError = initError
        }
    }

    deinit {
        if ownsSandbox {
            sandbox.cleanup()
        }
    }

    public func switchMode(_ newMode: FilesystemBackendMode) {
        cancelPendingDialog()
        mode = newMode
        activeHost = newMode == .appleHost ? appleHost : mockHost
        activeClient = FilesystemClient(provider: activeHost, surface: surface)
        validationErrors = []
        lastError = nil
        standardPaths = [:]
        standardPathNotes = [:]
        lastResolvedPath = nil
        recordSuccess("Switched backend to \(newMode.rawValue)")
        queryAllStandardPaths()
    }

    /// Queries a single `StandardPathKind` from the active `FilesystemProvider`.
    @discardableResult
    public func queryStandardPath(_ kind: StandardPathKind) -> String? {
        validationErrors = []
        selectedPathKind = kind
        do {
            let path = try activeClient.standardPath(kind)
            standardPaths[kind] = path
            standardPathNotes[kind] = nil
            lastResolvedPath = path
            lastError = nil
            recordSuccess("standardPath(\(standardPathKindLabel(kind))) -> \(path)")
            return path
        } catch {
            let message = formatFilesystemError(error)
            standardPaths.removeValue(forKey: kind)
            standardPathNotes[kind] = message
            if kind == selectedPathKind {
                lastResolvedPath = nil
            }
            lastError = message
            recordFailure("standardPath(\(standardPathKindLabel(kind))) failed: \(message)")
            return nil
        }
    }

    /// Queries all 6 `StandardPathKind` categories in order.
    public func queryAllStandardPaths() {
        validationErrors = []
        var resolvedCount = 0
        var unsupportedCount = 0
        var firstError: String?
        for kind in allStandardPathKinds {
            do {
                let path = try activeClient.standardPath(kind)
                standardPaths[kind] = path
                standardPathNotes[kind] = nil
                if kind == selectedPathKind {
                    lastResolvedPath = path
                }
                resolvedCount += 1
            } catch DirectError.status(ModStatus.unsupported.rawValue) {
                standardPaths.removeValue(forKey: kind)
                standardPathNotes[kind] = formatFilesystemError(
                    DirectError.status(ModStatus.unsupported.rawValue)
                )
                if kind == selectedPathKind {
                    lastResolvedPath = nil
                }
                unsupportedCount += 1
            } catch {
                let message = formatFilesystemError(error)
                standardPaths.removeValue(forKey: kind)
                standardPathNotes[kind] = message
                if kind == selectedPathKind {
                    lastResolvedPath = nil
                }
                if firstError == nil {
                    firstError = "\(standardPathKindLabel(kind)): \(message)"
                }
            }
        }
        if let firstError {
            lastError = firstError
            recordFailure("Resolved \(resolvedCount)/\(allStandardPathKinds.count) paths (\(firstError))")
        } else {
            lastError = nil
            if lastResolvedPath == nil {
                lastResolvedPath = standardPaths[selectedPathKind]
            }
            if unsupportedCount > 0 {
                recordSuccess(
                    "Resolved \(resolvedCount)/\(allStandardPathKinds.count) standard paths (\(unsupportedCount) unsupported on platform)"
                )
            } else {
                recordSuccess("Resolved all \(resolvedCount) standard paths")
            }
        }
    }

    /// Opens a file or directory picker using the given `PickerPreset`.
    public func pickFiles(preset: PickerPreset) {
        let opts = preset.makeOptions(initialDir: sandbox.rootPath)
        pickFiles(options: opts, label: preset.label)
    }

    /// Opens a directory picker (`pickDirectories: true`).
    public func pickDirectory() {
        let opts = FilePickerOptions(
            title: "Choose Workspace Folder",
            initialDir: sandbox.rootPath,
            filters: [],
            allowMultiple: false,
            pickDirectories: true
        )
        pickFiles(options: opts, label: "Select Directory")
    }

    /// Validates options and invokes `FilesystemProvider.pickFiles`.
    public func pickFiles(options: FilePickerOptions, label: String = "Pick Files") {
        var errors = validatePickerStrings(title: options.title, initialDir: options.initialDir)
        for filter in options.filters {
            errors.append(contentsOf: validateFileFilter(filter))
        }
        if !errors.isEmpty {
            validationErrors = errors
            lastError = formatFilesystemError(DirectError.status(ModStatus.invalidArg.rawValue))
            recordFailure("\(label) rejected: \(errors.first ?? "invalid options")")
            return
        }

        cancelPendingDialog()
        validationErrors = []
        lastError = nil
        let reqId = allocateRequestId()
        pendingRequestId = reqId
        lastOperation = "\(label) (request #\(reqId))..."

        activeHost.pickFiles(surface: surface, requestId: reqId, opts: options) { [weak self] result in
            let handle: @MainActor () -> Void = {
                guard let self else { return }
                if let current = self.pendingRequestId, current != reqId {
                    return
                }
                if self.pendingRequestId == reqId {
                    self.pendingRequestId = nil
                }
                switch result {
                case let .success(paths):
                    self.pickedPaths = paths
                    self.lastError = nil
                    if paths.isEmpty {
                        self.recordSuccess("\(label): dismissed (0 selected)")
                    } else {
                        self.recordSuccess("\(label): selected \(paths.count) item(s)")
                    }
                case let .failure(err):
                    let message = formatFilesystemError(err)
                    self.lastError = message
                    self.recordFailure("\(label) failed: \(message)")
                }
            }
            if Thread.isMainThread {
                MainActor.assumeIsolated(handle)
            } else {
                Task { @MainActor in handle() }
            }
        }
    }

    /// Validates options and invokes `FilesystemProvider.saveFile`.
    public func saveFile(
        defaultName: String? = nil,
        filters: [FileFilter] = [FileFilter(name: "Text Files", extensions: ["txt", "md"])]
    ) {
        let resolvedName = defaultName ?? draftSaveName
        let opts = SaveFileOptions(
            title: "Save Showcase File",
            defaultName: resolvedName.isEmpty ? nil : resolvedName,
            initialDir: sandbox.rootPath,
            filters: filters
        )
        var errors = validatePickerStrings(
            title: opts.title,
            initialDir: opts.initialDir,
            defaultName: opts.defaultName
        )
        for filter in opts.filters {
            errors.append(contentsOf: validateFileFilter(filter))
        }
        if !errors.isEmpty {
            validationErrors = errors
            lastError = formatFilesystemError(DirectError.status(ModStatus.invalidArg.rawValue))
            recordFailure("Save File rejected: \(errors.first ?? "invalid options")")
            return
        }

        cancelPendingDialog()
        validationErrors = []
        lastError = nil
        let reqId = allocateRequestId()
        pendingRequestId = reqId
        lastOperation = "Save File (request #\(reqId))..."

        activeHost.saveFile(surface: surface, requestId: reqId, opts: opts) { [weak self] result in
            let handle: @MainActor () -> Void = {
                guard let self else { return }
                if let current = self.pendingRequestId, current != reqId {
                    return
                }
                if self.pendingRequestId == reqId {
                    self.pendingRequestId = nil
                }
                switch result {
                case let .success(path):
                    self.savedPath = path
                    self.lastError = nil
                    if let path {
                        self.recordSuccess("Save File -> \(path)")
                    } else {
                        self.recordSuccess("Save File dismissed (no path)")
                    }
                case let .failure(err):
                    let message = formatFilesystemError(err)
                    self.lastError = message
                    self.recordFailure("Save File failed: \(message)")
                }
            }
            if Thread.isMainThread {
                MainActor.assumeIsolated(handle)
            } else {
                Task { @MainActor in handle() }
            }
        }
    }

    /// Cancels the active picker request if one is currently in flight.
    public func cancelPendingDialog() {
        guard let reqId = pendingRequestId else { return }
        pendingRequestId = nil
        activeHost.cancel(surface: surface, requestId: reqId)
        recordSuccess("Requested cancel for dialog #\(reqId)")
    }

    /// Refreshes the isolated sandbox workspace file listing.
    public func refreshWorkspace() {
        do {
            workspaceEntries = try sandbox.listEntries()
            lastError = nil
        } catch {
            let message = formatFilesystemError(error)
            lastError = message
            recordFailure("List workspace failed: \(message)")
        }
    }

    /// Writes `draftFileContent` to `draftFileName` inside the isolated sandbox workspace.
    public func writeDraftFile() {
        writeFile(relativePath: draftFileName, content: draftFileContent)
    }

    /// Validates and writes a UTF-8 file inside the isolated sandbox workspace.
    public func writeFile(relativePath: String, content: String) {
        var errors: [String] = []
        if let pathErr = validateWorkspaceRelativePath(relativePath) {
            errors.append(pathErr)
        }
        if let payloadErr = validateWorkspacePayload(content) {
            errors.append(payloadErr)
        }
        if !errors.isEmpty {
            validationErrors = errors
            lastError = formatFilesystemError(DirectError.status(ModStatus.invalidArg.rawValue))
            recordFailure("Write rejected: \(errors.first ?? "invalid input")")
            return
        }

        validationErrors = []
        do {
            let entry = try sandbox.writeFile(relativePath: relativePath, content: content)
            selectedFilePath = entry.relativePath
            selectedFileContent = content
            selectedEntryStat = entry
            lastError = nil
            refreshWorkspace()
            recordSuccess("Wrote \(entry.relativePath) (\(entry.sizeBytes) B)")
        } catch {
            let message = formatFilesystemError(error)
            lastError = message
            recordFailure("Write failed: \(message)")
        }
    }

    /// Creates a subdirectory inside the isolated sandbox workspace.
    public func createDirectory(relativePath: String? = nil) {
        let target = relativePath ?? draftDirectoryName
        if let pathErr = validateWorkspaceRelativePath(target) {
            validationErrors = [pathErr]
            lastError = formatFilesystemError(DirectError.status(ModStatus.invalidArg.rawValue))
            recordFailure("Create directory rejected: \(pathErr)")
            return
        }

        validationErrors = []
        do {
            let entry = try sandbox.createDirectory(relativePath: target)
            selectedEntryStat = entry
            lastError = nil
            refreshWorkspace()
            recordSuccess("Created directory \(entry.relativePath)")
        } catch {
            let message = formatFilesystemError(error)
            lastError = message
            recordFailure("Create directory failed: \(message)")
        }
    }

    /// Reads UTF-8 text from a file inside the isolated sandbox workspace.
    public func readWorkspaceFile(_ relativePath: String) {
        if let pathErr = validateWorkspaceRelativePath(relativePath) {
            validationErrors = [pathErr]
            lastError = formatFilesystemError(DirectError.status(ModStatus.invalidArg.rawValue))
            recordFailure("Read rejected: \(pathErr)")
            return
        }

        validationErrors = []
        do {
            let content = try sandbox.readFile(relativePath: relativePath)
            let stat = try sandbox.statEntry(relativePath: relativePath)
            selectedFilePath = relativePath
            selectedFileContent = content
            selectedEntryStat = stat
            lastError = nil
            recordSuccess("Read \(relativePath) (\(stat.sizeBytes) B)")
        } catch {
            let message = formatFilesystemError(error)
            lastError = message
            recordFailure("Read failed: \(message)")
        }
    }

    /// Inspects file/directory metadata (`stat`) inside the isolated sandbox workspace.
    public func statWorkspaceEntry(_ relativePath: String) {
        if let pathErr = validateWorkspaceRelativePath(relativePath) {
            validationErrors = [pathErr]
            lastError = formatFilesystemError(DirectError.status(ModStatus.invalidArg.rawValue))
            recordFailure("Stat rejected: \(pathErr)")
            return
        }

        validationErrors = []
        do {
            let stat = try sandbox.statEntry(relativePath: relativePath)
            selectedEntryStat = stat
            lastError = nil
            let kind = stat.isDirectory ? "directory" : "file"
            recordSuccess("Stat \(relativePath): \(kind), \(stat.sizeBytes) B")
        } catch {
            let message = formatFilesystemError(error)
            lastError = message
            recordFailure("Stat failed: \(message)")
        }
    }

    /// Deletes a file or directory inside the isolated sandbox workspace.
    public func deleteWorkspaceEntry(_ relativePath: String) {
        if let pathErr = validateWorkspaceRelativePath(relativePath) {
            validationErrors = [pathErr]
            lastError = formatFilesystemError(DirectError.status(ModStatus.invalidArg.rawValue))
            recordFailure("Delete rejected: \(pathErr)")
            return
        }

        validationErrors = []
        do {
            let deleted = try sandbox.deleteEntry(relativePath: relativePath)
            if selectedFilePath == relativePath {
                selectedFilePath = nil
                selectedFileContent = nil
            }
            if selectedEntryStat?.relativePath == relativePath {
                selectedEntryStat = nil
            }
            lastError = nil
            refreshWorkspace()
            recordSuccess(deleted ? "Deleted \(relativePath)" : "Entry already absent: \(relativePath)")
        } catch {
            let message = formatFilesystemError(error)
            lastError = message
            recordFailure("Delete failed: \(message)")
        }
    }

    /// Resets the isolated sandbox workspace back to its clean initial sample files.
    public func resetSandbox() {
        validationErrors = []
        do {
            try sandbox.reset()
            selectedFilePath = nil
            selectedFileContent = nil
            selectedEntryStat = nil
            lastError = nil
            refreshWorkspace()
            recordSuccess("Reset sandbox workspace")
        } catch {
            let message = formatFilesystemError(error)
            lastError = message
            recordFailure("Reset sandbox failed: \(message)")
        }
    }

    /// Executes a policy validation probe and populates structured validation/error feedback.
    public func runValidationProbe(_ probe: ValidationProbeCase) {
        switch probe {
        case .nulBytePath:
            writeFile(relativePath: "bad\0path.txt", content: "probe")
        case .pathTraversal:
            writeFile(relativePath: "../escape.txt", content: "probe")
        case .emptyPath:
            writeFile(relativePath: "", content: "probe")
        case .invalidExtensionFilter:
            let invalidOpts = FilePickerOptions(
                title: "Invalid Filter Probe",
                initialDir: sandbox.rootPath,
                filters: [FileFilter(name: "Broken", extensions: ["bad/ext", "a;b", "a?b"])],
                allowMultiple: false,
                pickDirectories: false
            )
            pickFiles(options: invalidOpts, label: "Invalid Filter Probe")
        case .oversizedPayload:
            let oversized = String(repeating: "A", count: sandboxMaxWriteBytes + 1)
            writeFile(relativePath: "oversized.txt", content: oversized)
        }
    }

    public func clearLog() {
        operationLog.removeAll()
    }

    public func cleanupSandbox() {
        sandbox.cleanup()
    }

    private func allocateRequestId() -> UInt64 {
        let id = nextRequestId
        nextRequestId += 1
        return id
    }

    private func recordSuccess(_ summary: String) {
        lastOperation = summary
        operationCount += 1
        appendLog(summary, isError: false)
    }

    private func recordFailure(_ summary: String) {
        lastOperation = summary
        operationCount += 1
        appendLog(summary, isError: true)
    }

    private func appendLog(_ summary: String, isError: Bool) {
        let entry = OperationLogEntry(id: nextLogId, summary: summary, isError: isError)
        nextLogId += 1
        operationLog.insert(entry, at: 0)
        if operationLog.count > 40 {
            operationLog.removeLast(operationLog.count - 40)
        }
    }
}
