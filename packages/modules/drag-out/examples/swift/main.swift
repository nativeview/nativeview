import Foundation
import NativeViewDragOutApple

func startReportDrag() async throws {
    // #region start
    let client = DragOutClient()
    let request = DragOutRequest(
        items: [DragOutItem(kind: .file, mimeType: "application/pdf", text: "/tmp/report.pdf", filename: "report.pdf")],
        allowedOperations: 7, originX: 24, originY: 24, preview: nil
    )
    _ = try await client.startDrag(request)
    // #endregion start
}

try await startReportDrag()
