public extension NvBoxShadowsView {
    /// CSS Backgrounds 3: a shadow's blur radius is twice the standard deviation of its Gaussian.
    static let sigmaPerBlur: Float = 0.5

    /// The shadows as values, for hosts that keep them longer than the record's bytes.
    var shadows: [NvBoxShadow] { (0..<Int(shadowCount)).map(shadow) }
}
