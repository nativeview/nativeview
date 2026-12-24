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
                    iconColor: 0xFFEB_6325,
                    iconRendering: .hierarchical,
                    attributes: [.keepsMenuPresented],
                    state: .on
                ),
                .submenu(
                    id: 10,
                    title: "Sort",
                    subtitle: nil,
                    icon: "arrow.up.arrow.down",
                    iconColor: 0x0000_0000,
                    iconRendering: .multicolor,
                    options: [.displayInline, .singleSelection],
                    preferredElementSize: .small,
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
                targetNodeId: 8,
                width: 280,
                height: 180,
                borderRadius: 16,
                backgroundColor: 0xFF1E_293B,
                commitStyle: .pop,
                sizeMode: .stretch
            ),
            accessories: [
                NvContextMenuAccessory(
                    nodeId: 8,
                    location: .preview,
                    edge: .auto,
                    alignment: .stretchTarget,
                    offsetX: 0,
                    offsetY: -12,
                    interactive: true,
                    transition: .slide,
                    transitionDelayMs: 120
                ),
                NvContextMenuAccessory(
                    nodeId: 9,
                    location: .menu,
                    edge: .bottom,
                    alignment: .stretchScreen,
                    offsetX: -4,
                    offsetY: 8,
                    interactive: false,
                    transition: .fade,
                    transitionDelayMs: 1000
                ),
            ],
            preferredElementSize: .medium
        )

        let bytes = try XCTUnwrap(NvContextMenuCodec.encodeSpec(spec))
        let decoded = try XCTUnwrap(NvContextMenuCodec.decodeSpec(bytes: bytes))
        XCTAssertEqual(decoded, spec)

        // Reject corrupt version (including wire v2), flag/count mismatch, reserved bits, bad delay, and truncated payloads.
        var bad = bytes
        bad[0] = 2
        XCTAssertNil(NvContextMenuCodec.decodeSpec(bytes: bad))
        var badBgFlag = bytes
        badBgFlag[4] = UInt8(NvContextMenuCodec.specFlagHasPreviewBgColor | NvContextMenuCodec.specFlagHasAccessories)
        XCTAssertNil(NvContextMenuCodec.decodeSpec(bytes: badBgFlag))
        var badAccCount = bytes
        badAccCount[8] = 0
        XCTAssertNil(NvContextMenuCodec.decodeSpec(bytes: badAccCount))
        var badAccBits = bytes
        badAccBits[(NvContextMenuCodec.specHeaderWords + 1) * 4 + 3] |= 0x02
        XCTAssertNil(NvContextMenuCodec.decodeSpec(bytes: badAccBits))
        XCTAssertNil(NvContextMenuCodec.encodeSpec(NvContextMenuSpec(accessories: [
            NvContextMenuAccessory(nodeId: 8, transitionDelayMs: 1001),
        ])))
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
            if case let .action(id, title, _, _, _, _, _, _) = $0 { return id == 43 && title == "Translate" }
            return false
        }))

        // Nested deferred inside ContextMenuDeferred rejected cleanly.
        func le32(_ v: UInt32) -> [UInt8] {
            [UInt8(v & 0xFF), UInt8((v >> 8) & 0xFF), UInt8((v >> 16) & 0xFF), UInt8((v >> 24) & 0xFF)]
        }
        let ver = Int(NvContextMenuCodec.wireVersion)
        let cyclicBytes = [ver, 1, 1, 42, 1, 3, 42].flatMap { le32(UInt32($0)) }
        XCTAssertNil(NvContextMenuCodec.decodeDeferred(bytes: cyclicBytes))

        // Duplicate deferred_id keeps first entry (matching Rust & C++).
        let dupBytes = [
            ver, 1, 2, // version, revision, 2 entries
            42, 1, 2, // first: deferred_id=42, 1 separator
            42, 0,    // second: deferred_id=42, 0 items (must not overwrite first)
        ].flatMap { le32(UInt32($0)) }
        let dup = try XCTUnwrap(NvContextMenuCodec.decodeDeferred(bytes: dupBytes))
        XCTAssertEqual(dup.entries[42]?.count, 1)
    }

    func testSubmenuRouteResolutionAndSeparatorGrouping() throws {
        let nestedItems: [NvContextMenuItem] = [
            .action(id: 1, title: "Copy", subtitle: nil, icon: nil, attributes: [], state: .off),
            .separator,
            .submenu(
                id: 10,
                title: "Share",
                subtitle: nil,
                icon: "square.and.arrow.up",
                options: [],
                children: [
                    .submenu(
                        id: 20,
                        title: "More",
                        subtitle: nil,
                        icon: nil,
                        options: [],
                        children: [
                            .action(id: 21, title: "AirDrop", subtitle: nil, icon: nil, attributes: [], state: .off),
                        ]
                    ),
                ]
            ),
            .separator,
            .separator,
            .action(id: 99, title: "Delete", subtitle: nil, icon: "trash", attributes: [.destructive], state: .off),
        ]

        // Separator grouping drops empty sections cleanly.
        let sections = nvContextMenuSplitSections(nestedItems)
        XCTAssertEqual(sections.count, 3)
        XCTAssertEqual(sections[0].count, 1)
        XCTAssertEqual(sections[1].count, 1)
        XCTAssertEqual(sections[2].count, 1)

        // Route resolves deeply nested submenu even if preceding items shift sibling index.
        let route = NvContextMenuSubmenuRoute(path: [
            NvContextMenuSubmenuHop(id: 10, index: 0),
            NvContextMenuSubmenuHop(id: 20, index: 5),
        ])
        let resolved = try XCTUnwrap(route.resolve(in: nestedItems))
        XCTAssertEqual(resolved.title, "More")
        XCTAssertEqual(resolved.children.count, 1)
        if case let .action(id, title, _, _, _, _, _, _) = resolved.children[0] {
            XCTAssertEqual(id, 21)
            XCTAssertEqual(title, "AirDrop")
        } else {
            XCTFail("expected nested action")
        }

        // Zero-ID submenu nested inside an inline section after a separator still resolves by ordinal.
        let zeroIdItems: [NvContextMenuItem] = [
            .action(id: 1, title: "Pin", subtitle: nil, icon: nil, attributes: [], state: .off),
            .separator,
            .submenu(
                id: 0,
                title: "Inline",
                subtitle: nil,
                icon: nil,
                options: [.displayInline],
                children: [
                    .submenu(
                        id: 0,
                        title: "Export",
                        subtitle: nil,
                        icon: nil,
                        options: [],
                        children: [
                            .action(id: 31, title: "PDF", subtitle: nil, icon: nil, attributes: [], state: .off),
                        ]
                    ),
                ]
            ),
        ]
        let zeroRoute = NvContextMenuSubmenuRoute(path: [NvContextMenuSubmenuHop(id: 0, index: 0)])
        let zeroResolved = try XCTUnwrap(zeroRoute.resolve(in: zeroIdItems))
        XCTAssertEqual(zeroResolved.title, "Export")
        XCTAssertEqual(zeroResolved.children.count, 1)
    }
}
