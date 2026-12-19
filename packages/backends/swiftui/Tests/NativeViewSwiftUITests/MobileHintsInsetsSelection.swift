import CNvAbi
import CoreGraphics
import Foundation
import NativeViewHost
import XCTest
@testable import NativeViewSwiftUI

#if os(macOS)
import AppKit
#endif

private func noApp(_ id: UInt32) -> UnsafeRawPointer? { nil }

final class NvMobileHintsInsetsSelectionTests: XCTestCase {
    private var m: MockRuntime { MockRuntime.shared }

    override func setUp() {
        super.setUp()
        MockRuntime.shared.reset()
    }

    func testKeyboardGeometryDockedSplitScreenFloatingAndWireEncoding() throws {
        // 1. Full-screen docked iPhone keyboard.
        let full = NvWindowInsetsGeometry.computeKeyboard(
            viewBounds: CGRect(x: 0, y: 0, width: 390, height: 844),
            keyboardFrameInView: CGRect(x: 0, y: 508, width: 390, height: 336),
            isHide: false,
            animationDurationSeconds: 0.25
        )
        XCTAssertEqual(full.height, 336, accuracy: 0.01)
        XCTAssertEqual(full.animationDurationMs, 250)
        XCTAssertEqual(full.flags, UInt16(nvKeyboardInsetFlagVisible | nvKeyboardInsetFlagInteractiveDismiss))

        let kbBytes = NvWindowInsetsGeometry.encodeKeyboardLE(full)
        XCTAssertEqual(kbBytes.count, Int(nvWindowKeyboardInsetsBytes))
        let decodedH = kbBytes.withUnsafeBytes { Float(bitPattern: $0.load(fromByteOffset: 0, as: UInt32.self).littleEndian) }
        let decodedDur = kbBytes.withUnsafeBytes { $0.load(fromByteOffset: 4, as: UInt16.self).littleEndian }
        let decodedFlags = kbBytes.withUnsafeBytes { $0.load(fromByteOffset: 6, as: UInt16.self).littleEndian }
        XCTAssertEqual(decodedH, 336, accuracy: 0.01)
        XCTAssertEqual(decodedDur, 250)
        XCTAssertEqual(decodedFlags, full.flags)

        // 2. iPad Split View docked keyboard.
        let split = NvWindowInsetsGeometry.computeKeyboard(
            viewBounds: CGRect(x: 0, y: 0, width: 375, height: 1024),
            keyboardFrameInView: CGRect(x: -649, y: 680, width: 1024, height: 344),
            isHide: false,
            animationDurationSeconds: 0.25
        )
        XCTAssertEqual(split.height, 344, accuracy: 0.01)
        XCTAssertNotEqual(split.flags & UInt16(nvKeyboardInsetFlagVisible), 0)

        // 3. Floating iPad keyboard (lifted off bottom and/or narrow on wide screen) -> 0.
        let floating = NvWindowInsetsGeometry.computeKeyboard(
            viewBounds: CGRect(x: 0, y: 0, width: 1024, height: 768),
            keyboardFrameInView: CGRect(x: 600, y: 320, width: 320, height: 260),
            isHide: false,
            animationDurationSeconds: 0.25
        )
        XCTAssertEqual(floating.height, 0)
        XCTAssertEqual(floating.flags & UInt16(nvKeyboardInsetFlagVisible), 0)

        let floatingBottom = NvWindowInsetsGeometry.computeKeyboard(
            viewBounds: CGRect(x: 0, y: 0, width: 1024, height: 768),
            keyboardFrameInView: CGRect(x: 680, y: 508, width: 320, height: 260),
            isHide: false,
            animationDurationSeconds: 0.25
        )
        XCTAssertEqual(floatingBottom.height, 0)
        XCTAssertEqual(floatingBottom.flags & UInt16(nvKeyboardInsetFlagVisible), 0)

        // 4. Hide notification -> 0.
        let hidden = NvWindowInsetsGeometry.computeKeyboard(
            viewBounds: CGRect(x: 0, y: 0, width: 390, height: 844),
            keyboardFrameInView: CGRect(x: 0, y: 508, width: 390, height: 336),
            isHide: true,
            animationDurationSeconds: 0.25
        )
        XCTAssertEqual(hidden.height, 0)
        XCTAssertEqual(hidden.flags & UInt16(nvKeyboardInsetFlagVisible), 0)

        // 4b. Empty-frame / zero-size show notifications normalize to hide (RN #59559).
        for emptyFrame in [
            CGRect.zero,
            CGRect.null,
            CGRect(x: 0, y: 844, width: 390, height: 0),
            CGRect(x: 0, y: 508, width: 0, height: 336),
        ] {
            let emptyShow = NvWindowInsetsGeometry.computeKeyboard(
                viewBounds: CGRect(x: 0, y: 0, width: 390, height: 844),
                keyboardFrameInView: emptyFrame,
                isHide: false,
                animationDurationSeconds: 0.25
            )
            XCTAssertEqual(emptyShow.height, 0)
            XCTAssertEqual(emptyShow.flags & UInt16(nvKeyboardInsetFlagVisible), 0)
        }
        let encodedZeroShow = NvWindowInsetsGeometry.encodeKeyboardLE(NvKeyboardInsetsPayload(
            height: 0,
            animationDurationMs: 250,
            flags: UInt16(nvKeyboardInsetFlagVisible | nvKeyboardInsetFlagInteractiveDismiss)
        ))
        let zeroShowFlags = encodedZeroShow.withUnsafeBytes { $0.load(fromByteOffset: 6, as: UInt16.self).littleEndian }
        XCTAssertEqual(zeroShowFlags, UInt16(nvKeyboardInsetFlagInteractiveDismiss),
                       "encodeKeyboardLE clears VISIBLE when height <= 0")

        // 4c. DidShow/DidHide settle updates (unchanged height+flags, duration 0) deduplicate.
        let didShowZeroDur = NvWindowInsetsGeometry.encodeKeyboardLE(NvKeyboardInsetsPayload(
            height: 336, animationDurationMs: 0,
            flags: UInt16(nvKeyboardInsetFlagVisible | nvKeyboardInsetFlagInteractiveDismiss)
        ))
        XCTAssertTrue(NvWindowInsetsGeometry.isRedundantKeyboardUpdate(previous: kbBytes, next: didShowZeroDur))
        let dragged = NvWindowInsetsGeometry.encodeKeyboardLE(NvKeyboardInsetsPayload(
            height: 280, animationDurationMs: 0,
            flags: UInt16(nvKeyboardInsetFlagVisible | nvKeyboardInsetFlagInteractiveDismiss)
        ))
        XCTAssertFalse(NvWindowInsetsGeometry.isRedundantKeyboardUpdate(previous: kbBytes, next: dragged))

        // 5. Controller pushes SERVICE_WINDOW payloads directly into runtime with zero frame churn.
        let controller = try NvSurfaceController(surfaceId: 11, getInterface: noApp, runtimeApi: MockRuntime.api)
        m.pushedEvents.removeAll() // the session-start host environment report
        controller.pushHostEvent(serviceId: nvServiceWindow, eventId: nvEventWindowKeyboardInsets, payload: kbBytes)
        let saBytes = NvWindowInsetsGeometry.encodeSafeAreaLE(top: 59, right: 0, bottom: 34, left: 0)
        XCTAssertEqual(saBytes.count, Int(nvWindowSafeAreaInsetsBytes))
        controller.pushHostEvent(serviceId: nvServiceWindow, eventId: nvEventWindowSafeAreaInsets, payload: saBytes)
        XCTAssertEqual(m.pushedEvents.count, 2)
        XCTAssertEqual(m.pushedEvents[0].0, nvServiceWindow)
        XCTAssertEqual(m.pushedEvents[0].1, nvEventWindowKeyboardInsets)
        XCTAssertEqual(m.pushedEvents[0].2, Array(kbBytes))
        XCTAssertEqual(m.pushedEvents[1].0, nvServiceWindow)
        XCTAssertEqual(m.pushedEvents[1].1, nvEventWindowSafeAreaInsets)
        XCTAssertEqual(m.pushedEvents[1].2, Array(saBytes))

        // 6. Display cutout encoding (iOS Dynamic Island, iOS Notch, landscape, macOS MacBook notch).
        let islandBytes = NvDisplayCutout.encodeIOS(
            viewWidth: 393, viewHeight: 852, safeTop: 59, safeRight: 0, safeBottom: 34, safeLeft: 0, isPhone: true)
        XCTAssertEqual(islandBytes.count, Int(nvDisplayCutoutHeaderBytes + nvDisplayCutoutRectBytes))
        XCTAssertEqual(islandBytes[16], UInt8(nvDisplayCutoutKindDynamicIsland))
        XCTAssertEqual(islandBytes[17], 1)

        let notchBytes = NvDisplayCutout.encodeIOS(
            viewWidth: 390, viewHeight: 844, safeTop: 47, safeRight: 0, safeBottom: 34, safeLeft: 0, isPhone: true)
        XCTAssertEqual(notchBytes[16], UInt8(nvDisplayCutoutKindNotch))
        XCTAssertEqual(notchBytes[17], 1)

        let macNotch = NvDisplayCutout.encodeMacOSNotch(
            screenMaxY: 982, auxLeftMaxX: 650, auxRightMinX: 862, auxHeight: 37, safeTop: 37,
            viewInScreenMinX: 0, viewInScreenMaxY: 982, viewWidth: 1512, viewHeight: 982)
        XCTAssertEqual(macNotch.count, Int(nvDisplayCutoutHeaderBytes + nvDisplayCutoutRectBytes))
        XCTAssertEqual(macNotch[16], UInt8(nvDisplayCutoutKindNotch))
        XCTAssertEqual(macNotch[17], 1)

        controller.pushHostEvent(serviceId: nvServiceWindow, eventId: nvEventWindowDisplayCutout, payload: Data(islandBytes))
        XCTAssertEqual(m.pushedEvents.count, 3)
        XCTAssertEqual(m.pushedEvents[2].1, nvEventWindowDisplayCutout)
        XCTAssertEqual(m.pushedEvents[2].2, islandBytes)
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

    func testSelectableTextRichAttributesMultiRunAndClippedGeometry() {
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

        let plainAttr = NvSelectableTextBuilder.makeNSAttributedString(for: plainDesc)
        XCTAssertEqual(plainAttr.string, "Plain selectable")
        let plainAttrs = plainAttr.attributes(at: 0, effectiveRange: nil)
        XCTAssertEqual((plainAttrs[.kern] as? NSNumber)?.doubleValue ?? 0, 1.5, accuracy: 0.01)
        XCTAssertEqual(plainAttrs[.underlineStyle] as? Int, NSUnderlineStyle.single.rawValue)
        let plainPara = plainAttrs[.paragraphStyle] as? NSParagraphStyle
        XCTAssertEqual(plainPara?.minimumLineHeight ?? 0, 24, accuracy: 0.01)

        // Multi-run paragraph preserves distinct run attributes (bold/strikethrough + kern).
        let multiDesc = NvSelectableTextDescriptor(
            id: NodeId(raw: 11),
            frame: CGRect(x: 0, y: 0, width: 200, height: 40),
            visibleClip: nil,
            text: "Hello World",
            style: baseStyle,
            opacity: 1.0,
            accessibilityLabel: "Hello World",
            runs: [
                NvSelectableTextRun(
                    text: "Hello ", color: NvColor(Rgba(packed: 0xFF0000FF)), background: nil,
                    fontFamily: "", fontSize: 16, fontWeight: 700, italic: false,
                    letterSpacing: 0.5, lineHeight: LengthValue(unit: .points, value: 22),
                    decoration: NvTextDecoration.underline, hidden: false
                ),
                NvSelectableTextRun(
                    text: "World", color: NvColor(Rgba(packed: 0xFFFF0000)), background: nil,
                    fontFamily: "", fontSize: 18, fontWeight: 400, italic: true,
                    letterSpacing: 2.0, lineHeight: LengthValue(unit: .points, value: 26),
                    decoration: NvTextDecoration.lineThrough, hidden: false
                ),
            ]
        )
        let multiAttr = NvSelectableTextBuilder.makeNSAttributedString(for: multiDesc)
        XCTAssertEqual(multiAttr.string, "Hello World")
        let run0 = multiAttr.attributes(at: 0, effectiveRange: nil)
        let run1 = multiAttr.attributes(at: 6, effectiveRange: nil)
        XCTAssertEqual((run0[.kern] as? NSNumber)?.doubleValue ?? 0, 0.5, accuracy: 0.01)
        XCTAssertEqual(run0[.underlineStyle] as? Int, NSUnderlineStyle.single.rawValue)
        XCTAssertNil(run0[.strikethroughStyle])
        XCTAssertEqual((run1[.kern] as? NSNumber)?.doubleValue ?? 0, 2.0, accuracy: 0.01)
        XCTAssertEqual(run1[.strikethroughStyle] as? Int, NSUnderlineStyle.single.rawValue)
        XCTAssertNil(run1[.underlineStyle])
    }
}
