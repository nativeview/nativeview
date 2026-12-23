import CoreGraphics
import Foundation
import NativeViewHost
import NativeViewLottieAppleCore
import NativeViewLottieDirect

public typealias NvLottieLoopMode = NvLottieTables.Values.LottieLoopMode
public typealias NvLottieFit = NvLottieTables.Values.LottieFit

/// Decoded `nv.lottie` row (`NvLottieTables.Lottie`) using single-source `NvLottiePolicy` bounds.
public struct NvLottieProps: Equatable, Hashable, Sendable {
    public let assetId: UInt32
    public let playing: Bool
    public let loopMode: NvLottieLoopMode
    public let fit: NvLottieFit
    public let flags: UInt32
    public let speed: Float
    public let progress: Float
    public let startFrame: Float
    public let endFrame: Float
    public let reducedMotionFrame: Float
    public let playSeq: UInt32

    public var isReducedMotion: Bool {
        (flags & UInt32(NvLottiePolicy.lottieFlagReducedMotion)) != 0
    }

    public var hasScrub: Bool {
        progress.isFinite && progress >= 0.0
    }

    public init(
        assetId: UInt32 = 0,
        playing: Bool = true,
        loopMode: NvLottieLoopMode = .loop,
        fit: NvLottieFit = .contain,
        flags: UInt32 = 0,
        speed: Float = 1.0,
        progress: Float = -1.0,
        startFrame: Float = -1.0,
        endFrame: Float = -1.0,
        reducedMotionFrame: Float = -1.0,
        playSeq: UInt32 = 0
    ) {
        self.assetId = assetId
        self.playing = playing
        self.loopMode = loopMode
        self.fit = fit
        self.flags = flags
        self.speed = speed.isFinite ? min(16.0, max(-16.0, speed)) : 1.0
        self.progress = progress.isFinite ? progress : -1.0
        self.startFrame = startFrame.isFinite ? startFrame : -1.0
        self.endFrame = endFrame.isFinite ? endFrame : -1.0
        self.reducedMotionFrame = reducedMotionFrame.isFinite ? reducedMotionFrame : -1.0
        self.playSeq = playSeq
    }

    public static func decode(table: TableReader, row: Int) -> NvLottieProps {
        let assetId = table.resource(row, NvLottieTables.Lottie.asset) ?? 0
        let playing = table.bool(row, NvLottieTables.Lottie.playing) ?? true
        let loopMode = NvLottieLoopMode(rawValue: table.enumValue(row, NvLottieTables.Lottie.loopMode) ?? 1) ?? .loop
        let fit = NvLottieFit(rawValue: table.enumValue(row, NvLottieTables.Lottie.fit) ?? 0) ?? .contain
        let flags = table.u32(row, NvLottieTables.Lottie.lottieFlags) ?? 0
        let speed = table.f32(row, NvLottieTables.Lottie.speed) ?? 1.0
        let progress = table.f32(row, NvLottieTables.Lottie.progress) ?? -1.0
        let startFrame = table.f32(row, NvLottieTables.Lottie.startFrame) ?? -1.0
        let endFrame = table.f32(row, NvLottieTables.Lottie.endFrame) ?? -1.0
        let reducedMotionFrame = table.f32(row, NvLottieTables.Lottie.reducedMotionFrame) ?? -1.0
        let playSeq = table.u32(row, NvLottieTables.Lottie.playSeq) ?? 0
        return NvLottieProps(
            assetId: assetId,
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
        )
    }

    public func toCParams(baseOpacity: Float, visible: Bool) -> NvAppleLottieParams {
        NvAppleLottieParams(
            playing: playing,
            loop_mode: loopMode.rawValue,
            fit: fit.rawValue,
            flags: flags,
            speed: speed,
            progress: progress,
            start_frame: startFrame,
            end_frame: endFrame,
            reduced_motion_frame: reducedMotionFrame,
            play_seq: playSeq,
            base_opacity: baseOpacity,
            visible: visible
        )
    }
}
