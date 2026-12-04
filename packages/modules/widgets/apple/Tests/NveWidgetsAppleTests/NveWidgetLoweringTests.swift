import CNveAbi
import Foundation
import NveAdaptivePaintApple
import NveDateTextApple
import NveGaugeApple
import NveHost
import NveImageApple
import NveProgressApple
import NveSvgApple
import NveToggleApple
import NveWidgetsProviderApple
import XCTest

final class NveWidgetLoweringTests: XCTestCase {
    private let lowerer = NveWidgetSceneLowerer()

    func testSystemSmallAndAccessoryLinkHoistingVsMediumInlineLink() throws {
        let b = TestWidgetSceneBuilder()
        let linkNode = b.addChild(to: b.rootNode)
        let hrefSpan = b.internText("nve://todos/42")
        b.setRow(node: linkNode, key: NveTables.Link.key, words: NveTables.Link.words, defaults: NveTables.Link.defaults) { row in
            TestWidgetSceneBuilder.setStr(&row, NveTables.Link.href, span: hrefSpan)
        }
        let textSpan = b.internText("Open Todo")
        b.setRow(node: linkNode, key: NveTables.Text.key, words: NveTables.Text.words, defaults: NveTables.Text.defaults) { row in
            TestWidgetSceneBuilder.setStr(&row, NveTables.Text.text, span: textSpan)
        }

        // systemSmall & all accessory families hoist first Link to root `.widgetURL` and strip inner `linkURL`.
        for family in [NveWidgetFamily.systemSmall, .accessoryCircular, .accessoryRectangular, .accessoryInline] {
            let scene = try b.withSceneReader { reader, resources in
                lowerer.lower(reader: reader, family: family, resources: resources)
            }
            XCTAssertEqual(scene.widgetURL?.absoluteString, "nve://todos/42", "family \(family)")
            if case let .text(_, _, style) = scene.root {
                XCTAssertNil(style.linkURL, "inner linkURL must be stripped on \(family)")
            }
        }

        // systemMedium preserves inner `style.linkURL` directly on the node and does not hoist to `.widgetURL`.
        let medium = try b.withSceneReader { reader, resources in
            lowerer.lower(reader: reader, family: .systemMedium, resources: resources)
        }
        XCTAssertNil(medium.widgetURL)
        guard case let .text(s, _, style) = medium.root else {
            XCTFail("expected .text with linkURL on systemMedium, got \(medium.root)")
            return
        }
        XCTAssertEqual(s, "Open Todo")
        XCTAssertEqual(style.linkURL?.absoluteString, "nve://todos/42")
    }

    func testAccessoryInlineExtractsFirstIconAndText() throws {
        let b = TestWidgetSceneBuilder()
        let row = b.addChild(to: b.rootNode)
        let iconNode = b.addChild(to: row)
        let svgRes = b.addSampleSvgResource()
        b.setRow(node: iconNode, key: NveSvgTables.Svg.key, words: NveSvgTables.Svg.words, defaults: NveSvgTables.Svg.defaults) { r in
            TestWidgetSceneBuilder.setField(&r, NveSvgTables.Svg.picture, raw: svgRes)
        }

        let labelNode = b.addChild(to: row)
        let labelSpan = b.internText("3 tasks left")
        b.setRow(node: labelNode, key: NveTables.Text.key, words: NveTables.Text.words, defaults: NveTables.Text.defaults) { r in
            TestWidgetSceneBuilder.setStr(&r, NveTables.Text.text, span: labelSpan)
        }

        let secondText = b.addChild(to: row)
        let secondSpan = b.internText("Ignored second label")
        b.setRow(node: secondText, key: NveTables.Text.key, words: NveTables.Text.words, defaults: NveTables.Text.defaults) { r in
            TestWidgetSceneBuilder.setStr(&r, NveTables.Text.text, span: secondSpan)
        }

        let scene = try b.withSceneReader { reader, resources in
            lowerer.lower(reader: reader, family: .accessoryInline, resources: resources)
        }
        let inline = try XCTUnwrap(scene.inlineContent)
        XCTAssertNotNil(inline.icon)
        XCTAssertEqual(inline.icon?.shapes.count, 1)
        XCTAssertEqual(inline.text, "3 tasks left")
        XCTAssertNil(inline.dateText)
    }

