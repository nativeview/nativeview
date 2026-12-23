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

/// Camera preview aspect-fit policy matching `packages/modules/camera/src/preview.rs`.
public enum NvCameraPreviewFit: UInt8, Equatable, Sendable {
    case cover = 0
    case contain = 1
    case fill = 2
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
            }
        } else if sessionId > 0 {
            host.updatePreviewLayout(
                targetViewOrLayer: rawSelf,
                isLayer: false,
                resizeMode: fit.rawValue,
                mirrorMode: mirror.rawValue,
                orientationLock: orientationLock.rawValue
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

private struct NvPlatformCameraPreviewRepresentable: NSViewRepresentable {
    let host: AppleCameraHost
    let sessionId: UInt32
    let fit: NvCameraPreviewFit
    let mirror: NvCameraPreviewMirror
    let orientationLock: NvCameraPreviewOrientationLock
    let cornerRadius: CGFloat

    func makeNSView(context: Context) -> NvCameraPreviewContainerView {
        let view = NvCameraPreviewContainerView(frame: .zero)
        view.apply(
            host: host,
            sessionId: sessionId,
            fit: fit,
            mirror: mirror,
            orientationLock: orientationLock,
            cornerRadius: cornerRadius
        )
        return view
    }

    func updateNSView(_ nsView: NvCameraPreviewContainerView, context: Context) {
        nsView.apply(
            host: host,
            sessionId: sessionId,
            fit: fit,
            mirror: mirror,
            orientationLock: orientationLock,
            cornerRadius: cornerRadius
        )
    }

    static func dismantleNSView(_ nsView: NvCameraPreviewContainerView, coordinator: ()) {
        nsView.detach()
        nsView.removeFromSuperview()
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
            }
        } else if sessionId > 0 {
            host.updatePreviewLayout(
                targetViewOrLayer: rawSelf,
                isLayer: false,
                resizeMode: fit.rawValue,
                mirrorMode: mirror.rawValue,
                orientationLock: orientationLock.rawValue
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

private struct NvPlatformCameraPreviewRepresentable: UIViewRepresentable {
    let host: AppleCameraHost
    let sessionId: UInt32
    let fit: NvCameraPreviewFit
    let mirror: NvCameraPreviewMirror
    let orientationLock: NvCameraPreviewOrientationLock
    let cornerRadius: CGFloat

    func makeUIView(context: Context) -> NvCameraPreviewContainerView {
        let view = NvCameraPreviewContainerView(frame: .zero)
        view.apply(
            host: host,
            sessionId: sessionId,
            fit: fit,
            mirror: mirror,
            orientationLock: orientationLock,
            cornerRadius: cornerRadius
        )
        return view
    }

    func updateUIView(_ uiView: NvCameraPreviewContainerView, context: Context) {
        uiView.apply(
            host: host,
            sessionId: sessionId,
            fit: fit,
            mirror: mirror,
            orientationLock: orientationLock,
            cornerRadius: cornerRadius
        )
    }

    static func dismantleUIView(_ uiView: NvCameraPreviewContainerView, coordinator: ()) {
        uiView.detach()
        uiView.removeFromSuperview()
    }
}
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
    public let mirror: NvCameraPreviewMirror
    public let orientationLock: NvCameraPreviewOrientationLock
    public let cornerRadius: CGFloat

    public init(
        host: AppleCameraHost,
        sessionId: UInt32 = 0,
        fit: NvCameraPreviewFit = .cover,
        mirror: NvCameraPreviewMirror = .auto,
        orientationLock: NvCameraPreviewOrientationLock = .auto,
        cornerRadius: CGFloat = 0
    ) {
        self.host = host
        self.sessionId = sessionId
        self.fit = fit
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
            host: host,
            sessionId: sessionId,
            fit: fit,
            mirror: mirror,
            orientationLock: orientationLock,
            cornerRadius: cornerRadius
        )
        #endif
    }
}
#endif
