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

        // Nested deferred inside ContextMenuDeferred rejected cleanly.
        func le32(_ v: UInt32) -> [UInt8] {
            [UInt8(v & 0xFF), UInt8((v >> 8) & 0xFF), UInt8((v >> 16) & 0xFF), UInt8((v >> 24) & 0xFF)]
        }
        let cyclicBytes = [1, 1, 1, 42, 1, 3, 42].flatMap { le32(UInt32($0)) }
        XCTAssertNil(NvContextMenuCodec.decodeDeferred(bytes: cyclicBytes))

        // Duplicate deferred_id keeps first entry (matching Rust & C++).
        let dupBytes = [
            1, 1, 2, // version, revision, 2 entries
            42, 1, 2, // first: deferred_id=42, 1 separator
            42, 0,    // second: deferred_id=42, 0 items (must not overwrite first)
        ].flatMap { le32(UInt32($0)) }
        let dup = try XCTUnwrap(NvContextMenuCodec.decodeDeferred(bytes: dupBytes))
        XCTAssertEqual(dup.entries[42]?.count, 1)
    }
}
