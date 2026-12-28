import AVFoundation
import Foundation
import QuartzCore

#if os(iOS)
import Flutter
import UIKit
public typealias NvVideoNativeView = UIView
#elseif os(macOS)
import AppKit
import FlutterMacOS
public typealias NvVideoNativeView = NSView
#endif

func nvVideoGravity(for resizeMode: Int) -> AVLayerVideoGravity {
    switch resizeMode {
    case 1:
        return .resizeAspectFill
    case 2:
        return .resize
    default:
        return .resizeAspect
    }
}

/// Native iOS/macOS `AVPlayerLayer` host view mounted by Flutter PlatformViews for `nv.video_player`.
///
/// Renders hardware-decoded video inside an intermediate clipping `CALayer` so full `Framing`
/// (`fit` including `none`/`scaleDown`, `positionX`/`positionY`, `viewX`/`viewY`/`viewW`/`viewH`)
/// clips strictly to `dst` without bleeding into letterboxed regions.
final class VideoContainerView: NvVideoNativeView {
    let sessionId: Int
    private weak var plugin: NvVideoFlutterPlugin?
    private(set) var resizeMode: Int
    private(set) var positionX: Double
    private(set) var positionY: Double
    private(set) var viewX: Double
    private(set) var viewY: Double
    private(set) var viewW: Double
    private(set) var viewH: Double
    private(set) var controlsEnabled: Bool
    private(set) var pipEnabled: Bool
    private(set) var desiredPipRequested: Bool
    private(set) var desiredPipRequestGen: Int = 0
    private var lastHandledPipGen: Int = 0
    private var pipTransitionInFlight: Bool = false
    private var inFlightPipTarget: Bool = false
    private var inFlightPipGen: Int = 0
    private var pipController: AnyObject?

    var pipRequested: Bool { desiredPipRequested }
    var activePipRequestGen: Int { desiredPipRequestGen }
    private(set) var posterUri: String
    private(set) var sampling: Int
    private var videoWidth: CGFloat = 0
    private var videoHeight: CGFloat = 0

    private let clipLayer: CALayer
    let playerLayer: AVPlayerLayer

