import CNvAbi
import CoreGraphics
import Foundation
import NativeViewHost
import NativeViewHostAbi
import XCTest
@testable import NativeViewWatchOS

final class NvGenericA11ySemanticsTests: XCTestCase {
    private var m: MockRuntime { MockRuntime.shared }

    override func setUp() {
        super.setUp()
        MockRuntime.shared.reset()
    }

    private func makeSession() throws -> NvRuntimeSession {
        try NvRuntimeSession(api: MockRuntime.api, surfaceId: 77)
    }

    func testTruncatedParagraphPaintsItsCutAndLabelsItsFullText() throws {
        var s = SceneBuilder()
        let root = s.node(rect: CGRect(x: 0, y: 0, width: 320, height: 200))
        let cut = s.node(parent: root, rect: CGRect(x: 0, y: 0, width: 60, height: 20))
        let fits = s.node(parent: root, rect: CGRect(x: 0, y: 30, width: 300, height: 20))
        let button = s.node(parent: root, rect: CGRect(x: 0, y: 60, width: 60, height: 20))
        s.setChildren(root, [cut, fits, button])
        s.setParagraph(cut, text: "Read the\u{2026}", runs: [NvTextRun.sized(textLen: 11, size: 14)], maxLines: 1,
                       fullText: "Read the full article")
        s.setParagraph(fits, text: "Short", runs: [NvTextRun.sized(textLen: 5, size: 14)])
        // A pressable paragraph is labelled by its own (logical) text.
        s.setParagraph(button, text: "Pay\u{2026}", runs: [NvTextRun.sized(textLen: 6, size: 14)], maxLines: 1,
                       fullText: "Pay the invoice")
        s.sparse(NvTables.Accessibility.key, words: NvTables.Accessibility.words, defaults: NvTables.Accessibility.defaults, button) {
            SceneBuilder.put(&$0, NvTables.Accessibility.role, NvAriaRole.button.rawValue)
        }
        m.scene = s
        m.frameId = 1
        let store = NvSceneStore(session: try makeSession())
        store.sync()

        let painted = store.withTables { t -> (Bool, String?)? in
            t.scene.paragraphSpan(forNode: Int(cut.index)).map { ($0.isTruncated, t.scene.paragraphTextString(for: $0)) }
        }
        XCTAssertEqual(painted??.0, true)
        XCTAssertEqual(painted??.1, "Read the\u{2026}", "paints the cut")
        let byId = Dictionary(uniqueKeysWithValues: store.accessibilityElements().map { ($0.id, $0) })
        XCTAssertEqual(byId[cut]?.label, "Read the full article")
        XCTAssertEqual(byId[fits]?.label, "Short")
        XCTAssertEqual(byId[button]?.label, "Pay the invoice")
        XCTAssertFalse(byId.values.contains { $0.label.contains("\u{2026}") }, "the painted mark is never read")
    }

