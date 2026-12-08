import Foundation
import NativeViewHost

/// Limits matching `packages/modules/storage/src/lib.rs`.
public enum StorageLimits {
    public static let maxNamespaceLength: Int = 128
    public static let maxKeyLength: Int = 64 * 1024
    public static let maxValueLength: Int = 16 * 1024 * 1024
    public static let maxBatchOps: Int = 65_536
}

/// Single write operation executed by `StorageStore.commitBatch(namespace:ops:)`.
public enum StorageWriteOp: Equatable, Sendable {
    case put(key: [UInt8], value: [UInt8])
    case delete(key: [UInt8])
}

/// Key/value entry returned by prefix scans in lexicographical byte order.
public struct StorageEntry: Equatable, Sendable {
    public let key: [UInt8]
    public let value: [UInt8]

    public init(key: [UInt8], value: [UInt8]) {
        self.key = key
        self.value = value
    }
}

/// Canonical validation matching `packages/modules/storage/src/lib.rs`.
public enum StorageValidation {
    public static func validateNamespace(_ namespace: String) throws {
        let utf8 = Array(namespace.utf8)
        if utf8.isEmpty || utf8.count > StorageLimits.maxNamespaceLength {
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
        if namespace == "." || namespace == ".." || namespace.contains("..") || namespace.hasSuffix(".") {
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
        for byte in utf8 {
            let isUpper = byte >= 65 && byte <= 90
            let isLower = byte >= 97 && byte <= 122
            let isDigit = byte >= 48 && byte <= 57
            let isPunct = byte == 45 || byte == 95 || byte == 46 // '-', '_', '.'
            if !(isUpper || isLower || isDigit || isPunct) {
                throw DirectError.status(ModStatus.invalidArg.rawValue)
            }
        }
        let stem = namespace.split(separator: ".", maxSplits: 1, omittingEmptySubsequences: false)
            .first.map(String.init) ?? namespace
        if isWindowsReservedName(stem) {
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
    }

    public static func validateKey(_ key: [UInt8]) throws {
        if key.isEmpty || key.count > StorageLimits.maxKeyLength {
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
    }

    public static func validatePrefix(_ prefix: [UInt8]) throws {
        if prefix.count > StorageLimits.maxKeyLength {
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
    }

    public static func validateValue(_ value: [UInt8]) throws {
        if value.count > StorageLimits.maxValueLength {
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
    }

    public static func validateBatch(_ ops: [StorageWriteOp]) throws {
        if ops.count > StorageLimits.maxBatchOps {
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
        for op in ops {
            switch op {
            case let .put(key, value):
                try validateKey(key)
                try validateValue(value)
            case let .delete(key):
                try validateKey(key)
            }
        }
    }

    private static func isWindowsReservedName(_ stem: String) -> Bool {
        let upper = stem.uppercased()
        switch upper {
        case "CON", "PRN", "AUX", "NUL":
            return true
        case "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8", "COM9",
             "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9":
            return true
        default:
            return false
        }
    }
}

/// Deterministic, order- and prefix-preserving key codec matching `packages/modules/storage/web/src/codec.rs`.
public enum StorageKeyCodec {
    public static let defaultKeyPrefix = "nv:kv:v1:"
    private static let hexDigits: [UInt8] = Array("0123456789abcdef".utf8)

    public static func encodeNamespacePrefix(
        prefix: String = defaultKeyPrefix,
        namespace: String
    ) throws -> String {
        try StorageValidation.validateNamespace(namespace)
        return "\(prefix)\(namespace):"
    }

    public static func encodeKey(
        prefix: String = defaultKeyPrefix,
        namespace: String,
        key: [UInt8]
    ) throws -> String {
        try StorageValidation.validateNamespace(namespace)
        try StorageValidation.validateKey(key)
        return "\(prefix)\(namespace):\(encodeHex(key))"
    }

    public static func encodeScanPrefix(
        prefix: String = defaultKeyPrefix,
        namespace: String,
        keyPrefix: [UInt8]
    ) throws -> String {
        try StorageValidation.validateNamespace(namespace)
        try StorageValidation.validatePrefix(keyPrefix)
        return "\(prefix)\(namespace):\(encodeHex(keyPrefix))"
    }

    public static func decodeKey(
        prefix: String = defaultKeyPrefix,
        namespace: String,
        fullKey: String
    ) -> [UInt8]? {
        let scope = "\(prefix)\(namespace):"
        guard fullKey.hasPrefix(scope) else { return nil }
        let hexStart = fullKey.index(fullKey.startIndex, offsetBy: scope.count)
        let hex = fullKey[hexStart...]
        return decodeHex(hex)
    }

    public static func encodeHex(_ bytes: [UInt8]) -> String {
        var out = [UInt8]()
        out.reserveCapacity(bytes.count * 2)
        for byte in bytes {
            out.append(hexDigits[Int(byte >> 4)])
            out.append(hexDigits[Int(byte & 0x0F)])
        }
        return String(decoding: out, as: UTF8.self)
    }

    public static func decodeHex<S: StringProtocol>(_ hex: S) -> [UInt8]? {
        let utf8 = Array(hex.utf8)
        guard !utf8.isEmpty, utf8.count % 2 == 0, utf8.count / 2 <= StorageLimits.maxKeyLength else {
            return nil
        }
        var out = [UInt8]()
        out.reserveCapacity(utf8.count / 2)
        var index = 0
        while index < utf8.count {
            guard let hi = decodeNibble(utf8[index]), let lo = decodeNibble(utf8[index + 1]) else {
                return nil
            }
            out.append((hi << 4) | lo)
            index += 2
        }
        return out
    }

    private static func decodeNibble(_ byte: UInt8) -> UInt8? {
        switch byte {
        case 48...57: return byte - 48       // '0'...'9'
        case 97...102: return byte - 97 + 10 // 'a'...'f'
        default: return nil
        }
    }
}