    init(
        frame: CGRect,
        sessionId: Int,
        resizeMode: Int,
        controls: Bool,
        posterUri: String,
        sampling: Int,
        plugin: NvVideoFlutterPlugin?,
        positionX: Double = 0.5,
        positionY: Double = 0.5,
        viewX: Double = 0.0,
        viewY: Double = 0.0,
        viewW: Double = 1.0,
        viewH: Double = 1.0,
        pip: Bool = false,
        pipRequestGen: Int = 0
    ) {
        self.sessionId = sessionId
        self.resizeMode = resizeMode
        self.positionX = positionX
        self.positionY = positionY
        self.viewX = viewX
        self.viewY = viewY
        self.viewW = viewW
        self.viewH = viewH
        self.controlsEnabled = controls
        self.pipEnabled = false
        self.desiredPipRequested = pip
        self.desiredPipRequestGen = pipRequestGen
        self.posterUri = posterUri
        self.sampling = sampling
        self.plugin = plugin
        let cl = CALayer()
        cl.masksToBounds = true
        let pl = AVPlayerLayer()
        pl.videoGravity = nvVideoGravity(for: resizeMode)
        cl.addSublayer(pl)
        self.clipLayer = cl
        self.playerLayer = pl
        super.init(frame: frame)
        #if os(macOS)
        self.wantsLayer = true
        if #available(macOS 14.0, *) {
            self.clipsToBounds = true
        }
        self.layer?.masksToBounds = true
        self.layer?.addSublayer(cl)
        #elseif os(iOS)
        self.clipsToBounds = true
        self.layer.addSublayer(cl)
        #endif
        applyFraming()
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("init(coder:) is not supported")
    }

    deinit {
        if let ctrl = pipController {
            let setDel = NSSelectorFromString("setDelegate:")
            if ctrl.responds(to: setDel) { _ = ctrl.perform(setDel, with: nil) }
            pipController = nil
        }
        if Thread.isMainThread {
            playerLayer.player = nil
            plugin?.unregisterContainer(self, sessionId: sessionId)
        } else {
            let sid = sessionId
            let weakPlugin = plugin
            DispatchQueue.main.async {
                weakPlugin?.pruneContainers(sessionId: sid)
            }
        }
    }

    func bind(player: AVPlayer?, resizeMode: Int) {
        self.resizeMode = resizeMode
        if playerLayer.player !== player {
            playerLayer.player = player
        }
        applyFraming()
        if player != nil && desiredPipRequested && !pipEnabled && !pipTransitionInFlight {
            syncPip(requested: true, requestGen: desiredPipRequestGen)
        }
    }

    func updateResizeMode(_ mode: Int) {
        resizeMode = mode
        applyFraming()
    }

    func updateVideoSize(width: Int, height: Int) {
        let w = CGFloat(max(0, width))
        let h = CGFloat(max(0, height))
        guard w != videoWidth || h != videoHeight else { return }
        videoWidth = w
        videoHeight = h
        applyFraming()
    }

    func updatePresentation(
        controls: Bool,
        posterUri: String,
        sampling: Int,
        positionX: Double? = nil,
        positionY: Double? = nil,
        viewX: Double? = nil,
        viewY: Double? = nil,
        viewW: Double? = nil,
        viewH: Double? = nil,
        pip: Bool? = nil,
        pipRequestGen: Int? = nil
    ) {
        self.controlsEnabled = controls
        self.posterUri = posterUri
        self.sampling = sampling
        if let v = positionX { self.positionX = v }
        if let v = positionY { self.positionY = v }
        if let v = viewX { self.viewX = v }
        if let v = viewY { self.viewY = v }
        if let v = viewW { self.viewW = v }
        if let v = viewH { self.viewH = v }
        applyFraming()
        if let v = pip {
            let gen = pipRequestGen ?? desiredPipRequestGen
            let changed = v != desiredPipRequested || (gen != 0 && gen != lastHandledPipGen)
            desiredPipRequested = v
            desiredPipRequestGen = gen
            if pipTransitionInFlight {
                // Keep immutable in-flight transition state intact; queued desire reconciles on completion.
                return
            }
            if changed || (v && !pipEnabled) {
                syncPip(requested: v, requestGen: gen)
            }
        }
    }

    static func isPipSupported() -> Bool {
        guard let cls = NSClassFromString("AVPictureInPictureController") as? NSObject.Type else { return false }
        let sel = NSSelectorFromString("isPictureInPictureSupported")
        guard cls.responds(to: sel), let imp = cls.method(for: sel) else { return false }
        typealias Fn = @convention(c) (AnyObject, Selector) -> ObjCBool
        return unsafeBitCast(imp, to: Fn.self)(cls, sel).boolValue
    }

    private func emitPip(active: Bool, rejected: Bool, requestGen: Int) {
        plugin?.emitVideoEvent("onPipChanged", arguments: [
            "sessionId": sessionId, "active": active, "rejected": rejected, "requestGen": requestGen,
        ])
    }

    private func reconcileQueuedPipDesire(afterFinishedGen finishedGen: Int) {
        guard !pipTransitionInFlight else { return }
        if desiredPipRequested != pipEnabled || (desiredPipRequestGen != 0 && desiredPipRequestGen != finishedGen && desiredPipRequestGen != lastHandledPipGen) {
            syncPip(requested: desiredPipRequested, requestGen: desiredPipRequestGen)
        }
    }

    private func syncPip(requested: Bool, requestGen: Int) {
        if pipTransitionInFlight {
            desiredPipRequested = requested
            desiredPipRequestGen = requestGen
            return
        }
        desiredPipRequested = requested
        desiredPipRequestGen = requestGen
        // Defer entering PiP until player is bound; bind(player:resizeMode:) will trigger it once.
        if requested && playerLayer.player == nil { return }
        lastHandledPipGen = requestGen
        guard Self.isPipSupported(),
              let cls = NSClassFromString("AVPictureInPictureController") as? NSObject.Type else {
            pipEnabled = false
            desiredPipRequested = false
            if requested { emitPip(active: false, rejected: true, requestGen: requestGen) }
            return
        }
        if requested {
            if pipEnabled {
                if requestGen != 0 { emitPip(active: true, rejected: false, requestGen: requestGen) }
                return
            }
            if pipController == nil {
                let initSel = NSSelectorFromString("initWithPlayerLayer:")
                let allocObj = cls.perform(NSSelectorFromString("alloc"))?.takeUnretainedValue() as AnyObject?
                if let allocObj, allocObj.responds(to: initSel),
                   let imp = (allocObj as? NSObject)?.method(for: initSel) {
                    typealias InitFn = @convention(c) (AnyObject, Selector, AVPlayerLayer) -> AnyObject?
                    pipController = unsafeBitCast(imp, to: InitFn.self)(allocObj, initSel, playerLayer)
                    let setDel = NSSelectorFromString("setDelegate:")
                    if let ctrl = pipController, ctrl.responds(to: setDel) { _ = ctrl.perform(setDel, with: self) }
                }
            }
            let startSel = NSSelectorFromString("startPictureInPicture")
            if let ctrl = pipController, ctrl.responds(to: startSel) {
                pipTransitionInFlight = true
                inFlightPipTarget = true
                inFlightPipGen = requestGen
                _ = ctrl.perform(startSel)
            } else {
                desiredPipRequested = pipEnabled
                emitPip(active: pipEnabled, rejected: true, requestGen: requestGen)
            }
        } else if let ctrl = pipController, pipEnabled {
            let stopSel = NSSelectorFromString("stopPictureInPicture")
            if ctrl.responds(to: stopSel) {
                pipTransitionInFlight = true
                inFlightPipTarget = false
                inFlightPipGen = requestGen
                _ = ctrl.perform(stopSel)
            } else {
                desiredPipRequested = true
                emitPip(active: true, rejected: true, requestGen: requestGen)
            }
        } else if pipEnabled {
            desiredPipRequested = true
            emitPip(active: true, rejected: true, requestGen: requestGen)
        } else if requestGen != 0 {
            emitPip(active: false, rejected: false, requestGen: requestGen)
        }
    }

    @objc func pictureInPictureControllerDidStartPictureInPicture(_ controller: AnyObject) {
        guard controller === pipController else { return }
        let matched = pipTransitionInFlight && inFlightPipTarget
        let finishedGen = matched ? inFlightPipGen : 0
        let hadQueuedNewer = pipTransitionInFlight && (desiredPipRequested != true || (desiredPipRequestGen != 0 && desiredPipRequestGen != inFlightPipGen))
        pipEnabled = true
        pipTransitionInFlight = false
        inFlightPipGen = 0
        if finishedGen == 0 && !hadQueuedNewer {
            desiredPipRequested = true
            desiredPipRequestGen = 0
        }
        emitPip(active: true, rejected: false, requestGen: finishedGen)
        if hadQueuedNewer { reconcileQueuedPipDesire(afterFinishedGen: finishedGen) }
    }

    @objc func pictureInPictureControllerDidStopPictureInPicture(_ controller: AnyObject) {
        guard controller === pipController else { return }
        let matched = pipTransitionInFlight && !inFlightPipTarget
        let finishedGen = matched ? inFlightPipGen : 0
        let hadQueuedNewer = pipTransitionInFlight && (desiredPipRequested != false || (desiredPipRequestGen != 0 && desiredPipRequestGen != inFlightPipGen))
        pipEnabled = false
        pipTransitionInFlight = false
        inFlightPipGen = 0
        if (finishedGen == 0 || matched) && !hadQueuedNewer {
            desiredPipRequested = false
            if finishedGen == 0 { desiredPipRequestGen = 0 }
        }
        emitPip(active: false, rejected: false, requestGen: finishedGen)
        if hadQueuedNewer { reconcileQueuedPipDesire(afterFinishedGen: finishedGen) }
    }

    @objc func pictureInPictureController(_ controller: AnyObject, failedToStartPictureInPictureWithError error: Error) {
        guard controller === pipController else { return }
        let finishedGen = pipTransitionInFlight ? inFlightPipGen : 0
        let hadQueuedNewer = pipTransitionInFlight && (desiredPipRequested != inFlightPipTarget || (desiredPipRequestGen != 0 && desiredPipRequestGen != inFlightPipGen))
        pipEnabled = false
        pipTransitionInFlight = false
        inFlightPipGen = 0
        if !hadQueuedNewer { desiredPipRequested = false }
        emitPip(active: false, rejected: true, requestGen: finishedGen)
        if hadQueuedNewer { reconcileQueuedPipDesire(afterFinishedGen: finishedGen) }
    }

    func unbindPlayer() {
        playerLayer.player = nil
    }

    private func applyFraming() {
        let natW: CGFloat
        let natH: CGFloat
        if videoWidth > 0 && videoHeight > 0 {
            natW = videoWidth
            natH = videoHeight
        } else if let sz = playerLayer.player?.currentItem?.presentationSize, sz.width > 0 && sz.height > 0 {
            natW = sz.width
            natH = sz.height
        } else {
            natW = 0
            natH = 0
        }
        let px = positionX.isFinite ? CGFloat(positionX) : 0.5
        let py = positionY.isFinite ? CGFloat(positionY) : 0.5
        let finVb = viewX.isFinite && viewY.isFinite && viewW.isFinite && viewH.isFinite
        let isFull = !finVb || (viewX == 0 && viewY == 0 && viewW == 1 && viewH == 1)
        let isPlain = isFull && px == 0.5 && py == 0.5 && resizeMode <= 2
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        defer { CATransaction.commit() }
        if isPlain || natW <= 0 || natH <= 0 || bounds.width <= 0 || bounds.height <= 0 {
            clipLayer.frame = bounds
            playerLayer.videoGravity = nvVideoGravity(for: resizeMode)
            playerLayer.frame = clipLayer.bounds
            return
        }
        let cx = (finVb ? CGFloat(viewX) : 0) * natW
        let cy = (finVb ? CGFloat(viewY) : 0) * natH
        let cw = (finVb ? CGFloat(viewW) : 1) * natW
        let ch = (finVb ? CGFloat(viewH) : 1) * natH
        guard cw > 0, ch > 0 else {
            clipLayer.frame = .zero
            playerLayer.frame = .zero
            return
        }
        let bw = bounds.width
        let bh = bounds.height
        let fw: CGFloat
        let fh: CGFloat
        switch resizeMode {
        case 1: // cover
            let s = max(bw / cw, bh / ch); fw = cw * s; fh = ch * s
        case 2: // fill
            fw = bw; fh = bh
        case 3: // none
            fw = cw; fh = ch
        case 4: // scaleDown
            let s = min(min(bw / cw, bh / ch), 1.0); fw = cw * s; fh = ch * s
        default: // contain
            let s = min(bw / cw, bh / ch); fw = cw * s; fh = ch * s
        }
        let ux = bounds.origin.x + (bw - fw) * px
        let uy = bounds.origin.y + (bh - fh) * py
        let sx = fw / cw
        let sy = fh / ch
        let imgX = ux - cx * sx
        let imgY = uy - cy * sy
        let imgW = natW * sx
        let imgH = natH * sy
        let x0 = max(max(bounds.origin.x, ux), imgX)
        let y0 = max(max(bounds.origin.y, uy), imgY)
        let x1 = min(min(bounds.maxX, ux + fw), imgX + imgW)
        let y1 = min(min(bounds.maxY, uy + fh), imgY + imgH)
        let visW = x1 - x0
        let visH = y1 - y0
        guard visW > 1e-4, visH > 1e-4 else {
            clipLayer.frame = .zero
            playerLayer.frame = .zero
            return
        }
        clipLayer.frame = CGRect(x: x0, y: y0, width: visW, height: visH)
        playerLayer.videoGravity = .resize
        playerLayer.frame = CGRect(x: imgX - x0, y: imgY - y0, width: imgW, height: imgH)
    }

    #if os(macOS)
    override var isFlipped: Bool { true }
    override func layout() {
        super.layout()
        applyFraming()
    }
    #elseif os(iOS)
    override func layoutSubviews() {
        super.layoutSubviews()
        applyFraming()
    }
    #endif
}