    func testTogglePrunesFallbackDescendantsAndComputesTargetPolarity() throws {
        for initialChecked in [false, true] {
            let b = TestWidgetSceneBuilder()
            let toggleNode = b.addChild(to: b.rootNode)
            let labelSpan = b.internText("Ship Slice 3B")
            b.setRow(node: toggleNode, key: NveToggleTables.Toggle.key, words: NveToggleTables.Toggle.words, defaults: NveToggleTables.Toggle.defaults) { r in
                TestWidgetSceneBuilder.setField(&r, NveToggleTables.Toggle.checked, raw: initialChecked ? 1 : 0)
                TestWidgetSceneBuilder.setField(&r, NveToggleTables.Toggle.disabled, raw: 0)
                TestWidgetSceneBuilder.setStr(&r, NveToggleTables.Toggle.label, span: labelSpan)
            }
            let payloadRes = b.addActionPayloadResource([0xAA, 0xBB, 0xCC])
            b.setRow(node: toggleNode, key: NveWidgetsTables.WidgetAction.key, words: NveWidgetsTables.WidgetAction.words, defaults: NveWidgetsTables.WidgetAction.defaults) { r in
                TestWidgetSceneBuilder.setU64(&r, NveWidgetsTables.WidgetAction.actionId, value: 0x1234_5678)
                TestWidgetSceneBuilder.setU64(&r, NveWidgetsTables.WidgetAction.actionSchemaHash, value: 0x9ABC_DEF0)
                TestWidgetSceneBuilder.setField(&r, NveWidgetsTables.WidgetAction.actionFlags, raw: NveWidgetActionFlags.takesToggleBool)
                TestWidgetSceneBuilder.setField(&r, NveWidgetsTables.WidgetAction.codec, raw: NveWidgetsTables.Values.WidgetActionCodec.rpcCbor.rawValue)
                TestWidgetSceneBuilder.setField(&r, NveWidgetsTables.WidgetAction.payload, raw: payloadRes)
            }

            // Fallback DOM track/thumb descendants that MUST be pruned unconditionally.
            let track = b.addChild(to: toggleNode)
            let thumb = b.addChild(to: track)
            let leakedSpan = b.internText("MUST_BE_PRUNED")
            b.setRow(node: thumb, key: NveTables.Text.key, words: NveTables.Text.words, defaults: NveTables.Text.defaults) { r in
                TestWidgetSceneBuilder.setStr(&r, NveTables.Text.text, span: leakedSpan)
            }

            let scene = try b.withSceneReader { reader, resources in
                lowerer.lower(reader: reader, family: .systemMedium, resources: resources)
            }
            guard case let .leaf(.toggle(model, action, _), style) = scene.root else {
                XCTFail("expected .leaf(.toggle), got \(scene.root)")
                return
            }
            XCTAssertNil(style.action, "toggle leaf owns its intent directly")
            XCTAssertEqual(model.checked, initialChecked)
            XCTAssertEqual(model.label, "Ship Slice 3B")
            let act = try XCTUnwrap(action)
            XCTAssertEqual(act.actionId, 0x1234_5678)
            XCTAssertEqual(act.schemaHash, 0x9ABC_DEF0)
            XCTAssertEqual(act.codec, .rpcCbor)
            XCTAssertEqual(act.toggleTargetValue, !initialChecked)
            XCTAssertEqual(Data(base64Encoded: act.payloadB64), Data([0xAA, 0xBB, 0xCC]))
        }
    }

