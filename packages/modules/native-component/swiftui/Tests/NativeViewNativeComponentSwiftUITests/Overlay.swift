import CNvAbi
import CoreGraphics
import Foundation
import NativeViewHost
import NativeViewNativeComponentApple
import NativeViewNativeComponentSwiftUI
import NativeViewSwiftUI
import NativeViewSwiftUITestSupport
import SwiftUI
import XCTest

#if os(macOS)
import AppKit
#endif

private func putNativeComponentRow(
    _ d: NvSwiftUISceneDouble,
    node: NodeId,
    component: String,
    propsResId: UInt32 = 0
) {
    let nameSpan = d.intern(component)
    d.edit(
        NvNativeComponentTables.NativeComponent.key,
        words: NvNativeComponentTables.NativeComponent.words,
        sparse: true,
        defaults: NvNativeComponentTables.NativeComponent.defaults,
        node,
        primary: true
    ) { w in
        NvSwiftUISceneDouble.putStr(&w, NvNativeComponentTables.NativeComponent.component, nameSpan)
        NvSwiftUISceneDouble.put(&w, NvNativeComponentTables.NativeComponent.props, propsResId)
    }
}

#if os(macOS)
@MainActor
private final class SpyNativeView: NSView {
    var storedEmit: NvNativeComponentEmit?
    var lastTitle: String = ""
    override var isFlipped: Bool { true }
}

@MainActor
private final class SpyComponentFactory: NvNativeComponentFactory {
    var createdCount = 0
    var updatedCount = 0
    var releasedCount = 0
    var lastProps = Data()
    weak var lastView: SpyNativeView?
    weak var releasedView: NSView?

    func createView(props: Data, emit: @escaping NvNativeComponentEmit) -> NSView {
        createdCount += 1
        lastProps = props
        let view = SpyNativeView(frame: .zero)
        view.wantsLayer = true
        view.layer?.backgroundColor = NSColor(srgbRed: 0.1, green: 0.4, blue: 0.9, alpha: 1.0).cgColor
        view.storedEmit = emit
        applyTitle(props, to: view)
        lastView = view
        return view
    }

    func updateView(_ view: NSView, props: Data) {
        updatedCount += 1
        lastProps = props
        if let spy = view as? SpyNativeView {
            applyTitle(props, to: spy)
        }
    }

    func releaseView(_ view: NSView) {
        releasedCount += 1
        releasedView = view
        if let spy = view as? SpyNativeView {
            spy.storedEmit = nil
        }
    }

    private func applyTitle(_ props: Data, to view: SpyNativeView) {
        guard !props.isEmpty else {
            view.lastTitle = ""
            return
        }
        view.lastTitle = (try? NvBinValueView.withParsed(props) { root in
            root.mapValue(forKey: "title")?.stringValue ?? ""
        }) ?? ""
    }
}
#endif

final class NativeComponentSwiftUITests: XCTestCase {
    private var d: NvSwiftUISceneDouble { NvSwiftUISceneDouble.shared }

    override func setUp() {
        super.setUp()
        NvSwiftUISceneDouble.shared.reset()
    }

