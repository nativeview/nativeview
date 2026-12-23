import Foundation
import NativeViewHost
import SwiftUI

public struct AuditLogEntry: Identifiable, Equatable, Sendable {
    public let id: Int
    public let message: String
    public let isError: Bool
}

@MainActor
public final class SecureStoreShowcaseController: ObservableObject {
    private static let probeService = "io.github.nativeview.secure-store.probe"

    @Published public var mode: DriverMode {
        didSet {
            if oldValue != mode {
                lastReadBytes = nil
                lastError = nil
                statusMessage = "Switched driver to \(mode.rawValue)"
            }
        }
    }
    @Published public var service: String = "io.github.nativeview.secure-store.showcase"
    @Published public var account: String = "api-token"
    @Published public var secretText: String = "nv_demo_token_2026"
    @Published public var revealSecret: Bool = false

    @Published public private(set) var lastReadBytes: [UInt8]?
    @Published public private(set) var statusMessage: String = "Ready"
    @Published public private(set) var lastError: String?
    @Published public private(set) var logs: [AuditLogEntry] = []

    private let keychainDriver: VaultDriver
    private let memoryDriver: VaultDriver
    private var nextLogId: Int = 1

    public init(
        initialMode: DriverMode = .inMemory,
        keychainDriver: VaultDriver = KeychainVaultDriver(),
        memoryDriver: VaultDriver = MemoryVaultDriver()
    ) {
        self.mode = initialMode
        self.keychainDriver = keychainDriver
        self.memoryDriver = memoryDriver
    }

    private var activeDriver: VaultDriver {
        switch mode {
        case .appleKeychain: return keychainDriver
        case .inMemory: return memoryDriver
        }
    }

    public var formattedReadValue: String {
        guard let bytes = lastReadBytes else { return "<not found>" }
        if !revealSecret {
            return String(repeating: "•", count: max(4, min(bytes.count, 16))) + " (\(bytes.count) bytes)"
        }
        if !bytes.contains(0), let utf8 = String(bytes: bytes, encoding: .utf8) {
            return utf8
        }
        return "hex: " + bytes.map { String(format: "%02X", $0) }.joined(separator: " ")
    }

    public func storeUtf8Secret() {
        storeBytes(secretText, description: "UTF-8 secret (\(secretText.utf8.count) B)")
    }

    public func storeBinarySample() {
        let sample: [UInt8] = [0x00, 0x01, 0x7F, 0x80, 0xFE, 0xFF, 0x42]
        storeBytes(sample, description: "binary sample (\(sample.count) B, includes 0x00)")
    }

    public func storeBytes(_ bytes: some WireBytes, description: String) {
        do {
            try activeDriver.set(service: service, account: account, secret: bytes.copyWireBytes())
            lastError = nil
            statusMessage = "Stored \(description) under (\(service), \(account))"
            appendLog("SET [\(mode.rawValue)] \(service)/\(account) -> \(description)", isError: false)
        } catch {
            recordError("set failed: \(describeError(error))")
        }
    }

    public func readSecret() {
        do {
            lastReadBytes = try activeDriver.get(service: service, account: account)
            lastError = nil
            if let bytes = lastReadBytes {
                statusMessage = "Read \(bytes.count) bytes for (\(service), \(account))"
                appendLog("GET [\(mode.rawValue)] \(service)/\(account) -> \(bytes.count) B", isError: false)
            } else {
                statusMessage = "No entry stored for (\(service), \(account))"
                appendLog("GET [\(mode.rawValue)] \(service)/\(account) -> nil", isError: false)
            }
        } catch {
            recordError("get failed: \(describeError(error))")
        }
    }

    public func deleteSecret() {
        do {
            let deleted = try activeDriver.delete(service: service, account: account)
            if deleted {
                lastReadBytes = nil
            }
            lastError = nil
            statusMessage = deleted
                ? "Deleted entry for (\(service), \(account))"
                : "No entry existed for (\(service), \(account))"
            appendLog("DELETE [\(mode.rawValue)] \(service)/\(account) -> deleted=\(deleted)", isError: false)
        } catch {
            recordError("delete failed: \(describeError(error))")
        }
    }

    public func applyPreset(account: String, secret: String) {
        self.account = account
        self.secretText = secret
    }

    public func probeEmptyService() {
        runValidationProbe(label: "empty service", service: "", account: "probe")
    }

    public func probeEmptyAccount() {
        runValidationProbe(label: "empty account", service: Self.probeService, account: "")
    }

    public func probeEmbeddedNulService() {
        runValidationProbe(label: "embedded NUL service", service: "bad\0svc", account: "probe")
    }

    public func probeEmbeddedNulAccount() {
        runValidationProbe(label: "embedded NUL account", service: Self.probeService, account: "bad\0acct")
    }

    public func clearLogs() {
        logs.removeAll()
    }

    private func runValidationProbe(label: String, service: String, account: String) {
        do {
            _ = try activeDriver.get(service: service, account: account)
            recordError("Validation probe (\(label)) unexpectedly succeeded")
        } catch DirectError.status(ModStatus.invalidArg.rawValue) {
            let detail = describeError(DirectError.status(ModStatus.invalidArg.rawValue))
            lastError = "Rejected \(label) as expected: \(detail)"
            statusMessage = "Validation probe passed (\(label))"
            appendLog("PROBE [\(mode.rawValue)] \(label) -> \(detail)", isError: false)
        } catch {
            recordError("Validation probe (\(label)) returned unexpected error: \(describeError(error))")
        }
    }

    private func recordError(_ message: String) {
        lastError = message
        statusMessage = "Operation failed"
        appendLog("ERR [\(mode.rawValue)] \(message)", isError: true)
    }

    private func appendLog(_ message: String, isError: Bool) {
        logs.insert(AuditLogEntry(id: nextLogId, message: message, isError: isError), at: 0)
        nextLogId += 1
        if logs.count > 40 {
            logs.removeLast(logs.count - 40)
        }
    }

    private func describeError(_ error: Error) -> String {
        if case let DirectError.status(code) = error {
            if let status = ModStatus(rawValue: code) {
                return "\(status) (\(code))"
            }
            return "DirectError.status(\(code))"
        }
        return "\(error)"
    }
}
