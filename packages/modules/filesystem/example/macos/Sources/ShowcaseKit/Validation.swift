import Foundation
import NativeViewFilesystemApple
import NativeViewHost

/// All 6 well-known directory categories exposed by `HybridFilesystemHost.standardPath`.
public let allStandardPathKinds: [StandardPathKind] = [
    .data,
    .cache,
    .config,
    .temp,
    .documents,
    .downloads,
]

/// Human-readable label for a `StandardPathKind`.
public func standardPathKindLabel(_ kind: StandardPathKind) -> String {
    switch kind {
    case .data: return "Data"
    case .cache: return "Cache"
    case .config: return "Config"
    case .temp: return "Temp"
    case .documents: return "Documents"
    case .downloads: return "Downloads"
    }
}

/// Interactive sandbox payload size limit (64 KiB) keeping demo writes bounded.
public let sandboxMaxWriteBytes: Int = 64 * 1024

/// Validates a relative path intended for the isolated sandbox workspace.
/// Rejects empty paths, embedded NUL bytes, absolute paths, and `..` traversal segments.
public func validateWorkspaceRelativePath(_ rawPath: String) -> String? {
    if rawPath.isEmpty {
        return "Path must not be empty."
    }
    if rawPath.utf8.contains(0) {
        return "Path must not contain embedded NUL bytes."
    }
    let trimmed = rawPath.trimmingCharacters(in: .whitespacesAndNewlines)
    if trimmed.isEmpty {
        return "Path must contain visible characters."
    }
    if trimmed != rawPath {
        return "Sandbox path must not have leading or trailing whitespace."
    }
    if rawPath.hasPrefix("/") || rawPath.hasPrefix("\\") {
        return "Sandbox path must be relative, not absolute."
    }
    if rawPath.contains("\\") {
        return "Sandbox path must use '/' separators."
    }
    let segments = rawPath.split(separator: "/", omittingEmptySubsequences: false)
    for segment in segments {
        if segment.isEmpty || segment == "." || segment == ".." {
            return "Sandbox path must not contain empty, '.', or '..' traversal segments."
        }
    }
    return nil
}

/// Validates a UTF-8 text payload written into the sandbox workspace.
public func validateWorkspacePayload(_ content: String) -> String? {
    let byteCount = content.utf8.count
    if content.utf8.contains(0) {
        return "Text payload must not contain embedded NUL bytes."
    }
    if byteCount > sandboxMaxWriteBytes {
        return "Payload exceeds sandbox cap of \(sandboxMaxWriteBytes) bytes (got \(byteCount) bytes)."
    }
    return nil
}

/// Validates a `FileFilter` using the canonical `AppleFilesystemHost.sanitizeExtension` helper.
public func validateFileFilter(_ filter: FileFilter) -> [String] {
    var errors: [String] = []
    if filter.name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
        errors.append("Filter name must not be empty.")
    }
    if filter.name.utf8.contains(0) {
        errors.append("Filter name must not contain embedded NUL bytes.")
    }
    if filter.extensions.isEmpty {
        errors.append("Filter '\(filter.name)' must list at least one extension.")
        return errors
    }
    for rawExt in filter.extensions {
        if rawExt.utf8.contains(0) {
            errors.append("Extension '\(rawExt.replacingOccurrences(of: "\0", with: "\\0"))' contains a NUL byte.")
            continue
        }
        let trimmed = rawExt.trimmingCharacters(in: CharacterSet(charactersIn: " \t"))
        if trimmed == "*" || trimmed == "*.*" {
            continue
        }
        if AppleFilesystemHost.sanitizeExtension(rawExt) == nil {
            errors.append("Invalid extension filter '\(rawExt)' rejected by canonical sanitizer.")
        }
    }
    return errors
}

/// Validates an optional picker directory path or default filename for embedded NUL bytes.
public func validatePickerStrings(title: String?, initialDir: String?, defaultName: String? = nil) -> [String] {
    var errors: [String] = []
    if let title, title.utf8.contains(0) {
        errors.append("Dialog title must not contain embedded NUL bytes.")
    }
    if let initialDir, initialDir.utf8.contains(0) {
        errors.append("Initial directory must not contain embedded NUL bytes.")
    }
    if let defaultName {
        if defaultName.utf8.contains(0) {
            errors.append("Default filename must not contain embedded NUL bytes.")
        }
        if defaultName.contains("/") || defaultName.contains("\\") {
            errors.append("Default filename must not contain path separators.")
        }
    }
    return errors
}

/// Structured validation probes available in the showcase UI and tests.
public enum ValidationProbeCase: String, CaseIterable, Identifiable, Sendable {
    case nulBytePath = "NUL Byte Path"
    case pathTraversal = "Path Traversal"
    case emptyPath = "Empty Path"
    case invalidExtensionFilter = "Invalid Filter Ext"
    case oversizedPayload = "Over-Cap Payload"

    public var id: String { rawValue }
}

/// Formats `DirectError` and Swift/Foundation errors into clear status strings.
public func formatFilesystemError(_ error: Error) -> String {
    if case let DirectError.status(code) = error {
        switch code {
        case ModStatus.invalidArg.rawValue:
            return "Invalid Argument (status \(code))"
        case ModStatus.unsupported.rawValue:
            return "Unsupported (status \(code))"
        case ModStatus.permissionDenied.rawValue:
            return "Permission Denied (status \(code))"
        case ModStatus.notFound.rawValue:
            return "Not Found (status \(code))"
        case ModStatus.ioError.rawValue:
            return "I/O Error (status \(code))"
        case ModStatus.codec.rawValue:
            return "Codec Error (status \(code))"
        case ModStatus.cancelled.rawValue:
            return "Cancelled (status \(code))"
        default:
            return "Direct Error (status \(code))"
        }
    }
    return error.localizedDescription
}
