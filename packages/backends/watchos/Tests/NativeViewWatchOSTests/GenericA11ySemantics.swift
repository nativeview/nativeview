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

    func testListItemPositionAndSizeExcludeBoxKindNoneItems() throws {
        var s = SceneBuilder()
        let root = s.node(rect: CGRect(x: 0, y: 0, width: 320, height: 240))
        let list = s.node(parent: root, rect: CGRect(x: 0, y: 0, width: 320, height: 180))
        let a = s.node(parent: list, rect: CGRect(x: 0, y: 0, width: 320, height: 40))
        let b = s.node(parent: list, rect: CGRect(x: 0, y: 40, width: 320, height: 40))
        let c = s.node(parent: list, rect: CGRect(x: 0, y: 80, width: 320, height: 40))
        s.setChildren(root, [list])
        s.setChildren(list, [a, b, c])
        s.sparse(NvTables.Accessibility.key, words: NvTables.Accessibility.words, defaults: NvTables.Accessibility.defaults, list) {
            SceneBuilder.put(&$0, NvTables.Accessibility.role, NvAriaRole.list.rawValue)
        }
        for (item, lbl) in [(a, "Alpha"), (b, "Beta"), (c, "Gamma")] {
            let sid = s.str(lbl)
            s.sparse(NvTables.Accessibility.key, words: NvTables.Accessibility.words, defaults: NvTables.Accessibility.defaults, item) {
                SceneBuilder.put(&$0, NvTables.Accessibility.role, NvAriaRole.listItem.rawValue)
                SceneBuilder.put(&$0, NvTables.Accessibility.label, sid)
            }
        }
        s.boxKind(b, nvBoxKindNone)
        m.scene = s
        m.frameId = 1
        let store = NvSceneStore(session: try makeSession())
        store.sync()

        let byId = Dictionary(uniqueKeysWithValues: store.accessibilityElements().map { ($0.id, $0) })
        XCTAssertNil(byId[b], "box_kind=NONE list item is omitted")
        let ea = try XCTUnwrap(byId[a])
        let ec = try XCTUnwrap(byId[c])
        XCTAssertEqual(ea.posInSet, 1)
        XCTAssertEqual(ea.setSize, 2)
        XCTAssertEqual(ec.posInSet, 2)
        XCTAssertEqual(ec.setSize, 2)
        XCTAssertEqual(NvSceneAccessibilityLayer.accessibilityValueText(for: ea), "1 of 2")
        XCTAssertEqual(NvSceneAccessibilityLayer.accessibilityValueText(for: ec), "2 of 2")
    }

    func testListItemPositionAndSizeExcludeAriaHiddenUntilFoundVisibilityHiddenAndInert() throws {
        var s = SceneBuilder()
        let root = s.node(rect: CGRect(x: 0, y: 0, width: 320, height: 280))
        let list = s.node(parent: root, rect: CGRect(x: 0, y: 0, width: 320, height: 240))
        let a = s.node(parent: list, rect: CGRect(x: 0, y: 0, width: 320, height: 30))
        let b = s.node(parent: list, rect: CGRect(x: 0, y: 30, width: 320, height: 30))
        let c = s.node(parent: list, rect: CGRect(x: 0, y: 60, width: 320, height: 30))
        let d = s.node(parent: list, rect: CGRect(x: 0, y: 90, width: 320, height: 30))
        let e = s.node(parent: list, rect: CGRect(x: 0, y: 120, width: 320, height: 30))
        let f = s.node(parent: list, rect: CGRect(x: 0, y: 150, width: 320, height: 30))
        s.setChildren(root, [list])
        s.setChildren(list, [a, b, c, d, e, f])
        s.sparse(NvTables.Accessibility.key, words: NvTables.Accessibility.words, defaults: NvTables.Accessibility.defaults, list) {
            SceneBuilder.put(&$0, NvTables.Accessibility.role, NvAriaRole.list.rawValue)
        }
        for (item, lbl) in [(a, "One"), (b, "AriaHidden"), (c, "UntilFound"), (d, "VisHidden"), (e, "Inert"), (f, "Two")] {
            let sid = s.str(lbl)
            s.sparse(NvTables.Accessibility.key, words: NvTables.Accessibility.words, defaults: NvTables.Accessibility.defaults, item) {
                SceneBuilder.put(&$0, NvTables.Accessibility.role, NvAriaRole.listItem.rawValue)
                SceneBuilder.put(&$0, NvTables.Accessibility.label, sid)
                if item == b { SceneBuilder.put(&$0, NvTables.Accessibility.hidden, UInt32(1)) }
                if item == c { SceneBuilder.put(&$0, NvTables.Accessibility.untilFound, UInt32(1)) }
            }
        }
        s.sparse(NvTables.Visual.key, words: NvTables.Visual.words, defaults: NvTables.Visual.defaults, d) {
            SceneBuilder.put(&$0, NvTables.Visual.visibility, NvVisibility.hidden.rawValue)
        }
        s.sparse(NvTables.Interaction.key, words: NvTables.Interaction.words, defaults: NvTables.Interaction.defaults, e) {
            SceneBuilder.put(&$0, NvTables.Interaction.inert, UInt32(1))
        }
        m.scene = s
        m.frameId = 1
        let store = NvSceneStore(session: try makeSession())
        store.sync()

        let byId = Dictionary(uniqueKeysWithValues: store.accessibilityElements().map { ($0.id, $0) })
        for hidden in [b, c, d, e] {
            XCTAssertNil(byId[hidden], "hidden list item must not be exposed to VoiceOver")
        }
        let ea = try XCTUnwrap(byId[a])
        let ef = try XCTUnwrap(byId[f])
        XCTAssertEqual(ea.posInSet, 1)
        XCTAssertEqual(ea.setSize, 2)
        XCTAssertEqual(ef.posInSet, 2)
        XCTAssertEqual(ef.setSize, 2)
        XCTAssertEqual(NvSceneAccessibilityLayer.accessibilityValueText(for: ea), "1 of 2")
        XCTAssertEqual(NvSceneAccessibilityLayer.accessibilityValueText(for: ef), "2 of 2")
    }

    func testListItemDeduplicatesPlainTextPreservesInteractiveControlsAndStopsAtNestedList() throws {
        var s = SceneBuilder()
        let root = s.node(rect: CGRect(x: 0, y: 0, width: 320, height: 240))
        let outerList = s.node(parent: root, rect: CGRect(x: 0, y: 0, width: 320, height: 200))
        let outerLi = s.node(parent: outerList, rect: CGRect(x: 0, y: 0, width: 320, height: 120))
        let outerText = s.node(parent: outerLi, rect: CGRect(x: 0, y: 0, width: 200, height: 30))
        let actionBtn = s.node(parent: outerLi, rect: CGRect(x: 200, y: 0, width: 80, height: 30))
        let innerList = s.node(parent: outerLi, rect: CGRect(x: 16, y: 40, width: 280, height: 60))
        let innerLi = s.node(parent: innerList, rect: CGRect(x: 16, y: 40, width: 280, height: 30))
        let innerText = s.node(parent: innerLi, rect: CGRect(x: 16, y: 40, width: 280, height: 30))
        s.setChildren(root, [outerList])
        s.setChildren(outerList, [outerLi])
        s.setChildren(outerLi, [outerText, actionBtn, innerList])
        s.setChildren(innerList, [innerLi])
        s.setChildren(innerLi, [innerText])

        s.sparse(NvTables.Accessibility.key, words: NvTables.Accessibility.words, defaults: NvTables.Accessibility.defaults, outerList) {
            SceneBuilder.put(&$0, NvTables.Accessibility.role, NvAriaRole.list.rawValue)
        }
        s.sparse(NvTables.Accessibility.key, words: NvTables.Accessibility.words, defaults: NvTables.Accessibility.defaults, outerLi) {
            SceneBuilder.put(&$0, NvTables.Accessibility.role, NvAriaRole.listItem.rawValue)
        }
        s.setParagraph(outerText, text: "Outer item", runs: [NvTextRun.sized(textLen: 10, size: 14)])
        let btnLbl = s.str("Delete")
        s.sparse(NvTables.Accessibility.key, words: NvTables.Accessibility.words, defaults: NvTables.Accessibility.defaults, actionBtn) {
            SceneBuilder.put(&$0, NvTables.Accessibility.role, NvAriaRole.button.rawValue)
            SceneBuilder.put(&$0, NvTables.Accessibility.label, btnLbl)
        }
        s.sparse(NvTables.Accessibility.key, words: NvTables.Accessibility.words, defaults: NvTables.Accessibility.defaults, innerList) {
            SceneBuilder.put(&$0, NvTables.Accessibility.role, NvAriaRole.list.rawValue)
        }
        s.sparse(NvTables.Accessibility.key, words: NvTables.Accessibility.words, defaults: NvTables.Accessibility.defaults, innerLi) {
            SceneBuilder.put(&$0, NvTables.Accessibility.role, NvAriaRole.listItem.rawValue)
        }
        s.setParagraph(innerText, text: "Inner child", runs: [NvTextRun.sized(textLen: 11, size: 14)])

        m.scene = s
        m.frameId = 1
        let store = NvSceneStore(session: try makeSession())
        store.sync()

        let elems = store.accessibilityElements()
        let byId = Dictionary(uniqueKeysWithValues: elems.map { ($0.id, $0) })
        XCTAssertNil(byId[outerText], "plain text absorbed by outer ListItem must not be emitted twice")
        XCTAssertNil(byId[innerText], "plain text absorbed by inner ListItem must not be emitted twice")
        let outerEl = try XCTUnwrap(byId[outerLi])
        XCTAssertFalse(outerEl.label.contains("Inner child"), "outer ListItem must not absorb nested list text: \(outerEl.label)")
        XCTAssertTrue(outerEl.label.contains("Outer item"), "outer ListItem retains its own text: \(outerEl.label)")
        XCTAssertEqual(NvSceneAccessibilityLayer.accessibilityValueText(for: outerEl), "1 of 1")
        let btnEl = try XCTUnwrap(byId[actionBtn])
        XCTAssertEqual(btnEl.label, "Delete")
        XCTAssertTrue(btnEl.isInteractive)
        let innerEl = try XCTUnwrap(byId[innerLi])
        XCTAssertEqual(innerEl.label, "Inner child")
        XCTAssertEqual(NvSceneAccessibilityLayer.accessibilityValueText(for: innerEl), "1 of 1")
    }

    func testKeyShortcutsExposedAndCombinedWithHint() throws {
        var s = SceneBuilder()
        let root = s.node(rect: CGRect(x: 0, y: 0, width: 320, height: 200))
        let onlyKs = s.node(parent: root, rect: CGRect(x: 0, y: 0, width: 160, height: 30))
        let withHint = s.node(parent: root, rect: CGRect(x: 0, y: 40, width: 160, height: 30))
        let presKs = s.node(parent: root, rect: CGRect(x: 0, y: 80, width: 160, height: 30))
        s.setChildren(root, [onlyKs, withHint, presKs])

        let lblSave = s.str("Save")
        let ksSave = s.str("Control+S")
        s.sparse(NvTables.Accessibility.key, words: NvTables.Accessibility.words, defaults: NvTables.Accessibility.defaults, onlyKs) {
            SceneBuilder.put(&$0, NvTables.Accessibility.role, NvAriaRole.button.rawValue)
            SceneBuilder.put(&$0, NvTables.Accessibility.label, lblSave)
            SceneBuilder.put(&$0, NvTables.Accessibility.keyShortcuts, ksSave)
        }
        let lblSearch = s.str("Search")
        let hintSearch = s.str("Opens command bar")
        let ksSearch = s.str("Meta+K")
        s.sparse(NvTables.Accessibility.key, words: NvTables.Accessibility.words, defaults: NvTables.Accessibility.defaults, withHint) {
            SceneBuilder.put(&$0, NvTables.Accessibility.role, NvAriaRole.button.rawValue)
            SceneBuilder.put(&$0, NvTables.Accessibility.label, lblSearch)
            SceneBuilder.put(&$0, NvTables.Accessibility.hint, hintSearch)
            SceneBuilder.put(&$0, NvTables.Accessibility.keyShortcuts, ksSearch)
        }
        let ksPres = s.str("Escape")
        s.sparse(NvTables.Accessibility.key, words: NvTables.Accessibility.words, defaults: NvTables.Accessibility.defaults, presKs) {
            SceneBuilder.put(&$0, NvTables.Accessibility.role, NvAriaRole.presentation.rawValue)
            SceneBuilder.put(&$0, NvTables.Accessibility.keyShortcuts, ksPres)
        }

        m.scene = s
        m.frameId = 1
        let store = NvSceneStore(session: try makeSession())
        store.sync()

        let byId = Dictionary(uniqueKeysWithValues: store.accessibilityElements().map { ($0.id, $0) })
        let saveEl = try XCTUnwrap(byId[onlyKs])
        XCTAssertEqual(saveEl.keyShortcuts, "Control+S")
        XCTAssertEqual(NvSceneAccessibilityLayer.accessibilityHintText(for: saveEl), "Shortcut: Control+S")

        let searchEl = try XCTUnwrap(byId[withHint])
        XCTAssertEqual(searchEl.keyShortcuts, "Meta+K")
        XCTAssertEqual(NvSceneAccessibilityLayer.accessibilityHintText(for: searchEl), "Opens command bar, Shortcut: Meta+K")

        let presEl = try XCTUnwrap(byId[presKs], "aria-keyshortcuts is a global ARIA attribute that defeats role=presentation")
        XCTAssertEqual(presEl.keyShortcuts, "Escape")
        XCTAssertEqual(NvSceneAccessibilityLayer.accessibilityHintText(for: presEl), "Shortcut: Escape")
    }

    func testInertContainerWithoutAccessibilityRowHidesAllDescendantsFromVoiceOver() throws {
        var s = SceneBuilder()
        let root = s.node(rect: CGRect(x: 0, y: 0, width: 320, height: 200))
        let inertBox = s.node(parent: root, rect: CGRect(x: 0, y: 0, width: 320, height: 100))
        let hiddenBtn = s.node(parent: inertBox, rect: CGRect(x: 0, y: 0, width: 120, height: 40))
        let hiddenText = s.node(parent: inertBox, rect: CGRect(x: 0, y: 50, width: 200, height: 30))
        let liveBtn = s.node(parent: root, rect: CGRect(x: 0, y: 110, width: 120, height: 40))
        s.setChildren(root, [inertBox, liveBtn])
        s.setChildren(inertBox, [hiddenBtn, hiddenText])

        // `inertBox` intentionally has NO Accessibility row — only Interaction.inert = true.
        s.sparse(NvTables.Interaction.key, words: NvTables.Interaction.words, defaults: NvTables.Interaction.defaults, inertBox) {
            SceneBuilder.put(&$0, NvTables.Interaction.inert, UInt32(1))
        }
        let hLbl = s.str("Hidden Action")
        s.sparse(NvTables.Accessibility.key, words: NvTables.Accessibility.words, defaults: NvTables.Accessibility.defaults, hiddenBtn) {
            SceneBuilder.put(&$0, NvTables.Accessibility.role, NvAriaRole.button.rawValue)
            SceneBuilder.put(&$0, NvTables.Accessibility.label, hLbl)
        }
        s.setParagraph(hiddenText, text: "Plain text inside inert container", runs: [NvTextRun.sized(textLen: 33, size: 14)])
        let lLbl = s.str("Live Action")
        s.sparse(NvTables.Accessibility.key, words: NvTables.Accessibility.words, defaults: NvTables.Accessibility.defaults, liveBtn) {
            SceneBuilder.put(&$0, NvTables.Accessibility.role, NvAriaRole.button.rawValue)
            SceneBuilder.put(&$0, NvTables.Accessibility.label, lLbl)
        }

        m.scene = s
        m.frameId = 1
        let store = NvSceneStore(session: try makeSession())
        store.sync()

        let byId = Dictionary(uniqueKeysWithValues: store.accessibilityElements().map { ($0.id, $0) })
        XCTAssertNil(byId[inertBox])
        XCTAssertNil(byId[hiddenBtn], "button inside inert container must be hidden from VoiceOver")
        XCTAssertNil(byId[hiddenText], "plain text inside inert container must be hidden from VoiceOver")
        let liveEl = try XCTUnwrap(byId[liveBtn])
        XCTAssertEqual(liveEl.label, "Live Action")
    }

    func testExplicitSetSemanticsOverridesAndPartialFallbackInVoiceOver() throws {
        var s = SceneBuilder()
        let root = s.node(rect: CGRect(x: 0, y: 0, width: 320, height: 240))
        let list = s.node(parent: root, rect: CGRect(x: 0, y: 0, width: 320, height: 80))
        let liPosOnly = s.node(parent: list, rect: CGRect(x: 0, y: 0, width: 320, height: 30))
        let liSizeOnly = s.node(parent: list, rect: CGRect(x: 0, y: 30, width: 320, height: 30))
        let opt = s.node(parent: root, rect: CGRect(x: 0, y: 90, width: 320, height: 30))
        let treeItem = s.node(parent: root, rect: CGRect(x: 0, y: 120, width: 320, height: 30))
        let menuItem = s.node(parent: root, rect: CGRect(x: 0, y: 150, width: 320, height: 30))
        s.setChildren(root, [list, opt, treeItem, menuItem])
        s.setChildren(list, [liPosOnly, liSizeOnly])

        s.sparse(NvTables.Accessibility.key, words: NvTables.Accessibility.words, defaults: NvTables.Accessibility.defaults, list) {
            SceneBuilder.put(&$0, NvTables.Accessibility.role, NvAriaRole.list.rawValue)
        }
        for (nid, role, lbl) in [
            (liPosOnly, NvAriaRole.listItem, "First"),
            (liSizeOnly, NvAriaRole.listItem, "Second"),
            (opt, NvAriaRole.option, "Choice"),
            (treeItem, NvAriaRole.treeItem, "Folder"),
            (menuItem, NvAriaRole.menuItem, "Copy"),
        ] {
            let sid = s.str(lbl)
            s.sparse(NvTables.Accessibility.key, words: NvTables.Accessibility.words, defaults: NvTables.Accessibility.defaults, nid) {
                SceneBuilder.put(&$0, NvTables.Accessibility.role, role.rawValue)
                SceneBuilder.put(&$0, NvTables.Accessibility.label, sid)
            }
        }
        s.sparse(NvSetSemantics.key, words: 2, defaults: [0, 0], liPosOnly) { $0[0] = 5; $0[1] = 0 }
        s.sparse(NvSetSemantics.key, words: 2, defaults: [0, 0], liSizeOnly) { $0[0] = 0; $0[1] = 9 }
        s.sparse(NvSetSemantics.key, words: 2, defaults: [0, 0], opt) { $0[0] = 3; $0[1] = 8 }
        s.sparse(NvSetSemantics.key, words: 2, defaults: [0, 0], treeItem) { $0[0] = 4; $0[1] = 6 }
        s.sparse(NvSetSemantics.key, words: 2, defaults: [0, 0], menuItem) { $0[0] = 2; $0[1] = 0 }

        m.scene = s
        m.frameId = 1
        let store = NvSceneStore(session: try makeSession())
        store.sync()

        let byId = Dictionary(uniqueKeysWithValues: store.accessibilityElements().map { ($0.id, $0) })
        let e1 = try XCTUnwrap(byId[liPosOnly])
        XCTAssertEqual(e1.posInSet, 5)
        XCTAssertEqual(e1.setSize, 2)
        XCTAssertEqual(NvSceneAccessibilityLayer.accessibilityValueText(for: e1), "5 of 2")

        let e2 = try XCTUnwrap(byId[liSizeOnly])
        XCTAssertEqual(e2.posInSet, 2)
        XCTAssertEqual(e2.setSize, 9)
        XCTAssertEqual(NvSceneAccessibilityLayer.accessibilityValueText(for: e2), "2 of 9")

        let eOpt = try XCTUnwrap(byId[opt])
        XCTAssertEqual(NvSceneAccessibilityLayer.accessibilityValueText(for: eOpt), "3 of 8")

        let eTree = try XCTUnwrap(byId[treeItem])
        XCTAssertEqual(NvSceneAccessibilityLayer.accessibilityValueText(for: eTree), "4 of 6")

        let eMenu = try XCTUnwrap(byId[menuItem])
        XCTAssertEqual(NvSceneAccessibilityLayer.accessibilityValueText(for: eMenu), "item 2")
    }
}
