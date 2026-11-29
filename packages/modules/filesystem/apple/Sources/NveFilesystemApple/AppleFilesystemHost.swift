import CNveAbi
import Foundation
import NveHost
import UniformTypeIdentifiers

#if os(macOS)
import AppKit
#elseif os(iOS)
import UIKit
#endif

#if os(iOS)
@MainActor
private final class DocumentPickerDelegateBox: NSObject, UIDocumentPickerDelegate {
    private let onPick: ([URL]) -> Void
    private let onCancel: () -> Void

    init(onPick: @escaping ([URL]) -> Void, onCancel: @escaping () -> Void) {
        self.onPick = onPick
        self.onCancel = onCancel
    }

    func documentPicker(_ controller: UIDocumentPickerViewController, didPickDocumentsAt urls: [URL]) {
        _ = controller
        onPick(urls)
    }

    func documentPickerWasCancelled(_ controller: UIDocumentPickerViewController) {
        _ = controller
        onCancel()
    }
}
#endif

/// Apple (macOS `FileManager`/`NSOpenPanel`/`NSSavePanel` & iOS `FileManager`/
/// `UIDocumentPickerViewController`) Swift 6 Direct-FFI Filesystem host leaf.
public final class AppleFilesystemHost: HybridFilesystemHost, @unchecked Sendable {
    private final class PendingOp: @unchecked Sendable {
        #if os(macOS)
        weak var panel: NSSavePanel?
        #elseif os(iOS)
        weak var picker: UIDocumentPickerViewController?
        var delegate: AnyObject?
        var tempDir: URL?
        #endif
        var onCancel: (@Sendable () -> Void)?

        init(onCancel: (@Sendable () -> Void)? = nil) {
            self.onCancel = onCancel
        }
    }

    private let lock = NSLock()
    private var pending: [UInt64: PendingOp] = [:]

    public init() {}

    deinit {
        let ops: [PendingOp] = {
            lock.lock()
            let values = Array(pending.values)
            pending.removeAll()
            lock.unlock()
            return values
        }()
        guard !ops.isEmpty else { return }
        for op in ops {
            let cb = op.onCancel
            op.onCancel = nil
            cb?()
        }
        DispatchQueue.main.async {
            for op in ops {
                #if os(macOS)
                MainActor.assumeIsolated {
                    op.panel?.cancel(nil)
                }
                #elseif os(iOS)
                MainActor.assumeIsolated {
                    op.picker?.dismiss(animated: false)
                }
                if let dir = op.tempDir {
                    try? FileManager.default.removeItem(at: dir)
                }
                #endif
            }
        }
    }

    private static func stripTrailingSlash(_ path: String) -> String {
        var out = path
        while out.count > 1, out.hasSuffix("/") {
            out.removeLast()
        }
        return out
    }

    private static func sanitizeExtension(_ raw: String) -> String? {
        var ext = raw.trimmingCharacters(in: CharacterSet(charactersIn: " \t"))
        if ext.hasPrefix("*.") {
            ext.removeFirst(2)
        }
        while ext.hasPrefix(".") {
            ext.removeFirst()
        }
        guard !ext.isEmpty else { return nil }
        for b in ext.utf8 {
            if b <= 0x20 || b == 0x7F || b == UInt8(ascii: "/") || b == UInt8(ascii: "\\")
                || b == UInt8(ascii: ";") || b == UInt8(ascii: ":") || b == UInt8(ascii: "*")
                || b == UInt8(ascii: "?") {
                return nil
            }
        }
        return ext
    }

    private static func contentTypes(from filters: [FileFilter]) -> [UTType] {
        var types: [UTType] = []
        for filter in filters {
            for raw in filter.extensions {
                guard let ext = sanitizeExtension(raw) else { continue }
                if let ut = UTType(filenameExtension: ext), !types.contains(ut) {
                    types.append(ut)
                }
            }
        }
        return types
    }

    private func isPending(_ requestId: UInt64) -> Bool {
        lock.lock()
        let exists = pending[requestId] != nil
        lock.unlock()
        return exists
    }

    private func takePending(_ requestId: UInt64) -> PendingOp? {
        lock.lock()
        let op = pending.removeValue(forKey: requestId)
        lock.unlock()
        return op
    }