    @MainActor
    func testPassiveCanvasFallbackRendersPolicyMagentaPlaceholder() throws {
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 240, height: 100))
        let nc = d.addNode(parent: root, rect: CGRect(x: 20, y: 20, width: 200, height: 60))
        d.setChildren(root, [nc])
        d.edit(NvTables.Visual.key, words: NvTables.Visual.words, sparse: false, defaults: NvTables.Visual.defaults, root) {
            NvSwiftUISceneDouble.put(&$0, NvTables.Visual.background, Rgba.pack(255, 255, 255))
        }
        putNativeComponentRow(d, node: nc, component: "UnknownWidget")

        let registry = NvSwiftUIComponentRegistry(overlays: [NvNativeComponentOverlayComponent(registry: NvNativeComponentRegistry())])
        let controller = try d.makeController(surfaceId: 101, components: registry)
        controller.store.sync()

        let descs = controller.store.nativeComponents()
        XCTAssertEqual(descs.count, 1)
        XCTAssertEqual(descs[0].model.component, "UnknownWidget")
        XCTAssertEqual(descs[0].model.placeholderLabel, "Unregistered native component: UnknownWidget")

        let cg = try XCTUnwrap(nvRenderScene(controller.store, width: 240, height: 100))
        // Translucent magenta fill (#D946EF at 15%) over white shifts green channel clearly below red/blue.
        let magentaPx = nvCountPixels(cg, in: CGRect(x: 24, y: 24, width: 192, height: 52)) { r, g, b, _ in
            r > g + 8 && b > g + 8
        }
        XCTAssertGreaterThan(magentaPx, 500, "passive fallback must draw magenta placeholder")
    }

    #if os(macOS)
    @MainActor
    func testLiveNSHostingViewMountsPropsUpdatesEventsRenameFallbackAndZeroRetainCycles() throws {
        let _ = NSApplication.shared

        let reg = NvNativeComponentRegistry()
        let ratingFactory = SpyComponentFactory()
        let switchFactory = SpyComponentFactory()
        reg.register(ratingFactory, forName: "RatingCard")
        reg.register(switchFactory, forName: "CustomSwitch")

        let props1 = try NvBinValue.map([("title", .string("Release v1")), ("rating", .int64(4))]).encode()
        let props2 = try NvBinValue.map([("title", .string("Release v2")), ("rating", .int64(5))]).encode()
        let words1 = try XCTUnwrap(NvNativeComponentPropsCodec.encodeWords(props1))
        let words2 = try XCTUnwrap(NvNativeComponentPropsCodec.encodeWords(props2))

        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 380, height: 240))
        let clipBox = d.addNode(parent: root, rect: CGRect(x: 0, y: 20, width: 380, height: 200))
        let cardNode = d.addNode(parent: clipBox, rect: CGRect(x: 20, y: 20, width: 200, height: 120))
        let childBadge = d.addNode(parent: cardNode, rect: CGRect(x: 140, y: 40, width: 40, height: 40))
        let missingNode = d.addNode(parent: clipBox, rect: CGRect(x: 230, y: 20, width: 130, height: 80))
        d.setChildren(root, [clipBox])
        d.setChildren(clipBox, [cardNode, missingNode])
        d.setChildren(cardNode, [childBadge])

        d.edit(NvTables.Visual.key, words: NvTables.Visual.words, sparse: false, defaults: NvTables.Visual.defaults, clipBox) {
            NvSwiftUISceneDouble.put(&$0, NvTables.Visual.overflowX, UInt32(NV_OVERFLOW_HIDDEN))
            NvSwiftUISceneDouble.put(&$0, NvTables.Visual.overflowY, UInt32(NV_OVERFLOW_HIDDEN))
        }
        d.edit(NvTables.Visual.key, words: NvTables.Visual.words, sparse: false, defaults: NvTables.Visual.defaults, cardNode) {
            NvSwiftUISceneDouble.put(&$0, NvTables.Visual.borderRadius, Float(14).bitPattern)
            NvSwiftUISceneDouble.put(&$0, NvTables.Visual.cornerCurve, UInt32(NV_CORNER_CURVE_CONTINUOUS))
        }
        d.edit(NvTables.Visual.key, words: NvTables.Visual.words, sparse: false, defaults: NvTables.Visual.defaults, childBadge) {
            NvSwiftUISceneDouble.put(&$0, NvTables.Visual.background, Rgba.pack(20, 230, 40))
        }

        d.resources[1] = (NvNativeComponentPropsCodec.resourceKind.value, words1)
        putNativeComponentRow(d, node: cardNode, component: "RatingCard", propsResId: 1)
        putNativeComponentRow(d, node: missingNode, component: "UnregisteredMap")

        let overlay = NvNativeComponentOverlayComponent(registry: reg)
        let components = NvSwiftUIComponentRegistry(overlays: [overlay])
        let controller = try d.makeController(surfaceId: 102, components: components)
        controller.store.sync()

        weak var weakHostView: NvNativeComponentHostView?
        weak var weakRatingView: SpyNativeView?
        weak var weakSwitchView: SpyNativeView?
        var capturedEmit: NvNativeComponentEmit?

        try autoreleasepool {
            let hosting = NSHostingView(rootView: NvSceneCanvasView(controller: controller))
            hosting.frame = CGRect(x: 0, y: 0, width: 380, height: 240)
            let window = NSWindow(
                contentRect: NSRect(x: 0, y: 0, width: 380, height: 240),
                styleMask: [.titled], backing: .buffered, defer: false
            )
            window.contentView = hosting
            hosting.layoutSubtreeIfNeeded()
            nvPumpRunLoop(0.08)

            let hosts = nvFindViews(NvNativeComponentHostView.self, in: hosting)
            XCTAssertEqual(hosts.count, 2, "must mount both registered view and unregistered placeholder host")
            let cardHost = try XCTUnwrap(hosts.first(where: { $0.activeComponentName == "RatingCard" }))
            let missingHost = try XCTUnwrap(hosts.first(where: { $0.activeComponentName == "UnregisteredMap" }))
            weakHostView = cardHost

            // 1. Registered view mounted with initial NvBinValue props, bounds, corner radius & curve.
            XCTAssertEqual(ratingFactory.createdCount, 1)
            XCTAssertEqual(ratingFactory.updatedCount, 0)
            XCTAssertEqual(ratingFactory.lastProps, props1)
            let ratingView = try XCTUnwrap(ratingFactory.lastView)
            weakRatingView = ratingView
            XCTAssertEqual(ratingView.lastTitle, "Release v1")
            XCTAssertTrue(cardHost.mountedView === ratingView)
            XCTAssertFalse(cardHost.isPlaceholder)
            XCTAssertEqual(cardHost.bounds.size.width, 200, accuracy: 1.0)
            XCTAssertEqual(cardHost.bounds.size.height, 120, accuracy: 1.0)
            XCTAssertEqual(ratingView.frame.size.width, 200, accuracy: 1.0)
            XCTAssertEqual(ratingView.frame.size.height, 120, accuracy: 1.0)
            XCTAssertEqual(cardHost.layer?.cornerRadius ?? -1, 14, accuracy: 1e-3)
            XCTAssertEqual(cardHost.layer?.cornerCurve, .continuous)
            XCTAssertEqual(cardHost.layer?.masksToBounds, true)

            // 2. Unregistered component renders placeholder view with canonical label.
            XCTAssertTrue(missingHost.isPlaceholder)
            let placeholder = try XCTUnwrap(missingHost.mountedView as? NvNativeComponentPlaceholderView)
            XCTAssertEqual(placeholder.labelText, "Unregistered native component: UnregisteredMap")

            // 3. Mounted NSView renders blue; foreground NV child paints crisp green above it.
            let rep = try XCTUnwrap(nvRenderOffscreen(hosting))
            let nativePx = try XCTUnwrap(nvSrgbColor(rep, x: 60, y: 60))
            XCTAssertGreaterThan(nativePx.blueComponent, 0.70, "mounted native NSView must render blue")
            let badgePx = try XCTUnwrap(nvSrgbColor(rep, x: 160, y: 60))
            XCTAssertGreaterThan(badgePx.greenComponent, 0.70, "overlay child must render crisp green above native NSView")

            // 4. Custom event emission (main thread + background thread + empty-name rejection).
            let emit = try XCTUnwrap(ratingView.storedEmit)
            capturedEmit = emit
            let ratePayload = try NvBinValue.map([("score", .int64(5))]).encode()
            XCTAssertFalse(emit("", ratePayload), "empty event name must be rejected")
            d.dispatchedBatches.removeAll()
            XCTAssertTrue(emit("onRate", ratePayload))

            let bgDone = DispatchSemaphore(value: 0)
            DispatchQueue.global(qos: .userInitiated).async {
                _ = emit("onBackgroundPing", Data())
                bgDone.signal()
            }
            XCTAssertEqual(bgDone.wait(timeout: .now() + 2.0), .success)
            nvPumpRunLoop(0.06)

            let emitted = d.dispatchedBatches.flatMap { $0 }
            XCTAssertEqual(emitted.count, 2)
            XCTAssertEqual(emitted[0].nodeId, cardNode.raw)
            XCTAssertEqual(emitted[0].kind, .custom)
            XCTAssertEqual(emitted[0].name, "onRate")
            if case let .binValue(bytes) = emitted[0].payload {
                XCTAssertEqual(bytes, ratePayload)
            } else {
                XCTFail("expected binValue payload for onRate")
            }
            XCTAssertEqual(emitted[1].nodeId, cardNode.raw)
            XCTAssertEqual(emitted[1].name, "onBackgroundPing")

            // 5. Live props update triggers updateView once; new resource id with identical bytes is a no-op.
            d.resources[2] = (NvNativeComponentPropsCodec.resourceKind.value, words2)
            putNativeComponentRow(d, node: cardNode, component: "RatingCard", propsResId: 2)
            d.frameId += 1
            controller.store.sync()
            hosting.layoutSubtreeIfNeeded()
            nvPumpRunLoop(0.04)

            XCTAssertEqual(ratingFactory.createdCount, 1)
            XCTAssertEqual(ratingFactory.updatedCount, 1)
            XCTAssertEqual(ratingView.lastTitle, "Release v2")

            d.resources[3] = (NvNativeComponentPropsCodec.resourceKind.value, words2)
            putNativeComponentRow(d, node: cardNode, component: "RatingCard", propsResId: 3)
            d.frameId += 1
            controller.store.sync()
            hosting.layoutSubtreeIfNeeded()
            nvPumpRunLoop(0.04)
            XCTAssertEqual(ratingFactory.updatedCount, 1, "identical props bytes must not trigger redundant updateView")

            // 6. Component rename releases old RatingCard view and mounts CustomSwitch.
            putNativeComponentRow(d, node: cardNode, component: "CustomSwitch", propsResId: 3)
            d.frameId += 1
            controller.store.sync()
            hosting.layoutSubtreeIfNeeded()
            nvPumpRunLoop(0.04)

            XCTAssertEqual(ratingFactory.releasedCount, 1)
            XCTAssertEqual(switchFactory.createdCount, 1)
            XCTAssertEqual(cardHost.activeComponentName, "CustomSwitch")
            let swView = try XCTUnwrap(switchFactory.lastView)
            weakSwitchView = swView
            XCTAssertTrue(cardHost.mountedView === swView)
            XCTAssertFalse(emit("onStale", Data()), "emit closure from released view must return false")

            // 7. Unmount node -> releases CustomSwitch, removes host view, zero retain cycles.
            d.setChildren(clipBox, [])
            d.frameId += 1
            controller.store.sync()
            hosting.layoutSubtreeIfNeeded()
            nvPumpRunLoop(0.05)

            XCTAssertTrue(nvFindViews(NvNativeComponentHostView.self, in: hosting).isEmpty)
            XCTAssertEqual(switchFactory.releasedCount, 1)
            XCTAssertNil(weakHostView?.superview)
            window.contentView = nil
        }

        nvPumpRunLoop(0.05)
        XCTAssertFalse(capturedEmit?("onAfterUnmount", Data()) ?? true)
        XCTAssertNil(weakRatingView, "old RatingCard view must deallocate with zero retain cycles")
        XCTAssertNil(weakSwitchView, "unmounted CustomSwitch view must deallocate with zero retain cycles")
        XCTAssertNil(weakHostView, "NvNativeComponentHostView must deallocate with zero retain cycles")
    }

    @MainActor
    func testA11yFallbackOnlyWhenUnregisteredAndFactoryReplacementUnregisterControllerRebind() throws {
        let _ = NSApplication.shared

        let reg = NvNativeComponentRegistry()
        let factoryA = SpyComponentFactory()
        let factoryB = SpyComponentFactory()
        reg.register(factoryA, forName: "RatingCard")

        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 320, height: 160))
        let regNode = d.addNode(parent: root, rect: CGRect(x: 10, y: 10, width: 140, height: 60))
        let unregNode = d.addNode(parent: root, rect: CGRect(x: 160, y: 10, width: 140, height: 60))
        d.setChildren(root, [regNode, unregNode])
        putNativeComponentRow(d, node: regNode, component: "RatingCard")
        putNativeComponentRow(d, node: unregNode, component: "MissingCard")

        let overlay = NvNativeComponentOverlayComponent(registry: reg)
        let components = NvSwiftUIComponentRegistry(overlays: [overlay])
        let controller1 = try d.makeController(surfaceId: 103, components: components)
        let controller2 = try d.makeController(surfaceId: 104, components: components)
        controller1.store.sync()
        controller2.store.sync()

        // 1. Registered node without nv.accessibility label must NOT fall back to "Unregistered...".
        let descs = controller1.store.nativeComponents()
        let regDesc = try XCTUnwrap(descs.first(where: { $0.id == regNode }))
        let unregDesc = try XCTUnwrap(descs.first(where: { $0.id == unregNode }))
        XCTAssertEqual(regDesc.accessibilityLabel, "", "registered component must not leak unregistered placeholder label")
        XCTAssertEqual(unregDesc.accessibilityLabel, "Unregistered native component: MissingCard")

        let a11yElements = controller1.store.accessibilityElements()
        XCTAssertFalse(
            a11yElements.contains(where: { $0.id == regNode && $0.label.contains("Unregistered") }),
            "accessibilityInfo must not attach unregistered label to registered component"
        )
        XCTAssertTrue(
            a11yElements.contains(where: { $0.id == unregNode && $0.label == "Unregistered native component: MissingCard" })
        )

        // 2. Host view handles explicit a11y label/hint, controller rebinding, factory replacement, and unregistration.
        let host = NvNativeComponentHostView(frame: CGRect(x: 0, y: 0, width: 140, height: 60), registry: reg)
        host.apply(descriptor: regDesc, controller: controller1)
        XCTAssertEqual(factoryA.createdCount, 1)
        XCTAssertNil(host.accessibilityLabel(), "unset descriptor label must not overwrite host a11y label")
        let viewA = try XCTUnwrap(factoryA.lastView)
        let emitA = try XCTUnwrap(viewA.storedEmit)

        // Main-thread emit returns actual Bool and routes to controller1 (surfaceId 103).
        d.dispatchedBatches.removeAll()
        XCTAssertTrue(emitA("onPing", Data()))
        XCTAssertEqual(d.dispatchedBatches.flatMap { $0 }.last?.surfaceId, 103)

        // Controller replacement rebinds emit gate without remounting the view.
        host.apply(descriptor: regDesc, controller: controller2)
        XCTAssertEqual(factoryA.createdCount, 1, "controller swap must rebind gate in-place")
        XCTAssertEqual(factoryA.releasedCount, 0)
        d.dispatchedBatches.removeAll()
        XCTAssertTrue(emitA("onPingAfterRebind", Data()))
        XCTAssertEqual(d.dispatchedBatches.flatMap { $0 }.last?.surfaceId, 104)

        // Explicit a11y label & hint apply cleanly to the host view.
        let labeledDesc = NvNativeComponentDescriptor(
            id: regNode,
            frame: regDesc.frame,
            visibleClip: nil,
            cornerRadius: 0,
            model: regDesc.model,
            accessibilityLabel: "User rating",
            accessibilityHint: "Swipe to adjust"
        )
        host.apply(descriptor: labeledDesc, controller: controller2)
        XCTAssertEqual(host.accessibilityLabel(), "User rating")
        XCTAssertEqual(host.accessibilityHelp(), "Swipe to adjust")

        // Factory replacement triggers remount from factoryA -> factoryB.
        reg.register(factoryB, forName: "RatingCard")
        host.apply(descriptor: regDesc, controller: controller2)
        XCTAssertEqual(factoryA.releasedCount, 1)
        XCTAssertEqual(factoryB.createdCount, 1)
        XCTAssertFalse(emitA("onStaleA", Data()), "emit from replaced factory view must return false")

        // Factory unregistration tears down factoryB view and mounts placeholder.
        reg.unregister(name: "RatingCard")
        host.apply(descriptor: regDesc, controller: controller2)
        XCTAssertEqual(factoryB.releasedCount, 1)
        XCTAssertTrue(host.isPlaceholder)
        host.detach()
    }
    #endif
}
