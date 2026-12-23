import CoreGraphics
import Foundation
import NativeViewHost
import NativeViewParticlesAppleCore

public typealias NvParticleShape = NvParticlesTables.Values.ParticleShape
public typealias NvEmitterShape = NvParticlesTables.Values.EmitterShape
public typealias NvEmissionMode = NvParticlesTables.Values.EmissionMode

/// Built-in particle emitter presets matching Rust `ParticleSpec`.
public enum NvParticlesPreset: String, CaseIterable, Equatable, Hashable, Sendable {
    case confetti
    case sparkles
    case celebrationBurst
    case coinBurst
}

/// Decoded `nv.particles` row (`NvParticlesTables.Particles`) using single-source
/// `NvParticlesPolicy` defaults and bounds.
public struct NvParticlesProps: Equatable, Hashable, Sendable {
    public let shape: NvParticleShape
    public let emitterShape: NvEmitterShape
    public let mode: NvEmissionMode
    public let flags: UInt32
    public let burstSeq: UInt32
    public let count: UInt32
    public let birthRate: Float
    public let lifetimeMs: UInt32
    public let velocity: Float
    public let spreadDeg: Float
    public let directionDeg: Float
    public let gravity: Float
    public let drag: Float
    public let spinSpeed: Float
    public let scale: Float
    public let originX: Float
    public let originY: Float
    public let paletteLen: UInt32
    public let palette: [UInt32]

    public static var confettiPalette: [UInt32] {
        NvParticlesPolicy.particlesConfettiPaletteRgba.map { UInt32(truncatingIfNeeded: $0) }
    }

    public static var sparklePalette: [UInt32] {
        NvParticlesPolicy.particlesSparklePaletteRgba.map { UInt32(truncatingIfNeeded: $0) }
    }

    public static var coinPalette: [UInt32] {
        NvParticlesPolicy.particlesCoinPaletteRgba.map { UInt32(truncatingIfNeeded: $0) }
    }

    public static func confetti(
        burstSeq: UInt32 = 0,
        count: UInt32 = 72,
        mode: NvEmissionMode = .burst,
        flags: UInt32 = 0
    ) -> NvParticlesProps {
        NvParticlesProps(
            shape: .confetti,
            emitterShape: .line,
            mode: mode,
            flags: flags,
            burstSeq: burstSeq,
            count: count,
            birthRate: 28.0,
            lifetimeMs: 1700,
            velocity: 380.0,
            spreadDeg: 72.0,
            directionDeg: -90.0,
            gravity: 460.0,
            drag: 1.35,
            spinSpeed: 300.0,
            scale: 1.05,
            originX: 0.5,
            originY: 0.72,
            paletteLen: UInt32(NvParticlesPolicy.particlesMaxPaletteColors),
            palette: confettiPalette
        )
    }

    public static func sparkles(
        burstSeq: UInt32 = 0,
        count: UInt32 = 48,
        mode: NvEmissionMode = .burst,
        flags: UInt32 = 0
    ) -> NvParticlesProps {
        NvParticlesProps(
            shape: .sparkle,
            emitterShape: .circle,
            mode: mode,
            flags: flags,
            burstSeq: burstSeq,
            count: count,
            birthRate: 20.0,
            lifetimeMs: 1250,
            velocity: 110.0,
            spreadDeg: 360.0,
            directionDeg: -90.0,
            gravity: -25.0,
            drag: 1.8,
            spinSpeed: 140.0,
            scale: 1.15,
            originX: 0.5,
            originY: 0.5,
            paletteLen: UInt32(NvParticlesPolicy.particlesMaxPaletteColors),
            palette: sparklePalette
        )
    }

    public static func celebrationBurst(
        burstSeq: UInt32 = 0,
        count: UInt32 = 96,
        mode: NvEmissionMode = .burst,
        flags: UInt32 = 0
    ) -> NvParticlesProps {
        NvParticlesProps(
            shape: .star,
            emitterShape: .point,
            mode: mode,
            flags: flags,
            burstSeq: burstSeq,
            count: count,
            birthRate: 36.0,
            lifetimeMs: 1600,
            velocity: 340.0,
            spreadDeg: 360.0,
            directionDeg: -90.0,
            gravity: 300.0,
            drag: 1.1,
            spinSpeed: 260.0,
            scale: 1.1,
            originX: 0.5,
            originY: 0.48,
            paletteLen: UInt32(NvParticlesPolicy.particlesMaxPaletteColors),
            palette: confettiPalette
        )
    }

