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
    public let tint: Rgba?
    public let slotsId: UInt32

    public var isReducedMotion: Bool {
        (flags & UInt32(NvLottiePolicy.lottieFlagReducedMotion)) != 0
    }

    public var mirrorDirectional: Bool {
        (flags & UInt32(NvLottiePolicy.lottieFlagMirrorDirectional)) != 0
    }

    public var inheritTextColor: Bool {
        (flags & UInt32(NvLottiePolicy.lottieFlagInheritTextColor)) != 0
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
        playSeq: UInt32 = 0,
        tint: Rgba? = nil,
        slotsId: UInt32 = 0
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
        self.tint = tint
        self.slotsId = slotsId
    }

    public static func decode(table: TableReader, row: Int) -> NvLottieProps {
        NvLottieProps(
            assetId: table.resource(row, NvLottieTables.Lottie.asset) ?? 0,
            playing: table.bool(row, NvLottieTables.Lottie.playing) ?? true,
            loopMode: NvLottieLoopMode(rawValue: table.enumValue(row, NvLottieTables.Lottie.loopMode) ?? 1) ?? .loop,
            fit: NvLottieFit(rawValue: table.enumValue(row, NvLottieTables.Lottie.fit) ?? 0) ?? .contain,
            flags: table.u32(row, NvLottieTables.Lottie.lottieFlags) ?? 0,
            speed: table.f32(row, NvLottieTables.Lottie.speed) ?? 1.0,
            progress: table.f32(row, NvLottieTables.Lottie.progress) ?? -1.0,
            startFrame: table.f32(row, NvLottieTables.Lottie.startFrame) ?? -1.0,
            endFrame: table.f32(row, NvLottieTables.Lottie.endFrame) ?? -1.0,
            reducedMotionFrame: table.f32(row, NvLottieTables.Lottie.reducedMotionFrame) ?? -1.0,
            playSeq: table.u32(row, NvLottieTables.Lottie.playSeq) ?? 0,
            tint: table.color(row, NvLottieTables.Lottie.tint),
            slotsId: table.resource(row, NvLottieTables.Lottie.slots) ?? 0
        )
    }

    public func toCParams(
        baseOpacity: Float,
        visible: Bool,
        inheritedTextColor: Rgba? = nil,
        isRtl: Bool = false
    ) -> NvAppleLottieParams {
        let primary = tint ?? (inheritTextColor ? inheritedTextColor : nil)
        return NvAppleLottieParams(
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
            visible: visible,
            has_primary_color: primary != nil,
            primary_color: primary?.packed ?? 0,
            mirror_x: isRtl && mirrorDirectional
        )
    }
}
