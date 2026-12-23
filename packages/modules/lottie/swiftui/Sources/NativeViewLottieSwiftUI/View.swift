import CoreGraphics
import Foundation
import NativeViewLottieApple
import NativeViewLottieAppleCore
import NativeViewLottieDirect
import SwiftUI

#if os(macOS)
import AppKit
#elseif canImport(UIKit) && !os(watchOS)
import UIKit
#endif

/// Thread-safe bounded cache mapping Lottie JSON source strings to compiled `nv.res.lottie`
/// asset bytes so SwiftUI re-renders never re-parse unchanged JSON.
public final class NvLottieAssetCache: @unchecked Sendable {
    public static let shared = NvLottieAssetCache()

    private let lock = NSLock()
    private let maxEntries: Int
    private var entries: [String: Data] = [:]
    private var insertionOrder: [String] = []

    public init(maxEntries: Int = 64) {
        self.maxEntries = max(1, maxEntries)
    }

    /// Number of currently cached compiled assets.
    public var count: Int {
        lock.lock()
        defer { lock.unlock() }
        return entries.count
    }

    /// Returns cached compiled `nv.res.lottie` bytes for `json`, compiling once via `LottieClient`
    /// on cache miss. Returns `nil` if compilation fails (failures are not cached).
    public func assetData(forJson json: String, client: LottieClient? = nil) -> Data? {
        lock.lock()
        if let cached = entries[json] {
            lock.unlock()
            return cached
        }
        lock.unlock()

        let resolvedClient = client ?? LottieClient()
        guard let bytes = try? resolvedClient.parseJson(json), !bytes.isEmpty else {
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

    /// Removes all cached entries.
    public func clear() {
        lock.lock()
        entries.removeAll(keepingCapacity: false)
        insertionOrder.removeAll(keepingCapacity: false)
        lock.unlock()
    }
}

/// Standalone SwiftUI `View` rendering a Lottie animation via CoreGraphics (`NvAppleLottieView`)
/// with on-demand `CADisplayLink`/`CVDisplayLink` (0 Hz at rest).
///
/// Accepts either precompiled `nv.res.lottie` `assetData` (zero Rust/FFI dependency at render time)
/// or standard Lottie `json` (compiled once via `LottieClient` and cached by content string).
public struct NvLottie: View {
    public let assetData: Data?
    public let props: NvLottieProps
    public let baseOpacity: Double
    public let onComplete: (@MainActor @Sendable () -> Void)?

    /// Creates a Lottie view from precompiled `nv.res.lottie` bytes and explicit `NvLottieProps`.
    public init(
        assetData: Data?,
        props: NvLottieProps,
        baseOpacity: Double = 1.0,
        onComplete: (@MainActor @Sendable () -> Void)? = nil
    ) {
        self.assetData = assetData
        self.props = props
        self.baseOpacity = baseOpacity.isFinite ? min(1.0, max(0.0, baseOpacity)) : 1.0
        self.onComplete = onComplete
    }

    /// Creates a Lottie view from precompiled `nv.res.lottie` bytes with ergonomic playback options.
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
        baseOpacity: Double = 1.0,
        onComplete: (@MainActor @Sendable () -> Void)? = nil
    ) {
        let flags: UInt32 = reducedMotion ? UInt32(NvLottiePolicy.lottieFlagReducedMotion) : 0
        self.init(
            assetData: assetData,
            props: NvLottieProps(
                playing: playing,
                loopMode: loopMode,
                fit: fit,
                flags: flags,
                speed: speed,
                progress: progress,
                startFrame: startFrame,
                endFrame: endFrame,
                reducedMotionFrame: reducedMotionFrame,
                playSeq: playSeq
            ),
            baseOpacity: baseOpacity,
            onComplete: onComplete
        )
    }

    /// Creates a Lottie view from standard Lottie JSON and explicit `NvLottieProps`.
    /// JSON is compiled once via `LottieClient` and cached in `cache` so SwiftUI re-renders
    /// never re-parse unchanged JSON.
    public init(
        json: String,
        props: NvLottieProps,
        baseOpacity: Double = 1.0,
        cache: NvLottieAssetCache = .shared,
        client: LottieClient? = nil,
        onComplete: (@MainActor @Sendable () -> Void)? = nil
    ) {
        self.init(
            assetData: cache.assetData(forJson: json, client: client),
            props: props,
            baseOpacity: baseOpacity,
            onComplete: onComplete
        )
    }

    /// Creates a Lottie view from standard Lottie JSON with ergonomic playback options.
    /// JSON is compiled once via `LottieClient` and cached in `cache` so SwiftUI re-renders
    /// never re-parse unchanged JSON.
    public init(
        json: String,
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
        baseOpacity: Double = 1.0,
        cache: NvLottieAssetCache = .shared,
        client: LottieClient? = nil,
        onComplete: (@MainActor @Sendable () -> Void)? = nil
    ) {
        let flags: UInt32 = reducedMotion ? UInt32(NvLottiePolicy.lottieFlagReducedMotion) : 0
        self.init(
            assetData: cache.assetData(forJson: json, client: client),
            props: NvLottieProps(
                playing: playing,
                loopMode: loopMode,
                fit: fit,
                flags: flags,
                speed: speed,
                progress: progress,
                startFrame: startFrame,
                endFrame: endFrame,
                reducedMotionFrame: reducedMotionFrame,
                playSeq: playSeq
            ),
            baseOpacity: baseOpacity,
            onComplete: onComplete
        )
    }

    public var body: some View {
        #if !os(watchOS)
        NvPlatformLottieView(
            assetData: assetData,
            props: props,
            baseOpacity: baseOpacity,
            onComplete: onComplete
        )
        #else
        EmptyView()
        #endif
    }
}

#if !os(watchOS)
@MainActor
private func nvApplyLottie(
    assetData: Data?,
    props: NvLottieProps,
    baseOpacity: Double,
    onComplete: (@MainActor @Sendable () -> Void)?,
    to view: NvAppleLottieView
) {
    if let onComplete {
        view.nvOnComplete = {
            MainActor.assumeIsolated {
                onComplete()
            }
        }
    } else {
        view.nvOnComplete = nil
    }
    view.apply(props.toCParams(baseOpacity: Float(baseOpacity), visible: true), assetData: assetData)
}

#if os(macOS)
private struct NvPlatformLottieView: NSViewRepresentable {
    let assetData: Data?
    let props: NvLottieProps
    let baseOpacity: Double
    let onComplete: (@MainActor @Sendable () -> Void)?