    public static func coinBurst(
        burstSeq: UInt32 = 0,
        count: UInt32 = 40,
        mode: NvEmissionMode = .burst,
        flags: UInt32 = 0
    ) -> NvParticlesProps {
        NvParticlesProps(
            shape: .circle,
            emitterShape: .point,
            mode: mode,
            flags: flags,
            burstSeq: burstSeq,
            count: count,
            birthRate: 18.0,
            lifetimeMs: 1450,
            velocity: 420.0,
            spreadDeg: 56.0,
            directionDeg: -90.0,
            gravity: 680.0,
            drag: 0.65,
            spinSpeed: 220.0,
            scale: 1.15,
            originX: 0.5,
            originY: 0.75,
            paletteLen: UInt32(NvParticlesPolicy.particlesMaxPaletteColors),
            palette: coinPalette
        )
    }

    public static func preset(
        _ preset: NvParticlesPreset,
        burstSeq: UInt32 = 0,
        mode: NvEmissionMode = .burst,
        flags: UInt32 = 0
    ) -> NvParticlesProps {
        switch preset {
        case .confetti:
            return .confetti(burstSeq: burstSeq, mode: mode, flags: flags)
        case .sparkles:
            return .sparkles(burstSeq: burstSeq, mode: mode, flags: flags)
        case .celebrationBurst:
            return .celebrationBurst(burstSeq: burstSeq, mode: mode, flags: flags)
        case .coinBurst:
            return .coinBurst(burstSeq: burstSeq, mode: mode, flags: flags)
        }
    }

    public func with(
        burstSeq: UInt32? = nil,
        mode: NvEmissionMode? = nil,
        flags: UInt32? = nil
    ) -> NvParticlesProps {
        NvParticlesProps(
            shape: shape,
            emitterShape: emitterShape,
            mode: mode ?? self.mode,
            flags: flags ?? self.flags,
            burstSeq: burstSeq ?? self.burstSeq,
            count: count,
            birthRate: birthRate,
            lifetimeMs: lifetimeMs,
            velocity: velocity,
            spreadDeg: spreadDeg,
            directionDeg: directionDeg,
            gravity: gravity,
            drag: drag,
            spinSpeed: spinSpeed,
            scale: scale,
            originX: originX,
            originY: originY,
            paletteLen: paletteLen,
            palette: palette
        )
    }

    public var isReducedMotion: Bool {
        (flags & UInt32(NvParticlesPolicy.particlesFlagReducedMotion)) != 0
    }

    public var isPaused: Bool {
        (flags & UInt32(NvParticlesPolicy.particlesFlagPaused)) != 0
    }

    public var clipsToBounds: Bool {
        (flags & UInt32(NvParticlesPolicy.particlesFlagClipToBounds)) != 0
    }

    public var effectiveCount: UInt32 {
        let cap = UInt32(NvParticlesPolicy.particlesMaxPoolCapacity)
        let clamped = min(max(count, 1), cap)
        if isReducedMotion {
            return min(clamped, UInt32(NvParticlesPolicy.particlesReducedMotionMaxCount))
        }
        return clamped
    }

    public static var baseSizePx: CGFloat {
        CGFloat(NvParticlesPolicy.particlesBaseSizePx)
    }

    public static var maxStepDtSeconds: Double {
        Double(NvParticlesPolicy.particlesMaxDtMs) * 0.001
    }

