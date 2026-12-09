/// The in-flight presses of the close-request keys (`isCloseRequestKey`,
/// [INV:close-request-single-path]): whether a host consumes each press and whether its UP is
/// forwarded at all. Every first DOWN of a close key starts a press, and so does a repeat with no
/// press in flight (its first DOWN went elsewhere: the repeat is the press's first DOWN here, its
/// UP is paired with it); whether it is consumed is
/// decided there, from the `close_target` scene fact, and kept for its repeats and its UP (the
/// overlay is closed by the time the UP arrives). An UP without a recorded DOWN (its DOWN went
/// elsewhere, or a platform already synthesized the whole press, as AppKit's `cancelOperation:`
/// does before the real `keyUp:`) is dropped: never forwarded, never consumed. Other keys pass
/// through untracked. The host forwards every DOWN, and every UP this answers `forward` for.
public struct CloseKeyPress: Sendable {
    /// The verdict on one UP.
    public struct Up: Equatable, Sendable {
        /// Forward the UP to the runtime (its DOWN was recorded, or it is no close key).
        public let forward: Bool
        /// The host consumes the UP (its press was consumed).
        public let consumed: Bool
    }

    /// Bit `i`: the press of `CloseRequestKey.all[i]` is in flight / consumed.
    private var inFlight: UInt8 = 0
    private var consumed: UInt8 = 0

    public init() {}

    private static func bit(_ key: String) -> UInt8 {
        CloseRequestKey.all.firstIndex(of: key).map { 1 << $0 } ?? 0
    }

    /// A DOWN of `key`; `closeTarget` is the last frame's fact (`0`: none). Returns whether it is consumed.
    public mutating func down(_ key: String, repeat isRepeat: Bool, closeTarget: UInt32) -> Bool {
        let b = Self.bit(key)
        if b != 0, !isRepeat || inFlight & b == 0 {
            inFlight |= b
            consumed = closeTarget != 0 ? consumed | b : consumed & ~b
        }
        return inFlight & consumed & b != 0
    }

    /// The UP of `key`: forwarded iff its DOWN was recorded (or it is no close key), consumed iff
    /// its press was.
    public mutating func up(_ key: String) -> Up {
        let b = Self.bit(key)
        guard b != 0 else { return Up(forward: true, consumed: false) }
        guard inFlight & b != 0 else { return Up(forward: false, consumed: false) }
        defer {
            inFlight &= ~b
            consumed &= ~b
        }
        return Up(forward: true, consumed: consumed & b != 0)
    }
}
