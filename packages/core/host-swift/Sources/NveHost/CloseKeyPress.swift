/// Whether a host consumes the press of a close-request key (`isCloseRequestKey`,
/// [INV:close-request-single-path]). The answer is decided once, on the press's first DOWN, from
/// the `close_target` scene fact, and kept for its repeats and its UP: the overlay is closed by the
/// time the UP arrives, so the UP of a consumed press is still consumed and a lone UP (its DOWN went
/// elsewhere) never is. The host forwards every DOWN and UP as a plain key itself.
public struct CloseKeyPress: Sendable {
    /// The close key whose in-flight press is consumed, else `nil`.
    private var consumed: String?

    public init() {}

    /// A DOWN of `key`; `closeTarget` is the last frame's fact (`0`: none). Returns whether it is consumed.
    public mutating func down(_ key: String, repeat isRepeat: Bool, closeTarget: UInt32) -> Bool {
        if !isRepeat { consumed = closeTarget != 0 && isCloseRequestKey(key) ? key : nil }
        return key == consumed
    }

    /// The UP of `key`: consumed iff its DOWN was.
    public mutating func up(_ key: String) -> Bool {
        guard key == consumed else { return false }
        consumed = nil
        return true
    }
}
