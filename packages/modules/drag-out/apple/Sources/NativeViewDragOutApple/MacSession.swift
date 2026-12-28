#if os(macOS)
import AppKit
import UniformTypeIdentifiers

final class InMemoryFilePromiseDelegate: NSObject, NSFilePromiseProviderDelegate, @unchecked Sendable {
    let data: Data, filename: String, onFinished: @Sendable () -> Void
    init(data: Data, filename: String, onFinished: @escaping @Sendable () -> Void) { self.data = data; self.filename = filename; self.onFinished = onFinished }
    func filePromiseProvider(_ p: NSFilePromiseProvider, fileNameForType t: String) -> String { filename }
    func filePromiseProvider(_ p: NSFilePromiseProvider, writePromiseTo url: URL, completionHandler: @escaping (Error?) -> Void) { do { try data.write(to: url, options: .atomic); completionHandler(nil) } catch { completionHandler(error) }; onFinished() }
}

extension AppleDragOutHost: NSDraggingSource {
    func beginMacDrag(request: DragOutRequest, sessionId: UInt32) {
        guard let view = resolveView?() ?? (NSApp.keyWindow ?? NSApp.mainWindow ?? NSApp.windows.first(where: \.isVisible))?.contentView, let window = view.window else { finishSession(operation: .none, cancelled: true, x: request.originX, y: request.originY); return }
        var items: [NSDraggingItem] = []; var batch: [(UUID, InMemoryFilePromiseDelegate)] = []
        for item in request.items {
            let pb = NSPasteboardItem()
            switch item.kind {
            case .text: if let t = item.text { pb.setString(t, forType: .string); items.append(NSDraggingItem(pasteboardWriter: pb)) }
            case .file: if let raw = item.text, let p = Self.localPath(from: raw) { pb.setString(URL(fileURLWithPath: p).absoluteString, forType: .fileURL); items.append(NSDraggingItem(pasteboardWriter: pb)) }
            case .image, .bytes:
                let bytes = Data(item.bytes); let uti = UTType(mimeType: item.mimeType)?.identifier ?? UTType.data.identifier
                if let name = item.filename, !bytes.isEmpty {
                    let id = UUID(); let del = InMemoryFilePromiseDelegate(data: bytes, filename: name) { [weak self] in Task { @MainActor in self?.activeFilePromises.removeValue(forKey: id) } }
                    batch.append((id, del)); items.append(NSDraggingItem(pasteboardWriter: NSFilePromiseProvider(fileType: uti, delegate: del)))
                } else if !bytes.isEmpty { pb.setData(bytes, forType: NSPasteboard.PasteboardType(uti)); items.append(NSDraggingItem(pasteboardWriter: pb)) }
            case .uri: if let u = item.text { pb.setString(u, forType: .URL); items.append(NSDraggingItem(pasteboardWriter: pb)) }
            }
        }
        guard !items.isEmpty else { finishSession(operation: .none, cancelled: true, x: request.originX, y: request.originY); return }
        for (id, del) in batch { activeFilePromises[id] = del }; activeDragPromiseIds = batch.map(\.0)
        let img = buildMacPreviewImage(preview: request.preview, count: request.items.count); let origin = CGPoint(x: CGFloat(request.originX), y: view.bounds.height - CGFloat(request.originY))
        items.forEach { $0.setDraggingFrame(NSRect(origin: origin, size: img.size), contents: img) }
        let ev = NSEvent.mouseEvent(with: .leftMouseDragged, location: origin, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 1.0) ?? NSApp.currentEvent ?? NSEvent()
        sync.withLock { $0.sessionLive = true }
        activeDraggingSession = view.beginDraggingSession(with: items, event: ev, source: self); activeDraggingSession?.draggingFormation = .stack
    }
    public func draggingSession(_ s: NSDraggingSession, sourceOperationMaskFor c: NSDraggingContext) -> NSDragOperation {
        sync.withLock { $0.sessionLive = true }
        return NSDragOperation(rawValue: ((activeAllowedOps & 1) != 0 ? NSDragOperation.copy.rawValue : 0) | ((activeAllowedOps & 2) != 0 ? NSDragOperation.move.rawValue : 0) | ((activeAllowedOps & 4) != 0 ? NSDragOperation.link.rawValue : 0))
    }
    public func draggingSession(_ s: NSDraggingSession, willBeginAt p: NSPoint) { sync.withLock { $0.sessionLive = true } }
    public func draggingSession(_ s: NSDraggingSession, movedTo p: NSPoint) { if let sid = sync.withLock({ $0.activeSessionId }) { emitSession(sessionId: sid, phase: .moved, operation: .none, x: Float(p.x), y: Float(p.y)) } }
    public func draggingSession(_ s: NSDraggingSession, endedAt p: NSPoint, operation: NSDragOperation) {
        let ids = activeDragPromiseIds; activeDragPromiseIds = []
        let op: DragOperation = operation.contains(.move) ? .move : (operation.contains(.copy) ? .copy : (operation.contains(.link) ? .link : .none))
        finishSession(operation: op, cancelled: op == .none, x: Float(p.x), y: Float(p.y))
        if op == .none { ids.forEach { activeFilePromises.removeValue(forKey: $0) } }
        else if !ids.isEmpty { Task { @MainActor [weak self] in try? await Task.sleep(for: .seconds(30)); ids.forEach { self?.activeFilePromises.removeValue(forKey: $0) } } }
    }
}
#endif