    public init(
        shape: NvParticleShape = .confetti,
        emitterShape: NvEmitterShape = .point,
        mode: NvEmissionMode = .burst,
        flags: UInt32 = 0,
        burstSeq: UInt32 = 0,
        count: UInt32 = UInt32(NvParticlesPolicy.particlesDefaultCount),
        birthRate: Float = Float(NvParticlesPolicy.particlesDefaultBirthRate),
        lifetimeMs: UInt32 = UInt32(NvParticlesPolicy.particlesDefaultLifetimeMs),
        velocity: Float = Float(NvParticlesPolicy.particlesDefaultVelocityPx),
        spreadDeg: Float = Float(NvParticlesPolicy.particlesDefaultSpreadDeg),
        directionDeg: Float = -90.0,
        gravity: Float = Float(NvParticlesPolicy.particlesDefaultGravityPx),
        drag: Float = Float(NvParticlesPolicy.particlesDefaultDragPct) / 100.0,
        spinSpeed: Float = Float(NvParticlesPolicy.particlesDefaultSpinDeg),
        scale: Float = Float(NvParticlesPolicy.particlesDefaultScalePct) / 100.0,
        originX: Float = 0.5,
        originY: Float = 0.5,
        paletteLen: UInt32 = UInt32(NvParticlesPolicy.particlesMaxPaletteColors),
        palette: [UInt32] = NvParticlesProps.confettiPalette
    ) {
        let maxPal = Int(NvParticlesPolicy.particlesMaxPaletteColors)
        var padded = Array(palette.prefix(maxPal))
        while padded.count < maxPal {
            padded.append(padded.first ?? 0xFFFFFFFF)
        }
        self.shape = shape
        self.emitterShape = emitterShape
        self.mode = mode
        self.flags = flags
        self.burstSeq = burstSeq
        self.count = min(max(count, 1), UInt32(NvParticlesPolicy.particlesMaxPoolCapacity))
        self.birthRate = birthRate.isFinite ? max(0.0, min(512.0, birthRate)) : Float(NvParticlesPolicy.particlesDefaultBirthRate)
        self.lifetimeMs = max(100, min(15_000, lifetimeMs))
        self.velocity = velocity.isFinite ? max(0.0, min(2400.0, velocity)) : Float(NvParticlesPolicy.particlesDefaultVelocityPx)
        self.spreadDeg = spreadDeg.isFinite ? max(0.0, min(360.0, spreadDeg)) : Float(NvParticlesPolicy.particlesDefaultSpreadDeg)
        self.directionDeg = directionDeg.isFinite ? directionDeg : -90.0
        self.gravity = gravity.isFinite ? max(-2000.0, min(4000.0, gravity)) : Float(NvParticlesPolicy.particlesDefaultGravityPx)
        self.drag = drag.isFinite ? max(0.0, min(12.0, drag)) : Float(NvParticlesPolicy.particlesDefaultDragPct) / 100.0
        self.spinSpeed = spinSpeed.isFinite ? max(0.0, min(2160.0, spinSpeed)) : Float(NvParticlesPolicy.particlesDefaultSpinDeg)
        self.scale = scale.isFinite ? max(0.2, min(6.0, scale)) : Float(NvParticlesPolicy.particlesDefaultScalePct) / 100.0
        self.originX = originX.isFinite ? max(0.0, min(1.0, originX)) : 0.5
        self.originY = originY.isFinite ? max(0.0, min(1.0, originY)) : 0.5
        self.paletteLen = min(max(paletteLen, 1), UInt32(NvParticlesPolicy.particlesMaxPaletteColors))
        self.palette = padded
    }

