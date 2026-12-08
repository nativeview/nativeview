import AppKit
import NativeViewAdaptivePaintApple
import NativeViewHost
import ShowcaseKit
import SwiftUI
import XCTest

final class AdaptivePaintShowcaseTests: XCTestCase {
    func testAdaptivePaintSchemaMetadataAndRowRoundTrip() {
        XCTAssertEqual(NvAdaptivePaintTables.all.count, 1)
        XCTAssertEqual(NvAdaptivePaintTables.all[0].name, "nv.adaptive_paint")
        XCTAssertEqual(NvAdaptivePaintTables.AdaptivePaint.words, 4)
        XCTAssertFalse(NvAdaptivePaintTables.AdaptivePaint.dense)
        XCTAssertEqual(NvAdaptivePaintTables.AdaptivePaint.defaults, [0, 0, 0, 0])
        XCTAssertEqual(NvAdaptivePaintTables.Values.SystemColor.allCases.count, 17)
        XCTAssertEqual(NvAdaptivePaintTables.Values.SemanticTone.allCases.count, 6)

        let darkBg = Rgba(r: 24, g: 24, b: 27, a: 255)
        let darkFg = Rgba(r: 248, g: 250, b: 252, a: 255)
        let darkBorder = Rgba(r: 63, g: 63, b: 70, a: 255)

        let row = AdaptivePaintRow(
            bgSystem: .surfaceElevated,
            fgSystem: .labelPrimary,
            borderSystem: .borderStrong,
            bgTone: .emphasis,
            fgTone: .accent,
            darkBg: darkBg,
            darkFg: darkFg,
            darkBorder: darkBorder
        )

        XCTAssertEqual(row.words.count, NvAdaptivePaintTables.AdaptivePaint.words)
        XCTAssertEqual(row.bgSystem, .surfaceElevated)
        XCTAssertEqual(row.fgSystem, .labelPrimary)
        XCTAssertEqual(row.borderSystem, .borderStrong)
        XCTAssertEqual(row.bgTone, .emphasis)
        XCTAssertEqual(row.fgTone, .accent)
        XCTAssertEqual(row.darkBg, darkBg)
        XCTAssertEqual(row.darkFg, darkFg)
        XCTAssertEqual(row.darkBorder, darkBorder)

        let emptyRow = AdaptivePaintRow()
        XCTAssertEqual(emptyRow.words, NvAdaptivePaintTables.AdaptivePaint.defaults)
        XCTAssertNil(emptyRow.darkBg)
        XCTAssertNil(emptyRow.darkFg)
        XCTAssertNil(emptyRow.darkBorder)
    }

    func testAllSystemColorsResolveAndAdaptAcrossAppearances() throws {
        XCTAssertNil(AdaptivePaintResolver.resolveSystemColor(.none_, appearance: .light))
        XCTAssertNil(AdaptivePaintResolver.resolveSystemColor(.none_, appearance: .dark))

        for role in ShowcaseModel.activeSystemRoles {
            let light = try XCTUnwrap(
                AdaptivePaintResolver.resolveSystemColor(role, appearance: .light),
                "\(role) must resolve in Light (.aqua)"
            )
            let dark = try XCTUnwrap(
                AdaptivePaintResolver.resolveSystemColor(role, appearance: .dark),
                "\(role) must resolve in Dark (.darkAqua)"
            )
            XCTAssertGreaterThan(light.a, 0, "\(role) light alpha must be non-zero")
            XCTAssertGreaterThan(dark.a, 0, "\(role) dark alpha must be non-zero")
        }

        // Semantic surfaces and labels must exhibit measurable RGB divergence between Light & Dark.
        let adaptiveRoles: [NvSystemColor] = [
            .surfaceCanvas,
            .surfaceBase,
            .surfaceElevated,
            .surfaceSubtle,
            .labelPrimary,
            .labelSecondary,
            .labelTertiary,
            .borderSubtle,
            .borderStrong,
        ]
        for role in adaptiveRoles {
            let light = try XCTUnwrap(AdaptivePaintResolver.resolveSystemColor(role, appearance: .light))
            let dark = try XCTUnwrap(AdaptivePaintResolver.resolveSystemColor(role, appearance: .dark))
            let distance = AdaptivePaintResolver.rgbDistance(light, dark)
            XCTAssertGreaterThan(
                distance,
                40,
                "\(role) must measurably diverge between Light (\(light)) and Dark (\(dark)); delta=\(distance)"
            )
        }

        // Verify expected luminance polarity: surfaceBase brighter in Light, labelPrimary darker in Light.
        let lightSurface = try XCTUnwrap(AdaptivePaintResolver.resolveSystemColor(.surfaceBase, appearance: .light))
        let darkSurface = try XCTUnwrap(AdaptivePaintResolver.resolveSystemColor(.surfaceBase, appearance: .dark))
        XCTAssertGreaterThan(
            Int(lightSurface.r) + Int(lightSurface.g) + Int(lightSurface.b),
            Int(darkSurface.r) + Int(darkSurface.g) + Int(darkSurface.b)
        )

        let lightLabel = try XCTUnwrap(AdaptivePaintResolver.resolveSystemColor(.labelPrimary, appearance: .light))
        let darkLabel = try XCTUnwrap(AdaptivePaintResolver.resolveSystemColor(.labelPrimary, appearance: .dark))
        XCTAssertLessThan(
            Int(lightLabel.r) + Int(lightLabel.g) + Int(lightLabel.b),
            Int(darkLabel.r) + Int(darkLabel.g) + Int(darkLabel.b)
        )
    }

