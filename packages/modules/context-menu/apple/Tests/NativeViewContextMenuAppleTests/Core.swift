import Foundation
import NativeViewContextMenuApple
import NativeViewHost
import XCTest

final class ContextMenuAppleCoreTests: XCTestCase {
    func testSpecCodecRoundtripSubmenusPreviewAndDeferred() throws {
        let spec = NvContextMenuSpec(
            title: "Card Actions",
            items: [
                .action(
                    id: 1,
                    title: "Pin",
                    subtitle: "Keep on top",
                    icon: "pin",
                    attributes: [.keepsMenuPresented],
                    state: .on
                ),
                .submenu(
                    id: 10,
                    title: "Sort",
                    subtitle: nil,
                    icon: "arrow.up.arrow.down",
                    options: [.displayInline, .singleSelection],
                    children: [
                        .action(id: 11, title: "Name", subtitle: nil, icon: nil, attributes: [], state: .mixed),
                        .action(id: 12, title: "Date", subtitle: nil, icon: nil, attributes: [.disabled], state: .off),
                    ]
                ),
                .separator,
                .deferred(deferredId: 42),
                .action(id: 99, title: "Delete", subtitle: nil, icon: "trash", attributes: [.destructive], state: .off),
            ],
            preview: NvContextMenuPreviewConfig(
                customNodeId: 7,
                width: 280,
                height: 180,
                borderRadius: 16,
                commitStyle: .pop
            ),
            auxiliaryPreviewNodeId: 8
        )

        let bytes = try XCTUnwrap(NvContextMenuCodec.encodeSpec(spec))
        let decoded = try XCTUnwrap(NvContextMenuCodec.decodeSpec(bytes: bytes))
        XCTAssertEqual(decoded, spec)

        // Reject corrupt version and truncated payloads.
        var bad = bytes
        bad[0] = 99
        XCTAssertNil(NvContextMenuCodec.decodeSpec(bytes: bad))
        XCTAssertNil(NvContextMenuCodec.decodeSpec(bytes: Array(bytes.dropLast(4))))

        // Deferred resolution splicing.
        let model = NvContextMenuModel(
            spec: decoded,
            deferred: NvContextMenuDeferred(
                revision: 1,
                entries: [42: [.action(id: 43, title: "Translate", subtitle: nil, icon: "globe", attributes: [], state: .off)]]
            )
        )
        let resolved = model.resolvedItems()
        XCTAssertTrue(resolved.contains(where: {
            if case let .action(id, title, _, _, _, _) = $0 { return id == 43 && title == "Translate" }
            return false
        }))
    }
}