    public func standardPath(surface: NveSurfaceToken, kind: StandardPathKind) throws -> String {
        _ = surface
        if kind == .temp {
            let tmp = NSTemporaryDirectory()
            guard !tmp.isEmpty else { throw DirectError.status(ModStatus.ioError.rawValue) }
            return Self.stripTrailingSlash(tmp)
        }

        let dir: FileManager.SearchPathDirectory
        switch kind {
        case .data:
            dir = .applicationSupportDirectory
        case .cache:
            dir = .cachesDirectory
        case .config:
            dir = .libraryDirectory
        case .documents:
            dir = .documentDirectory
        case .downloads:
            #if os(macOS)
            dir = .downloadsDirectory
            #else
            throw DirectError.status(ModStatus.unsupported.rawValue)
            #endif
        case .temp:
            dir = .cachesDirectory
        }

        guard var url = FileManager.default.urls(for: dir, in: .userDomainMask).first else {
            throw DirectError.status(ModStatus.ioError.rawValue)
        }
        if kind == .config {
            url = url.appendingPathComponent("Preferences", isDirectory: true)
        }
        return Self.stripTrailingSlash(url.path)
    }

    public func pickFiles(
        surface: NveSurfaceToken,
        requestId: UInt64,
        opts: FilePickerOptions,
        completion: @escaping @Sendable (Result<[String], DirectError>) -> Void
    ) {
        _ = surface
        #if os(macOS) || os(iOS)
        lock.lock()
        pending[requestId] = PendingOp {
            completion(.failure(.status(ModStatus.cancelled.rawValue)))
        }
        lock.unlock()

        DispatchQueue.main.async { [weak self] in
            guard let self, self.isPending(requestId) else { return }
            #if os(macOS)
            MainActor.assumeIsolated {
                let panel = NSOpenPanel()
                if let title = opts.title, !title.isEmpty { panel.title = title }
                if let dir = opts.initialDir, !dir.isEmpty {
                    panel.directoryURL = URL(fileURLWithPath: dir, isDirectory: true)
                }
                panel.allowsMultipleSelection = opts.allowMultiple
                panel.canChooseFiles = !opts.pickDirectories
                panel.canChooseDirectories = opts.pickDirectories
                let types = Self.contentTypes(from: opts.filters)
                if !types.isEmpty && !opts.pickDirectories {
                    panel.allowedContentTypes = types
                }
                self.lock.lock()
                guard let op = self.pending[requestId] else {
                    self.lock.unlock()
                    return
                }
                op.panel = panel
                self.lock.unlock()
                panel.begin { [weak self] response in
                    guard let self, self.takePending(requestId) != nil else { return }
                    if response == .OK {
                        completion(.success(panel.urls.map(\.path)))
                    } else {
                        completion(.success([]))
                    }
                }
            }
            #elseif os(iOS)
            MainActor.assumeIsolated {
                guard let presenter = Self.activePresenter() else {
                    if self.takePending(requestId) != nil {
                        completion(.failure(.status(ModStatus.unsupported.rawValue)))
                    }
                    return
                }
                let types: [UTType]
                if opts.pickDirectories {
                    types = [.folder]
                } else {
                    let filtered = Self.contentTypes(from: opts.filters)
                    types = filtered.isEmpty ? [.item] : filtered
                }
                // Open files with `asCopy: true` so iOS copies outside-sandbox files into an app-readable
                // temp location; directories require `asCopy: false`.
                let picker = UIDocumentPickerViewController(
                    forOpeningContentTypes: types,
                    asCopy: !opts.pickDirectories
                )
                picker.allowsMultipleSelection = opts.allowMultiple && !opts.pickDirectories
                if let dir = opts.initialDir, !dir.isEmpty {
                    picker.directoryURL = URL(fileURLWithPath: dir, isDirectory: true)
                }
                let delegate = DocumentPickerDelegateBox(
                    onPick: { [weak self] urls in
                        guard let self, self.takePending(requestId) != nil else { return }
                        completion(.success(urls.map(\.path)))
                    },
                    onCancel: { [weak self] in
                        guard let self, self.takePending(requestId) != nil else { return }
                        completion(.success([]))
                    }
                )
                picker.delegate = delegate
                self.lock.lock()
                guard let op = self.pending[requestId] else {
                    self.lock.unlock()
                    return
                }
                op.picker = picker
                op.delegate = delegate
                self.lock.unlock()
                presenter.present(picker, animated: true)
            }
            #endif
        }
        #else
        _ = requestId
        _ = opts
        completion(.failure(.status(ModStatus.unsupported.rawValue)))
        #endif
    }