    func testPureZStackVsSingleFlowPlusBadgeOverlayAndInsets() throws {
        // Case A: Pure ZStack ONLY when all children are `Position::Absolute`.
        let zBuilder = TestWidgetSceneBuilder()
        for label in ["Back", "Front"] {
            let layer = zBuilder.addChild(to: zBuilder.rootNode)
            let span = zBuilder.internText(label)
            zBuilder.setRow(node: layer, key: NveTables.Text.key, words: NveTables.Text.words, defaults: NveTables.Text.defaults) { r in
                TestWidgetSceneBuilder.setStr(&r, NveTables.Text.text, span: span)
            }
            zBuilder.setRow(node: layer, key: NveTables.Layout.key, words: NveTables.Layout.words, defaults: NveTables.Layout.defaults) { r in
                TestWidgetSceneBuilder.setField(&r, NveTables.Layout.position, raw: NvePosition.absolute.rawValue)
            }
        }
        let zScene = try zBuilder.withSceneReader { reader, resources in
            lowerer.lower(reader: reader, family: .systemMedium, resources: resources)
        }
        guard case let .zStack(_, children, overlays, _) = zScene.root else {
            XCTFail("expected pure .zStack when all children are absolute, got \(zScene.root)")
            return
        }
        XCTAssertEqual(children.count, 2)
        XCTAssertTrue(overlays.isEmpty)

        // Case B: [1 flow child + 1 corner badge] MUST route to stack + `.overlay(alignment:)` with insets!
        let mixBuilder = TestWidgetSceneBuilder()
        let flow1 = mixBuilder.addChild(to: mixBuilder.rootNode)
        let f1Span = mixBuilder.internText("Card Body")
        mixBuilder.setRow(node: flow1, key: NveTables.Text.key, words: NveTables.Text.words, defaults: NveTables.Text.defaults) { r in
            TestWidgetSceneBuilder.setStr(&r, NveTables.Text.text, span: f1Span)
        }
        let badge = mixBuilder.addChild(to: mixBuilder.rootNode)
        let badgeSpan = mixBuilder.internText("NEW")
        mixBuilder.setRow(node: badge, key: NveTables.Text.key, words: NveTables.Text.words, defaults: NveTables.Text.defaults) { r in
            TestWidgetSceneBuilder.setStr(&r, NveTables.Text.text, span: badgeSpan)
        }
        mixBuilder.setRow(node: badge, key: NveTables.Layout.key, words: NveTables.Layout.words, defaults: NveTables.Layout.defaults) { r in
            TestWidgetSceneBuilder.setField(&r, NveTables.Layout.position, raw: NvePosition.absolute.rawValue)
            TestWidgetSceneBuilder.setField(&r, NveTables.Layout.insetTop, raw: TestWidgetSceneBuilder.encodePoints(6))
            TestWidgetSceneBuilder.setField(&r, NveTables.Layout.insetRight, raw: TestWidgetSceneBuilder.encodePoints(8))
        }

        let mixScene = try mixBuilder.withSceneReader { reader, resources in
            lowerer.lower(reader: reader, family: .systemMedium, resources: resources)
        }
        guard case let .vStack(_, _, flowKids, overlays, _) = mixScene.root else {
            XCTFail("expected .vStack with overlays for [1 flow + 1 badge], got \(mixScene.root)")
            return
        }
        XCTAssertEqual(flowKids.count, 1)
        XCTAssertEqual(overlays.count, 1)
        XCTAssertEqual(overlays[0].alignment, .topTrailing)
        XCTAssertEqual(overlays[0].insets, NveWidgetEdgeInsets(top: 6, leading: 0, bottom: 0, trailing: 8))
    }