#if os(iOS)
final class VideoPlatformViewWrapper: NSObject, FlutterPlatformView {
    private let container: VideoContainerView

    init(container: VideoContainerView) {
        self.container = container
        super.init()
    }

    func view() -> UIView {
        container
    }
}
#endif

/// `FlutterPlatformViewFactory` registered under `io.github.nativeview.video/platform_view`.
final class VideoPlatformViewFactory: NSObject, FlutterPlatformViewFactory {
    private weak var plugin: NvVideoFlutterPlugin?

    init(plugin: NvVideoFlutterPlugin) {
        self.plugin = plugin
        super.init()
    }

    #if os(iOS)
    func createArgsCodec() -> FlutterMessageCodec & NSObjectProtocol {
        FlutterStandardMessageCodec.sharedInstance()
    }

    func create(
        withFrame frame: CGRect,
        viewIdentifier viewId: Int64,
        arguments args: Any?
    ) -> FlutterPlatformView {
        VideoPlatformViewWrapper(container: makeContainer(frame: frame, arguments: args))
    }
    #elseif os(macOS)
    func createArgsCodec() -> (FlutterMessageCodec & NSObjectProtocol)? {
        FlutterStandardMessageCodec.sharedInstance()
    }

    func create(withViewIdentifier viewId: Int64, arguments args: Any?) -> NSView {
        makeContainer(frame: .zero, arguments: args)
    }
    #endif

