import AppKit
import CoreGraphics
import Foundation
import NativeViewHost
import NativeViewHostAbi
import NativeViewSwiftUI
import NativeViewSwiftUITestSupport
import NativeViewTextInputApple
import NativeViewTextInputSwiftUI
import SwiftUI
import XCTest
@testable import ShowcaseKit

/// The calling thread's borrowed spans payload, or `nil` outside a borrow.
private func borrowedSpans(_ state: TextInputSceneState) -> (ptr: UnsafePointer<UInt8>, len: Int)? {
    guard case let .found(_, slice) = state.resource(kShowcaseSpansResourceId), let ptr = slice.ptr else { return nil }
    return (ptr, Int(slice.len))
}

final class ShowcaseVerificationTests: XCTestCase {
    @MainActor
    private func firstSubview<T: NSView>(of type: T.Type, in view: NSView) -> T? {
        if let hit = view as? T { return hit }
        for sub in view.subviews {
            if let hit = firstSubview(of: type, in: sub) { return hit }
        }
        return nil
    }

    @MainActor
    func testPresetsHintsPasswordSuppressionFallbackPixelsAndControlledEvents() async throws {
        var config = TextInputShowcaseConfig(preset: .plainText)
        let bridge = try TextInputSceneBridge(config: config, stageSize: CGSize(width: 480, height: 120))
        XCTAssertEqual(bridge.sceneState.activeBorrowCount, 0)

        // 1. Plain Text preset decodes descriptor + a11y + dispatches Change/Submit through NvRuntimeApi.
        let plainInputs = bridge.controller.store.textInputs()
        XCTAssertEqual(plainInputs.count, 1)
        XCTAssertEqual(plainInputs[0].props.value, "Ada Lovelace")
        XCTAssertEqual(plainInputs[0].props.autofill, .name)
        XCTAssertFalse(plainInputs[0].props.secure)

        let nodeId = bridge.inputNodeId
        let sid = bridge.controller.surfaceId
        let ts = NativeViewSwiftUI.NvEvent.nowUs()
        bridge.controller.dispatchBatch { batch in
            batch.pushTableEventText(
                table: NvTextInputTables.TextInput.key,
                surface: sid,
                node: nodeId.raw,
                timestamp: ts,
                event: NvTextInputTables.TextInput.Event.change.rawValue,
                text: "Grace Hopper"
            )
            batch.pushTableEventText(
                table: NvTextInputTables.TextInput.key,
                surface: sid,
                node: nodeId.raw,
                timestamp: ts,
                event: NvTextInputTables.TextInput.Event.submit.rawValue,
                text: "Grace Hopper"
            )
        }
        bridge.controller.store.sync()
        await Task.yield()
        XCTAssertEqual(bridge.controller.store.textInputs().first?.props.value, "Grace Hopper")
        XCTAssertEqual(bridge.changeCount, 1)
        XCTAssertEqual(bridge.submitCount, 1)
        XCTAssertEqual(bridge.lastSubmitted, "Grace Hopper")

        // 2. Email preset sets email inputKind/inputMode/autofill.
        config.applyPreset(.email)
        bridge.apply(config: config, stageSize: CGSize(width: 480, height: 60))
        let emailProps = try XCTUnwrap(bridge.controller.store.textInputs().first?.props)
        XCTAssertEqual(emailProps.inputKind, .email)
        XCTAssertEqual(emailProps.inputMode, .email)
        XCTAssertEqual(emailProps.autofill, .email)

        // 3. Password preset (secure=true, multiline=true) forces single-line, suppresses spans, and masks a11y.
        config.applyPreset(.password)
        config.enableSpans = true
        bridge.apply(config: config, stageSize: CGSize(width: 480, height: 60))
        let passDesc = try XCTUnwrap(bridge.controller.store.textInputs().first)
        XCTAssertTrue(passDesc.props.secure)
        XCTAssertFalse(passDesc.props.multiline)
        XCTAssertNil(passDesc.spans)
        let passA11y = bridge.controller.store.accessibilityElements().first(where: { $0.id == passDesc.id })
        XCTAssertEqual(passA11y?.isSecure, true)
        XCTAssertEqual(passA11y?.value, String(repeating: "•", count: "hunter2-secret".count))

        // 4. Multiline preset decodes multiline = true.
        config.applyPreset(.multiline)
        bridge.apply(config: config, stageSize: CGSize(width: 480, height: 120))
        let multiDesc = try XCTUnwrap(bridge.controller.store.textInputs().first)
        XCTAssertTrue(multiDesc.props.multiline)
        XCTAssertFalse(multiDesc.props.secure)

        // 5. Styled Spans preset resolves 4 canonical spans and passive fallback paints distinct ink pixels
        //    (and skips painting when overlay id is in skipOverlayIds).
        config.applyPreset(.styledSpans)
        bridge.apply(config: config, stageSize: CGSize(width: 480, height: 60))
        let spansDesc = try XCTUnwrap(bridge.controller.store.textInputs().first)
        XCTAssertEqual(spansDesc.spans?.spans.count, 4)

        func renderStage(skip: Set<NodeId>) throws -> CGImage {
            let canvas = Canvas { ctx, _ in
                NvSceneRenderer.draw(store: bridge.controller.store, into: &ctx, skipOverlayIds: skip)
            }.frame(width: 480, height: 60)
            let renderer = ImageRenderer(content: canvas)
            renderer.scale = 1
            return try XCTUnwrap(renderer.cgImage)
        }

        let unskipped = try renderStage(skip: [])
        let skipped = try renderStage(skip: [spansDesc.id])
        let unskippedInk = nvCountPixels(unskipped, in: CGRect(x: 4, y: 4, width: 472, height: 36)) { r, g, b, _ in
            r < 200 || g < 200 || b < 200
        }
        let skippedInk = nvCountPixels(skipped, in: CGRect(x: 4, y: 4, width: 472, height: 36)) { r, g, b, _ in
            r < 200 || g < 200 || b < 200
        }
        XCTAssertGreaterThan(unskippedInk, 40, "passive text-input fallback must paint text pixels")
        XCTAssertEqual(skippedInk, 0, "mounted overlay must suppress passive fallback paint")

        // 6. Controlled Clear bumps valueGen cleanly and leaves borrow count balanced at 0.
        let prevGen = config.valueGen
        config.clearValue()
        bridge.apply(config: config, stageSize: CGSize(width: 480, height: 60))
        let cleared = try XCTUnwrap(bridge.controller.store.textInputs().first)
        XCTAssertEqual(cleared.props.value, "")
        XCTAssertEqual(cleared.props.valueGen, prevGen &+ 1)
        XCTAssertEqual(bridge.sceneState.activeBorrowCount, 0)
    }

