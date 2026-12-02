import CNveAbi
import Foundation
import NveDateTextApple
import NveGaugeApple
import NveHost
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

        // systemSmall & all accessory families hoist first Link to root `.widgetURL` and strip inner `.link`.
        for family in [NveWidgetFamily.systemSmall, .accessoryCircular, .accessoryRectangular, .accessoryInline] {
            let scene = try b.withSceneReader { reader, resources in
                lowerer.lower(reader: reader, family: family, resources: resources)
            }
            XCTAssertEqual(scene.widgetURL?.absoluteString, "nve://todos/42", "family \(family)")
            if case .link = scene.root {
                XCTFail("inner .link must be stripped on \(family)")
            }
        }

        // systemMedium preserves inner `.link` and does not hoist to `.widgetURL`.
        let medium = try b.withSceneReader { reader, resources in
            lowerer.lower(reader: reader, family: .systemMedium, resources: resources)
        }
        XCTAssertNil(medium.widgetURL)
        guard case let .link(url, child, _) = medium.root else {
            XCTFail("expected .link on systemMedium, got \(medium.root)")
            return
        }
        XCTAssertEqual(url.absoluteString, "nve://todos/42")
        if case let .text(s, _, _) = child {
            XCTAssertEqual(s, "Open Todo")
        } else {
            XCTFail("expected .text child inside .link")
        }
    }

    func testAccessoryInlineExtractsFirstIconAndText() throws {
        let b = TestWidgetSceneBuilder()
        let row = b.addChild(to: b.rootNode)
        let iconNode = b.addChild(to: row)
        let svgRes = b.addSampleSvgResource()
        b.setRow(node: iconNode, key: NveModuleTables.Svg.key, words: NveModuleTables.Svg.words, defaults: NveModuleTables.Svg.defaults) { r in
            TestWidgetSceneBuilder.setField(&r, NveModuleTables.Svg.picture, raw: svgRes)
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
            b.setRow(node: toggleNode, key: NveModuleTables.Toggle.key, words: NveModuleTables.Toggle.words, defaults: NveModuleTables.Toggle.defaults) { r in
                TestWidgetSceneBuilder.setField(&r, NveModuleTables.Toggle.checked, raw: initialChecked ? 1 : 0)
                TestWidgetSceneBuilder.setField(&r, NveModuleTables.Toggle.disabled, raw: 0)
                TestWidgetSceneBuilder.setStr(&r, NveModuleTables.Toggle.label, span: labelSpan)
            }
            let payloadRes = b.addActionPayloadResource([0xAA, 0xBB, 0xCC])
            b.setRow(node: toggleNode, key: NveModuleTables.WidgetAction.key, words: NveModuleTables.WidgetAction.words, defaults: NveModuleTables.WidgetAction.defaults) { r in
                TestWidgetSceneBuilder.setU64(&r, NveModuleTables.WidgetAction.actionId, value: 0x1234_5678)
                TestWidgetSceneBuilder.setU64(&r, NveModuleTables.WidgetAction.actionSchemaHash, value: 0x9ABC_DEF0)
                TestWidgetSceneBuilder.setField(&r, NveModuleTables.WidgetAction.actionFlags, raw: NveWidgetActionFlags.takesToggleBool)
                TestWidgetSceneBuilder.setField(&r, NveModuleTables.WidgetAction.payload, raw: payloadRes)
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
            guard case let .leaf(.toggle(model, action, _), _) = scene.root else {
                XCTFail("expected .leaf(.toggle), got \(scene.root)")
                return
            }
            XCTAssertEqual(model.checked, initialChecked)
            XCTAssertEqual(model.label, "Ship Slice 3B")
            let act = try XCTUnwrap(action)
            XCTAssertEqual(act.actionId, 0x1234_5678)
            XCTAssertEqual(act.schemaHash, 0x9ABC_DEF0)
            XCTAssertEqual(act.toggleTargetValue, !initialChecked)
            XCTAssertEqual(Data(base64Encoded: act.payloadB64), Data([0xAA, 0xBB, 0xCC]))
        }
    }

    func testPureZStackVsMixedCornerBadgeOverlay() throws {
        // Case A: Pure ZStack (child 0 = flow base, children 1..N = Position::Absolute).
        let zBuilder = TestWidgetSceneBuilder()
        let baseNode = zBuilder.addChild(to: zBuilder.rootNode)
        let baseSpan = zBuilder.internText("Background")
        zBuilder.setRow(node: baseNode, key: NveTables.Text.key, words: NveTables.Text.words, defaults: NveTables.Text.defaults) { r in
            TestWidgetSceneBuilder.setStr(&r, NveTables.Text.text, span: baseSpan)
        }
        let absLayer = zBuilder.addChild(to: zBuilder.rootNode)
        let absSpan = zBuilder.internText("Foreground")
        zBuilder.setRow(node: absLayer, key: NveTables.Text.key, words: NveTables.Text.words, defaults: NveTables.Text.defaults) { r in
            TestWidgetSceneBuilder.setStr(&r, NveTables.Text.text, span: absSpan)
        }
        zBuilder.setRow(node: absLayer, key: NveTables.Layout.key, words: NveTables.Layout.words, defaults: NveTables.Layout.defaults) { r in
            TestWidgetSceneBuilder.setField(&r, NveTables.Layout.position, raw: NvePosition.absolute.rawValue)
        }

        let zScene = try zBuilder.withSceneReader { reader, resources in
            lowerer.lower(reader: reader, family: .systemMedium, resources: resources)
        }
        guard case let .zStack(_, children, _) = zScene.root else {
            XCTFail("expected pure .zStack, got \(zScene.root)")
            return
        }
        XCTAssertEqual(children.count, 2)

        // Case B: Mixed flow (2+ flow children) + Position::Absolute corner badges -> `.overlay(alignment:)`.
        let mixBuilder = TestWidgetSceneBuilder()
        let flow1 = mixBuilder.addChild(to: mixBuilder.rootNode)
        let f1Span = mixBuilder.internText("Title")
        mixBuilder.setRow(node: flow1, key: NveTables.Text.key, words: NveTables.Text.words, defaults: NveTables.Text.defaults) { r in
            TestWidgetSceneBuilder.setStr(&r, NveTables.Text.text, span: f1Span)
        }
        let flow2 = mixBuilder.addChild(to: mixBuilder.rootNode)
        let f2Span = mixBuilder.internText("Subtitle")
        mixBuilder.setRow(node: flow2, key: NveTables.Text.key, words: NveTables.Text.words, defaults: NveTables.Text.defaults) { r in
            TestWidgetSceneBuilder.setStr(&r, NveTables.Text.text, span: f2Span)
        }
        let badge = mixBuilder.addChild(to: mixBuilder.rootNode)
        let badgeSpan = mixBuilder.internText("NEW")
        mixBuilder.setRow(node: badge, key: NveTables.Text.key, words: NveTables.Text.words, defaults: NveTables.Text.defaults) { r in
            TestWidgetSceneBuilder.setStr(&r, NveTables.Text.text, span: badgeSpan)
        }
        mixBuilder.setRow(node: badge, key: NveTables.Layout.key, words: NveTables.Layout.words, defaults: NveTables.Layout.defaults) { r in
            TestWidgetSceneBuilder.setField(&r, NveTables.Layout.position, raw: NvePosition.absolute.rawValue)
            TestWidgetSceneBuilder.setField(&r, NveTables.Layout.insetTop, raw: TestWidgetSceneBuilder.encodePoints(4))
            TestWidgetSceneBuilder.setField(&r, NveTables.Layout.insetRight, raw: TestWidgetSceneBuilder.encodePoints(4))
        }

        let mixScene = try mixBuilder.withSceneReader { reader, resources in
            lowerer.lower(reader: reader, family: .systemMedium, resources: resources)
        }
        guard case let .overlay(base, overlays, _) = mixScene.root else {
            XCTFail("expected .overlay for mixed flow + corner badge, got \(mixScene.root)")
            return
        }
        if case let .vStack(_, _, flowKids, _) = base {
            XCTAssertEqual(flowKids.count, 2)
        } else {
            XCTFail("expected .vStack base inside .overlay, got \(base)")
        }
        XCTAssertEqual(overlays.count, 1)
        XCTAssertEqual(overlays[0].alignment, .topTrailing)
    }

    func testRootCardHoistingWrapperElisionAndWidgetStyleFlags() throws {
        let b = TestWidgetSceneBuilder()
        // Root Card with adaptive background + padding + corner radius.
        b.setRow(node: b.rootNode, key: NveTables.Visual.key, words: NveTables.Visual.words, defaults: NveTables.Visual.defaults) { r in
            TestWidgetSceneBuilder.setField(&r, NveTables.Visual.background, raw: Rgba(r: 250, g: 250, b: 252, a: 255).packed)
            TestWidgetSceneBuilder.setField(&r, NveTables.Visual.borderRadius, raw: Float(16).bitPattern)
        }
        b.setRow(node: b.rootNode, key: NveTables.AdaptivePaint.key, words: NveTables.AdaptivePaint.words, defaults: NveTables.AdaptivePaint.defaults) { r in
            TestWidgetSceneBuilder.setField(&r, NveTables.AdaptivePaint.bgSystem, raw: NveSystemColor.surfaceElevated.rawValue)
        }
        b.setRow(node: b.rootNode, key: NveTables.Layout.key, words: NveTables.Layout.words, defaults: NveTables.Layout.defaults) { r in
            TestWidgetSceneBuilder.setField(&r, NveTables.Layout.paddingTop, raw: TestWidgetSceneBuilder.encodePoints(12))
            TestWidgetSceneBuilder.setField(&r, NveTables.Layout.paddingLeft, raw: TestWidgetSceneBuilder.encodePoints(12))
            TestWidgetSceneBuilder.setField(&r, NveTables.Layout.paddingBottom, raw: TestWidgetSceneBuilder.encodePoints(12))
            TestWidgetSceneBuilder.setField(&r, NveTables.Layout.paddingRight, raw: TestWidgetSceneBuilder.encodePoints(12))
        }

        // Redundant single-child transparent wrapper -> MUST be elided!
        let redundantWrapper = b.addChild(to: b.rootNode)
        let styledBox = b.addChild(to: redundantWrapper)
        b.setRow(node: styledBox, key: NveModuleTables.WidgetStyle.key, words: NveModuleTables.WidgetStyle.words, defaults: NveModuleTables.WidgetStyle.defaults) { r in
            let flags = NveWidgetStyleFlags.accentable
                | NveWidgetStyleFlags.privacySensitive
                | NveWidgetStyleFlags.containerRelativeShape
            TestWidgetSceneBuilder.setField(&r, NveModuleTables.WidgetStyle.styleFlags, raw: flags)
            TestWidgetSceneBuilder.setField(&r, NveModuleTables.WidgetStyle.imageAccentMode, raw: NveImageAccentMode.accentedDesaturated.rawValue)
        }
        let leafText = b.addChild(to: styledBox)
        let span = b.internText("Secret Balance")
        b.setRow(node: leafText, key: NveTables.Text.key, words: NveTables.Text.words, defaults: NveTables.Text.defaults) { r in
            TestWidgetSceneBuilder.setStr(&r, NveTables.Text.text, span: span)
        }

        let scene = try b.withSceneReader { reader, resources in
            lowerer.lower(reader: reader, family: .systemMedium, resources: resources)
        }
        // Root Card hoisted to `scene.rootBackground`.
        let rootBg = try XCTUnwrap(scene.rootBackground)
        XCTAssertEqual(rootBg.background, .system(.surfaceElevated))
        XCTAssertEqual(rootBg.padding, NveWidgetEdgeInsets(top: 12, leading: 12, bottom: 12, trailing: 12))
        XCTAssertEqual(rootBg.cornerRadius, 16)

        // Inner root node has background & padding stripped, and redundant wrapper was elided directly to `styledBox`.
        guard case let .vStack(_, _, rootKids, rootStyle) = scene.root else {
            XCTFail("expected .vStack root, got \(scene.root)")
            return
        }
        XCTAssertNil(rootStyle.background)
        XCTAssertTrue(rootStyle.padding.isZero)
        XCTAssertEqual(rootKids.count, 1)

        // `styledBox` was NOT elided because it carries `nve.widget.style` flags.
        guard case let .vStack(_, _, innerKids, innerStyle) = rootKids[0] else {
            XCTFail("expected preserved styled wrapper, got \(rootKids[0])")
            return
        }
        XCTAssertTrue(innerStyle.accentable)
        XCTAssertTrue(innerStyle.privacySensitive)
        XCTAssertTrue(innerStyle.containerRelativeShape)
        XCTAssertEqual(innerStyle.imageAccentMode, .accentedDesaturated)
        XCTAssertEqual(innerKids.count, 1)
    }

    func testAllFivePrimitiveLeavesAndInlineRasterRejection() throws {
        let b = TestWidgetSceneBuilder()
        // 1. SVG
        let svgNode = b.addChild(to: b.rootNode)
        let svgRes = b.addSampleSvgResource()
        b.setRow(node: svgNode, key: NveModuleTables.Svg.key, words: NveModuleTables.Svg.words, defaults: NveModuleTables.Svg.defaults) { r in
            TestWidgetSceneBuilder.setField(&r, NveModuleTables.Svg.picture, raw: svgRes)
        }
        // 2. Gauge
        let gaugeNode = b.addChild(to: b.rootNode)
        let gLabel = b.internText("Battery")
        let gVal = b.internText("75%")
        b.setRow(node: gaugeNode, key: NveModuleTables.Gauge.key, words: NveModuleTables.Gauge.words, defaults: NveModuleTables.Gauge.defaults) { r in
            TestWidgetSceneBuilder.setField(&r, NveModuleTables.Gauge.value, raw: Float(0.75).bitPattern)
            TestWidgetSceneBuilder.setStr(&r, NveModuleTables.Gauge.label, span: gLabel)
            TestWidgetSceneBuilder.setStr(&r, NveModuleTables.Gauge.valueText, span: gVal)
        }
        // 3. Progress
        let progNode = b.addChild(to: b.rootNode)
        b.setRow(node: progNode, key: NveModuleTables.Progress.key, words: NveModuleTables.Progress.words, defaults: NveModuleTables.Progress.defaults) { r in
            TestWidgetSceneBuilder.setField(&r, NveModuleTables.Progress.value, raw: Float(40).bitPattern)
            TestWidgetSceneBuilder.setField(&r, NveModuleTables.Progress.total, raw: Float(100).bitPattern)
        }
        // 4. DateText
        let dateNode = b.addChild(to: b.rootNode)
        let fbSpan = b.internText("0:00")
        b.setRow(node: dateNode, key: NveModuleTables.DateText.key, words: NveModuleTables.DateText.words, defaults: NveModuleTables.DateText.defaults) { r in
            TestWidgetSceneBuilder.setI64(&r, NveModuleTables.DateText.startEpochS, value: 1_700_000_000)
            TestWidgetSceneBuilder.setI64(&r, NveModuleTables.DateText.targetEpochS, value: 1_700_000_300)
            TestWidgetSceneBuilder.setField(&r, NveModuleTables.DateText.mode, raw: NveDateTextMode.boundedCountdown.rawValue)
            TestWidgetSceneBuilder.setStr(&r, NveModuleTables.DateText.fallback, span: fbSpan)
        }
        // 5. Image with URL (accepted) and Image with inline bytes (rejected).
        let imgOk = b.addChild(to: b.rootNode)
        let urlRes = b.addImageUrlResource("/tmp/sample.png")
        b.setRow(node: imgOk, key: NveTables.Image.key, words: NveTables.Image.words, defaults: NveTables.Image.defaults) { r in
            TestWidgetSceneBuilder.setField(&r, NveTables.Image.src, raw: urlRes)
        }
        let imgBad = b.addChild(to: b.rootNode)
        let badRes = b.addInlineRasterImageResource([0x89, 0x50, 0x4E, 0x47])
        b.setRow(node: imgBad, key: NveTables.Image.key, words: NveTables.Image.words, defaults: NveTables.Image.defaults) { r in
            TestWidgetSceneBuilder.setField(&r, NveTables.Image.src, raw: badRes)
        }

        let scene = try b.withSceneReader { reader, resources in
            lowerer.lower(reader: reader, family: .systemLarge, resources: resources)
        }
        guard case let .vStack(_, _, kids, _) = scene.root else {
            XCTFail("expected .vStack, got \(scene.root)")
            return
        }
        // 5 valid children (svg, gauge, progress, dateText, url-image); inline-raster image rejected/dropped.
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
