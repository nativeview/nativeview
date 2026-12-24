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
#endif

final class NativeViewButtonSwiftUITests: XCTestCase {
    private var d: NvSwiftUISceneDouble { NvSwiftUISceneDouble.shared }

    override func setUp() {
        super.setUp()
        NvSwiftUISceneDouble.shared.reset()
    }

    @MainActor
    func testDescriptorDecodeStyleOverridesPassiveFallbackAndAccessibility() throws {
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 260, height: 140))
        let primary = d.addNode(parent: root, rect: CGRect(x: 10, y: 10, width: 120, height: 38))
        let destructive = d.addNode(parent: root, rect: CGRect(x: 10, y: 60, width: 140, height: 46))
        d.setChildren(root, [primary, destructive])
        d.edit(NvTables.Visual.key, words: NvTables.Visual.words, sparse: false, defaults: NvTables.Visual.defaults, root) {
            NvSwiftUISceneDouble.put(&$0, NvTables.Visual.background, Rgba.pack(255, 255, 255))
        }
        d.edit(NvTables.Visual.key, words: NvTables.Visual.words, sparse: false, defaults: NvTables.Visual.defaults, primary) {
            NvSwiftUISceneDouble.put(&$0, NvTables.Visual.background, Rgba.pack(124, 58, 237))
            NvSwiftUISceneDouble.put(&$0, NvTables.Visual.borderColor, Rgba.pack(91, 33, 182))
            NvSwiftUISceneDouble.put(&$0, NvTables.Visual.borderWidth, Float(2).bitPattern)
            NvSwiftUISceneDouble.put(&$0, NvTables.Visual.borderRadius, Float(14).bitPattern)
            NvSwiftUISceneDouble.put(&$0, NvTables.Visual.opacity, Float(0.9).bitPattern)
        }
        d.edit(NvTables.Typography.key, words: NvTables.Typography.words, sparse: true, defaults: NvTables.Typography.defaults, primary) {
            $0[0] |= NvTables.Typography.color.explicitMask | NvTables.Typography.fontSize.explicitMask | NvTables.Typography.fontWeight.explicitMask
            NvSwiftUISceneDouble.put(&$0, NvTables.Typography.color, Rgba.pack(254, 240, 138))
            NvSwiftUISceneDouble.put(&$0, NvTables.Typography.fontSize, Float(18).bitPattern)
            NvSwiftUISceneDouble.put(&$0, NvTables.Typography.fontWeight, UInt32(700))
        }

        let saveStr = d.intern("Save")
        d.edit(
            NvButtonTables.Button.key, words: NvButtonTables.Button.words,
            sparse: true, defaults: NvButtonTables.Button.defaults, primary, primary: true
        ) {
            NvSwiftUISceneDouble.putStr(&$0, NvButtonTables.Button.label, saveStr)
            NvSwiftUISceneDouble.put(&$0, NvButtonTables.Button.variant, NvButtonVariant.primary.rawValue)
            NvSwiftUISceneDouble.put(&$0, NvButtonTables.Button.size, NvButtonSize.md.rawValue)
            NvSwiftUISceneDouble.put(&$0, NvButtonTables.Button.role, NvButtonRole.submit.rawValue)
        }

        let delStr = d.intern("Delete")
        d.edit(
            NvButtonTables.Button.key, words: NvButtonTables.Button.words,
            sparse: true, defaults: NvButtonTables.Button.defaults, destructive, primary: true
        ) {
            NvSwiftUISceneDouble.putStr(&$0, NvButtonTables.Button.label, delStr)
            NvSwiftUISceneDouble.put(&$0, NvButtonTables.Button.variant, NvButtonVariant.destructive.rawValue)
            NvSwiftUISceneDouble.put(&$0, NvButtonTables.Button.size, NvButtonSize.lg.rawValue)
            NvSwiftUISceneDouble.put(&$0, NvButtonTables.Button.loading, UInt32(1))
            NvSwiftUISceneDouble.put(&$0, NvButtonTables.Button.tint, Rgba.pack(220, 38, 38))
        }

        let registry = NvSwiftUIComponentRegistry(overlays: [NvButtonOverlayComponent()])
        let controller = try d.makeController(surfaceId: 80, components: registry)
        controller.store.sync()

        let buttons = controller.store.buttons()
        XCTAssertEqual(buttons.count, 2)
        XCTAssertEqual(buttons[0].id, primary)
        XCTAssertEqual(buttons[0].model.label, "Save")
        XCTAssertEqual(buttons[0].model.variant, .primary)
        XCTAssertEqual(buttons[0].model.role, .submit)
        XCTAssertFalse(buttons[0].isDisabled)
        XCTAssertEqual(buttons[0].style.background?.packed, Rgba.pack(124, 58, 237))
        XCTAssertEqual(buttons[0].style.borderWidth, 2)
        XCTAssertEqual(buttons[0].style.borderRadius, 14)
        XCTAssertEqual(buttons[0].style.textColor?.packed, Rgba.pack(254, 240, 138))
        XCTAssertEqual(buttons[0].style.fontSize, 18)
        XCTAssertEqual(buttons[0].style.fontWeight, 700)
        XCTAssertEqual(buttons[0].opacity, 0.9, accuracy: 1e-4)

        XCTAssertEqual(buttons[1].id, destructive)
        XCTAssertEqual(buttons[1].model.label, "Delete")
        XCTAssertEqual(buttons[1].model.variant, .destructive)
        XCTAssertEqual(buttons[1].model.size, .lg)
        XCTAssertTrue(buttons[1].model.loading)
        XCTAssertTrue(buttons[1].isDisabled)
        XCTAssertEqual(buttons[1].accessibilityValue, "busy")
        XCTAssertFalse(buttons[1].accessibilityHidden)
        XCTAssertNil(buttons[1].style.textColor, "unstyled button must not override native label color")
        XCTAssertNil(buttons[1].style.fontSize)

        let a11yById = Dictionary(uniqueKeysWithValues: controller.store.accessibilityElements().map { ($0.id, $0) })
        XCTAssertEqual(a11yById[primary]?.role, .button)
        XCTAssertEqual(a11yById[primary]?.label, "Save")
        XCTAssertEqual(a11yById[destructive]?.role, .button)
        XCTAssertEqual(a11yById[destructive]?.label, "Delete")
        XCTAssertEqual(a11yById[destructive]?.value, "busy")

        func countPurplePixels(skip: Set<NodeId>) throws -> Int {
            let canvas = Canvas { ctx, _ in
                NvSceneRenderer.draw(store: controller.store, into: &ctx, skipOverlayIds: skip)
            }.frame(width: 260, height: 140)
            let r = ImageRenderer(content: canvas)
            r.scale = 1
            let cg = try XCTUnwrap(r.cgImage)
            return nvCountPixels(cg, in: CGRect(x: 10, y: 10, width: 120, height: 38)) { red, green, blue, _ in
                red > 80 && green < 110 && blue > 180
            }
        }
        XCTAssertGreaterThan(try countPurplePixels(skip: []), 500, "passive paintFallback draws when not mounted")
        XCTAssertEqual(try countPurplePixels(skip: [primary]), 0, "mounted chrome-owning overlay skips canvas background and border")

        func countYellowTextPixels(skip: Set<NodeId>) throws -> Int {
            let canvas = Canvas { ctx, _ in
                NvSceneRenderer.draw(store: controller.store, into: &ctx, skipOverlayIds: skip)
            }.frame(width: 260, height: 140)
            let r = ImageRenderer(content: canvas)
            r.scale = 1
            let cg = try XCTUnwrap(r.cgImage)
            return nvCountPixels(cg, in: CGRect(x: 12, y: 12, width: 116, height: 34)) { red, green, blue, _ in
                red > 200 && green > 190 && blue < 170
            }
        }
        XCTAssertGreaterThan(try countYellowTextPixels(skip: []), 10, "passive fallback paints label glyphs")
        XCTAssertEqual(try countYellowTextPixels(skip: [primary]), 0, "mounted overlay skips fallback label paint")
    }

    @MainActor
    func testVisualChildrenGuardDefersCompositeButMountsWithDisplayNoneChild() throws {
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 260, height: 60))
        let composite = d.addNode(parent: root, rect: CGRect(x: 0, y: 0, width: 120, height: 40))
        let visChild = d.addNode(parent: composite, rect: CGRect(x: 0, y: 0, width: 120, height: 40))
        let withHidden = d.addNode(parent: root, rect: CGRect(x: 130, y: 0, width: 120, height: 40))
        let hiddenChild = d.addNode(parent: withHidden, rect: CGRect(x: 130, y: 0, width: 120, height: 40))
        d.setChildren(root, [composite, withHidden])
        d.setChildren(composite, [visChild])
        d.setChildren(withHidden, [hiddenChild])
        d.setDisplayNone(hiddenChild, true)

        let lbl = d.intern("Action")
        for btn in [composite, withHidden] {
            d.edit(
                NvButtonTables.Button.key, words: NvButtonTables.Button.words,
                sparse: true, defaults: NvButtonTables.Button.defaults, btn, primary: true
            ) {
                NvSwiftUISceneDouble.putStr(&$0, NvButtonTables.Button.label, lbl)
                NvSwiftUISceneDouble.put(&$0, NvButtonTables.Button.variant, NvButtonVariant.primary.rawValue)
            }
        }
        d.edit(NvTables.Visual.key, words: NvTables.Visual.words, sparse: false, defaults: NvTables.Visual.defaults, visChild) {
            NvSwiftUISceneDouble.put(&$0, NvTables.Visual.background, Rgba.pack(16, 185, 129))
        }

        let controller = try d.makeController(
            surfaceId: 81,
            components: NvSwiftUIComponentRegistry(overlays: [NvButtonOverlayComponent()])
        )
        controller.store.sync()

        let buttons = controller.store.buttons()
        XCTAssertEqual(buttons.map(\.id), [withHidden], "visual child defers overlay; display:none child does not")

        let cg = try XCTUnwrap(nvRenderScene(controller.store, width: 260, height: 60))
        let childPx = nvPixelAt(cg, x: 60, y: 20)
        XCTAssertGreaterThan(childPx.1, 160, "visual child renders unswallowed")
        XCTAssertLessThan(childPx.0, 50)
    }

    #if os(macOS)
    @MainActor
    func testMountedSwiftUIButtonDispatchesPressAndRespectsDisabled() throws {
        let _ = NSApplication.shared
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 260, height: 120))
        let enabledBtn = d.addNode(parent: root, rect: CGRect(x: 10, y: 10, width: 120, height: 38))
        let disabledBtn = d.addNode(parent: root, rect: CGRect(x: 10, y: 60, width: 120, height: 38))
        d.setChildren(root, [enabledBtn, disabledBtn])

        let okStr = d.intern("Confirm")
        let waitStr = d.intern("Saving")
        d.edit(
            NvButtonTables.Button.key, words: NvButtonTables.Button.words,
            sparse: true, defaults: NvButtonTables.Button.defaults, enabledBtn, primary: true
        ) {
            NvSwiftUISceneDouble.putStr(&$0, NvButtonTables.Button.label, okStr)
            NvSwiftUISceneDouble.put(&$0, NvButtonTables.Button.variant, NvButtonVariant.primary.rawValue)
            NvSwiftUISceneDouble.put(&$0, NvButtonTables.Button.size, NvButtonSize.md.rawValue)
        }
        d.edit(
            NvButtonTables.Button.key, words: NvButtonTables.Button.words,
            sparse: true, defaults: NvButtonTables.Button.defaults, disabledBtn, primary: true
        ) {
            NvSwiftUISceneDouble.putStr(&$0, NvButtonTables.Button.label, waitStr)
            NvSwiftUISceneDouble.put(&$0, NvButtonTables.Button.variant, NvButtonVariant.secondary.rawValue)
            NvSwiftUISceneDouble.put(&$0, NvButtonTables.Button.disabled, UInt32(1))
        }

        let comp = NvButtonOverlayComponent()
        let controller = try d.makeController(surfaceId: 82, components: NvSwiftUIComponentRegistry(overlays: [comp]))
        controller.store.sync()

        let overlays = controller.store.sceneOverlays(includeOverlays: true, includeSelectableText: false).overlays
        XCTAssertEqual(overlays.count, 2)

        func findA11yButton(in element: AnyObject) -> NSAccessibilityProtocol? {
            if let a11y = element as? NSAccessibilityProtocol,
               let role = a11y.accessibilityRole(), role == .button
            {
                return a11y
            }
            if let view = element as? NSView {
                for sub in view.subviews {
                    if let hit = findA11yButton(in: sub) { return hit }
                }
            }
            if let a11y = element as? NSAccessibilityProtocol {
                for list in [a11y.accessibilityChildren(), a11y.accessibilityChildrenInNavigationOrder()] {
                    guard let kids = list else { continue }
                    for child in kids {
                        if let hit = findA11yButton(in: child as AnyObject) { return hit }
                    }
                }
            }
            return nil
        }

        let hostEnabled = NSHostingView(rootView: comp.makeView(descriptor: overlays[0], controller: controller))
        hostEnabled.frame = NSRect(x: 0, y: 0, width: 120, height: 38)
        let win1 = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 120, height: 38),
            styleMask: [.titled], backing: .buffered, defer: false
        )
        win1.contentView = hostEnabled
        hostEnabled.layoutSubtreeIfNeeded()
        hostEnabled.displayIfNeeded()
        nvPumpRunLoop(0.05)

        let enabledDesc = try XCTUnwrap(overlays[0].payload(as: NvButtonDescriptor.self))
        let enabledView = NvSwiftUIButtonView(descriptor: enabledDesc, controller: controller)
        d.dispatchedBatches.removeAll()
        if let enabledA11y = findA11yButton(in: hostEnabled) {
            XCTAssertTrue(enabledA11y.isAccessibilityEnabled())
            XCTAssertTrue(enabledA11y.accessibilityPerformPress())
        } else {
            // Headless XCTest without window-server accessibility tree: invoke the SwiftUI Button action directly.
            enabledView.dispatchPressIfEnabled()
        }
        let presses = d.dispatchedBatches.flatMap { $0 }.filter { $0.record.interaction == .press }
        XCTAssertEqual(presses.count, 1)
        XCTAssertEqual(presses[0].record.node, enabledBtn.raw)
        XCTAssertEqual(presses[0].record.surface, 82)
        XCTAssertEqual([presses[0].record.x, presses[0].record.y], [70, 29])
        win1.contentView = nil

        let hostDisabled = NSHostingView(rootView: comp.makeView(descriptor: overlays[1], controller: controller))
        hostDisabled.frame = NSRect(x: 0, y: 0, width: 120, height: 38)
        let win2 = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 120, height: 38),
            styleMask: [.titled], backing: .buffered, defer: false
        )
        win2.contentView = hostDisabled
        hostDisabled.layoutSubtreeIfNeeded()
        hostDisabled.displayIfNeeded()
        nvPumpRunLoop(0.05)

        let disabledDesc = try XCTUnwrap(overlays[1].payload(as: NvButtonDescriptor.self))
        let disabledView = NvSwiftUIButtonView(descriptor: disabledDesc, controller: controller)
        d.dispatchedBatches.removeAll()
        if let disabledA11y = findA11yButton(in: hostDisabled) {
            XCTAssertFalse(disabledA11y.isAccessibilityEnabled())
            _ = disabledA11y.accessibilityPerformPress()
        } else {
            disabledView.dispatchPressIfEnabled()
        }
        XCTAssertTrue(d.dispatchedBatches.flatMap { $0 }.filter { $0.record.interaction == .press }.isEmpty)
        win2.contentView = nil

        // Verify ImageRenderer renders every variant, size, loading, disabled, italic custom font, and custom-style combination.
        for variant in NvButtonVariant.allCases {
            for size in NvButtonSize.allCases {
                let model = NvButtonModel(label: "Go", variant: variant, size: size, role: .button, disabled: variant == .outline, loading: variant == .ghost, tint: nil)
                let style = variant == .secondary
                    ? NvButtonStyleOverrides(borderColor: NvColor(Rgba(packed: Rgba.pack(30, 64, 175))), borderWidth: 2, borderRadius: 10, italic: true, fontFamily: "Helvetica")
                    : NvButtonStyleOverrides()
                let desc = NvButtonDescriptor(
                    id: enabledBtn, frame: CGRect(x: 0, y: 0, width: 110, height: 38), visibleClip: nil,
                    model: model, coreDisabled: false, style: style, opacity: 1.0,
                    accessibilityLabel: "Go", accessibilityHint: nil,
                    accessibilityValue: model.loading ? "busy" : nil, accessibilityHidden: false
                )
                let renderer = ImageRenderer(content: NvSwiftUIButtonView(descriptor: desc, controller: controller))
                renderer.scale = 1
                let img = try XCTUnwrap(renderer.cgImage)
                XCTAssertGreaterThan(img.width, 0)
                XCTAssertGreaterThan(img.height, 0)
            }
        }
    }
    #endif
}