    public func saveFile(
        surface: NveSurfaceToken,
        requestId: UInt64,
        opts: SaveFileOptions,
        completion: @escaping @Sendable (Result<String?, DirectError>) -> Void
    ) {
        _ = surface
        #if os(macOS) || os(iOS)
        lock.lock()
        pending[requestId] = PendingOp {
            completion(.failure(.status(ModStatus.cancelled.rawValue)))
        }
        lock.unlock()

        DispatchQueue.main.async { [weak self] in
            guard let self, self.isPending(requestId) else { return }
            #if os(macOS)
            MainActor.assumeIsolated {
                let panel = NSSavePanel()
                if let title = opts.title, !title.isEmpty { panel.title = title }
                if let name = opts.defaultName, !name.isEmpty { panel.nameFieldStringValue = name }
                if let dir = opts.initialDir, !dir.isEmpty {
                    panel.directoryURL = URL(fileURLWithPath: dir, isDirectory: true)
                }
                let types = Self.contentTypes(from: opts.filters)
                if !types.isEmpty {
                    panel.allowedContentTypes = types
                }
                self.lock.lock()
                guard let op = self.pending[requestId] else {
                    self.lock.unlock()
                    return
                }
                op.panel = panel
                self.lock.unlock()
                panel.begin { [weak self] response in
                    guard let self, self.takePending(requestId) != nil else { return }
                    if response == .OK, let path = panel.url?.path, !path.isEmpty {
                        completion(.success(path))
                    } else {
                        completion(.success(nil))
                    }
                }
            }
            #elseif os(iOS)
            MainActor.assumeIsolated {
                guard let presenter = Self.activePresenter() else {
                    if self.takePending(requestId) != nil {
                        completion(.failure(.status(ModStatus.unsupported.rawValue)))
                    }
                    return
                }
                let tmpDir = URL(fileURLWithPath: NSTemporaryDirectory(), isDirectory: true)
                    .appendingPathComponent("nve-save-\(requestId)", isDirectory: true)
                let baseName: String = {
                    guard let raw = opts.defaultName, !raw.isEmpty else { return "untitled" }
                    let last = URL(fileURLWithPath: raw).lastPathComponent
                    return (last.isEmpty || last == "." || last == ".." || last == "/") ? "untitled" : last
                }()
                let tmpFile = tmpDir.appendingPathComponent(baseName)
                do {
                    try FileManager.default.createDirectory(at: tmpDir, withIntermediateDirectories: true)
                    try Data().write(to: tmpFile)
                } catch {
                    try? FileManager.default.removeItem(at: tmpDir)
                    if self.takePending(requestId) != nil {
                        completion(.failure(.status(ModStatus.ioError.rawValue)))
                    }
                    return
                }
                let picker = UIDocumentPickerViewController(forExporting: [tmpFile], asCopy: true)
                if let dir = opts.initialDir, !dir.isEmpty {
                    picker.directoryURL = URL(fileURLWithPath: dir, isDirectory: true)
                }
                let delegate = DocumentPickerDelegateBox(
                    onPick: { [weak self] urls in
                        guard let self, let op = self.takePending(requestId) else { return }
                        if let d = op.tempDir { try? FileManager.default.removeItem(at: d) }
                        completion(.success(urls.first?.path))
                    },
                    onCancel: { [weak self] in
                        guard let self, let op = self.takePending(requestId) else { return }
                        if let d = op.tempDir { try? FileManager.default.removeItem(at: d) }
                        completion(.success(nil))
                    }
                )
                picker.delegate = delegate
                self.lock.lock()
                guard let op = self.pending[requestId] else {
                    self.lock.unlock()
                    try? FileManager.default.removeItem(at: tmpDir)
                    return
                }
                op.picker = picker
                op.delegate = delegate
                op.tempDir = tmpDir
                self.lock.unlock()
                presenter.present(picker, animated: true)
            }
            #endif
        }
        #else
        _ = requestId
        _ = opts
        completion(.failure(.status(ModStatus.unsupported.rawValue)))
        #endif
    }

    public func cancel(surface: NveSurfaceToken, requestId: UInt64) {
        _ = surface
        guard let op = takePending(requestId) else { return }
        let cancelCb = op.onCancel
        op.onCancel = nil
        cancelCb?()
        DispatchQueue.main.async {
            #if os(macOS)
            MainActor.assumeIsolated {
                op.panel?.cancel(nil)
            }
            #elseif os(iOS)
            MainActor.assumeIsolated {
                op.picker?.dismiss(animated: true)
            }
            if let dir = op.tempDir {
                try? FileManager.default.removeItem(at: dir)
            }
            #else
            _ = op
            #endif
        }
    }

    #if os(iOS)
    @MainActor
    private static func activePresenter() -> UIViewController? {
        var keyWindow: UIWindow?
        for scene in UIApplication.shared.connectedScenes {
            guard let ws = scene as? UIWindowScene else { continue }
            for w in ws.windows {
                if w.isKeyWindow {
                    keyWindow = w
                    break
                }
                if keyWindow == nil && !w.isHidden {
                    keyWindow = w
                }
            }
            if keyWindow?.isKeyWindow == true { break }
        }
        var vc = keyWindow?.rootViewController
        while let presented = vc?.presentedViewController {
            vc = presented
        }
        return vc
    }
    #endif
}
