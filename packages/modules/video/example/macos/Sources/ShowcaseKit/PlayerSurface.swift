import AppKit
import NativeViewVideoApple
import NativeViewVideoAppleCore
import SwiftUI

/// SwiftUI `NSViewRepresentable` mounting the native `NvAppleVideoPlayerView` (`AVPlayerLayer`)
/// backed by `AppleVideoHost.registryRef`.
public struct AppleVideoPlayerSurface: NSViewRepresentable {
    public let registry: NvVideoAppleRegistryRef
    public let sessionId: UInt32
    public let fit: NvVideoTables.Values.VideoResizeMode
    public let controls: Bool

    public init(
        registry: NvVideoAppleRegistryRef,
        sessionId: UInt32,
        fit: NvVideoTables.Values.VideoResizeMode,
        controls: Bool
    ) {
        self.registry = registry
        self.sessionId = sessionId
        self.fit = fit
        self.controls = controls
    }

    public func makeNSView(context _: Context) -> NvAppleVideoPlayerView {
        let view = NvAppleVideoPlayerView(frame: .zero, registry: registry)
        view.nvPlayerLayer.cornerRadius = 8
        view.nvPlayerLayer.masksToBounds = true
        sync(view)
        return view
    }

    public func updateNSView(_ nsView: NvAppleVideoPlayerView, context _: Context) {
        sync(nsView)
    }

    public static func dismantleNSView(_ nsView: NvAppleVideoPlayerView, coordinator _: ()) {
        nsView.detachSession()
    }

    private func sync(_ view: NvAppleVideoPlayerView) {
        if sessionId != 0 {
            view.attachSessionId(sessionId, fit: appleResizeMode(for: fit), controls: controls)
        } else {
            view.detachSession()
        }
    }
}

/// Offline preview stage displayed when running the deterministic In-Memory Driver.
struct InMemoryVideoStageView: View {
    let sessionId: UInt32
    let activeSource: String
    let fit: NvVideoTables.Values.VideoResizeMode
    let snapshot: VideoPlaybackSnapshot?

    var body: some View {
        ZStack {
            RoundedRectangle(cornerRadius: 8)
                .fill(Color(nsColor: .windowBackgroundColor).opacity(0.6))
                .overlay(
                    RoundedRectangle(cornerRadius: 8)
                        .strokeBorder(Color.secondary.opacity(0.35), lineWidth: 1)
                )

            VStack(spacing: 8) {
                Text(sessionId == 0 ? "No Active Video Session" : "In-Memory Session #\(sessionId)")
                    .font(.headline)
                if let snap = snapshot {
                    Text("\(formatPlaybackState(snap.state)) • Fit: \(videoResizeModeLabel(fit)) • \(snap.videoWidth)x\(snap.videoHeight)")
                        .font(.subheadline.monospacedDigit())
                        .foregroundStyle(.secondary)
                    if snap.durationMs > 0 {
                        ProgressView(
                            value: Double(min(snap.positionMs, snap.durationMs)),
                            total: Double(snap.durationMs)
                        )
                        .frame(maxWidth: 320)
                    }
                }
                if !activeSource.isEmpty {
                    Text(activeSource)
                        .font(.caption.monospaced())
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                        .truncationMode(.middle)
                        .padding(.horizontal, 16)
                }
            }
            .padding(16)
        }
    }
}