    func testRootCardHoistingWithLinkBorderAndWidgetStyleFlags() throws {
        let b = TestWidgetSceneBuilder()
        // Root Card with adaptive background + border + padding + corner radius + Link.
        b.setRow(node: b.rootNode, key: NveTables.Visual.key, words: NveTables.Visual.words, defaults: NveTables.Visual.defaults) { r in
            TestWidgetSceneBuilder.setField(&r, NveTables.Visual.background, raw: Rgba(r: 250, g: 250, b: 252, a: 255).packed)
            TestWidgetSceneBuilder.setField(&r, NveTables.Visual.borderColor, raw: Rgba(r: 0xE2, g: 0xE8, b: 0xF0, a: 0xFF).packed)
            TestWidgetSceneBuilder.setField(&r, NveTables.Visual.borderWidth, raw: Float(1.5).bitPattern)
            TestWidgetSceneBuilder.setField(&r, NveTables.Visual.borderRadius, raw: Float(16).bitPattern)
        }
        b.setRow(node: b.rootNode, key: NveAdaptivePaintTables.AdaptivePaint.key, words: NveAdaptivePaintTables.AdaptivePaint.words, defaults: NveAdaptivePaintTables.AdaptivePaint.defaults) { r in
            TestWidgetSceneBuilder.setField(&r, NveAdaptivePaintTables.AdaptivePaint.bgSystem, raw: NveSystemColor.surfaceElevated.rawValue)
            TestWidgetSceneBuilder.setField(&r, NveAdaptivePaintTables.AdaptivePaint.borderSystem, raw: NveSystemColor.borderSubtle.rawValue)
        }
        b.setRow(node: b.rootNode, key: NveTables.Layout.key, words: NveTables.Layout.words, defaults: NveTables.Layout.defaults) { r in
            TestWidgetSceneBuilder.setField(&r, NveTables.Layout.paddingTop, raw: TestWidgetSceneBuilder.encodePoints(12))
            TestWidgetSceneBuilder.setField(&r, NveTables.Layout.paddingLeft, raw: TestWidgetSceneBuilder.encodePoints(12))
            TestWidgetSceneBuilder.setField(&r, NveTables.Layout.paddingBottom, raw: TestWidgetSceneBuilder.encodePoints(12))
            TestWidgetSceneBuilder.setField(&r, NveTables.Layout.paddingRight, raw: TestWidgetSceneBuilder.encodePoints(12))
        }
        let rootHref = b.internText("nve://card")
        b.setRow(node: b.rootNode, key: NveTables.Link.key, words: NveTables.Link.words, defaults: NveTables.Link.defaults) { r in
            TestWidgetSceneBuilder.setStr(&r, NveTables.Link.href, span: rootHref)
        }

        // Redundant single-child transparent wrapper -> MUST be elided!
        let redundantWrapper = b.addChild(to: b.rootNode)
        let styledBox = b.addChild(to: redundantWrapper)
        b.setRow(node: styledBox, key: NveWidgetsTables.WidgetStyle.key, words: NveWidgetsTables.WidgetStyle.words, defaults: NveWidgetsTables.WidgetStyle.defaults) { r in
            let flags = NveWidgetStyleFlags.accentable
                | NveWidgetStyleFlags.privacySensitive
                | NveWidgetStyleFlags.containerRelativeShape
            TestWidgetSceneBuilder.setField(&r, NveWidgetsTables.WidgetStyle.styleFlags, raw: flags)
            TestWidgetSceneBuilder.setField(&r, NveWidgetsTables.WidgetStyle.imageAccentMode, raw: NveWidgetsTables.Values.ImageAccentMode.accentedDesaturated.rawValue)
        }
        let leafText = b.addChild(to: styledBox)
        let span = b.internText("Secret Balance")
        b.setRow(node: leafText, key: NveTables.Text.key, words: NveTables.Text.words, defaults: NveTables.Text.defaults) { r in
            TestWidgetSceneBuilder.setStr(&r, NveTables.Text.text, span: span)
        }

        let scene = try b.withSceneReader { reader, resources in
            lowerer.lower(reader: reader, family: .systemMedium, resources: resources)
        }
        // Root Card hoisted to `scene.rootBackground` EVEN WITH `Link` on root.
        let rootBg = try XCTUnwrap(scene.rootBackground)
        XCTAssertEqual(rootBg.background, .system(.surfaceElevated))
        XCTAssertEqual(rootBg.borderColor, .system(.borderSubtle))
        XCTAssertEqual(rootBg.borderWidth, 1.5, accuracy: 1e-4)
        XCTAssertEqual(rootBg.padding, NveWidgetEdgeInsets(top: 12, leading: 12, bottom: 12, trailing: 12))
        XCTAssertEqual(rootBg.cornerRadius, 16)

        guard case let .vStack(_, _, rootKids, _, rootStyle) = scene.root else {
            XCTFail("expected .vStack root, got \(scene.root)")
            return
        }
        XCTAssertNil(rootStyle.background)
        XCTAssertTrue(rootStyle.padding.isZero)
        XCTAssertEqual(rootStyle.linkURL?.absoluteString, "nve://card")
        XCTAssertEqual(rootKids.count, 1)

        guard case let .vStack(_, _, innerKids, _, innerStyle) = rootKids[0] else {
            XCTFail("expected preserved styled wrapper, got \(rootKids[0])")
            return
        }
        XCTAssertTrue(innerStyle.accentable)
        XCTAssertTrue(innerStyle.privacySensitive)
        XCTAssertTrue(innerStyle.containerRelativeShape)
        XCTAssertEqual(innerStyle.imageAccentMode, .accentedDesaturated)
        XCTAssertEqual(innerKids.count, 1)
    }

