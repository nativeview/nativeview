import Foundation

/// Monotonic shader clock shared by the standalone view and the scene painter.
package struct ShaderAnimationClock: Sendable {
    private var base: Float = 0
    private var accumulated: TimeInterval = 0
    private var start: TimeInterval?
    private var running = false

    package init() {}

    package mutating func sync(time: Float, animate: Bool, paused: Bool, reduced: Bool, now: TimeInterval) {
        if !animate || base != time {
            base = time
            accumulated = 0
            start = nil
        }
        running = animate && !paused
        setReducedMotion(reduced, now: now)
    }

    package mutating func setReducedMotion(_ reduced: Bool, now: TimeInterval) {
        if running && !reduced {
            if start == nil { start = now }
        } else if let start {
            accumulated += max(0, now - start)
            self.start = nil
        }
    }

    package func value(at now: TimeInterval) -> Float {
        let elapsed = accumulated + max(0, now - (start ?? now))
        return NvShaderUniformValue.sanitizeFloat(base + Float(elapsed))
    }
}
