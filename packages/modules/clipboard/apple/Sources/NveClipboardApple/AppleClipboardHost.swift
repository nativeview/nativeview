import CNveAbi
import Foundation
import NveHost

#if os(macOS)
import AppKit
#elseif os(iOS)
import UIKit
#endif

/// Apple (macOS `NSPasteboard` / iOS `UIPasteboard`) Swift 6 Direct-FFI Clipboard host leaf.
public final class AppleClipboardHost: HybridClipboardHost, @unchecked Sendable {
    private let pasteboardName: String?

    /// Creates a clipboard host targeting the system general pasteboard, or a named pasteboard
    /// (for isolated tests) when `pasteboardName` is non-nil.
    public init(pasteboardName: String? = nil) {
        self.pasteboardName = pasteboardName
    }

    deinit {
        #if os(macOS)
        if let name = pasteboardName {
            NSPasteboard(name: NSPasteboard.Name(name)).releaseGlobally()
        }
        #endif
    }

    #if os(macOS)
    private func resolvePasteboard() -> NSPasteboard {
        if let name = pasteboardName {
            return NSPasteboard(name: NSPasteboard.Name(name))
        }
        return NSPasteboard.general
    }
    #elseif os(iOS)
    private func resolvePasteboard() throws -> UIPasteboard {
        if let name = pasteboardName {
            guard let pb = UIPasteboard(name: UIPasteboard.Name(name), create: true) else {
                throw DirectError.status(ModStatus.unsupported.rawValue)
            }
            return pb
        }
        return UIPasteboard.general
    }
    #endif

    public func readText(surface: NveSurfaceToken) throws -> String? {
        _ = surface
        #if os(macOS)
        return resolvePasteboard().string(forType: .string)
        #elseif os(iOS)
        let pb = try resolvePasteboard()
        guard pb.hasStrings else { return nil }
        return pb.string
        #else
        throw DirectError.status(ModStatus.unsupported.rawValue)
        #endif
    }

    public func writeText(surface: NveSurfaceToken, text: String) throws {
        _ = surface
        #if os(macOS)
        let pb = resolvePasteboard()
        pb.clearContents()
        guard pb.setString(text, forType: .string) else {
            throw DirectError.status(ModStatus.ioError.rawValue)
        }
        #elseif os(iOS)
        let pb = try resolvePasteboard()
        pb.string = text
        #else
        _ = text
        throw DirectError.status(ModStatus.unsupported.rawValue)
        #endif
    }

    public func hasText(surface: NveSurfaceToken) throws -> Bool {
        _ = surface
        #if os(macOS)
        guard let text = resolvePasteboard().string(forType: .string) else { return false }
        return !text.isEmpty
        #elseif os(iOS)
        let pb = try resolvePasteboard()
        guard pb.hasStrings, let text = pb.string else { return false }
        return !text.isEmpty
        #else
        throw DirectError.status(ModStatus.unsupported.rawValue)
        #endif
    }

    public func clear(surface: NveSurfaceToken) throws {
        _ = surface
        #if os(macOS)
        resolvePasteboard().clearContents()
        #elseif os(iOS)
        let pb = try resolvePasteboard()
        pb.items = []
        #else
        throw DirectError.status(ModStatus.unsupported.rawValue)
        #endif
    }

    public func readTextAsync(
        surface: NveSurfaceToken,
        requestId: UInt64,
        completion: @escaping @Sendable (Result<String?, DirectError>) -> Void
    ) {
        _ = requestId
        do {
            completion(.success(try readText(surface: surface)))
        } catch let err as DirectError {
            completion(.failure(err))
        } catch {
            completion(.failure(.status(ModStatus.internalError.rawValue)))
        }
    }
}
