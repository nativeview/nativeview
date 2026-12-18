import CoreGraphics

extension CGSize {
    /// Takes `proposed` when it is a drawable stage size (both sides positive) and returns the
    /// size kept, so a stage keeps its last real size through zero-sized layout passes.
    @discardableResult
    public mutating func adopt(_ proposed: CGSize?) -> CGSize {
        if let proposed, proposed.width > 0, proposed.height > 0 { self = proposed }
        return self
    }
}
