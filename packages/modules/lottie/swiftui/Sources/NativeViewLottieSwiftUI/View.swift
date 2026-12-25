import CoreGraphics
import Foundation
import NativeViewHost
import NativeViewLottieApple
import NativeViewLottieAppleCore
import NativeViewLottieDirect
import SwiftUI

#if os(macOS)
import AppKit
#elseif canImport(UIKit) && !os(watchOS)
import UIKit
#endif

/// Thread-safe bounded cache mapping Lottie JSON source strings to compiled `nv.res.lottie` bytes.
public final class NvLottieAssetCache: @unchecked Sendable {
    public static let shared = NvLottieAssetCache()

    private let lock = NSLock()
    private let maxEntries: Int
    private var entries: [String: Data] = [:]
    private var insertionOrder: [String] = []

    public init(maxEntries: Int = 64) {
        self.maxEntries = max(1, maxEntries)
    }

    public var count: Int {
        lock.lock()
        defer { lock.unlock() }
        return entries.count
    }

    public func assetData(forJson json: String, client: LottieClient? = nil) -> Data? {
        lock.lock()
        if let cached = entries[json] {
            lock.unlock()
            return cached
        }
        lock.unlock()

        guard let bytes = try? (client ?? LottieClient()).parseJson(json), !bytes.isEmpty else {
            return nil
        }
        let data = Data(bytes)

        lock.lock()
        if entries[json] == nil {
            if insertionOrder.count >= maxEntries, let evicted = insertionOrder.first {
                insertionOrder.removeFirst()
                entries.removeValue(forKey: evicted)
            }
            insertionOrder.append(json)
            entries[json] = data
        }
        let result = entries[json] ?? data
        lock.unlock()
        return result
    }

    public func clear() {
        lock.lock()
        entries.removeAll(keepingCapacity: false)
        insertionOrder.removeAll(keepingCapacity: false)
        lock.unlock()
    }
}

/// Standalone SwiftUI `View` rendering an `NVLT` v2 Lottie animation via CoreGraphics (`NvAppleLottieView`).
public struct NvLottie: View {
    public let assetData: Data?
    public let props: NvLottieProps
    public let slotsData: Data?
    public let inheritedTextColor: Rgba?
    public let isRtl: Bool
    public let baseOpacity: Double
    public let onComplete: (@MainActor @Sendable () -> Void)?

    public init(
        assetData: Data?,
        props: NvLottieProps,
        slotsData: Data? = nil,
        inheritedTextColor: Rgba? = nil,
        isRtl: Bool = false,
        baseOpacity: Double = 1.0,
        onComplete: (@MainActor @Sendable () -> Void)? = nil
    ) {
        self.assetData = assetData
        self.props = props
        self.slotsData = slotsData
        self.inheritedTextColor = inheritedTextColor
        self.isRtl = isRtl
        self.baseOpacity = baseOpacity.isFinite ? min(1.0, max(0.0, baseOpacity)) : 1.0
        self.onComplete = onComplete
    }

    public init(
        assetData: Data?,
        playing: Bool = true,
        loopMode: NvLottieLoopMode = .loop,
        fit: NvLottieFit = .contain,
        speed: Float = 1.0,
        progress: Float = -1.0,
        startFrame: Float = -1.0,
        endFrame: Float = -1.0,
        reducedMotionFrame: Float = -1.0,
        playSeq: UInt32 = 0,
        reducedMotion: Bool = false,
        mirrorDirectional: Bool = false,
        inheritTextColor: Bool = false,
        tint: Rgba? = nil,
        slotsData: Data? = nil,
        inheritedTextColor: Rgba? = nil,
        isRtl: Bool = false,
        baseOpacity: Double = 1.0,
        onComplete: (@MainActor @Sendable () -> Void)? = nil
    ) {
        var flags: UInt32 = 0
        if reducedMotion { flags |= UInt32(NvLottiePolicy.lottieFlagReducedMotion) }
        if mirrorDirectional { flags |= UInt32(NvLottiePolicy.lottieFlagMirrorDirectional) }
        if inheritTextColor { flags |= UInt32(NvLottiePolicy.lottieFlagInheritTextColor) }
        self.init(
            assetData: assetData,
            props: NvLottieProps(
                playing: playing, loopMode: loopMode, fit: fit, flags: flags, speed: speed,
                progress: progress, startFrame: startFrame, endFrame: endFrame,
                reducedMotionFrame: reducedMotionFrame, playSeq: playSeq, tint: tint
            ),
            slotsData: slotsData, inheritedTextColor: inheritedTextColor, isRtl: isRtl,
            baseOpacity: baseOpacity, onComplete: onComplete
        )
    }

