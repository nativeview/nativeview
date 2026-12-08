import AppKit
import CNvAbi
import NativeViewCameraApple
import NativeViewHost
import SwiftUI

/// Layer-backed `NSView` that mounts and synchronizes `AppleCameraHost`'s `AVCaptureVideoPreviewLayer`.
@MainActor
public final class CameraPreviewContainerView: NSView {
    private weak var desiredHost: AppleCameraHost?
    private var desiredSessionId: UInt32 = 0
    private weak var attachedHost: AppleCameraHost?
    private var attachedSessionId: UInt32 = 0
    private var detachedFromWindow: Bool = false
    private var currentResizeMode: UInt8 = UInt8(NvCameraTables.Values.CameraResizeMode.cover.rawValue)
    private var currentMirrorMode: UInt8 = UInt8(NvCameraTables.Values.CameraMirrorMode.auto.rawValue)
    private var currentOrientationLock: UInt8 = UInt8(NvCameraTables.Values.CameraOrientationLock.auto.rawValue)

    public private(set) var lastAttachStatus: Int32 = ModStatus.ok.rawValue
    public private(set) var layoutUpdateCount: Int = 0

    public override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        wantsLayer = true
        layer?.backgroundColor = NSColor.black.cgColor
        layer?.cornerRadius = 10
        layer?.masksToBounds = true
    }

    @available(*, unavailable)
    required init?(coder _: NSCoder) {
        fatalError("init(coder:) is not supported")
    }

    public var isAttached: Bool {
        attachedHost != nil && attachedSessionId != 0
    }

    @discardableResult
    public func syncPreview(
        host: AppleCameraHost,
        sessionId: UInt32,
        fit: NvCameraTables.Values.CameraResizeMode,
        mirror: NvCameraTables.Values.CameraMirrorMode,
        orientationLock: NvCameraTables.Values.CameraOrientationLock
    ) -> Int32 {
        let resizeRaw = UInt8(fit.rawValue)
        let mirrorRaw = UInt8(mirror.rawValue)
        let orientRaw = UInt8(orientationLock.rawValue)

        currentResizeMode = resizeRaw
        currentMirrorMode = mirrorRaw
        currentOrientationLock = orientRaw

        if sessionId == 0 {
            detach()
            lastAttachStatus = ModStatus.ok.rawValue
            return ModStatus.ok.rawValue
        }

        desiredHost = host
        desiredSessionId = sessionId

        if detachedFromWindow {
            detachLiveLayer()
            lastAttachStatus = ModStatus.ok.rawValue
            return ModStatus.ok.rawValue
        }

        if attachedHost === host && attachedSessionId == sessionId {
            let selfPtr = Unmanaged.passUnretained(self).toOpaque()
            host.updatePreviewLayout(
                targetViewOrLayer: selfPtr,
                isLayer: false,
                resizeMode: resizeRaw,
                mirrorMode: mirrorRaw,
                orientationLock: orientRaw
            )
            layoutUpdateCount += 1
            return lastAttachStatus
        }

        detachLiveLayer()
        return attachLiveLayer(host: host, sessionId: sessionId)
    }

    public func detach() {
        desiredHost = nil
        desiredSessionId = 0
        detachLiveLayer()
    }

    private func detachLiveLayer() {
        guard let host = attachedHost else {
            attachedSessionId = 0
            return
        }
        let selfPtr = Unmanaged.passUnretained(self).toOpaque()
        host.detachPreview(targetViewOrLayer: selfPtr, isLayer: false)
        attachedHost = nil
        attachedSessionId = 0
    }

    @discardableResult
    private func attachLiveLayer(host: AppleCameraHost, sessionId: UInt32) -> Int32 {
        let selfPtr = Unmanaged.passUnretained(self).toOpaque()
        let rc = host.attachPreview(
            sessionId: sessionId,
            targetViewOrLayer: selfPtr,
            isLayer: false,
            resizeMode: currentResizeMode,
            mirrorMode: currentMirrorMode,
            orientationLock: currentOrientationLock
        )
        lastAttachStatus = rc
        if rc == ModStatus.ok.rawValue {
            attachedHost = host
            attachedSessionId = sessionId
        }
        return rc
    }

    public override func layout() {
        super.layout()
        guard let host = attachedHost, attachedSessionId != 0 else { return }
        let selfPtr = Unmanaged.passUnretained(self).toOpaque()
        host.updatePreviewLayout(
            targetViewOrLayer: selfPtr,
            isLayer: false,
            resizeMode: currentResizeMode,
            mirrorMode: currentMirrorMode,
            orientationLock: currentOrientationLock
        )
        layoutUpdateCount += 1
    }

    public override func viewWillMove(toWindow newWindow: NSWindow?) {
        if newWindow == nil {
            detachedFromWindow = true
            detachLiveLayer()
        }
        super.viewWillMove(toWindow: newWindow)
    }

    public override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        guard window != nil else { return }
        detachedFromWindow = false
        guard !isAttached, let host = desiredHost, desiredSessionId != 0 else {
            return
        }
        _ = attachLiveLayer(host: host, sessionId: desiredSessionId)
    }
}

/// SwiftUI `NSViewRepresentable` bridging `CameraPreviewContainerView` to `AppleCameraHost`.
public struct CameraPreviewSurface: NSViewRepresentable {
    public let host: AppleCameraHost
    public let sessionId: UInt32
    public let fit: NvCameraTables.Values.CameraResizeMode
    public let mirror: NvCameraTables.Values.CameraMirrorMode
    public let orientationLock: NvCameraTables.Values.CameraOrientationLock

    public init(
        host: AppleCameraHost,
        sessionId: UInt32,
        fit: NvCameraTables.Values.CameraResizeMode,
        mirror: NvCameraTables.Values.CameraMirrorMode,
        orientationLock: NvCameraTables.Values.CameraOrientationLock
    ) {
        self.host = host
        self.sessionId = sessionId
        self.fit = fit
        self.mirror = mirror
        self.orientationLock = orientationLock
    }

    public func makeNSView(context _: Context) -> CameraPreviewContainerView {
        let view = CameraPreviewContainerView(frame: .zero)
        view.syncPreview(
            host: host,
            sessionId: sessionId,
            fit: fit,
            mirror: mirror,
            orientationLock: orientationLock
        )
        return view
    }

    public func updateNSView(_ nsView: CameraPreviewContainerView, context _: Context) {
        nsView.syncPreview(
            host: host,
            sessionId: sessionId,
            fit: fit,
            mirror: mirror,
            orientationLock: orientationLock
        )
    }

    public static func dismantleNSView(_ nsView: CameraPreviewContainerView, coordinator _: ()) {
        nsView.detach()
    }
}
