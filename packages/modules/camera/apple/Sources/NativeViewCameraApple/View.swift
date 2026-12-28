#if canImport(SwiftUI)
import CoreGraphics
import Foundation
import SwiftUI

#if os(macOS)
import AppKit
import QuartzCore
#elseif canImport(UIKit) && !os(watchOS)
import QuartzCore
import UIKit
#endif

/// Camera preview aspect-fit policy matching `packages/modules/camera/src/table.rs`.
public enum NvCameraPreviewFit: UInt8, Equatable, Sendable {
    case cover = 0
    case contain = 1
    case fill = 2
    case none = 3
    case scaleDown = 4
}

/// Camera preview horizontal mirror policy matching `packages/modules/camera/src/preview.rs`.
public enum NvCameraPreviewMirror: UInt8, Equatable, Sendable {
    case auto = 0
    case never = 1
    case always = 2
}

/// Camera preview orientation lock matching `packages/modules/camera/src/preview.rs`.
public enum NvCameraPreviewOrientationLock: UInt8, Equatable, Sendable {
    case auto = 0
    case portrait = 1
    case landscapeLeft = 2
    case landscapeRight = 3
    case portraitUpsideDown = 4
}

#if os(macOS)
@MainActor
private final class NvCameraPreviewContainerView: NSView {
    var boundHost: AppleCameraHost?
    var boundSessionId: UInt32 = 0

    override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        wantsLayer = true
        layer?.masksToBounds = true
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("init(coder:) is not supported")
    }

    func apply(
        host: AppleCameraHost,
        sessionId: UInt32,
        fit: NvCameraPreviewFit,
        positionX: Float,
        positionY: Float,
        viewX: Float,
        viewY: Float,
        viewW: Float,
        viewH: Float,
        mirror: NvCameraPreviewMirror,
        orientationLock: NvCameraPreviewOrientationLock,
        cornerRadius: CGFloat
    ) {
        wantsLayer = true
        layer?.cornerRadius = cornerRadius
        layer?.masksToBounds = true
        let rawSelf = Unmanaged.passUnretained(self).toOpaque()
        if boundHost !== host || boundSessionId != sessionId {
            detach()
            if sessionId > 0 {
                boundHost = host
                boundSessionId = sessionId
                host.attachPreview(
                    sessionId: sessionId,
                    targetViewOrLayer: rawSelf,
                    isLayer: false,
                    resizeMode: fit.rawValue,
                    mirrorMode: mirror.rawValue,
                    orientationLock: orientationLock.rawValue
                )
                host.updatePreviewFraming(
                    targetViewOrLayer: rawSelf,
                    isLayer: false,
                    resizeMode: fit.rawValue,
                    mirrorMode: mirror.rawValue,
                    orientationLock: orientationLock.rawValue,
                    positionX: positionX,
                    positionY: positionY,
                    viewX: viewX,
                    viewY: viewY,
                    viewW: viewW,
                    viewH: viewH
                )
            }
        } else if sessionId > 0 {
            host.updatePreviewFraming(
                targetViewOrLayer: rawSelf,
                isLayer: false,
                resizeMode: fit.rawValue,
                mirrorMode: mirror.rawValue,
                orientationLock: orientationLock.rawValue,
                positionX: positionX,
                positionY: positionY,
                viewX: viewX,
                viewY: viewY,
                viewW: viewW,
                viewH: viewH
            )
        }
    }

    func detach() {
        if let h = boundHost, boundSessionId > 0 {
            let rawSelf = Unmanaged.passUnretained(self).toOpaque()
            h.detachPreview(targetViewOrLayer: rawSelf, isLayer: false)
        }
        boundHost = nil
        boundSessionId = 0
    }
}
#elseif canImport(UIKit) && !os(watchOS)
@MainActor
private final class NvCameraPreviewContainerView: UIView {
    var boundHost: AppleCameraHost?
    var boundSessionId: UInt32 = 0

    override init(frame: CGRect) {
        super.init(frame: frame)
        clipsToBounds = true
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("init(coder:) is not supported")
    }

    func apply(
        host: AppleCameraHost,
        sessionId: UInt32,
        fit: NvCameraPreviewFit,
        positionX: Float,
        positionY: Float,
        viewX: Float,
        viewY: Float,
        viewW: Float,
        viewH: Float,
        mirror: NvCameraPreviewMirror,
        orientationLock: NvCameraPreviewOrientationLock,
        cornerRadius: CGFloat
    ) {
        layer.cornerRadius = cornerRadius
        layer.masksToBounds = true
        let rawSelf = Unmanaged.passUnretained(self).toOpaque()
        if boundHost !== host || boundSessionId != sessionId {
            detach()
            if sessionId > 0 {
                boundHost = host
                boundSessionId = sessionId
                host.attachPreview(
                    sessionId: sessionId,
                    targetViewOrLayer: rawSelf,
                    isLayer: false,
                    resizeMode: fit.rawValue,
                    mirrorMode: mirror.rawValue,
                    orientationLock: orientationLock.rawValue
                )
                host.updatePreviewFraming(
                    targetViewOrLayer: rawSelf, isLayer: false, resizeMode: fit.rawValue,
                    mirrorMode: mirror.rawValue, orientationLock: orientationLock.rawValue,
                    positionX: positionX, positionY: positionY, viewX: viewX, viewY: viewY, viewW: viewW, viewH: viewH
                )
            }
        } else if sessionId > 0 {
            host.updatePreviewFraming(
                targetViewOrLayer: rawSelf, isLayer: false, resizeMode: fit.rawValue,
                mirrorMode: mirror.rawValue, orientationLock: orientationLock.rawValue,
                positionX: positionX, positionY: positionY, viewX: viewX, viewY: viewY, viewW: viewW, viewH: viewH
            )
        }
    }