    public static func decode(table: TableReader, row: Int) -> NvParticlesProps {
        let shape = NvParticleShape(rawValue: table.enumValue(row, NvParticlesTables.Particles.shape) ?? 0) ?? .confetti
        let emitterShape = NvEmitterShape(rawValue: table.enumValue(row, NvParticlesTables.Particles.emitterShape) ?? 0) ?? .point
        let mode = NvEmissionMode(rawValue: table.enumValue(row, NvParticlesTables.Particles.mode) ?? 0) ?? .burst
        let flags = table.u32(row, NvParticlesTables.Particles.particleFlags) ?? 0
        let burstSeq = table.u32(row, NvParticlesTables.Particles.burstSeq) ?? 0
        let count = table.u32(row, NvParticlesTables.Particles.count) ?? UInt32(NvParticlesPolicy.particlesDefaultCount)
        let birthRate = table.f32(row, NvParticlesTables.Particles.birthRate) ?? Float(NvParticlesPolicy.particlesDefaultBirthRate)
        let lifetimeMs = table.u32(row, NvParticlesTables.Particles.lifetimeMs) ?? UInt32(NvParticlesPolicy.particlesDefaultLifetimeMs)
        let velocity = table.f32(row, NvParticlesTables.Particles.velocity) ?? Float(NvParticlesPolicy.particlesDefaultVelocityPx)
        let spreadDeg = table.f32(row, NvParticlesTables.Particles.spreadDeg) ?? Float(NvParticlesPolicy.particlesDefaultSpreadDeg)
        let directionDeg = table.f32(row, NvParticlesTables.Particles.directionDeg) ?? -90.0
        let gravity = table.f32(row, NvParticlesTables.Particles.gravity) ?? Float(NvParticlesPolicy.particlesDefaultGravityPx)
        let drag = table.f32(row, NvParticlesTables.Particles.drag) ?? (Float(NvParticlesPolicy.particlesDefaultDragPct) / 100.0)
        let spinSpeed = table.f32(row, NvParticlesTables.Particles.spinSpeed) ?? Float(NvParticlesPolicy.particlesDefaultSpinDeg)
        let scale = table.f32(row, NvParticlesTables.Particles.scale) ?? (Float(NvParticlesPolicy.particlesDefaultScalePct) / 100.0)
        let originX = table.f32(row, NvParticlesTables.Particles.originX) ?? 0.5
        let originY = table.f32(row, NvParticlesTables.Particles.originY) ?? 0.5
        let paletteLen = table.u32(row, NvParticlesTables.Particles.paletteLen) ?? UInt32(NvParticlesPolicy.particlesMaxPaletteColors)
        let c0 = table.color(row, NvParticlesTables.Particles.color0)?.packed ?? 0xFF5E3FF4
        let c1 = table.color(row, NvParticlesTables.Particles.color1)?.packed ?? 0xFF24BFFB
        let c2 = table.color(row, NvParticlesTables.Particles.color2)?.packed ?? 0xFF81B910
        let c3 = table.color(row, NvParticlesTables.Particles.color3)?.packed ?? 0xFFF8BD38
        let c4 = table.color(row, NvParticlesTables.Particles.color4)?.packed ?? 0xFFF755A8
        let c5 = table.color(row, NvParticlesTables.Particles.color5)?.packed ?? 0xFF1673F9
        return NvParticlesProps(
            shape: shape,
            emitterShape: emitterShape,
            mode: mode,
            flags: flags,
            burstSeq: burstSeq,
            count: count,
            birthRate: birthRate,
            lifetimeMs: lifetimeMs,
            velocity: velocity,
            spreadDeg: spreadDeg,
            directionDeg: directionDeg,
            gravity: gravity,
            drag: drag,
            spinSpeed: spinSpeed,
            scale: scale,
            originX: originX,
            originY: originY,
            paletteLen: paletteLen,
            palette: [c0, c1, c2, c3, c4, c5]
        )
    }

    public func toCParams(baseOpacity: Float, visible: Bool) -> NvAppleParticlesParams {
        NvAppleParticlesParams(
            shape: shape.rawValue,
            emitter_shape: emitterShape.rawValue,
            mode: mode.rawValue,
            reduced_motion: isReducedMotion,
            paused: isPaused,
            clip_to_bounds: clipsToBounds,
            burst_seq: burstSeq,
            count: count,
            reduced_max_count: UInt32(NvParticlesPolicy.particlesReducedMotionMaxCount),
            birth_rate: birthRate,
            lifetime_ms: lifetimeMs,
            velocity: velocity,
            spread_deg: spreadDeg,
            direction_deg: directionDeg,
            gravity: gravity,
            drag: drag,
            spin_speed: spinSpeed,
            scale: scale,
            origin_x: originX,
            origin_y: originY,
            palette_len: paletteLen,
            palette: (palette[0], palette[1], palette[2], palette[3], palette[4], palette[5]),
            base_opacity: baseOpacity,
            visible: visible
        )
    }
}
