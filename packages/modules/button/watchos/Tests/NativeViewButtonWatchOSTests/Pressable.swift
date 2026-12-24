import CNvAbi
import CoreGraphics
import Foundation
import NativeViewButtonApple
import NativeViewHost
import NativeViewWatchOS
import NativeViewWatchOSTestSupport
import SwiftUI
import XCTest
@testable import NativeViewButtonWatchOS

#if os(macOS)
import AppKit
import ApplicationServices
#endif

final class NativeViewPressableSwiftUITests: XCTestCase {
    private var d: NvSwiftUISceneDouble { NvSwiftUISceneDouble.shared }

    override func setUp() {
        super.setUp()
        NvSwiftUISceneDouble.shared.reset()
    }

    @MainActor
    func testDescriptorDecodePreservesChildrenChromeAndDerivesAccessibility() throws {
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 260, height: 140))
        let card = d.addNode(parent: root, rect: CGRect(x: 10, y: 10, width: 220, height: 48))
        let badge = d.addNode(parent: card, rect: CGRect(x: 16, y: 16, width: 32, height: 32))
        let childText = d.addNode(parent: card, rect: CGRect(x: 56, y: 20, width: 140, height: 24))
        let loadingPress = d.addNode(parent: root, rect: CGRect(x: 10, y: 72, width: 220, height: 44))
        d.setChildren(root, [card, loadingPress])
        d.setChildren(card, [badge, childText])

        d.edit(NvTables.Visual.key, words: NvTables.Visual.words, sparse: false, defaults: NvTables.Visual.defaults, root) {
            NvSwiftUISceneDouble.put(&$0, NvTables.Visual.background, Rgba.pack(255, 255, 255))
        }
        d.edit(NvTables.Visual.key, words: NvTables.Visual.words, sparse: false, defaults: NvTables.Visual.defaults, card) {
            NvSwiftUISceneDouble.put(&$0, NvTables.Visual.background, Rgba.pack(37, 99, 235))
            NvSwiftUISceneDouble.put(&$0, NvTables.Visual.borderRadius, Float(10).bitPattern)
        }
        d.edit(NvTables.Visual.key, words: NvTables.Visual.words, sparse: false, defaults: NvTables.Visual.defaults, badge) {
            NvSwiftUISceneDouble.put(&$0, NvTables.Visual.background, Rgba.pack(16, 185, 129))
        }
        let childSpan = d.intern("Open Details")
        d.edit(NvTables.Text.key, words: NvTables.Text.words, sparse: true, defaults: NvTables.Text.defaults, childText) {
            NvSwiftUISceneDouble.putStr(&$0, NvTables.Text.text, childSpan)
        }

        d.edit(
            NvButtonTables.Pressable.key, words: NvButtonTables.Pressable.words,
            sparse: true, defaults: NvButtonTables.Pressable.defaults, card, primary: true
        ) {
            NvSwiftUISceneDouble.put(&$0, NvButtonTables.Pressable.role, NvButtonRole.submit.rawValue)
        }
        d.edit(NvTables.Interaction.key, words: NvTables.Interaction.words, sparse: true, defaults: NvTables.Interaction.defaults, card) {
            $0[Int(NvTables.Interaction.eventsWord)] = InteractionEventId.press.eventBit
        }
        d.focusable.insert(card.raw)

        let loadingHint = d.intern("Submitting request")
        d.edit(
            NvButtonTables.Pressable.key, words: NvButtonTables.Pressable.words,
            sparse: true, defaults: NvButtonTables.Pressable.defaults, loadingPress, primary: true
        ) {
            NvSwiftUISceneDouble.put(&$0, NvButtonTables.Pressable.role, NvButtonRole.button.rawValue)
            NvSwiftUISceneDouble.put(&$0, NvButtonTables.Pressable.loading, UInt32(1))
        }
        d.edit(NvTables.Accessibility.key, words: NvTables.Accessibility.words, sparse: true, defaults: NvTables.Accessibility.defaults, loadingPress) {
            NvSwiftUISceneDouble.putStr(&$0, NvTables.Accessibility.hint, loadingHint)
        }
        d.focusable.insert(loadingPress.raw)

        let comp = NvPressableOverlayComponent()
        XCTAssertTrue(comp.mountsNativeOverlays)
        XCTAssertFalse(comp.paintsOwnChrome)
        XCTAssertFalse(comp.rendersChildrenInOverlay)
        XCTAssertFalse(comp.hasLeafMeasurer)

        let registry = NvSwiftUIComponentRegistry(overlays: [comp])
        let controller = try d.makeController(surfaceId: 90, components: registry)
        controller.store.sync()

        let pressables = controller.store.pressables()
        XCTAssertEqual(pressables.count, 2, "pressable with visual children must still mount its overlay")

        XCTAssertEqual(pressables[0].id, card)
        XCTAssertEqual(pressables[0].model.role, .submit)
        XCTAssertFalse(pressables[0].isDisabled)
        XCTAssertTrue(pressables[0].canActivate)
        XCTAssertTrue(pressables[0].isFocusable)
        XCTAssertTrue(pressables[0].listensPress)
        XCTAssertTrue(pressables[0].exposesButtonTrait)
        XCTAssertEqual(pressables[0].accessibilityLabel, "Open Details")
        XCTAssertNil(pressables[0].accessibilityValue)

        XCTAssertEqual(pressables[1].id, loadingPress)
        XCTAssertTrue(pressables[1].model.loading)
        XCTAssertTrue(pressables[1].isDisabled)
        XCTAssertFalse(pressables[1].canActivate)
        XCTAssertFalse(pressables[1].isFocusable, "loading pressable must not report focusable")
        XCTAssertEqual(pressables[1].accessibilityValue, "busy")
        XCTAssertEqual(pressables[1].accessibilityHint, "Submitting request")

        let a11yById = Dictionary(uniqueKeysWithValues: controller.store.accessibilityElements().map { ($0.id, $0) })
        XCTAssertEqual(a11yById[card]?.role, .button)
        XCTAssertEqual(a11yById[card]?.label, "Open Details")
        XCTAssertEqual(a11yById[loadingPress]?.role, .button)
        XCTAssertEqual(a11yById[loadingPress]?.value, "busy")
        XCTAssertEqual(a11yById[loadingPress]?.hint, "Submitting request")

        // Verify mounted overlay does NOT suppress canvas background or visual children rendering.
        let canvas = Canvas { ctx, _ in
            NvSceneRenderer.draw(store: controller.store, into: &ctx, skipOverlayIds: [card])
        }.frame(width: 260, height: 140)
        let renderer = ImageRenderer(content: canvas)
        renderer.scale = 1
        let cg = try XCTUnwrap(renderer.cgImage)

        let cardBgPx = nvPixelAt(cg, x: 180, y: 30)
        XCTAssertGreaterThan(cardBgPx.2, 200, "pressable background chrome must render even when overlay is mounted")
        XCTAssertLessThan(cardBgPx.0, 80)

        let badgePx = nvPixelAt(cg, x: 32, y: 32)
        XCTAssertGreaterThan(badgePx.1, 150, "visual child inside pressable must render unswallowed")
        XCTAssertLessThan(badgePx.0, 60)
    }

    @MainActor
    func testPressableWithOwnTextRendersTextEvenWhenOverlayMounted() throws {
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 240, height: 80))
        let press = d.addNode(parent: root, rect: CGRect(x: 10, y: 10, width: 200, height: 50))
        d.setChildren(root, [press])

        d.edit(NvTables.Visual.key, words: NvTables.Visual.words, sparse: false, defaults: NvTables.Visual.defaults, root) {
            NvSwiftUISceneDouble.put(&$0, NvTables.Visual.background, Rgba.pack(255, 255, 255))
        }
        d.edit(NvTables.Visual.key, words: NvTables.Visual.words, sparse: false, defaults: NvTables.Visual.defaults, press) {
            NvSwiftUISceneDouble.put(&$0, NvTables.Visual.background, Rgba.pack(30, 64, 175))
        }
        let ownText = d.intern("Tap Me")
        d.edit(NvTables.Text.key, words: NvTables.Text.words, sparse: true, defaults: NvTables.Text.defaults, press) {
            NvSwiftUISceneDouble.putStr(&$0, NvTables.Text.text, ownText)
        }
        d.edit(NvTables.Typography.key, words: NvTables.Typography.words, sparse: true, defaults: NvTables.Typography.defaults, press) {
            $0[0] |= NvTables.Typography.color.explicitMask | NvTables.Typography.fontSize.explicitMask | NvTables.Typography.fontWeight.explicitMask
            NvSwiftUISceneDouble.put(&$0, NvTables.Typography.color, Rgba.pack(254, 240, 138))
            NvSwiftUISceneDouble.put(&$0, NvTables.Typography.fontSize, Float(22).bitPattern)
            NvSwiftUISceneDouble.put(&$0, NvTables.Typography.fontWeight, UInt32(700))
        }
        d.edit(
            NvButtonTables.Pressable.key, words: NvButtonTables.Pressable.words,
            sparse: true, defaults: NvButtonTables.Pressable.defaults, press, primary: true
        ) {
            NvSwiftUISceneDouble.put(&$0, NvButtonTables.Pressable.role, NvButtonRole.button.rawValue)
        }
        d.focusable.insert(press.raw)

        let controller = try d.makeController(
            surfaceId: 94,
            components: NvSwiftUIComponentRegistry(overlays: [NvPressableOverlayComponent()])
        )
        controller.store.sync()

        let pressables = controller.store.pressables()
        XCTAssertEqual(pressables.count, 1)
        XCTAssertEqual(pressables[0].accessibilityLabel, "Tap Me")

        func countYellowTextPixels(skip: Set<NodeId>) throws -> Int {
            let canvas = Canvas { ctx, _ in
                NvSceneRenderer.draw(store: controller.store, into: &ctx, skipOverlayIds: skip)
            }.frame(width: 240, height: 80)
            let renderer = ImageRenderer(content: canvas)
            renderer.scale = 1
            let cg = try XCTUnwrap(renderer.cgImage)
            return nvCountPixels(cg, in: CGRect(x: 10, y: 10, width: 200, height: 50)) { red, green, blue, _ in
                red > 200 && green > 190 && blue < 170
            }
        }
        XCTAssertGreaterThan(
            try countYellowTextPixels(skip: [press]),
            15,
            "nv.pressable with own nv.text must render its text even when its overlay is mounted"
        )
        XCTAssertGreaterThan(
            try countYellowTextPixels(skip: []),
            15,
            "nv.pressable with own nv.text must render its text when overlay is not skipped"
        )
    }

    @MainActor
    func testLoadingPressablePreservesExplicitAccessibilityValue() throws {
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 260, height: 180))
        let explicitLoading = d.addNode(parent: root, rect: CGRect(x: 10, y: 10, width: 200, height: 40))
        let defaultLoading = d.addNode(parent: root, rect: CGRect(x: 10, y: 60, width: 200, height: 40))
        let emptyValueLoading = d.addNode(parent: root, rect: CGRect(x: 10, y: 110, width: 200, height: 40))
        d.setChildren(root, [explicitLoading, defaultLoading, emptyValueLoading])

        for n in [explicitLoading, defaultLoading, emptyValueLoading] {
            d.edit(
                NvButtonTables.Pressable.key, words: NvButtonTables.Pressable.words,
                sparse: true, defaults: NvButtonTables.Pressable.defaults, n, primary: true
            ) {
                NvSwiftUISceneDouble.put(&$0, NvButtonTables.Pressable.loading, UInt32(1))
            }
        }
        let val50 = d.intern("50%")
        let emptyVal = d.intern("")
        d.edit(NvTables.Accessibility.key, words: NvTables.Accessibility.words, sparse: true, defaults: NvTables.Accessibility.defaults, explicitLoading) {
            NvSwiftUISceneDouble.putStr(&$0, NvTables.Accessibility.valueText, val50)
        }
        d.edit(NvTables.Accessibility.key, words: NvTables.Accessibility.words, sparse: true, defaults: NvTables.Accessibility.defaults, emptyValueLoading) {
            NvSwiftUISceneDouble.putStr(&$0, NvTables.Accessibility.valueText, emptyVal)
        }

        let controller = try d.makeController(
            surfaceId: 95,
            components: NvSwiftUIComponentRegistry(overlays: [NvPressableOverlayComponent()])
        )
        controller.store.sync()

        let byId = Dictionary(uniqueKeysWithValues: controller.store.pressables().map { ($0.id, $0) })
        XCTAssertEqual(byId[explicitLoading]?.accessibilityValue, "50%")
        XCTAssertEqual(byId[defaultLoading]?.accessibilityValue, "busy")
        XCTAssertEqual(byId[emptyValueLoading]?.accessibilityValue, "busy")

        let a11yById = Dictionary(uniqueKeysWithValues: controller.store.accessibilityElements().map { ($0.id, $0) })
        XCTAssertEqual(
            a11yById[explicitLoading]?.value,
            "50%",
            "accessibilityInfo must not overwrite explicit nv.accessibility.value with \"busy\""
        )
        XCTAssertEqual(a11yById[defaultLoading]?.value, "busy")
        XCTAssertEqual(a11yById[emptyValueLoading]?.value, "busy")
    }

    @MainActor
    func testInheritedDisabledPointerEventsNoneAndNonButtonAriaRoleDeferral() throws {
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 300, height: 270))
        let disabledGroup = d.addNode(parent: root, rect: CGRect(x: 0, y: 0, width: 140, height: 100))
        let inheritedDisabled = d.addNode(parent: disabledGroup, rect: CGRect(x: 10, y: 5, width: 120, height: 40))
        let inheritedDisabledTab = d.addNode(parent: disabledGroup, rect: CGRect(x: 10, y: 50, width: 120, height: 40))
        let passthrough = d.addNode(parent: root, rect: CGRect(x: 10, y: 110, width: 120, height: 40))
        let tabTrigger = d.addNode(parent: root, rect: CGRect(x: 10, y: 160, width: 120, height: 40))
        let disabledTab = d.addNode(parent: root, rect: CGRect(x: 10, y: 210, width: 120, height: 40))
        d.setChildren(root, [disabledGroup, passthrough, tabTrigger, disabledTab])
        d.setChildren(disabledGroup, [inheritedDisabled, inheritedDisabledTab])

        d.edit(NvTables.Interaction.key, words: NvTables.Interaction.words, sparse: true, defaults: NvTables.Interaction.defaults, disabledGroup) {
            NvSwiftUISceneDouble.put(&$0, NvTables.Interaction.disabled, UInt32(1))
        }
        d.edit(NvTables.Interaction.key, words: NvTables.Interaction.words, sparse: true, defaults: NvTables.Interaction.defaults, passthrough) {
            NvSwiftUISceneDouble.put(&$0, NvTables.Interaction.pointerEvents, NvPointerEvents.none_.rawValue)
        }
        for n in [inheritedDisabled, inheritedDisabledTab, passthrough, tabTrigger] {
            d.edit(
                NvButtonTables.Pressable.key, words: NvButtonTables.Pressable.words,
                sparse: true, defaults: NvButtonTables.Pressable.defaults, n, primary: true
            ) {
                NvSwiftUISceneDouble.put(&$0, NvButtonTables.Pressable.role, NvButtonRole.button.rawValue)
            }
            d.focusable.insert(n.raw)
        }
        d.edit(
            NvButtonTables.Pressable.key, words: NvButtonTables.Pressable.words,
            sparse: true, defaults: NvButtonTables.Pressable.defaults, disabledTab, primary: true
        ) {
            NvSwiftUISceneDouble.put(&$0, NvButtonTables.Pressable.disabled, UInt32(1))
        }
        for n in [inheritedDisabledTab, tabTrigger, disabledTab] {
            d.edit(NvTables.Accessibility.key, words: NvTables.Accessibility.words, sparse: true, defaults: NvTables.Accessibility.defaults, n) {
                NvSwiftUISceneDouble.put(&$0, NvTables.Accessibility.role, NvAriaRole.tab.rawValue)
            }
        }

        let controller = try d.makeController(
            surfaceId: 91,
            components: NvSwiftUIComponentRegistry(overlays: [NvPressableOverlayComponent()])
        )
        controller.store.sync()

        let byId = Dictionary(uniqueKeysWithValues: controller.store.pressables().map { ($0.id, $0) })
        XCTAssertNil(byId[tabTrigger], "enabled non-button ARIA pressable defers to canvas accessibility/pointer layer")
        XCTAssertNotNil(byId[disabledTab], "disabled non-button ARIA pressable keeps overlay hit absorption")
        XCTAssertFalse(byId[disabledTab]?.exposesButtonTrait ?? true)

        let inhTab = try XCTUnwrap(
            byId[inheritedDisabledTab],
            "non-button ARIA pressable disabled via ancestor Interaction.disabled must keep overlay hit absorption"
        )
        XCTAssertTrue(inhTab.coreDisabled)
        XCTAssertTrue(inhTab.isDisabled)
        XCTAssertFalse(inhTab.canActivate)
        XCTAssertFalse(inhTab.isFocusable)
        XCTAssertFalse(inhTab.exposesButtonTrait)

        let inh = try XCTUnwrap(byId[inheritedDisabled])
        XCTAssertTrue(inh.coreDisabled)
        XCTAssertTrue(inh.isDisabled)
        XCTAssertFalse(inh.canActivate)
        XCTAssertFalse(inh.isFocusable)

        let pt = try XCTUnwrap(byId[passthrough])
        XCTAssertTrue(pt.pointerEventsNone)
        XCTAssertFalse(pt.isDisabled)
        XCTAssertFalse(pt.canActivate)
        XCTAssertFalse(pt.isFocusable)

        // Dispatching through NvSwiftUIPressableView respects both inherited disabled and pointer-events: none.
        d.dispatchedBatches.removeAll()
        NvSwiftUIPressableView(descriptor: inh, controller: controller).dispatchPressIfEnabled()
        NvSwiftUIPressableView(descriptor: inhTab, controller: controller).dispatchPressIfEnabled()
        NvSwiftUIPressableView(descriptor: pt, controller: controller).dispatchPressIfEnabled()
        XCTAssertTrue(d.dispatchedBatches.flatMap { $0 }.filter { $0.record.interaction == .press }.isEmpty)
    }

    @MainActor
    func testLifecycleUpdatesAndRemovalClearDescriptorCleanly() throws {
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 200, height: 80))
        let press = d.addNode(parent: root, rect: CGRect(x: 10, y: 10, width: 120, height: 40))
        d.setChildren(root, [press])
        d.edit(
            NvButtonTables.Pressable.key, words: NvButtonTables.Pressable.words,
            sparse: true, defaults: NvButtonTables.Pressable.defaults, press, primary: true
        ) {
            NvSwiftUISceneDouble.put(&$0, NvButtonTables.Pressable.disabled, UInt32(0))
        }
        d.focusable.insert(press.raw)

        let controller = try d.makeController(
            surfaceId: 92,
            components: NvSwiftUIComponentRegistry(overlays: [NvPressableOverlayComponent()])
        )
        controller.store.sync()
        XCTAssertEqual(controller.store.pressables().count, 1)
        XCTAssertFalse(controller.store.pressables()[0].isDisabled)

        // Transition enabled -> disabled on next frame.
        d.frameId += 1
        d.edit(
            NvButtonTables.Pressable.key, words: NvButtonTables.Pressable.words,
            sparse: true, defaults: NvButtonTables.Pressable.defaults, press, primary: true
        ) {
            NvSwiftUISceneDouble.put(&$0, NvButtonTables.Pressable.disabled, UInt32(1))
        }
        controller.store.sync()
        XCTAssertEqual(controller.store.pressables().count, 1)
        XCTAssertTrue(controller.store.pressables()[0].isDisabled)

        // Hide node (`display: none`) -> unmounts descriptor.
        d.frameId += 1
        d.setDisplayNone(press, true)
        controller.store.sync()
        XCTAssertTrue(controller.store.pressables().isEmpty)
    }

    @MainActor
    func testDirectViewDispatchHonorsEnabledAndDisabled() throws {
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 260, height: 120))
        let enabledPress = d.addNode(parent: root, rect: CGRect(x: 10, y: 10, width: 120, height: 38))
        let disabledPress = d.addNode(parent: root, rect: CGRect(x: 10, y: 60, width: 120, height: 38))
        d.setChildren(root, [enabledPress, disabledPress])

        d.edit(
            NvButtonTables.Pressable.key, words: NvButtonTables.Pressable.words,
            sparse: true, defaults: NvButtonTables.Pressable.defaults, enabledPress, primary: true
        ) {
            NvSwiftUISceneDouble.put(&$0, NvButtonTables.Pressable.role, NvButtonRole.button.rawValue)
        }
        d.edit(
            NvButtonTables.Pressable.key, words: NvButtonTables.Pressable.words,
            sparse: true, defaults: NvButtonTables.Pressable.defaults, disabledPress, primary: true
        ) {
            NvSwiftUISceneDouble.put(&$0, NvButtonTables.Pressable.disabled, UInt32(1))
        }

        let controller = try d.makeController(
            surfaceId: 96,
            components: NvSwiftUIComponentRegistry(overlays: [NvPressableOverlayComponent()])
        )
        controller.store.sync()
        let pressables = controller.store.pressables()
        XCTAssertEqual(pressables.count, 2)

        d.dispatchedBatches.removeAll()
        NvSwiftUIPressableView(descriptor: pressables[0], controller: controller).dispatchPressIfEnabled()
        let presses = d.dispatchedBatches.flatMap { $0 }.filter { $0.record.interaction == .press }
        XCTAssertEqual(presses.count, 1)
        XCTAssertEqual(presses[0].record.node, enabledPress.raw)
        XCTAssertEqual(presses[0].record.surface, 96)
        XCTAssertEqual([presses[0].record.x, presses[0].record.y], [70, 29])

        d.dispatchedBatches.removeAll()
        NvSwiftUIPressableView(descriptor: pressables[1], controller: controller).dispatchPressIfEnabled()
        XCTAssertTrue(d.dispatchedBatches.flatMap { $0 }.filter { $0.record.interaction == .press }.isEmpty)
    }

    #if os(macOS)
    @MainActor
    func testMountedSwiftUIPressableDispatchesPressExposesButtonA11yAndBlocksDisabled() throws {
        let app = NSApplication.shared
        app.setActivationPolicy(.accessory)
        app.finishLaunching()
        // Materialize SwiftUI's macOS AccessibilityNode tree in headless XCTest.
        _ = AXUIElementSetAttributeValue(
            AXUIElementCreateApplication(getpid()),
            "AXEnhancedUserInterface" as CFString,
            kCFBooleanTrue
        )

        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 260, height: 120))
        let enabledPress = d.addNode(parent: root, rect: CGRect(x: 10, y: 10, width: 120, height: 38))
        let disabledPress = d.addNode(parent: root, rect: CGRect(x: 10, y: 60, width: 120, height: 38))
        d.setChildren(root, [enabledPress, disabledPress])

        let labelSpan = d.intern("Tap Card")
        d.edit(NvTables.Accessibility.key, words: NvTables.Accessibility.words, sparse: true, defaults: NvTables.Accessibility.defaults, enabledPress) {
            NvSwiftUISceneDouble.putStr(&$0, NvTables.Accessibility.label, labelSpan)
        }
        d.edit(
            NvButtonTables.Pressable.key, words: NvButtonTables.Pressable.words,
            sparse: true, defaults: NvButtonTables.Pressable.defaults, enabledPress, primary: true
        ) {
            NvSwiftUISceneDouble.put(&$0, NvButtonTables.Pressable.role, NvButtonRole.button.rawValue)
        }
        d.edit(
            NvButtonTables.Pressable.key, words: NvButtonTables.Pressable.words,
            sparse: true, defaults: NvButtonTables.Pressable.defaults, disabledPress, primary: true
        ) {
            NvSwiftUISceneDouble.put(&$0, NvButtonTables.Pressable.disabled, UInt32(1))
        }
        d.focusable.insert(enabledPress.raw)

        let comp = NvPressableOverlayComponent()
        let controller = try d.makeController(surfaceId: 93, components: NvSwiftUIComponentRegistry(overlays: [comp]))
        controller.store.sync()

        let overlays = controller.store.sceneOverlays(includeOverlays: true, includeSelectableText: false).overlays
        XCTAssertEqual(overlays.count, 2)

        // SwiftUI.AccessibilityNode implements @objc NSAccessibility selectors without declaring
        // Swift conformance to NSAccessibilityProtocol, so dispatch dynamically via AnyObject.
        func findA11yButton(in element: AnyObject) -> AnyObject? {
            if let role = element.accessibilityRole?(), role == .button {
                return element
            }
            if let view = element as? NSView {
                for sub in view.subviews {
                    if let hit = findA11yButton(in: sub) { return hit }
                }
            }
            for list in [element.accessibilityChildren?(), element.accessibilityChildrenInNavigationOrder?()] {
                guard let kids = list else { continue }
                for child in kids {
                    if let hit = findA11yButton(in: child as AnyObject) { return hit }
                }
            }
            return nil
        }

        let hostEnabled = NSHostingView(rootView: comp.makeView(descriptor: overlays[0], controller: controller))
        hostEnabled.frame = NSRect(x: 0, y: 0, width: 120, height: 38)
        let win1 = NSWindow(
            contentRect: NSRect(x: -5000, y: -5000, width: 120, height: 38),
            styleMask: [.titled], backing: .buffered, defer: false
        )
        win1.isReleasedWhenClosed = false
        win1.contentView = hostEnabled
        defer {
            win1.orderOut(nil)
            win1.contentView = nil
        }
        win1.orderBack(nil)
        hostEnabled.layoutSubtreeIfNeeded()
        hostEnabled.displayIfNeeded()
        nvPumpRunLoop(0.05)

        d.dispatchedBatches.removeAll()
        let enabledA11y = try XCTUnwrap(
            findA11yButton(in: hostEnabled),
            "mounted enabled pressable must expose an NSAccessibility .button element"
        )
        XCTAssertEqual(enabledA11y.accessibilityLabel?(), "Tap Card")
        XCTAssertEqual(enabledA11y.isAccessibilityEnabled?(), true)
        XCTAssertEqual(enabledA11y.accessibilityPerformPress?(), true)
        let presses = d.dispatchedBatches.flatMap { $0 }.filter { $0.record.interaction == .press }
        XCTAssertEqual(presses.count, 1)
        XCTAssertEqual(presses[0].record.node, enabledPress.raw)
        XCTAssertEqual(presses[0].record.surface, 93)
        XCTAssertEqual([presses[0].record.x, presses[0].record.y], [70, 29])

        let hostDisabled = NSHostingView(rootView: comp.makeView(descriptor: overlays[1], controller: controller))
        hostDisabled.frame = NSRect(x: 0, y: 0, width: 120, height: 38)
        let win2 = NSWindow(
            contentRect: NSRect(x: -5000, y: -5000, width: 120, height: 38),
            styleMask: [.titled], backing: .buffered, defer: false
        )
        win2.isReleasedWhenClosed = false
        win2.contentView = hostDisabled
        defer {
            win2.orderOut(nil)
            win2.contentView = nil
        }
        win2.orderBack(nil)
        hostDisabled.layoutSubtreeIfNeeded()
        hostDisabled.displayIfNeeded()
        nvPumpRunLoop(0.05)

        d.dispatchedBatches.removeAll()
        let disabledA11y = try XCTUnwrap(
            findA11yButton(in: hostDisabled),
            "mounted disabled pressable must expose an NSAccessibility .button element"
        )
        XCTAssertEqual(disabledA11y.isAccessibilityEnabled?(), false)
        _ = disabledA11y.accessibilityPerformPress?()
        XCTAssertTrue(d.dispatchedBatches.flatMap { $0 }.filter { $0.record.interaction == .press }.isEmpty)
    }
    #endif
}
