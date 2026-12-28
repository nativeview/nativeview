#if canImport(UIKit) && !os(watchOS)
import UIKit
import UniformTypeIdentifiers

extension AppleDragOutHost: UIDragInteractionDelegate {
    func beginIosDrag(request: DragOutRequest, sessionId: UInt32) {
        let wins = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.flatMap(\.windows); let w = wins.first(where: \.isKeyWindow) ?? wins.first
        guard let view = resolveView?() ?? w?.rootViewController?.view ?? w?.subviews.first else { finishSession(operation: .none, cancelled: true, x: request.originX, y: request.originY); return }
        pendingIosRequest = request
        if !attachedViews.contains(view) { view.addInteraction(UIDragInteraction(delegate: self)); attachedViews.add(view) }
    }
    public func dragInteraction(_ interaction: UIDragInteraction, itemsForBeginning session: UIDragSession) -> [UIDragItem] {
        guard let req = pendingIosRequest else { return [] }
        let previewImg = req.preview.flatMap { buildIosPreviewImage(preview: $0, count: req.items.count) }
        let dragItems: [UIDragItem] = req.items.compactMap { item in
            let p = NSItemProvider()
            switch item.kind {
            case .text: guard let t = item.text, !t.isEmpty else { return nil }; p.registerDataRepresentation(forTypeIdentifier: UTType.utf8PlainText.identifier, visibility: .all) { d in d(t.data(using: .utf8), nil); return nil }
            case .file: guard let raw = item.text, let path = Self.localPath(from: raw) else { return nil }; let u = URL(fileURLWithPath: path); p.suggestedName = item.filename ?? u.lastPathComponent; p.registerObject(u as NSURL, visibility: .all)
            case .image, .bytes: guard !item.bytes.isEmpty else { return nil }; let data = Data(item.bytes), uti = UTType(mimeType: item.mimeType)?.identifier ?? UTType.data.identifier; p.suggestedName = item.filename; p.registerDataRepresentation(forTypeIdentifier: uti, visibility: .all) { d in d(data, nil); return nil }
            case .uri: guard let u = item.text, let url = URL(string: u) else { return nil }; p.registerObject(url as NSURL, visibility: .all)
            }
            if let f = item.filename, p.suggestedName == nil { p.suggestedName = f }
            let di = UIDragItem(itemProvider: p)
            if let img = previewImg { di.previewProvider = { let iv = UIImageView(image: img); iv.frame = CGRect(origin: .zero, size: img.size); return UIDragPreview(view: iv) } }
            return di
        }
        guard !dragItems.isEmpty else { finishSession(operation: .none, cancelled: true, x: req.originX, y: req.originY); return [] }
        sync.withLock { $0.sessionLive = true }; return dragItems
    }
    public func dragInteraction(_ i: UIDragInteraction, willAnimateLiftWith a: UIDragAnimating, session s: UIDragSession) { a.addCompletion { [weak self] pos in if pos == .start { self?.finishSession(operation: .none, cancelled: true, x: 0, y: 0) } } }
    public func dragInteraction(_ i: UIDragInteraction, session s: UIDragSession, willEndWith op: UIDropOperation) { let out: DragOperation = op == .move ? .move : (op == .copy ? .copy : .none); let pt = i.view.map { s.location(in: $0) } ?? .zero; finishSession(operation: out, cancelled: out == .none, x: Float(pt.x), y: Float(pt.y)) }
}
#endif
