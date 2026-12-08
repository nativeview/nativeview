import CNvAbi
import CoreGraphics
import Foundation
import NativeViewBlurApple
import NativeViewBlurSwiftUI
import NativeViewButtonApple
import NativeViewButtonSwiftUI
import NativeViewChartsApple
import NativeViewChartsSwiftUI
import NativeViewCheckboxApple
import NativeViewCheckboxSwiftUI
import NativeViewDatePickerApple
import NativeViewDatePickerSwiftUI
import NativeViewDateTextApple
import NativeViewDateTextSwiftUI
import NativeViewGaugeApple
import NativeViewGaugeSwiftUI
import NativeViewHost
import NativeViewImageApple
import NativeViewImageSwiftUI
import NativeViewMediaFit
import NativeViewProgressApple
import NativeViewProgressSwiftUI
import NativeViewSelectApple
import NativeViewSelectSwiftUI
import NativeViewSliderApple
import NativeViewSliderSwiftUI
import NativeViewStandardSwift
import NativeViewSvgApple
import NativeViewSvgSwiftUI
import NativeViewSwiftUI
import NativeViewSwiftUITestSupport
import NativeViewTextInputApple
import NativeViewTextInputSwiftUI
import NativeViewToggleApple
import NativeViewToggleSwiftUI
import NativeViewVideoApple
import NativeViewVideoAppleCore
import NativeViewVideoSwiftUI
import NativeViewWebViewApple
import NativeViewWebViewAppleCore
import NativeViewWebViewSwiftUI
import SwiftUI
import XCTest

#if os(macOS)
import AppKit
import WebKit
#endif

final class NvStandardComponentsTests: XCTestCase {
    override func setUp() {
        super.setUp()
        NvSwiftUISceneDouble.shared.reset()
    }

    func testStandardComponentsRegistersAllEighteenComponents() {
        let registry = NvStandardComponents.makeRegistry()
        XCTAssertEqual(registry.paintCount, 5)
        XCTAssertEqual(registry.overlayCount, 13)
        XCTAssertEqual(registry.count, 18)
        NvStandardComponents.register(on: registry)
        XCTAssertEqual(registry.paintCount, 5)
        XCTAssertEqual(registry.overlayCount, 13)
        XCTAssertEqual(registry.count, 18)
    }