    func makeNSView(context: Context) -> NvAppleLottieView {
        let view = NvAppleLottieView(frame: .zero)
        nvApplyLottie(
            assetData: assetData,
            props: props,
            baseOpacity: baseOpacity,
            onComplete: onComplete,
            to: view
        )
        return view
    }

    func updateNSView(_ nsView: NvAppleLottieView, context: Context) {
        nvApplyLottie(
            assetData: assetData,
            props: props,
            baseOpacity: baseOpacity,
            onComplete: onComplete,
            to: nsView
        )
    }
}
#elseif canImport(UIKit)
private struct NvPlatformLottieView: UIViewRepresentable {
    let assetData: Data?
    let props: NvLottieProps
    let baseOpacity: Double
    let onComplete: (@MainActor @Sendable () -> Void)?

    func makeUIView(context: Context) -> NvAppleLottieView {
        let view = NvAppleLottieView(frame: .zero)
        nvApplyLottie(
            assetData: assetData,
            props: props,
            baseOpacity: baseOpacity,
            onComplete: onComplete,
            to: view
        )
        return view
    }

    func updateUIView(_ uiView: NvAppleLottieView, context: Context) {
        nvApplyLottie(
            assetData: assetData,
            props: props,
            baseOpacity: baseOpacity,
            onComplete: onComplete,
            to: uiView
        )
    }
}
#endif
#endif