    public init(
        json: String, props: NvLottieProps, slotsData: Data? = nil,
        inheritedTextColor: Rgba? = nil, isRtl: Bool = false, baseOpacity: Double = 1.0,
        cache: NvLottieAssetCache = .shared, client: LottieClient? = nil,
        onComplete: (@MainActor @Sendable () -> Void)? = nil
    ) {
        self.init(
            assetData: cache.assetData(forJson: json, client: client), props: props,
            slotsData: slotsData, inheritedTextColor: inheritedTextColor, isRtl: isRtl,
            baseOpacity: baseOpacity, onComplete: onComplete
        )
    }

    public init(
        json: String, playing: Bool = true, loopMode: NvLottieLoopMode = .loop,
        fit: NvLottieFit = .contain, speed: Float = 1.0, progress: Float = -1.0,
        startFrame: Float = -1.0, endFrame: Float = -1.0, reducedMotionFrame: Float = -1.0,
        playSeq: UInt32 = 0, reducedMotion: Bool = false, mirrorDirectional: Bool = false,
        inheritTextColor: Bool = false, tint: Rgba? = nil, slotsData: Data? = nil,
        inheritedTextColor: Rgba? = nil, isRtl: Bool = false, baseOpacity: Double = 1.0,
        cache: NvLottieAssetCache = .shared, client: LottieClient? = nil,
        onComplete: (@MainActor @Sendable () -> Void)? = nil
    ) {
        self.init(
            assetData: cache.assetData(forJson: json, client: client), playing: playing,
            loopMode: loopMode, fit: fit, speed: speed, progress: progress, startFrame: startFrame,
            endFrame: endFrame, reducedMotionFrame: reducedMotionFrame, playSeq: playSeq,
            reducedMotion: reducedMotion, mirrorDirectional: mirrorDirectional,
            inheritTextColor: inheritTextColor, tint: tint, slotsData: slotsData,
            inheritedTextColor: inheritedTextColor, isRtl: isRtl, baseOpacity: baseOpacity,
            onComplete: onComplete
        )
    }

    public var body: some View {
        #if !os(watchOS)
        NvPlatformLottieView(
            assetData: assetData, props: props, slotsData: slotsData,
            inheritedTextColor: inheritedTextColor, isRtl: isRtl,
            baseOpacity: baseOpacity, onComplete: onComplete
        )
        #else
        EmptyView()
        #endif
    }
}

#if !os(watchOS)
@MainActor
private func nvApplyLottie(_ p: NvPlatformLottieView, to view: NvAppleLottieView) {
    view.nvOnComplete = p.onComplete.map { cb in { MainActor.assumeIsolated { cb() } } }
    view.apply(
        p.props.toCParams(
            baseOpacity: Float(p.baseOpacity),
            visible: true,
            inheritedTextColor: p.inheritedTextColor,
            isRtl: p.isRtl
        ),
        assetData: p.assetData,
        slotsData: p.slotsData
    )
}

private struct NvPlatformLottieView {
    let assetData: Data?, props: NvLottieProps, slotsData: Data?, inheritedTextColor: Rgba?, isRtl: Bool
    let baseOpacity: Double, onComplete: (@MainActor @Sendable () -> Void)?
}

#if os(macOS)
extension NvPlatformLottieView: NSViewRepresentable {
    func makeNSView(context: Context) -> NvAppleLottieView {
        let view = NvAppleLottieView(frame: .zero)
        nvApplyLottie(self, to: view)
        return view
    }

    func updateNSView(_ nsView: NvAppleLottieView, context: Context) {
        nvApplyLottie(self, to: nsView)
    }
}
#elseif canImport(UIKit)
extension NvPlatformLottieView: UIViewRepresentable {
    func makeUIView(context: Context) -> NvAppleLottieView {
        let view = NvAppleLottieView(frame: .zero)
        nvApplyLottie(self, to: view)
        return view
    }

    func updateUIView(_ uiView: NvAppleLottieView, context: Context) {
        nvApplyLottie(self, to: uiView)
    }
}
#endif
#endif
