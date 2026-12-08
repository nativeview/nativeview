#if os(macOS)
import AppKit
import CNvAbi
import CoreGraphics
import Foundation
import NativeViewButtonApple
import NativeViewButtonSwiftUI
import NativeViewCheckboxApple
import NativeViewCheckboxSwiftUI
import NativeViewDatePickerApple
import NativeViewDatePickerSwiftUI
import NativeViewHost
import NativeViewMediaFit
import NativeViewProgressApple
import NativeViewProgressSwiftUI
import NativeViewSelectApple
import NativeViewSelectSwiftUI
import NativeViewSliderApple
import NativeViewSliderSwiftUI
import NativeViewStandardSwift
import NativeViewSwiftUI
import NativeViewSwiftUITestSupport
import NativeViewToggleApple
import NativeViewToggleSwiftUI
import NativeViewVideoApple
import NativeViewVideoAppleCore
import NativeViewVideoSwiftUI
import NativeViewWebViewApple
import NativeViewWebViewAppleCore
import NativeViewWebViewSwiftUI
import SwiftUI
import WebKit
import XCTest

final class NvStandardLiveControlsHostingTests: XCTestCase {
    override func setUp() {
        super.setUp()
        NvSwiftUISceneDouble.shared.reset()
    }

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
}
#endif