    @MainActor
    func testThreeTierPrecedenceAndModelTransitions() throws {
        let lightFallback = Rgba(r: 250, g: 240, b: 230, a: 255)
        let darkOverride = Rgba(r: 16, g: 24, b: 48, a: 255)

        // Tier 1: SystemColor overrides both explicit dark pair and light fallback.
        let tier1Light = AdaptivePaintResolver.resolveChannel(
            systemRole: .surfaceBase,
            darkOverride: darkOverride,
            lightFallback: lightFallback,
            appearance: .light
        )
        let tier1Dark = AdaptivePaintResolver.resolveChannel(
            systemRole: .surfaceBase,
            darkOverride: darkOverride,
            lightFallback: lightFallback,
            appearance: .dark
        )
        XCTAssertEqual(tier1Light.tier, .systemColor)
        XCTAssertEqual(tier1Dark.tier, .systemColor)
        XCTAssertEqual(tier1Light.rgba, AdaptivePaintResolver.resolveSystemColor(.surfaceBase, appearance: .light))
        XCTAssertEqual(tier1Dark.rgba, AdaptivePaintResolver.resolveSystemColor(.surfaceBase, appearance: .dark))
        XCTAssertNotEqual(tier1Dark.rgba, darkOverride)
        XCTAssertNotEqual(tier1Light.rgba, lightFallback)

        // Tier 2: Explicit Light/Dark pair switches exactly between lightFallback and darkOverride.
        let tier2Light = AdaptivePaintResolver.resolveChannel(
            systemRole: .none_,
            darkOverride: darkOverride,
            lightFallback: lightFallback,
            appearance: .light
        )
        let tier2Dark = AdaptivePaintResolver.resolveChannel(
            systemRole: .none_,
            darkOverride: darkOverride,
            lightFallback: lightFallback,
            appearance: .dark
        )
        XCTAssertEqual(tier2Light.tier, .explicitPair)
        XCTAssertEqual(tier2Dark.tier, .explicitPair)
        XCTAssertEqual(tier2Light.rgba, lightFallback)
        XCTAssertEqual(tier2Dark.rgba, darkOverride)

        // Tier 3: Fixed RGBA stays byte-identical across Light and Dark.
        let tier3Light = AdaptivePaintResolver.resolveChannel(
            systemRole: .none_,
            darkOverride: nil,
            lightFallback: lightFallback,
            appearance: .light
        )
        let tier3Dark = AdaptivePaintResolver.resolveChannel(
            systemRole: .none_,
            darkOverride: nil,
            lightFallback: lightFallback,
            appearance: .dark
        )
        XCTAssertEqual(tier3Light.tier, .fixedRgba)
        XCTAssertEqual(tier3Dark.tier, .fixedRgba)
        XCTAssertEqual(tier3Light.rgba, lightFallback)
        XCTAssertEqual(tier3Dark.rgba, lightFallback)

        // ShowcaseModel interactive transitions & gallery swatches.
        let model = ShowcaseModel()
        XCTAssertEqual(model.swatches.count, 16)
        XCTAssertEqual(model.resolvedSurface.background.tier, .systemColor)

        model.tierMode = .explicitPair
        model.bgTone = .good
        model.appearance = .light
        XCTAssertEqual(model.resolvedSurface.background.rgba, model.lightBg)
        XCTAssertEqual(model.resolvedSurface.bgTone, .good)

        model.appearance = .dark
        XCTAssertEqual(model.resolvedSurface.background.rgba, model.darkBg)

        model.tierMode = .fixedRgba
        XCTAssertEqual(model.encodedRow.words, NvAdaptivePaintTables.AdaptivePaint.defaults)
        XCTAssertEqual(model.resolvedSurface.background.rgba, model.lightBg)
        model.appearance = .light
        XCTAssertEqual(model.resolvedSurface.background.rgba, model.lightBg)

        // Clicking a swatch jumps back to Tier 1 and targets the right channel.
        model.selectSwatch(.danger)
        XCTAssertEqual(model.tierMode, .systemColor)
        XCTAssertEqual(model.bgSystemRole, .danger)
        XCTAssertEqual(model.resolvedSurface.background.systemRole, .danger)

        model.selectSwatch(.labelSecondary)
        XCTAssertEqual(model.fgSystemRole, .labelSecondary)

        model.selectSwatch(.borderStrong)
        XCTAssertEqual(model.borderSystemRole, .borderStrong)
    }

    @MainActor
    func testLiveAppKitHostingViewRendersStage() {
        let model = ShowcaseModel()
        let host = NSHostingView(rootView: StageView(model: model))
        host.appearance = ShowcaseAppearance.light.nsAppearance
        host.frame = NSRect(x: 0, y: 0, width: 860, height: 620)
        host.layoutSubtreeIfNeeded()
        XCTAssertGreaterThanOrEqual(host.fittingSize.width, 820)
        XCTAssertGreaterThanOrEqual(host.fittingSize.height, 580)

        model.appearance = .dark
        host.appearance = ShowcaseAppearance.dark.nsAppearance
        host.rootView = StageView(model: model)
        host.layoutSubtreeIfNeeded()
        XCTAssertGreaterThanOrEqual(host.fittingSize.width, 820)
        XCTAssertGreaterThanOrEqual(host.fittingSize.height, 580)
    }
}
