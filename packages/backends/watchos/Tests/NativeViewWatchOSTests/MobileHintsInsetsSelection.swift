import CNvAbi
import CoreGraphics
import Foundation
import NativeViewHost
import XCTest
@testable import NativeViewWatchOS

private func noApp(_ id: UInt32) -> UnsafeRawPointer? { nil }

final class NvMobileHintsInsetsSelectionTests: XCTestCase {
    private var m: MockRuntime { MockRuntime.shared }

    override func setUp() {
        super.setUp()
        MockRuntime.shared.reset()
    }

    func testSceneDecodesSelectableTextOverlays() throws {
        var s = SceneBuilder()
        let root = s.node(rect: CGRect(x: 0, y: 0, width: 400, height: 400))
        let selTextNode = s.node(parent: root, rect: CGRect(x: 10, y: 60, width: 200, height: 30))
        let plainTextNode = s.node(parent: root, rect: CGRect(x: 10, y: 100, width: 200, height: 30))
        s.setChildren(root, [selTextNode, plainTextNode])

        let (selOff, selLen) = s.str("Copy this invoice code")
        s.edit(NvTables.Text.key, words: NvTables.Text.words, sparse: true, defaults: NvTables.Text.defaults, selTextNode) {
            SceneBuilder.put(&$0, NvTables.Text.text, selOff)
            $0[Int(NvTables.Text.text.word) + 1] = selLen
        }
        s.edit(NvTables.Typography.key, words: NvTables.Typography.words, sparse: true, defaults: NvTables.Typography.defaults, selTextNode) {
            $0[0] |= NvTables.Typography.userSelect.explicitMask
            SceneBuilder.put(&$0, NvTables.Typography.userSelect, NvUserSelect.text.rawValue)
        }

        let (plainOff, plainLen) = s.str("Non-selectable label")
        s.edit(NvTables.Text.key, words: NvTables.Text.words, sparse: true, defaults: NvTables.Text.defaults, plainTextNode) {
            SceneBuilder.put(&$0, NvTables.Text.text, plainOff)
            $0[Int(NvTables.Text.text.word) + 1] = plainLen
        }

        m.scene = s
        let controller = try NvSurfaceController(surfaceId: 12, getInterface: noApp, runtimeApi: MockRuntime.api)
        controller.store.sync()

        let overlays = controller.store.sceneOverlays(includeOverlays: true, includeSelectableText: true)
        XCTAssertEqual(overlays.selectableTexts.count, 1, "only user-select: text|all mounts a selectable overlay")
        XCTAssertEqual(overlays.selectableTexts[0].id, selTextNode)
        XCTAssertEqual(overlays.selectableTexts[0].text, "Copy this invoice code")
        XCTAssertEqual(overlays.selectableTexts[0].style.userSelect, .text)
    }

    func testSelectableTextClippedGeometry() {
        let baseStyle = NvTextStyle(
            color: NvColor(Rgba(packed: 0xFF281E14)),
            fontSize: 16,
            fontWeight: 400,
            italic: false,
            align: .left,
            maxLines: 0,
            decoration: NvTextDecoration.underline,
            fontFamily: "",
            letterSpacing: 1.5,
            lineHeight: LengthValue(unit: .points, value: 24),
            userSelect: .text
        )
        let plainDesc = NvSelectableTextDescriptor(
            id: NodeId(raw: 10),
            frame: CGRect(x: 10, y: -20, width: 200, height: 60),
            visibleClip: CGRect(x: 0, y: 0, width: 250, height: 100),
            text: "Plain selectable",
            style: baseStyle,
            opacity: 1.0,
            accessibilityLabel: "Plain selectable"
        )
        let rects = NvSelectableTextGeometry.clippedRects(frame: plainDesc.frame, visibleClip: plainDesc.visibleClip)
        XCTAssertEqual(rects?.outer, CGRect(x: 10, y: 0, width: 200, height: 40))
        XCTAssertEqual(rects?.contentRect, CGRect(x: 0, y: -20, width: 200, height: 60))
        XCTAssertFalse(NvSelectableTextSupport.usesNativeOverlays)
    }
}