    func testAncestorAdaptivePaintInheritanceAndCoreLoweringParity() throws {
        let b = TestWidgetSceneBuilder()
        // Row root so inferred vertical separator works.
        b.setRow(node: b.rootNode, key: NveTables.Layout.key, words: NveTables.Layout.words, defaults: NveTables.Layout.defaults) { r in
            TestWidgetSceneBuilder.setField(&r, NveTables.Layout.flexDirection, raw: NveFlexDirection.row.rawValue)
        }

        // 1. Ancestor Primary Button setting `fgSystem = .onAccent` + `Typography.color = #FFFFFF`.
        let btn = b.addChild(to: b.rootNode)
        b.setRow(node: btn, key: NveTables.Typography.key, words: NveTables.Typography.words, defaults: NveTables.Typography.defaults) { r in
            TestWidgetSceneBuilder.setField(&r, NveTables.Typography.color, raw: Rgba(r: 255, g: 255, b: 255, a: 255).packed)
        }
        b.setRow(node: btn, key: NveAdaptivePaintTables.AdaptivePaint.key, words: NveAdaptivePaintTables.AdaptivePaint.words, defaults: NveAdaptivePaintTables.AdaptivePaint.defaults) { r in
            TestWidgetSceneBuilder.setField(&r, NveAdaptivePaintTables.AdaptivePaint.fgSystem, raw: NveSystemColor.onAccent.rawValue)
        }
        let btnLabel = b.addChild(to: btn)
        let btnSpan = b.internText("Primary")
        b.setRow(node: btnLabel, key: NveTables.Text.key, words: NveTables.Text.words, defaults: NveTables.Text.defaults) { r in
            TestWidgetSceneBuilder.setStr(&r, NveTables.Text.text, span: btnSpan)
        }

        // 2. Unannotated white foreground text MUST stay `.fixed(white)`, NEVER `.system(.surfaceBase)`.
        let rawWhite = b.addChild(to: b.rootNode)
        b.setRow(node: rawWhite, key: NveTables.Typography.key, words: NveTables.Typography.words, defaults: NveTables.Typography.defaults) { r in
            TestWidgetSceneBuilder.setField(&r, NveTables.Typography.color, raw: Rgba(r: 255, g: 255, b: 255, a: 255).packed)
        }
        let rwSpan = b.internText("White")
        b.setRow(node: rawWhite, key: NveTables.Text.key, words: NveTables.Text.words, defaults: NveTables.Text.defaults) { r in
            TestWidgetSceneBuilder.setStr(&r, NveTables.Text.text, span: rwSpan)
        }

        // 3. `Display::Contents` fragment splicing its child directly into parent row.
        let frag = b.addChild(to: b.rootNode)
        b.setRow(node: frag, key: NveTables.Layout.key, words: NveTables.Layout.words, defaults: NveTables.Layout.defaults) { r in
            TestWidgetSceneBuilder.setField(&r, NveTables.Layout.display, raw: NveDisplay.contents.rawValue)
        }
        let spliced = b.addChild(to: frag)
        let splicedSpan = b.internText("Spliced")
        b.setRow(node: spliced, key: NveTables.Text.key, words: NveTables.Text.words, defaults: NveTables.Text.defaults) { r in
            TestWidgetSceneBuilder.setStr(&r, NveTables.Text.text, span: splicedSpan)
        }

        // 4. `Spacer(flex_grow: 1, flex_basis: 12)` preserves `minLength = 12`.
        let spacer = b.addChild(to: b.rootNode)
        b.setRow(node: spacer, key: NveTables.Layout.key, words: NveTables.Layout.words, defaults: NveTables.Layout.defaults) { r in
            TestWidgetSceneBuilder.setField(&r, NveTables.Layout.flexGrow, raw: Float(1).bitPattern)
            TestWidgetSceneBuilder.setField(&r, NveTables.Layout.flexBasis, raw: TestWidgetSceneBuilder.encodePoints(12))
        }

        // 5. Vertical `Separator` (`width = 1`, no explicit `Accessibility.orientation`; `role` is `.plusOne`).
        let sep = b.addChild(to: b.rootNode)
        b.setRow(node: sep, key: NveTables.Accessibility.key, words: NveTables.Accessibility.words, defaults: NveTables.Accessibility.defaults) { r in
            TestWidgetSceneBuilder.setField(&r, NveTables.Accessibility.role, raw: NveAriaRole.separator.rawValue + 1)
        }
        b.setRow(node: sep, key: NveTables.Layout.key, words: NveTables.Layout.words, defaults: NveTables.Layout.defaults) { r in
            TestWidgetSceneBuilder.setField(&r, NveTables.Layout.width, raw: TestWidgetSceneBuilder.encodePoints(1))
        }

        // 6. `Visibility::Hidden` sets `opacity = 0`.
        let hidden = b.addChild(to: b.rootNode)
        b.setRow(node: hidden, key: NveTables.Visual.key, words: NveTables.Visual.words, defaults: NveTables.Visual.defaults) { r in
            TestWidgetSceneBuilder.setField(&r, NveTables.Visual.visibility, raw: NveVisibility.hidden.rawValue)
        }
        let hidSpan = b.internText("Hidden")
        b.setRow(node: hidden, key: NveTables.Text.key, words: NveTables.Text.words, defaults: NveTables.Text.defaults) { r in
            TestWidgetSceneBuilder.setStr(&r, NveTables.Text.text, span: hidSpan)
        }

        // 7. Typed `WidgetActionCodec` round-trip (`.nveCodec` vs `.rpcCbor`, rejecting unknown raw values).
        XCTAssertNil(NveWidgetsTables.Values.WidgetActionCodec(rawValue: 99))
        let actionNode = b.addChild(to: b.rootNode)
        let actSpan = b.internText("TypedCodec")
        b.setRow(node: actionNode, key: NveTables.Text.key, words: NveTables.Text.words, defaults: NveTables.Text.defaults) { r in
            TestWidgetSceneBuilder.setStr(&r, NveTables.Text.text, span: actSpan)
        }
        b.setRow(node: actionNode, key: NveWidgetsTables.WidgetAction.key, words: NveWidgetsTables.WidgetAction.words, defaults: NveWidgetsTables.WidgetAction.defaults) { r in
            TestWidgetSceneBuilder.setU64(&r, NveWidgetsTables.WidgetAction.actionId, value: 1)
            TestWidgetSceneBuilder.setU64(&r, NveWidgetsTables.WidgetAction.actionSchemaHash, value: 2)
            TestWidgetSceneBuilder.setField(&r, NveWidgetsTables.WidgetAction.codec, raw: NveWidgetsTables.Values.WidgetActionCodec.rpcCbor.rawValue)
        }

        let scene = try b.withSceneReader { reader, resources in
            lowerer.lower(reader: reader, family: .systemMedium, resources: resources)
        }
        guard case let .hStack(_, _, kids, _, _) = scene.root else {
            XCTFail("expected .hStack, got \(scene.root)")
            return
        }
        XCTAssertEqual(kids.count, 7)
        if case let .text(s, ts, _) = kids[0] {
            XCTAssertEqual(s, "Primary")
            XCTAssertEqual(ts.color, .system(.onAccent))
        } else { XCTFail("expected Primary text at 0, got \(kids[0])") }
        if case let .text(s, ts, _) = kids[1] {
            XCTAssertEqual(s, "White")
            XCTAssertEqual(ts.color, .fixed(Rgba(r: 255, g: 255, b: 255, a: 255)))
        } else { XCTFail("expected White text at 1, got \(kids[1])") }
        if case let .text(s, _, _) = kids[2] {
            XCTAssertEqual(s, "Spliced")
        } else { XCTFail("expected Spliced text at 2, got \(kids[2])") }
        if case let .spacer(minLen) = kids[3] {
            XCTAssertEqual(minLen, 12)
        } else { XCTFail("expected Spacer(12) at 3, got \(kids[3])") }
        if case let .separator(_, thickness, vertical, _) = kids[4] {
            XCTAssertTrue(vertical)
            XCTAssertEqual(thickness, 1, accuracy: 1e-4)
        } else { XCTFail("expected vertical separator at 4, got \(kids[4])") }
        if case let .text(_, _, style) = kids[5] {
            XCTAssertEqual(style.opacity, 0, accuracy: 1e-5)
        } else { XCTFail("expected hidden text at 5, got \(kids[5])") }
        if case let .text(_, _, style) = kids[6] {
            XCTAssertEqual(style.action?.codec, .rpcCbor)
        } else { XCTFail("expected text with typed rpcCbor action at 6, got \(kids[6])") }
    }

