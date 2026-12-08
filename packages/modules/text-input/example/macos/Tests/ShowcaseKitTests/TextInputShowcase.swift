import CoreGraphics
import Foundation
import NativeViewHost
import NativeViewSwiftUI
import NativeViewSwiftUITestSupport
import NativeViewTextInputApple
import NativeViewTextInputSwiftUI
import ShowcaseKit
import SwiftUI
import XCTest

final class TextInputShowcaseVerification: XCTestCase {
    @MainActor
    func testPresetsHintsPasswordSuppressionFallbackPixelsAndControlledEvents() async throws {
        var config = TextInputShowcaseConfig(preset: .plainText)
        let bridge = try TextInputSceneBridge(config: config, stageSize: CGSize(width: 480, height: 120))
        XCTAssertEqual(bridge.activeBorrowCountForTesting, 0)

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
        XCTAssertEqual(bridge.activeBorrowCountForTesting, 0)
    }
}
