import Foundation
import NativeViewHost

/// Metadata snapshot for a file or directory inside `SandboxWorkspace`.
public struct WorkspaceEntry: Identifiable, Equatable, Sendable {
    public let relativePath: String
    public let fullPath: String
    public let isDirectory: Bool
    public let sizeBytes: UInt64
    public let modifiedAt: Date?

    public var id: String { relativePath }

    public var name: String {
        URL(fileURLWithPath: relativePath).lastPathComponent
    }
}

/// Errors thrown by `SandboxWorkspace` when validation or file operations fail.
public enum SandboxError: LocalizedError, Equatable, Sendable {
    case invalidPath(String)
    case invalidPayload(String)
    case escapedSandbox(String)
    case notFound(String)
    case ioFailed(String)

    public var errorDescription: String? {
        switch self {
        case let .invalidPath(msg): return msg
        case let .invalidPayload(msg): return msg
        case let .escapedSandbox(msg): return msg
        case let .notFound(msg): return msg
        case let .ioFailed(msg): return msg
        }
    }
}

/// Isolated temporary workspace directory so interactive demos and unit tests never mutate
/// files outside their dedicated temporary folder.
public final class SandboxWorkspace: @unchecked Sendable {
    public let rootURL: URL
    public var rootPath: String { rootURL.path }

    private let fileManager: FileManager

    public init(prefix: String = "nv-fs-showcase", fileManager: FileManager = .default) throws {
        self.fileManager = fileManager
        let baseTemp = fileManager.temporaryDirectory.resolvingSymlinksInPath().standardizedFileURL
        let dir = baseTemp.appendingPathComponent("\(prefix)-\(UUID().uuidString)", isDirectory: true)
        try fileManager.createDirectory(at: dir, withIntermediateDirectories: true)
        self.rootURL = dir.resolvingSymlinksInPath().standardizedFileURL
    }

    internal init(uncreatedFallbackPrefix prefix: String, fileManager: FileManager = .default) {
        self.fileManager = fileManager
        let baseTemp = fileManager.temporaryDirectory.resolvingSymlinksInPath().standardizedFileURL
        let dir = baseTemp.appendingPathComponent("\(prefix)-\(UUID().uuidString)", isDirectory: true)
        self.rootURL = dir.resolvingSymlinksInPath().standardizedFileURL
    }

    private func resolveInsideSandbox(_ relativePath: String) throws -> URL {
        if let err = validateWorkspaceRelativePath(relativePath) {
            throw SandboxError.invalidPath(err)
        }
        let candidate = rootURL.appendingPathComponent(relativePath).resolvingSymlinksInPath().standardizedFileURL
        let rootPrefix = rootURL.path.hasSuffix("/") ? rootURL.path : rootURL.path + "/"
        guard candidate.path.hasPrefix(rootPrefix) else {
            throw SandboxError.escapedSandbox("Resolved path escapes sandbox root.")
        }
        return candidate
    }

    /// Creates initial sample files inside the sandbox for immediate exploration.
    public func seedSamples() throws {
        #if os(iOS)
        let banner = "NativeView Filesystem iOS Showcase\nIsolated sandbox workspace.\n"
        let checklist = "- Standard paths\n- Document pickers\n- Sandboxed I/O\n"
        #else
        let banner = "NativeView Filesystem macOS Showcase\nIsolated sandbox workspace.\n"
        let checklist = "- Standard paths\n- Open/Save panels\n- Sandboxed I/O\n"
        #endif
        _ = try writeFile(
            relativePath: "welcome.txt",
            content: banner
        )
        _ = try writeFile(
            relativePath: "notes/checklist.md",
            content: checklist
        )
    }

    /// Writes UTF-8 text atomically to `relativePath` inside the sandbox.
    @discardableResult
    public func writeFile(relativePath: String, content: String) throws -> WorkspaceEntry {
        if let err = validateWorkspacePayload(content) {
            throw SandboxError.invalidPayload(err)
        }
        let url = try resolveInsideSandbox(relativePath)
        let parent = url.deletingLastPathComponent()
        do {
            try fileManager.createDirectory(at: parent, withIntermediateDirectories: true)
            try Data(content.utf8).write(to: url, options: .atomic)
        } catch {
            throw SandboxError.ioFailed(error.localizedDescription)
        }
        return try statEntry(relativePath: relativePath)
    }