    func detach() {
        if let h = boundHost, boundSessionId > 0 {
            let rawSelf = Unmanaged.passUnretained(self).toOpaque()
            h.detachPreview(targetViewOrLayer: rawSelf, isLayer: false)
        }
        boundHost = nil
        boundSessionId = 0
    }
}
#endif

#if os(macOS) || (canImport(UIKit) && !os(watchOS))
private struct NvPlatformCameraPreviewRepresentable {
    let host: AppleCameraHost
    let sessionId: UInt32
    let fit: NvCameraPreviewFit
    let positionX: Float
    let positionY: Float
    let viewX: Float
    let viewY: Float
    let viewW: Float
    let viewH: Float
    let mirror: NvCameraPreviewMirror
    let orientationLock: NvCameraPreviewOrientationLock
    let cornerRadius: CGFloat

    @MainActor
    func makePlatformView() -> NvCameraPreviewContainerView {
        let view = NvCameraPreviewContainerView(frame: .zero)
        updatePlatformView(view)
        return view
    }

    @MainActor
    func updatePlatformView(_ view: NvCameraPreviewContainerView) {
        view.apply(
            host: host, sessionId: sessionId, fit: fit,
            positionX: positionX, positionY: positionY, viewX: viewX, viewY: viewY, viewW: viewW, viewH: viewH,
            mirror: mirror, orientationLock: orientationLock, cornerRadius: cornerRadius
        )
    }

    @MainActor
    static func dismantlePlatformView(_ view: NvCameraPreviewContainerView) {
        view.detach()
        view.removeFromSuperview()
    }
}

#if os(macOS)
extension NvPlatformCameraPreviewRepresentable: NSViewRepresentable {
    func makeNSView(context _: Context) -> NvCameraPreviewContainerView { makePlatformView() }
    func updateNSView(_ nsView: NvCameraPreviewContainerView, context _: Context) { updatePlatformView(nsView) }
    static func dismantleNSView(_ nsView: NvCameraPreviewContainerView, coordinator _: ()) { dismantlePlatformView(nsView) }
}
#else
extension NvPlatformCameraPreviewRepresentable: UIViewRepresentable {
    func makeUIView(context _: Context) -> NvCameraPreviewContainerView { makePlatformView() }
    func updateUIView(_ uiView: NvCameraPreviewContainerView, context _: Context) { updatePlatformView(uiView) }
    static func dismantleUIView(_ uiView: NvCameraPreviewContainerView, coordinator _: ()) { dismantlePlatformView(uiView) }
}
#endif
#endif

/// Standalone SwiftUI camera preview view backed by `AVCaptureVideoPreviewLayer` via
/// ``AppleCameraHost``.
///
/// Mount directly in any SwiftUI hierarchy with a `sessionId` opened by `CameraClient` or
/// `AppleCameraHost`—no `NvSurfaceController` or `NvSceneView` required.
public struct NvCameraPreview: View {
    public let host: AppleCameraHost
    public let sessionId: UInt32
    public let fit: NvCameraPreviewFit
    public let positionX: Float
    public let positionY: Float
    public let viewX: Float
    public let viewY: Float
    public let viewW: Float
    public let viewH: Float
    public let mirror: NvCameraPreviewMirror
    public let orientationLock: NvCameraPreviewOrientationLock
    public let cornerRadius: CGFloat

    public init(
        host: AppleCameraHost,
        sessionId: UInt32 = 0,
        fit: NvCameraPreviewFit = .cover,
        positionX: Float = 0.5,
        positionY: Float = 0.5,
        viewX: Float = 0.0,
        viewY: Float = 0.0,
        viewW: Float = 1.0,
        viewH: Float = 1.0,
        mirror: NvCameraPreviewMirror = .auto,
        orientationLock: NvCameraPreviewOrientationLock = .auto,
        cornerRadius: CGFloat = 0
    ) {
        self.host = host
        self.sessionId = sessionId
        self.fit = fit
        self.positionX = positionX
        self.positionY = positionY
        self.viewX = viewX
        self.viewY = viewY
        self.viewW = viewW
        self.viewH = viewH
        self.mirror = mirror
        self.orientationLock = orientationLock
        self.cornerRadius = cornerRadius
    }

    public var body: some View {
        #if os(watchOS)
        RoundedRectangle(cornerRadius: cornerRadius)
            .fill(Color(.sRGB, red: 0.08, green: 0.09, blue: 0.11, opacity: 1.0))
        #else
        NvPlatformCameraPreviewRepresentable(
            host: host, sessionId: sessionId, fit: fit,
            positionX: positionX, positionY: positionY, viewX: viewX, viewY: viewY, viewW: viewW, viewH: viewH,
            mirror: mirror, orientationLock: orientationLock, cornerRadius: cornerRadius
        )
        #endif
    }
}
#endif