    func testGenericLiveExpandedCheckedRangeRequiredAndHiddenAncestorSemantics() throws {
        var s = SceneBuilder()
        let root = s.node(rect: CGRect(x: 0, y: 0, width: 320, height: 320))
        let liveNode = s.node(parent: root, rect: CGRect(x: 0, y: 0, width: 200, height: 30))
        let disclosure = s.node(parent: root, rect: CGRect(x: 0, y: 40, width: 200, height: 30))
        let checkbox = s.node(parent: root, rect: CGRect(x: 0, y: 80, width: 200, height: 30))
        let meter = s.node(parent: root, rect: CGRect(x: 0, y: 120, width: 200, height: 30))
        let hiddenGroup = s.node(parent: root, rect: CGRect(x: 0, y: 160, width: 200, height: 40))
        let hiddenChild = s.node(parent: hiddenGroup, rect: CGRect(x: 0, y: 160, width: 200, height: 30))
        s.setChildren(root, [liveNode, disclosure, checkbox, meter, hiddenGroup])
        s.setChildren(hiddenGroup, [hiddenChild])

        let liveLabel = s.str("Form error")
        s.sparse(NvTables.Accessibility.key, words: NvTables.Accessibility.words, defaults: NvTables.Accessibility.defaults, liveNode) {
            SceneBuilder.put(&$0, NvTables.Accessibility.label, liveLabel)
            SceneBuilder.put(&$0, NvTables.Accessibility.live, NvAriaLive.assertive.rawValue)
        }
        let discLabel = s.str("More info")
        s.sparse(NvTables.Accessibility.key, words: NvTables.Accessibility.words, defaults: NvTables.Accessibility.defaults, disclosure) {
            SceneBuilder.put(&$0, NvTables.Accessibility.role, NvAriaRole.button.rawValue)
            SceneBuilder.put(&$0, NvTables.Accessibility.label, discLabel)
            SceneBuilder.put(&$0, NvTables.Accessibility.expanded, NvAriaTriState.false_.rawValue)
        }
        let chkLabel = s.str("Accept terms")
        s.sparse(NvTables.Accessibility.key, words: NvTables.Accessibility.words, defaults: NvTables.Accessibility.defaults, checkbox) {
            SceneBuilder.put(&$0, NvTables.Accessibility.label, chkLabel)
            SceneBuilder.put(&$0, NvTables.Accessibility.checked, NvAriaTriState.mixed.rawValue)
            SceneBuilder.put(&$0, NvTables.Accessibility.required, UInt32(1))
        }
        let meterLabel = s.str("Progress")
        s.sparse(NvTables.Accessibility.key, words: NvTables.Accessibility.words, defaults: NvTables.Accessibility.defaults, meter) {
            SceneBuilder.put(&$0, NvTables.Accessibility.label, meterLabel)
            SceneBuilder.put(&$0, NvTables.Accessibility.valueMin, Float(0))
            SceneBuilder.put(&$0, NvTables.Accessibility.valueMax, Float(100))
            SceneBuilder.put(&$0, NvTables.Accessibility.valueNow, Float(42))
            SceneBuilder.setExplicit(&$0, NvTables.Accessibility.valueMin, NvTables.Accessibility.valueMax, NvTables.Accessibility.valueNow)
        }
        s.sparse(NvTables.Accessibility.key, words: NvTables.Accessibility.words, defaults: NvTables.Accessibility.defaults, hiddenGroup) {
            SceneBuilder.put(&$0, NvTables.Accessibility.hidden, UInt32(1))
        }
        let hiddenChildLabel = s.str("Suppressed live text")
        s.sparse(NvTables.Accessibility.key, words: NvTables.Accessibility.words, defaults: NvTables.Accessibility.defaults, hiddenChild) {
            SceneBuilder.put(&$0, NvTables.Accessibility.label, hiddenChildLabel)
            SceneBuilder.put(&$0, NvTables.Accessibility.live, NvAriaLive.polite.rawValue)
        }

        m.scene = s
        m.frameId = 1
        let store = NvSceneStore(session: try makeSession())
        store.sync()

        let byId = Dictionary(uniqueKeysWithValues: store.accessibilityElements().map { ($0.id, $0) })
        XCTAssertEqual(byId[liveNode]?.live, .assertive)
        XCTAssertEqual(byId[liveNode]?.label, "Form error")

        XCTAssertEqual(byId[disclosure]?.expanded, .false_)
        XCTAssertEqual(NvSceneAccessibilityLayer.accessibilityValueText(for: try XCTUnwrap(byId[disclosure])), "collapsed")

        XCTAssertEqual(byId[checkbox]?.checked, .mixed)
        XCTAssertEqual(byId[checkbox]?.isRequired, true)
        XCTAssertEqual(NvSceneAccessibilityLayer.accessibilityValueText(for: try XCTUnwrap(byId[checkbox])), "mixed, required")

        XCTAssertEqual(byId[meter]?.valueMin, 0)
        XCTAssertEqual(byId[meter]?.valueMax, 100)
        XCTAssertEqual(byId[meter]?.valueNow, 42)
        XCTAssertEqual(NvSceneAccessibilityLayer.accessibilityValueText(for: try XCTUnwrap(byId[meter])), "42")

        XCTAssertNil(byId[hiddenGroup], "aria-hidden ancestor must not be exposed")
        XCTAssertNil(byId[hiddenChild], "descendant of aria-hidden ancestor must not be exposed")
    }
}