    /// Creates a subdirectory inside the sandbox.
    @discardableResult
    public func createDirectory(relativePath: String) throws -> WorkspaceEntry {
        let url = try resolveInsideSandbox(relativePath)
        do {
            try fileManager.createDirectory(at: url, withIntermediateDirectories: true)
        } catch {
            throw SandboxError.ioFailed(error.localizedDescription)
        }
        return try statEntry(relativePath: relativePath)
    }

    /// Reads UTF-8 text from a file inside the sandbox.
    public func readFile(relativePath: String) throws -> String {
        let url = try resolveInsideSandbox(relativePath)
        guard fileManager.fileExists(atPath: url.path) else {
            throw SandboxError.notFound("File '\(relativePath)' does not exist in sandbox.")
        }
        do {
            let data = try Data(contentsOf: url)
            return String(decoding: data, as: UTF8.self)
        } catch {
            throw SandboxError.ioFailed(error.localizedDescription)
        }
    }

    /// Reads size, type, and modification time metadata for an entry inside the sandbox.
    public func statEntry(relativePath: String) throws -> WorkspaceEntry {
        let url = try resolveInsideSandbox(relativePath)
        var isDir: ObjCBool = false
        guard fileManager.fileExists(atPath: url.path, isDirectory: &isDir) else {
            throw SandboxError.notFound("Entry '\(relativePath)' does not exist in sandbox.")
        }
        do {
            let attrs = try fileManager.attributesOfItem(atPath: url.path)
            let size = (attrs[.size] as? NSNumber)?.uint64Value ?? 0
            let modified = attrs[.modificationDate] as? Date
            return WorkspaceEntry(
                relativePath: relativePath,
                fullPath: url.path,
                isDirectory: isDir.boolValue,
                sizeBytes: size,
                modifiedAt: modified
            )
        } catch {
            throw SandboxError.ioFailed(error.localizedDescription)
        }
    }

    /// Lists all files and subdirectories currently inside the sandbox, sorted by relative path.
    public func listEntries() throws -> [WorkspaceEntry] {
        guard fileManager.fileExists(atPath: rootURL.path) else {
            return []
        }
        let keys: [URLResourceKey] = [.isDirectoryKey, .fileSizeKey, .contentModificationDateKey]
        guard let enumerator = fileManager.enumerator(
            at: rootURL,
            includingPropertiesForKeys: keys,
            options: [.skipsHiddenFiles]
        ) else {
            return []
        }
        let rootPrefix = rootURL.path.hasSuffix("/") ? rootURL.path : rootURL.path + "/"
        var entries: [WorkspaceEntry] = []
        for case let itemURL as URL in enumerator {
            let standardized = itemURL.resolvingSymlinksInPath().standardizedFileURL
            guard standardized.path.hasPrefix(rootPrefix) else { continue }
            let rel = String(standardized.path.dropFirst(rootPrefix.count))
            let values = try? standardized.resourceValues(forKeys: Set(keys))
            entries.append(WorkspaceEntry(
                relativePath: rel,
                fullPath: standardized.path,
                isDirectory: values?.isDirectory ?? false,
                sizeBytes: UInt64(values?.fileSize ?? 0),
                modifiedAt: values?.contentModificationDate
            ))
        }
        entries.sort { $0.relativePath < $1.relativePath }
        return entries
    }

    /// Deletes a file or directory inside the sandbox. Returns `false` if already absent.
    @discardableResult
    public func deleteEntry(relativePath: String) throws -> Bool {
        let url = try resolveInsideSandbox(relativePath)
        guard fileManager.fileExists(atPath: url.path) else {
            return false
        }
        do {
            try fileManager.removeItem(at: url)
            return true
        } catch {
            throw SandboxError.ioFailed(error.localizedDescription)
        }
    }

    /// Clears every entry inside the sandbox and re-seeds sample files.
    public func reset() throws {
        if fileManager.fileExists(atPath: rootURL.path) {
            try fileManager.removeItem(at: rootURL)
        }
        try fileManager.createDirectory(at: rootURL, withIntermediateDirectories: true)
        try seedSamples()
    }

    /// Removes the temporary sandbox directory completely.
    public func cleanup() {
        if fileManager.fileExists(atPath: rootURL.path) {
            try? fileManager.removeItem(at: rootURL)
        }
    }
}