    @MainActor
    func testLiveAppKitOverlaysAttributedSpansPinnedResourceLookupAndTogglePreservation() throws {
        let comp = NvTextInputOverlayComponent()
        let bridge = try TextInputSceneBridge(config: TextInputShowcaseConfig(preset: .plainText))

        // 1. Live NvTextInputOverlayComponent.makeView mounts real NSTextField on Plain Text preset.
        let plainOverlays = bridge.controller.store.sceneOverlays(includeOverlays: true, includeSelectableText: false).overlays
        let plainOverlay = try XCTUnwrap(plainOverlays.first)
        let plainHost = NSHostingView(rootView: comp.makeView(descriptor: plainOverlay, controller: bridge.controller))
        plainHost.frame = NSRect(x: 0, y: 0, width: 480, height: 48)
        plainHost.layoutSubtreeIfNeeded()
        let plainField = try XCTUnwrap(firstSubview(of: NSTextField.self, in: plainHost))
        XCTAssertFalse(plainField is NSSecureTextField)
        XCTAssertEqual(plainField.stringValue, "Ada Lovelace")
        XCTAssertEqual(plainField.placeholderString, "Enter full name")

        // 2. Password preset mounts NSSecureTextField and suppresses multiline NSTextView.
        bridge.selectPreset(.password)
        let pwdOverlay = try XCTUnwrap(
            bridge.controller.store.sceneOverlays(includeOverlays: true, includeSelectableText: false).overlays.first
        )
        let pwdHost = NSHostingView(rootView: comp.makeView(descriptor: pwdOverlay, controller: bridge.controller))
        pwdHost.frame = NSRect(x: 0, y: 0, width: 480, height: 60)
        pwdHost.layoutSubtreeIfNeeded()
        let pwdField = try XCTUnwrap(firstSubview(of: NSSecureTextField.self, in: pwdHost))
        XCTAssertEqual(pwdField.stringValue, "hunter2-secret")
        XCTAssertNil(firstSubview(of: NSTextView.self, in: pwdHost))

        // 3. Multiline preset mounts real NSTextView inside NSScrollView.
        bridge.selectPreset(.multiline)
        let multiOverlay = try XCTUnwrap(
            bridge.controller.store.sceneOverlays(includeOverlays: true, includeSelectableText: false).overlays.first
        )
        let multiHost = NSHostingView(rootView: comp.makeView(descriptor: multiOverlay, controller: bridge.controller))
        multiHost.frame = NSRect(x: 0, y: 0, width: 480, height: 120)
        multiHost.layoutSubtreeIfNeeded()
        let multiTextView = try XCTUnwrap(firstSubview(of: NSTextView.self, in: multiHost))
        XCTAssertEqual(multiTextView.string, FieldPreset.multiline.spec.initialValue)

        // 4. Styled Spans preset mounts NSTextField with real attributed-string span attributes.
        bridge.selectPreset(.styledSpans)
        let spansOverlay = try XCTUnwrap(
            bridge.controller.store.sceneOverlays(includeOverlays: true, includeSelectableText: false).overlays.first
        )
        let spansHost = NSHostingView(rootView: comp.makeView(descriptor: spansOverlay, controller: bridge.controller))
        spansHost.frame = NSRect(x: 0, y: 0, width: 480, height: 48)
        spansHost.layoutSubtreeIfNeeded()
        let spansField = try XCTUnwrap(firstSubview(of: NSTextField.self, in: spansHost))
        let attr = spansField.attributedStringValue
        let fullText = attr.string as NSString
        XCTAssertEqual(attr.string, "deploy nv.text_input @urgent old_api")

        let tokenRange = fullText.range(of: "nv.text_input")
        XCTAssertNotEqual(tokenRange.location, NSNotFound)
        XCTAssertNotNil(
            attr.attribute(.backgroundColor, at: tokenRange.location, effectiveRange: nil),
            "nv.text_input span must attach a backgroundColor attribute"
        )

        let urgentRange = fullText.range(of: "@urgent")
        XCTAssertNotEqual(urgentRange.location, NSNotFound)
        XCTAssertEqual(
            attr.attribute(.underlineStyle, at: urgentRange.location, effectiveRange: nil) as? Int,
            NSUnderlineStyle.single.rawValue,
            "@urgent span must attach single underlineStyle"
        )

        let oldApiRange = fullText.range(of: "old_api")
        XCTAssertNotEqual(oldApiRange.location, NSNotFound)
        XCTAssertEqual(
            attr.attribute(.strikethroughStyle, at: oldApiRange.location, effectiveRange: nil) as? Int,
            NSUnderlineStyle.single.rawValue,
            "old_api span must attach single strikethroughStyle"
        )

        // 5. the spans resource must return nil outside a borrow, and resolve from the caller thread's
        //    pinned borrowed snapshot during an active scene_acquire/scene_release borrow even
        //    after publishedSnapshot is replaced mid-borrow (prevents UAF on spans buffer).
        let state = bridge.sceneState
        XCTAssertEqual(state.activeBorrowCount, 0)
        XCTAssertNil(
            borrowedSpans(state),
            "the spans resource must return nil outside an active scene_acquire borrow"
        )

        _ = state.acquireScene()
        XCTAssertEqual(state.activeBorrowCount, 1)
        let pinnedBefore = try XCTUnwrap(borrowedSpans(state))
        let pinnedBytesBefore = Data(bytes: pinnedBefore.ptr, count: pinnedBefore.len)

        // Replace publishedSnapshot with spans disabled while borrow is still active.
        var noSpansConfig = bridge.config
        noSpansConfig.enableSpans = false
        _ = state.rebuild(config: noSpansConfig, stageSize: CGSize(width: 480, height: 48))

        let pinnedDuring = try XCTUnwrap(
            borrowedSpans(state),
            "the spans resource must read from the active borrowed snapshot while pinned"
        )
        XCTAssertEqual(pinnedDuring.ptr, pinnedBefore.ptr)
        XCTAssertEqual(pinnedDuring.len, pinnedBefore.len)
        XCTAssertEqual(Data(bytes: pinnedDuring.ptr, count: pinnedDuring.len), pinnedBytesBefore)

        XCTAssertEqual(state.releaseScene(), 0)
        XCTAssertEqual(state.activeBorrowCount, 0)
        XCTAssertNil(
            borrowedSpans(state),
            "after releasing borrow, the spans resource must return nil outside a borrow"
        )

        // Confirm lookupResource still returns nil outside a borrow even when publishedSnapshot has spans,
        // and returns valid non-nil spans again once re-acquired.
        var reenabledConfig = bridge.config
        reenabledConfig.enableSpans = true
        _ = state.rebuild(config: reenabledConfig, stageSize: CGSize(width: 480, height: 48))
        XCTAssertNil(
            borrowedSpans(state),
            "the spans resource must return nil outside a borrow even when publishedSnapshot has spans"
        )
        _ = state.acquireScene()
        let reacquired = try XCTUnwrap(
            borrowedSpans(state),
            "the spans resource must return valid spans inside an active scene_acquire borrow"
        )
        XCTAssertGreaterThan(reacquired.len, 0)
        XCTAssertEqual(state.releaseScene(), 0)
        XCTAssertEqual(state.activeBorrowCount, 0)

        // 6. Toggling checkboxes never reverts live user edits, and toggling Secure off preserves
        //    non-password inputKind (.email) while restoring .text from .password.
        bridge.selectPreset(.email)
        XCTAssertEqual(bridge.config.inputKind, .email)
        bridge.setSecure(false)
        XCTAssertEqual(
            bridge.config.inputKind,
            .email,
            "toggling Secure off when inputKind is .email must preserve .email"
        )

        let nodeId = bridge.inputNodeId
        let sid = bridge.controller.surfaceId
        bridge.controller.dispatchBatch { batch in
            batch.pushTableEventText(
                table: NvTextInputTables.TextInput.key,
                surface: sid,
                node: nodeId.raw,
                timestamp: NativeViewSwiftUI.NvEvent.nowUs(),
                event: NvTextInputTables.TextInput.Event.change.rawValue,
                text: "custom-user@nativeview.dev"
            )
        }
        bridge.controller.store.sync()
        XCTAssertEqual(bridge.config.value, "custom-user@nativeview.dev")

        bridge.setReadOnly(true)
        XCTAssertEqual(bridge.controller.store.textInputs().first?.props.value, "custom-user@nativeview.dev")
        bridge.setReadOnly(false)
        XCTAssertEqual(bridge.controller.store.textInputs().first?.props.value, "custom-user@nativeview.dev")

        bridge.setMultiline(true)
        XCTAssertEqual(bridge.controller.store.textInputs().first?.props.value, "custom-user@nativeview.dev")
        bridge.setEnableSpans(true)
        XCTAssertEqual(bridge.controller.store.textInputs().first?.props.value, "custom-user@nativeview.dev")
        bridge.setEnableSpans(false)
        XCTAssertEqual(bridge.controller.store.textInputs().first?.props.value, "custom-user@nativeview.dev")

        bridge.setSecure(true)
        XCTAssertEqual(bridge.config.inputKind, .password)
        XCTAssertEqual(bridge.controller.store.textInputs().first?.props.value, "custom-user@nativeview.dev")

        bridge.setSecure(false)
        XCTAssertEqual(
            bridge.config.inputKind,
            .text,
            "toggling Secure off when inputKind is .password must restore .text"
        )
        XCTAssertEqual(bridge.controller.store.textInputs().first?.props.value, "custom-user@nativeview.dev")
        XCTAssertEqual(bridge.sceneState.activeBorrowCount, 0)
    }
}