    private func makeContainer(frame: CGRect, arguments args: Any?) -> VideoContainerView {
        let params = args as? [String: Any] ?? [:]
        let sid = (params["sessionId"] as? NSNumber)?.intValue ?? 0
        let fit = (params["fit"] as? NSNumber)?.intValue ?? 0
        let controls = (params["controls"] as? NSNumber)?.boolValue ?? true
        let posterUri = params["posterUri"] as? String ?? ""
        let sampling = (params["sampling"] as? NSNumber)?.intValue ?? 0
        let posX = (params["positionX"] as? NSNumber)?.doubleValue ?? 0.5
        let posY = (params["positionY"] as? NSNumber)?.doubleValue ?? 0.5
        let vx = (params["viewX"] as? NSNumber)?.doubleValue ?? 0.0
        let vy = (params["viewY"] as? NSNumber)?.doubleValue ?? 0.0
        let vw = (params["viewW"] as? NSNumber)?.doubleValue ?? 1.0
        let vh = (params["viewH"] as? NSNumber)?.doubleValue ?? 1.0
        let pip = (params["pip"] as? NSNumber)?.boolValue ?? false
        let pipGen = (params["pipRequestGen"] as? NSNumber)?.intValue ?? 0
        let owner = plugin
        let container = VideoContainerView(
            frame: frame,
            sessionId: sid,
            resizeMode: fit,
            controls: controls,
            posterUri: posterUri,
            sampling: sampling,
            plugin: owner,
            positionX: posX,
            positionY: posY,
            viewX: vx,
            viewY: vy,
            viewW: vw,
            viewH: vh,
            pip: pip,
            pipRequestGen: pipGen
        )
        owner?.registerContainer(container, sessionId: sid)
        return container
    }
}