    @MainActor
    func testStandardComponentsMountsAndPaintsSelectAndDatePickerEndToEnd() throws {
        let d = NvSwiftUISceneDouble.shared
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 380, height: 60))
        let sel = d.addNode(parent: root, rect: CGRect(x: 10, y: 12, width: 170, height: 36))
        let dp = d.addNode(parent: root, rect: CGRect(x: 196, y: 12, width: 170, height: 36))
        d.setChildren(root, [sel, dp])
        let optBytes = try XCTUnwrap(NvSelectOptionsCodec.encode([
            NvSelectOption(value: "a", label: "Alpha"),
            NvSelectOption(value: "b", label: "Beta"),
        ]))
        d.resources[31] = (NvSelectOptionsCodec.resourceKind.value, optBytes)
        d.edit(NvSelectTables.Select.key, words: NvSelectTables.Select.words, sparse: true, defaults: NvSelectTables.Select.defaults, sel, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvSelectTables.Select.options, 31)
            NvSwiftUISceneDouble.put(&$0, NvSelectTables.Select.selectedIndex, UInt32(bitPattern: 1))
            NvSwiftUISceneDouble.put(&$0, NvSelectTables.Select.tint, Rgba.pack(30, 190, 90))
        }
        d.edit(NvDatePickerTables.DatePicker.key, words: NvDatePickerTables.DatePicker.words, sparse: true, defaults: NvDatePickerTables.DatePicker.defaults, dp, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvDatePickerTables.DatePicker.value, UInt32(bitPattern: 20261207))
            NvSwiftUISceneDouble.put(&$0, NvDatePickerTables.DatePicker.tint, Rgba.pack(30, 120, 240))
        }
        let controller = try d.makeController(surfaceId: 60, components: NvStandardComponents.makeRegistry())
        controller.store.sync()
        XCTAssertEqual(controller.store.selects().count, 1)
        XCTAssertEqual(controller.store.selects()[0].model.displayText, "Beta")
        XCTAssertEqual(controller.store.datePickers().count, 1)
        XCTAssertEqual(controller.store.datePickers()[0].model.displayText, "2026-12-07")
        let cg = try XCTUnwrap(nvRenderScene(controller.store, width: 380, height: 60))
        let greenPx = nvCountPixels(cg, in: CGRect(x: 10, y: 12, width: 170, height: 36)) { r, g, b, _ in g > 130 && r < 100 && b < 130 }
        let bluePx = nvCountPixels(cg, in: CGRect(x: 196, y: 12, width: 170, height: 36)) { r, _, b, _ in b > 170 && r < 100 }
        XCTAssertGreaterThan(greenPx, 30)
        XCTAssertGreaterThan(bluePx, 30)
    }

    @MainActor
    func testStandardComponentsMountsAndPaintsCheckboxAndSliderEndToEnd() throws {
        let d = NvSwiftUISceneDouble.shared
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 220, height: 60))
        let cb = d.addNode(parent: root, rect: CGRect(x: 10, y: 18, width: 24, height: 24))
        let sl = d.addNode(parent: root, rect: CGRect(x: 48, y: 16, width: 160, height: 28))
        d.setChildren(root, [cb, sl])
        d.edit(NvCheckboxTables.Checkbox.key, words: NvCheckboxTables.Checkbox.words, sparse: true, defaults: NvCheckboxTables.Checkbox.defaults, cb, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvCheckboxTables.Checkbox.state, NvCheckboxState.checked.rawValue)
            NvSwiftUISceneDouble.put(&$0, NvCheckboxTables.Checkbox.tint, Rgba.pack(30, 190, 90))
        }
        d.edit(NvSliderTables.Slider.key, words: NvSliderTables.Slider.words, sparse: true, defaults: NvSliderTables.Slider.defaults, sl, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvSliderTables.Slider.value, Float(60).bitPattern)
            NvSwiftUISceneDouble.put(&$0, NvSliderTables.Slider.tint, Rgba.pack(30, 120, 240))
        }
        let controller = try d.makeController(surfaceId: 59, components: NvStandardComponents.makeRegistry())
        controller.store.sync()
        XCTAssertEqual(controller.store.checkboxes().count, 1)
        XCTAssertEqual(controller.store.checkboxes()[0].model.state, .checked)
        XCTAssertEqual(controller.store.sliders().count, 1)
        XCTAssertEqual(controller.store.sliders()[0].model.value, 60)
        let cg = try XCTUnwrap(nvRenderScene(controller.store, width: 220, height: 60))
        XCTAssertGreaterThan(nvPixelAt(cg, x: 13, y: 21).1, 140)
        XCTAssertGreaterThan(nvPixelAt(cg, x: 80, y: 30).2, 160)
    }

    @MainActor
    func testStandardComponentsMountsAndPaintsButtonEndToEnd() throws {
        let d = NvSwiftUISceneDouble.shared
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 200, height: 60))
        let btn = d.addNode(parent: root, rect: CGRect(x: 20, y: 11, width: 160, height: 38))
        d.setChildren(root, [btn])
        d.edit(NvTables.Visual.key, words: NvTables.Visual.words, sparse: false, defaults: NvTables.Visual.defaults, root) {
            NvSwiftUISceneDouble.put(&$0, NvTables.Visual.background, Rgba.pack(255, 255, 255))
        }
        let lbl = d.intern("Continue")
        d.edit(
            NvButtonTables.Button.key, words: NvButtonTables.Button.words,
            sparse: true, defaults: NvButtonTables.Button.defaults, btn, primary: true
        ) {
            NvSwiftUISceneDouble.putStr(&$0, NvButtonTables.Button.label, lbl)
            NvSwiftUISceneDouble.put(&$0, NvButtonTables.Button.variant, NvButtonVariant.primary.rawValue)
            NvSwiftUISceneDouble.put(&$0, NvButtonTables.Button.size, NvButtonSize.md.rawValue)
        }
        let controller = try d.makeController(surfaceId: 58, components: NvStandardComponents.makeRegistry())
        controller.store.sync()

        let buttons = controller.store.buttons()
        XCTAssertEqual(buttons.count, 1)
        XCTAssertEqual(buttons[0].model.label, "Continue")
        XCTAssertEqual(buttons[0].model.variant, .primary)

        let cg = try XCTUnwrap(nvRenderScene(controller.store, width: 200, height: 60))
        let blueFill = nvCountPixels(cg, in: CGRect(x: 24, y: 15, width: 152, height: 30)) { r, _, b, _ in
            b > 180 && r < 100
        }
        XCTAssertGreaterThan(blueFill, 1000, "standard-swift button passive fallback renders primary fill")
    }

    @MainActor
    func testStandardMotionReturnsNilForMissingLibrary() throws {
        let controller = try NvSwiftUISceneDouble.shared.makeController(surfaceId: 57)
        XCTAssertNil(controller.tryInstallDeclarativeMotionHook(libraryPath: "/nonexistent/libnv_motion_missing.dylib"))
    }

    @MainActor
    func testStandardComponentsMountsAndPaintsTextInputEndToEnd() throws {
        let d = NvSwiftUISceneDouble.shared
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 220, height: 60))
        let input = d.addNode(parent: root, rect: CGRect(x: 10, y: 10, width: 200, height: 40))
        d.setChildren(root, [input])
        d.edit(NvTables.Visual.key, words: NvTables.Visual.words, sparse: false, defaults: NvTables.Visual.defaults, root) {
            NvSwiftUISceneDouble.put(&$0, NvTables.Visual.background, Rgba.pack(255, 255, 255))
        }
        d.edit(NvTables.Visual.key, words: NvTables.Visual.words, sparse: false, defaults: NvTables.Visual.defaults, input) {
            NvSwiftUISceneDouble.put(&$0, NvTables.Visual.background, Rgba.pack(255, 255, 255))
        }
        let val = d.intern("HELLO")
        let ph = d.intern("Email")
        d.edit(
            NvTextInputTables.TextInput.key, words: NvTextInputTables.TextInput.words,
            sparse: true, defaults: NvTextInputTables.TextInput.defaults, input, primary: true
        ) {
            NvSwiftUISceneDouble.putStr(&$0, NvTextInputTables.TextInput.value, val)
            NvSwiftUISceneDouble.putStr(&$0, NvTextInputTables.TextInput.placeholder, ph)
            NvSwiftUISceneDouble.put(&$0, NvTextInputTables.TextInput.inputKind, NativeViewTextInputApple.NvInputKind.email.rawValue)
        }
        let controller = try d.makeController(surfaceId: 54, components: NvStandardComponents.makeRegistry())
        controller.store.sync()

        let inputs = controller.store.textInputs()
        XCTAssertEqual(inputs.count, 1)
        XCTAssertEqual(inputs[0].props.value, "HELLO")
        XCTAssertEqual(inputs[0].props.placeholder, "Email")
        XCTAssertEqual(inputs[0].props.inputKind, .email)
        XCTAssertEqual(controller.store.textInputValue(for: input), "HELLO")

        let a11y = controller.store.accessibilityElements()
        XCTAssertEqual(a11y.first?.role, .textField)
        XCTAssertEqual(a11y.first?.value, "HELLO")

        let cg = try XCTUnwrap(nvRenderScene(controller.store, width: 220, height: 60))
        let darkGlyphs = nvCountPixels(cg, in: CGRect(x: 12, y: 12, width: 196, height: 36)) { r, g, b, _ in
            r < 150 && g < 150 && b < 150
        }
        XCTAssertGreaterThan(darkGlyphs, 20, "standard-swift text-input passive fallback renders text")
    }

    @MainActor
    func testStandardComponentsMountsAndPaintsBlurEndToEnd() throws {
        let d = NvSwiftUISceneDouble.shared
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 200, height: 100))
        let blur = d.addNode(parent: root, rect: CGRect(x: 20, y: 20, width: 160, height: 60))
        d.setChildren(root, [blur])
        d.edit(NvTables.Visual.key, words: NvTables.Visual.words, sparse: false, defaults: NvTables.Visual.defaults, root) {
            NvSwiftUISceneDouble.put(&$0, NvTables.Visual.background, Rgba.pack(220, 30, 30))
        }
        d.edit(NvTables.Visual.key, words: NvTables.Visual.words, sparse: false, defaults: NvTables.Visual.defaults, blur) {
            NvSwiftUISceneDouble.put(&$0, NvTables.Visual.borderRadius, Float(14).bitPattern)
        }
        d.edit(
            NvBlurTables.BlurSurface.key, words: NvBlurTables.BlurSurface.words,
            sparse: true, defaults: NvBlurTables.BlurSurface.defaults, blur, primary: true
        ) {
            NvSwiftUISceneDouble.put(&$0, NvBlurTables.BlurSurface.material, NvBlurMaterial.thick.rawValue)
            NvSwiftUISceneDouble.put(&$0, NvBlurTables.BlurSurface.intensity, Float(0.85).bitPattern)
            NvSwiftUISceneDouble.put(&$0, NvBlurTables.BlurSurface.tint, Rgba.pack(20, 80, 240, 160))
        }
        let controller = try d.makeController(surfaceId: 55, components: NvStandardComponents.makeRegistry())
        controller.store.sync()

        let blurs = controller.store.blurSurfaces()
        XCTAssertEqual(blurs.count, 1)
        XCTAssertEqual(blurs[0].id, blur)
        XCTAssertEqual(blurs[0].props.material, .thick)
        XCTAssertEqual(blurs[0].props.intensity, 0.85, accuracy: 1e-4)
        XCTAssertEqual(blurs[0].cornerRadius, 14, accuracy: 1e-4)

        let cg = try XCTUnwrap(nvRenderScene(controller.store, width: 200, height: 100))
        let blueTinted = nvCountPixels(cg, in: CGRect(x: 40, y: 30, width: 100, height: 40)) { _, _, b, _ in b > 100 }
        XCTAssertGreaterThan(blueTinted, 1000, "standard-swift blur passive fallback renders tinted blur")
        let redOutside = nvCountPixels(cg, in: CGRect(x: 2, y: 2, width: 12, height: 12)) { r, _, b, _ in r > 180 && b < 60 }
        XCTAssertGreaterThan(redOutside, 100, "backdrop outside blur bounds stays red")
    }

    #if os(macOS)
    @MainActor
    func testStandardComponentsMountsWebViewAndVideoLiveInHostingView() throws {
        let _ = NSApplication.shared
        let d = NvSwiftUISceneDouble.shared
        let webHost = AppleWebViewHost(isolated: false)
        let videoHost = AppleVideoHost(isolated: false)
        let surface = NvSurfaceToken(surface_id: 56, reload_gen: 1)
        let webSid = try webHost.createSession(
            surface: surface,
            config: WebViewConfig(initialUrl: "about:blank", allowsBackForward: true, javascriptEnabled: true, userAgent: nil)
        )
        let vidSid = try videoHost.createSession(
            surface: surface,
            config: VideoPlayerConfig(
                sourceUri: "https://example.com/demo.mp4", autoplay: false, muted: true,
                looping: false, allowBackgroundAudio: false, volume: 0.5, playbackRate: 1.0, progressIntervalMs: 0
            )
        )
        defer {
            try? webHost.closeSession(surface: surface, sessionId: webSid)
            try? videoHost.closeSession(surface: surface, sessionId: vidSid)
        }

        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 420, height: 200))
        let wvNode = d.addNode(parent: root, rect: CGRect(x: 10, y: 10, width: 190, height: 180))
        let vidNode = d.addNode(parent: root, rect: CGRect(x: 210, y: 10, width: 190, height: 180))
        d.setChildren(root, [wvNode, vidNode])
        d.edit(NvTables.Visual.key, words: NvTables.Visual.words, sparse: false, defaults: NvTables.Visual.defaults, wvNode) {
            NvSwiftUISceneDouble.put(&$0, NvTables.Visual.borderRadius, Float(12).bitPattern)
        }
        d.edit(NvTables.Visual.key, words: NvTables.Visual.words, sparse: false, defaults: NvTables.Visual.defaults, vidNode) {
            NvSwiftUISceneDouble.put(&$0, NvTables.Visual.borderRadius, Float(10).bitPattern)
        }
        d.edit(
            NvWebviewTables.WebView.key, words: NvWebviewTables.WebView.words,
            sparse: true, defaults: NvWebviewTables.WebView.defaults, wvNode, primary: true
        ) {
            NvSwiftUISceneDouble.put(&$0, NvWebviewTables.WebView.sessionId, webSid)
            NvSwiftUISceneDouble.put(&$0, NvWebviewTables.WebView.scrollable, 1)
        }
        d.edit(
            NvVideoTables.VideoPlayer.key, words: NvVideoTables.VideoPlayer.words,
            sparse: true, defaults: NvVideoTables.VideoPlayer.defaults, vidNode, primary: true
        ) {
            NvSwiftUISceneDouble.put(&$0, NvVideoTables.VideoPlayer.sessionId, vidSid)
            NvSwiftUISceneDouble.put(&$0, NvVideoTables.VideoPlayer.fit, NvVideoResizeMode.cover.rawValue)
            NvSwiftUISceneDouble.put(&$0, NvVideoTables.VideoPlayer.controls, 0)
            NvSwiftUISceneDouble.put(&$0, NvVideoTables.VideoPlayer.sampling, NvImageSampling.nearest.rawValue)
        }

        let controller = try d.makeController(surfaceId: 56, components: NvStandardComponents.makeRegistry())
        controller.store.sync()

        XCTAssertEqual(controller.store.webViews().count, 1)
        XCTAssertEqual(controller.store.webViews()[0].props.sessionId, webSid)
        XCTAssertEqual(controller.store.videoPlayers().count, 1)
        XCTAssertEqual(controller.store.videoPlayers()[0].props.sessionId, vidSid)
        XCTAssertEqual(controller.store.videoPlayers()[0].props.fit, .cover)

        let hosting = NSHostingView(rootView: NvSceneCanvasView(controller: controller))
        hosting.frame = CGRect(x: 0, y: 0, width: 420, height: 200)
        let window = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 420, height: 200),
            styleMask: [.titled], backing: .buffered, defer: false
        )
        window.contentView = hosting
        hosting.layoutSubtreeIfNeeded()
        nvPumpRunLoop(0.08)

        let wvHosts = nvFindViews(NvWebViewHostView.self, in: hosting)
        XCTAssertEqual(wvHosts.count, 1)
        XCTAssertEqual(wvHosts[0].nvSessionId, webSid)
        XCTAssertTrue(wvHosts[0].nvAttached)
        XCTAssertEqual(nvFindViews(WKWebView.self, in: hosting).count, 1)
        XCTAssertTrue(try webHost.navigationState(surface: surface, sessionId: webSid).attached)

        let vidViews = nvFindViews(NvAppleVideoPlayerView.self, in: hosting)
        XCTAssertEqual(vidViews.count, 1)
        XCTAssertEqual(vidViews[0].nvSessionId, vidSid)
        XCTAssertNotNil(vidViews[0].nvPlayerLayer.player)
        XCTAssertEqual(vidViews[0].nvPlayerLayer.videoGravity, .resizeAspectFill)
        XCTAssertEqual(vidViews[0].nvPlayerLayer.minificationFilter, .nearest)

        // Unmount both nodes cleanly.
        d.setChildren(root, [])
        d.frameId += 1
        controller.store.sync()
        hosting.layoutSubtreeIfNeeded()
        nvPumpRunLoop(0.08)

        XCTAssertTrue(nvFindViews(NvWebViewHostView.self, in: hosting).isEmpty)
        XCTAssertTrue(nvFindViews(NvAppleVideoPlayerView.self, in: hosting).isEmpty)
        XCTAssertFalse(try webHost.navigationState(surface: surface, sessionId: webSid).attached)
        window.contentView = nil
    }

    @MainActor
    func testStandardComponentsMountsAllSevenNativeControlsLiveInHostingView() throws {
        let _ = NSApplication.shared
        let d = NvSwiftUISceneDouble.shared

        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 460, height: 420))
        let btn = d.addNode(parent: root, rect: CGRect(x: 20, y: 20, width: 180, height: 38))
        let swOn = d.addNode(parent: root, rect: CGRect(x: 20, y: 76, width: 44, height: 24))
        let swOff = d.addNode(parent: root, rect: CGRect(x: 84, y: 76, width: 44, height: 24))
        let cbIndet = d.addNode(parent: root, rect: CGRect(x: 20, y: 118, width: 20, height: 20))
        let cbChecked = d.addNode(parent: root, rect: CGRect(x: 56, y: 118, width: 20, height: 20))
        let cbUnchecked = d.addNode(parent: root, rect: CGRect(x: 92, y: 118, width: 20, height: 20))
        let slider = d.addNode(parent: root, rect: CGRect(x: 20, y: 156, width: 240, height: 28))
        let progDet = d.addNode(parent: root, rect: CGRect(x: 20, y: 202, width: 240, height: 10))
        let progIndet = d.addNode(parent: root, rect: CGRect(x: 20, y: 224, width: 240, height: 10))
        let selPlaceholder = d.addNode(parent: root, rect: CGRect(x: 20, y: 252, width: 240, height: 36))
        let selSelected = d.addNode(parent: root, rect: CGRect(x: 20, y: 300, width: 240, height: 36))
        let dp = d.addNode(parent: root, rect: CGRect(x: 20, y: 352, width: 240, height: 36))
        d.setChildren(root, [btn, swOn, swOff, cbIndet, cbChecked, cbUnchecked, slider, progDet, progIndet, selPlaceholder, selSelected, dp])

        let btnLbl = d.intern("Native Action (0)")
        d.edit(NvButtonTables.Button.key, words: NvButtonTables.Button.words, sparse: true, defaults: NvButtonTables.Button.defaults, btn, primary: true) {
            NvSwiftUISceneDouble.putStr(&$0, NvButtonTables.Button.label, btnLbl)
            NvSwiftUISceneDouble.put(&$0, NvButtonTables.Button.variant, NvButtonVariant.primary.rawValue)
            NvSwiftUISceneDouble.put(&$0, NvButtonTables.Button.size, NvButtonSize.md.rawValue)
        }

        let swLbl = d.intern("Auto-sync")
        d.edit(NvToggleTables.Toggle.key, words: NvToggleTables.Toggle.words, sparse: true, defaults: NvToggleTables.Toggle.defaults, swOn, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvToggleTables.Toggle.checked, 1)
            NvSwiftUISceneDouble.putStr(&$0, NvToggleTables.Toggle.label, swLbl)
        }
        d.edit(NvToggleTables.Toggle.key, words: NvToggleTables.Toggle.words, sparse: true, defaults: NvToggleTables.Toggle.defaults, swOff, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvToggleTables.Toggle.checked, 0)
            NvSwiftUISceneDouble.putStr(&$0, NvToggleTables.Toggle.label, swLbl)
        }

        let cbLbl = d.intern("Tri-state selection")
        for (node, state) in [(cbIndet, NvCheckboxState.indeterminate), (cbChecked, .checked), (cbUnchecked, .unchecked)] {
            d.edit(NvCheckboxTables.Checkbox.key, words: NvCheckboxTables.Checkbox.words, sparse: true, defaults: NvCheckboxTables.Checkbox.defaults, node, primary: true) {
                NvSwiftUISceneDouble.put(&$0, NvCheckboxTables.Checkbox.state, state.rawValue)
                NvSwiftUISceneDouble.putStr(&$0, NvCheckboxTables.Checkbox.label, cbLbl)
            }
        }

        d.edit(NvSliderTables.Slider.key, words: NvSliderTables.Slider.words, sparse: true, defaults: NvSliderTables.Slider.defaults, slider, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvSliderTables.Slider.value, Float(40).bitPattern)
            NvSwiftUISceneDouble.put(&$0, NvSliderTables.Slider.min, Float(0).bitPattern)
            NvSwiftUISceneDouble.put(&$0, NvSliderTables.Slider.max, Float(100).bitPattern)
            NvSwiftUISceneDouble.put(&$0, NvSliderTables.Slider.step, Float(5).bitPattern)
        }

        d.edit(NvProgressTables.Progress.key, words: NvProgressTables.Progress.words, sparse: true, defaults: NvProgressTables.Progress.defaults, progDet, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvProgressTables.Progress.value, Float(40).bitPattern)
            NvSwiftUISceneDouble.put(&$0, NvProgressTables.Progress.total, Float(100).bitPattern)
        }
        d.edit(NvProgressTables.Progress.key, words: NvProgressTables.Progress.words, sparse: true, defaults: NvProgressTables.Progress.defaults, progIndet, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvProgressTables.Progress.indeterminate, 1)
        }

        let optBytes = try XCTUnwrap(NvSelectOptionsCodec.encode([
            NvSelectOption(value: "macos", label: "macOS (AppKit)"),
            NvSelectOption(value: "linux", label: "Linux (GTK4 / Qt 6)"),
            NvSelectOption(value: "legacy", label: "Legacy X11 (disabled)", disabled: true),
            NvSelectOption(value: "windows", label: "Windows (Win32)"),
        ]))
        d.resources[41] = (NvSelectOptionsCodec.resourceKind.value, optBytes)
        let ph = d.intern("Choose target platform")
        d.edit(NvSelectTables.Select.key, words: NvSelectTables.Select.words, sparse: true, defaults: NvSelectTables.Select.defaults, selPlaceholder, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvSelectTables.Select.options, 41)
            NvSwiftUISceneDouble.put(&$0, NvSelectTables.Select.selectedIndex, UInt32(bitPattern: -1))
            NvSwiftUISceneDouble.putStr(&$0, NvSelectTables.Select.placeholder, ph)
        }
        d.edit(NvSelectTables.Select.key, words: NvSelectTables.Select.words, sparse: true, defaults: NvSelectTables.Select.defaults, selSelected, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvSelectTables.Select.options, 41)
            NvSwiftUISceneDouble.put(&$0, NvSelectTables.Select.selectedIndex, UInt32(bitPattern: 1))
            NvSwiftUISceneDouble.putStr(&$0, NvSelectTables.Select.placeholder, ph)
        }

        d.edit(NvDatePickerTables.DatePicker.key, words: NvDatePickerTables.DatePicker.words, sparse: true, defaults: NvDatePickerTables.DatePicker.defaults, dp, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvDatePickerTables.DatePicker.value, UInt32(bitPattern: 20261125))
            NvSwiftUISceneDouble.put(&$0, NvDatePickerTables.DatePicker.min, UInt32(bitPattern: 20260101))
            NvSwiftUISceneDouble.put(&$0, NvDatePickerTables.DatePicker.max, UInt32(bitPattern: 20261231))
        }

        let controller = try d.makeController(surfaceId: 61, components: NvStandardComponents.makeRegistry())
        let qaDir = ProcessInfo.processInfo.environment["NV_QA_SNAPSHOT_DIR"]

        for (mode, appearanceName, bgColor) in [
            ("light", NSAppearance.Name.aqua, Rgba.pack(248, 250, 252)),
            ("dark", NSAppearance.Name.darkAqua, Rgba.pack(18, 22, 30)),
        ] {
            d.edit(NvTables.Visual.key, words: NvTables.Visual.words, sparse: false, defaults: NvTables.Visual.defaults, root) {
                NvSwiftUISceneDouble.put(&$0, NvTables.Visual.background, bgColor)
            }
            d.frameId += 1
            controller.store.sync()

            XCTAssertEqual(controller.store.buttons().count, 1)
            XCTAssertEqual(controller.store.toggles().count, 2)
            XCTAssertEqual(controller.store.checkboxes().count, 3)
            XCTAssertEqual(controller.store.sliders().count, 1)
            XCTAssertEqual(controller.store.progressIndicators().count, 2)
            XCTAssertEqual(controller.store.selects().count, 2)
            XCTAssertEqual(controller.store.datePickers().count, 1)

            let hosting = NSHostingView(rootView: NvSceneCanvasView(controller: controller))
            hosting.frame = CGRect(x: 0, y: 0, width: 460, height: 420)
            let window = NSWindow(
                contentRect: NSRect(x: 0, y: 0, width: 460, height: 420),
                styleMask: [.titled], backing: .buffered, defer: false
            )
            window.appearance = NSAppearance(named: appearanceName)
            window.contentView = hosting
            hosting.layoutSubtreeIfNeeded()
            nvPumpRunLoop(0.1)

            // Verify AppKit-backed controls mounted inside NSHostingView with non-zero frames
            // (SwiftUI renders Button/Checkbox/Slider/Menu directly via platform layers on macOS).
            let switches = nvFindViews(NSSwitch.self, in: hosting)
            let progressViews = nvFindViews(NSProgressIndicator.self, in: hosting)
            let datePickers = nvFindViews(NSDatePicker.self, in: hosting)
            XCTAssertEqual(switches.count, 2, "\(mode): expected 2 live NSSwitch views")
            XCTAssertEqual(progressViews.count, 2, "\(mode): expected 2 live NSProgressIndicator views")
            XCTAssertEqual(datePickers.count, 1, "\(mode): expected 1 live NSDatePicker view")
            for v in (switches as [NSView]) + progressViews + datePickers {
                XCTAssertGreaterThan(v.bounds.width, 0, "\(mode): mounted \(type(of: v)) width > 0")
                XCTAssertGreaterThan(v.bounds.height, 0, "\(mode): mounted \(type(of: v)) height > 0")
            }

            // Capture live bitmap unconditionally and verify every control paints non-background pixels.
            let rep = try XCTUnwrap(hosting.bitmapImageRepForCachingDisplay(in: hosting.bounds))
            hosting.cacheDisplay(in: hosting.bounds, to: rep)
            let cg = try XCTUnwrap(rep.cgImage)
            let sx = CGFloat(cg.width) / hosting.bounds.width
            let sy = CGFloat(cg.height) / hosting.bounds.height
            let bgR = Int(bgColor & 0xFF)
            let bgG = Int((bgColor >> 8) & 0xFF)
            let bgB = Int((bgColor >> 16) & 0xFF)
            let controlRects: [(String, CGRect)] = [
                ("button", CGRect(x: 20, y: 20, width: 180, height: 38)),
                ("toggleOn", CGRect(x: 20, y: 76, width: 44, height: 24)),
                ("toggleOff", CGRect(x: 84, y: 76, width: 44, height: 24)),
                ("cbIndet", CGRect(x: 20, y: 118, width: 20, height: 20)),
                ("cbChecked", CGRect(x: 56, y: 118, width: 20, height: 20)),
                ("cbUnchecked", CGRect(x: 92, y: 118, width: 20, height: 20)),
                ("slider", CGRect(x: 20, y: 156, width: 240, height: 28)),
                ("progDet", CGRect(x: 20, y: 202, width: 240, height: 10)),
                ("progIndet", CGRect(x: 20, y: 224, width: 240, height: 10)),
                ("selPlaceholder", CGRect(x: 20, y: 252, width: 240, height: 36)),
                ("selSelected", CGRect(x: 20, y: 300, width: 240, height: 36)),
                ("datePicker", CGRect(x: 20, y: 352, width: 240, height: 36)),
            ]
            for (name, r) in controlRects {
                let scaled = CGRect(x: r.minX * sx, y: r.minY * sy, width: r.width * sx, height: r.height * sy)
                let painted = nvCountPixels(cg, in: scaled) { pr, pg, pb, _ in
                    abs(Int(pr) - bgR) + abs(Int(pg) - bgG) + abs(Int(pb) - bgB) > 18
                }
                XCTAssertGreaterThan(painted, 10, "\(mode): \(name) must paint visible pixels in live hosting view")
            }

            if let qaDir, !qaDir.isEmpty {
                let png = try XCTUnwrap(rep.representation(using: .png, properties: [:]))
                let outUrl = URL(fileURLWithPath: qaDir).appendingPathComponent("swiftui-native-controls-\(mode).png")
                try png.write(to: outUrl)
            }
            window.contentView = nil
        }
    }
    #endif

    @MainActor
    func testStandardComponentsEndToEndSvgRenderingAndPostInitRegistration() throws {
        let d = NvSwiftUISceneDouble.shared
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 50, height: 50))
        let svgNode = d.addNode(parent: root, rect: CGRect(x: 0, y: 0, width: 50, height: 50))
        d.setChildren(root, [svgNode])
        d.edit(NvTables.Visual.key, words: NvTables.Visual.words, sparse: false, defaults: NvTables.Visual.defaults, root) {
            NvSwiftUISceneDouble.put(&$0, NvTables.Visual.background, Rgba.pack(0, 0, 0))
        }
        d.edit(NvSvgTables.Svg.key, words: NvSvgTables.Svg.words, sparse: true, defaults: NvSvgTables.Svg.defaults, svgNode, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvSvgTables.Svg.picture, 8)
            NvSwiftUISceneDouble.put(&$0, NvSvgTables.Svg.tint, Rgba.pack(220, 40, 200))
        }
        let svgBody: [UInt32] = [
            Float(0).bitPattern, Float(0).bitPattern, Float(24).bitPattern, Float(24).bitPattern,
            NvSvgPictureOpcode.moveTo.rawValue, Float(0).bitPattern, Float(0).bitPattern,
            NvSvgPictureOpcode.lineTo.rawValue, Float(24).bitPattern, Float(0).bitPattern,
            NvSvgPictureOpcode.lineTo.rawValue, Float(24).bitPattern, Float(24).bitPattern,
            NvSvgPictureOpcode.lineTo.rawValue, Float(0).bitPattern, Float(24).bitPattern,
            NvSvgPictureOpcode.close.rawValue,
            NvSvgPictureOpcode.paintPath.rawValue,
            NvSvgPictureRenderer.paintFill | NvSvgPictureRenderer.paintFillCurrentColor,
            Rgba.pack(0, 0, 0), 0, Float(0).bitPattern,
        ]
        var hasher = Xxh64Hasher(seed: 0)
        for w in svgBody { hasher.update(u32: w) }
        let digest = hasher.digest()
        d.resources[8] = (NvSvgPicture.kind.value, nvPackU32Words([6, UInt32(truncatingIfNeeded: digest), UInt32(truncatingIfNeeded: digest >> 32)] + svgBody))

        let controller = try d.makeController(surfaceId: 52)
        controller.store.sync()
        XCTAssertEqual(controller.store.componentRevision, 0)

        let before = try XCTUnwrap(nvRenderScene(controller.store, width: 50, height: 50))
        XCTAssertLessThan(nvPixelAt(before, x: 25, y: 25).0, 10)

        controller.registerStandardComponents()
        XCTAssertGreaterThan(controller.store.componentRevision, 0)

        let after = try XCTUnwrap(nvRenderScene(controller.store, width: 50, height: 50))
        let svgPx = nvPixelAt(after, x: 25, y: 25)
        XCTAssertGreaterThan(svgPx.0, 180)
        XCTAssertGreaterThan(svgPx.2, 160)
    }

    @MainActor
    func testStandardComponentsRendersAllSevenVisualComponentsEndToEnd() throws {
        let d = NvSwiftUISceneDouble.shared
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 420, height: 60))
        let svgNode = d.addNode(parent: root, rect: CGRect(x: 0, y: 0, width: 60, height: 60))
        let toggleNode = d.addNode(parent: root, rect: CGRect(x: 60, y: 14, width: 60, height: 32))
        let gaugeNode = d.addNode(parent: root, rect: CGRect(x: 120, y: 24, width: 60, height: 12))
        let progressNode = d.addNode(parent: root, rect: CGRect(x: 180, y: 24, width: 60, height: 12))
        let dateNode = d.addNode(parent: root, rect: CGRect(x: 240, y: 10, width: 60, height: 40))
        let chartNode = d.addNode(parent: root, rect: CGRect(x: 300, y: 0, width: 60, height: 60))
        let imageNode = d.addNode(parent: root, rect: CGRect(x: 360, y: 0, width: 60, height: 60))
        d.setChildren(root, [svgNode, toggleNode, gaugeNode, progressNode, dateNode, chartNode, imageNode])

        d.edit(NvTables.Visual.key, words: NvTables.Visual.words, sparse: false, defaults: NvTables.Visual.defaults, root) {
            NvSwiftUISceneDouble.put(&$0, NvTables.Visual.background, Rgba.pack(0, 0, 0))
        }
        d.edit(NvSvgTables.Svg.key, words: NvSvgTables.Svg.words, sparse: true, defaults: NvSvgTables.Svg.defaults, svgNode, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvSvgTables.Svg.picture, 22)
            NvSwiftUISceneDouble.put(&$0, NvSvgTables.Svg.tint, Rgba.pack(20, 230, 40))
        }
        let svgBody: [UInt32] = [
            Float(0).bitPattern, Float(0).bitPattern, Float(10).bitPattern, Float(10).bitPattern,
            NvSvgPictureOpcode.moveTo.rawValue, Float(0).bitPattern, Float(0).bitPattern,
            NvSvgPictureOpcode.lineTo.rawValue, Float(10).bitPattern, Float(0).bitPattern,
            NvSvgPictureOpcode.lineTo.rawValue, Float(10).bitPattern, Float(10).bitPattern,
            NvSvgPictureOpcode.lineTo.rawValue, Float(0).bitPattern, Float(10).bitPattern,
            NvSvgPictureOpcode.close.rawValue,
            NvSvgPictureOpcode.paintPath.rawValue,
            NvSvgPictureRenderer.paintFill | NvSvgPictureRenderer.paintFillCurrentColor,
            Rgba.pack(0, 0, 0), 0, Float(0).bitPattern,
        ]
        var svgH = Xxh64Hasher(seed: 0); for w in svgBody { svgH.update(u32: w) }; let svgD = svgH.digest()
        d.resources[22] = (NvSvgPicture.kind.value, nvPackU32Words([6, UInt32(truncatingIfNeeded: svgD), UInt32(truncatingIfNeeded: svgD >> 32)] + svgBody))

        d.edit(NvToggleTables.Toggle.key, words: NvToggleTables.Toggle.words, sparse: true, defaults: NvToggleTables.Toggle.defaults, toggleNode, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvToggleTables.Toggle.checked, 1)
            NvSwiftUISceneDouble.put(&$0, NvToggleTables.Toggle.tint, Rgba.pack(30, 120, 245))
        }
        d.edit(NvGaugeTables.Gauge.key, words: NvGaugeTables.Gauge.words, sparse: true, defaults: NvGaugeTables.Gauge.defaults, gaugeNode, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvGaugeTables.Gauge.value, Float(0.8).bitPattern)
            NvSwiftUISceneDouble.put(&$0, NvGaugeTables.Gauge.min, Float(0).bitPattern)
            NvSwiftUISceneDouble.put(&$0, NvGaugeTables.Gauge.max, Float(1).bitPattern)
            NvSwiftUISceneDouble.put(&$0, NvGaugeTables.Gauge.style, NvGaugeTables.Values.GaugeStyle.linear.rawValue)
            NvSwiftUISceneDouble.put(&$0, NvGaugeTables.Gauge.tint, Rgba.pack(240, 180, 20))
        }
        d.edit(NvProgressTables.Progress.key, words: NvProgressTables.Progress.words, sparse: true, defaults: NvProgressTables.Progress.defaults, progressNode, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvProgressTables.Progress.value, Float(0.75).bitPattern)
            NvSwiftUISceneDouble.put(&$0, NvProgressTables.Progress.total, Float(1).bitPattern)
            NvSwiftUISceneDouble.put(&$0, NvProgressTables.Progress.tint, Rgba.pack(20, 220, 220))
        }
        d.edit(NvTables.Typography.key, words: NvTables.Typography.words, sparse: true, defaults: NvTables.Typography.defaults, dateNode) {
            $0[0] |= NvTables.Typography.color.explicitMask | NvTables.Typography.fontSize.explicitMask
            NvSwiftUISceneDouble.put(&$0, NvTables.Typography.color, Rgba.pack(245, 245, 245))
            NvSwiftUISceneDouble.put(&$0, NvTables.Typography.fontSize, Float(16).bitPattern)
        }
        let fb = d.intern("12:34")
        d.edit(NvDateTextTables.DateText.key, words: NvDateTextTables.DateText.words, sparse: true, defaults: NvDateTextTables.DateText.defaults, dateNode, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvDateTextTables.DateText.mode, NvDateTextTables.Values.DateTextMode.timer.rawValue)
            NvSwiftUISceneDouble.putStr(&$0, NvDateTextTables.DateText.fallback, fb)
        }
        let chartBody: [UInt32] = [
            UInt32(NvChartKind.heatmap.rawValue), 0, 0, 0, 0, Float(0).bitPattern, Float(1).bitPattern,
            NvChartSpecOpcode.heatmapCell.rawValue, 0, 0, Float(1).bitPattern, 2, 0, 0,
        ]
        var chH = Xxh64Hasher(seed: 0); chH.update(nvPackU32Words(chartBody)); let chD = chH.digest()
        d.resources[23] = (NvChartsTables.Chart.specResourceKind.value, nvPackU32Words([1, UInt32(truncatingIfNeeded: chD), UInt32(truncatingIfNeeded: chD >> 32)] + chartBody))
        d.edit(NvChartsTables.Chart.key, words: NvChartsTables.Chart.words, sparse: true, defaults: NvChartsTables.Chart.defaults, chartNode, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvChartsTables.Chart.spec, 23)
        }
        let magentaUri = "data:image/rgba;width=2;height=2;base64,\(Data([220, 20, 210, 255, 220, 20, 210, 255, 220, 20, 210, 255, 220, 20, 210, 255]).base64EncodedString())"
        d.resources[24] = (NvImageSource.kind.value, NvImageSource.url(magentaUri).encode())
        d.edit(NvImageTables.Image.key, words: NvImageTables.Image.words, sparse: true, defaults: NvImageTables.Image.defaults, imageNode, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvImageTables.Image.src, 24)
            NvSwiftUISceneDouble.put(&$0, NvImageTables.Image.fit, NativeViewMediaFit.NvImageFit.fill.rawValue)
        }

        let controller = try d.makeController(surfaceId: 53, components: NvStandardComponents.makeRegistry())
        controller.store.sync()
        XCTAssertEqual(controller.store.toggles().count, 1)
        XCTAssertEqual(controller.store.toggles()[0].model.checked, true)
        XCTAssertEqual(controller.store.progressIndicators().count, 1)
        XCTAssertEqual(controller.store.progressIndicators()[0].model.value, 0.75, accuracy: 1e-4)
        let cg = try XCTUnwrap(nvRenderScene(controller.store, width: 420, height: 60))

        XCTAssertGreaterThan(nvPixelAt(cg, x: 30, y: 30).1, 200)
        XCTAssertGreaterThan(nvPixelAt(cg, x: 76, y: 30).2, 180)
        XCTAssertGreaterThan(nvPixelAt(cg, x: 135, y: 30).0, 180)
        XCTAssertGreaterThan(nvPixelAt(cg, x: 135, y: 30).1, 140)
        XCTAssertGreaterThan(nvPixelAt(cg, x: 200, y: 30).1, 180)
        XCTAssertGreaterThan(nvPixelAt(cg, x: 200, y: 30).2, 180)
        let whiteGlyphs = nvCountPixels(cg, in: CGRect(x: 240, y: 10, width: 60, height: 40)) { r, g, b, _ in
            r > 120 && g > 120 && b > 120
        }
        XCTAssertGreaterThan(whiteGlyphs, 15)
        let chPx = nvPixelAt(cg, x: 330, y: 30)
        // Heatmap slot-2 amber cell composited over default light or dark chart background.
        XCTAssertGreaterThan(chPx.0, 60)
        XCTAssertGreaterThan(chPx.1, 45)
        XCTAssertGreaterThan(Int(chPx.0) - Int(chPx.2), 30)
        let imgPx = nvPixelAt(cg, x: 390, y: 30)
        XCTAssertGreaterThan(imgPx.0, 180)
        XCTAssertLessThan(imgPx.1, 60)
        XCTAssertGreaterThan(imgPx.2, 170)
    }
}