    func testAllFivePrimitiveLeavesAndInlineRasterAndDataUriRejection() throws {
        let b = TestWidgetSceneBuilder()
        // 1. SVG
        let svgNode = b.addChild(to: b.rootNode)
        let svgRes = b.addSampleSvgResource()
        b.setRow(node: svgNode, key: NveSvgTables.Svg.key, words: NveSvgTables.Svg.words, defaults: NveSvgTables.Svg.defaults) { r in
            TestWidgetSceneBuilder.setField(&r, NveSvgTables.Svg.picture, raw: svgRes)
        }
        // 2. Gauge
        let gaugeNode = b.addChild(to: b.rootNode)
        let gLabel = b.internText("Battery")
        let gVal = b.internText("75%")
        b.setRow(node: gaugeNode, key: NveGaugeTables.Gauge.key, words: NveGaugeTables.Gauge.words, defaults: NveGaugeTables.Gauge.defaults) { r in
            TestWidgetSceneBuilder.setField(&r, NveGaugeTables.Gauge.value, raw: Float(0.75).bitPattern)
            TestWidgetSceneBuilder.setStr(&r, NveGaugeTables.Gauge.label, span: gLabel)
            TestWidgetSceneBuilder.setStr(&r, NveGaugeTables.Gauge.valueText, span: gVal)
        }
        // 3. Progress
        let progNode = b.addChild(to: b.rootNode)
        b.setRow(node: progNode, key: NveProgressTables.Progress.key, words: NveProgressTables.Progress.words, defaults: NveProgressTables.Progress.defaults) { r in
            TestWidgetSceneBuilder.setField(&r, NveProgressTables.Progress.value, raw: Float(40).bitPattern)
            TestWidgetSceneBuilder.setField(&r, NveProgressTables.Progress.total, raw: Float(100).bitPattern)
        }
        // 4. DateText
        let dateNode = b.addChild(to: b.rootNode)
        let fbSpan = b.internText("0:00")
        b.setRow(node: dateNode, key: NveDateTextTables.DateText.key, words: NveDateTextTables.DateText.words, defaults: NveDateTextTables.DateText.defaults) { r in
            TestWidgetSceneBuilder.setI64(&r, NveDateTextTables.DateText.startEpochS, value: 1_700_000_000)
            TestWidgetSceneBuilder.setI64(&r, NveDateTextTables.DateText.targetEpochS, value: 1_700_000_300)
            TestWidgetSceneBuilder.setField(&r, NveDateTextTables.DateText.mode, raw: NveDateTextTables.Values.DateTextMode.boundedCountdown.rawValue)
            TestWidgetSceneBuilder.setStr(&r, NveDateTextTables.DateText.fallback, span: fbSpan)
        }
        // 5. Image with URL (accepted), inline bytes (rejected), and `data:` URI (rejected).
        let imgOk = b.addChild(to: b.rootNode)
        let urlRes = b.addImageUrlResource("/tmp/sample.png")
        b.setRow(node: imgOk, key: NveImageTables.Image.key, words: NveImageTables.Image.words, defaults: NveImageTables.Image.defaults) { r in
            TestWidgetSceneBuilder.setField(&r, NveImageTables.Image.src, raw: urlRes)
        }
        let imgBad = b.addChild(to: b.rootNode)
        let badRes = b.addInlineRasterImageResource([0x89, 0x50, 0x4E, 0x47])
        b.setRow(node: imgBad, key: NveImageTables.Image.key, words: NveImageTables.Image.words, defaults: NveImageTables.Image.defaults) { r in
            TestWidgetSceneBuilder.setField(&r, NveImageTables.Image.src, raw: badRes)
        }
        let imgDataUri = b.addChild(to: b.rootNode)
        let dataRes = b.addImageUrlResource("DATA:image/png;base64,iVBORw0KGgo=")
        b.setRow(node: imgDataUri, key: NveImageTables.Image.key, words: NveImageTables.Image.words, defaults: NveImageTables.Image.defaults) { r in
            TestWidgetSceneBuilder.setField(&r, NveImageTables.Image.src, raw: dataRes)
        }

        let scene = try b.withSceneReader { reader, resources in
            lowerer.lower(reader: reader, family: .systemLarge, resources: resources)
        }
        guard case let .vStack(_, _, kids, _, _) = scene.root else {
            XCTFail("expected .vStack, got \(scene.root)")
            return
        }
        XCTAssertEqual(kids.count, 5)
        if case .leaf(.svg, _) = kids[0] {} else { XCTFail("expected svg at 0") }
        if case .leaf(.gauge(let m, _), _) = kids[1] {
            XCTAssertEqual(m.normalizedFraction, 0.75, accuracy: 1e-5)
        } else { XCTFail("expected gauge at 1") }
        if case .leaf(.progress(let m, _), _) = kids[2] {
            XCTAssertEqual(m.safeDeterminateValues.value, 40, accuracy: 1e-5)
        } else { XCTFail("expected progress at 2") }
        if case .leaf(.dateText(let m, _), _) = kids[3] {
            XCTAssertEqual(m.mode, .boundedCountdown)
        } else { XCTFail("expected dateText at 3") }
        if case .image(let im, _) = kids[4] {
            XCTAssertEqual(im.sourceUrl, "/tmp/sample.png")
        } else { XCTFail("expected url image at 4") }
    }
}
