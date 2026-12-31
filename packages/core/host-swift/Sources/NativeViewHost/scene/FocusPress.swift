public extension SceneReader {
    /// Whether `node` is live (current generation) and focusable per the runtime's `focusable` fact.
    func isFocusable(_ node: NodeId) -> Bool {
        guard !node.isNull, let idx = index(of: node), idx > 0 else { return false }
        return facts.focusableAt(UInt32(idx)) != 0
    }

    /// Focus target (`.null` blurs) of a primary press on `hit` (the deepest painted node): the nearest focusable
    /// ancestor-or-self, or `current` when the walk meets `Interaction.keep_focus_on_press` first (the keeper itself never
    /// takes focus). The port of `nativeview_engine::press_focus_target` ([INV:press-focus-conformance]).
    func pressFocusTarget(hit: NodeId, current: NodeId) -> NodeId {
        let interaction = table(key: NvTables.Interaction.key)
        var cur = hit.isNull ? nil : index(of: hit)
        for _ in 0..<nvMaxTreeDepth {
            guard let idx = cur, idx > 0 else { return .null }
            if let interaction, let row = tableRow(interaction, forNode: idx),
               interaction.bool(row, NvTables.Interaction.keepFocusOnPress) == true
            {
                return current
            }
            if facts.focusableAt(UInt32(idx)) != 0, let id = nodeId(at: idx) { return id }
            guard let nodeRow = row(idx), let next = index(of: NodeId(raw: nodeRow.parent)), next != idx else {
                return .null
            }
            cur = next
        }
        return .null
    }
}

/// Finds the press that moves the focus among the samples of all contacts: the port of `nativeview_engine::FocusPress`
/// ([INV:press-focus-conformance]).
///
/// - A mouse presses on the way down, with its primary button.
/// - A finger or a pen presses when it lifts: scrolling a page does not end an edit. It was the only contact, stayed within
///   the slop, lifted before the time of a long press, and no gesture took it.
///
/// Ask twice for each sample. `before` comes before the app hears of it, so that what the app focuses in answer to the release
/// of a finger keeps the focus. `after` comes with the answer of the core. Samples that go to a native control and not to the
/// core count too, with an empty answer.
public struct FocusPress: Sendable {
    /// One sample as the OS reports it, in logical points.
    public struct Sample: Sendable {
        public let event: InteractionEventId
        public let id: UInt32
        /// `nvPointerType*`.
        public let pointerType: UInt32
        public let button: Int
        public let x, y: Float
        public let timestampUs: UInt64

        public init(
            _ event: InteractionEventId, id: UInt32, pointerType: UInt32, button: Int = 0, x: Float, y: Float, timestampUs: UInt64
        ) {
            (self.event, self.id, self.pointerType, self.button) = (event, id, pointerType, button)
            (self.x, self.y, self.timestampUs) = (x, y, timestampUs)
        }
    }

    /// A finger that can still turn out to be a press.
    private struct Candidate {
        let down: Sample
        /// Whether the app captured the contact when it went down (`nil`: it has not answered yet).
        var isCaptured: Bool?
    }

    private let slop: Float
    private let longPressUs: UInt64
    private var down: Set<UInt32> = []
    private var candidate: Candidate?

    public init(slop: Float = Float(NvPressPolicy.touchSlopDp), longPressMs: UInt32 = UInt32(NvPressPolicy.longPressMs)) {
        self.slop = slop
        longPressUs = UInt64(longPressMs) * 1_000
        down.reserveCapacity(NvPressPolicy.maxActivePointers)
    }

    /// Whether `sample` ends the press of a finger or pen that moves the focus.
    public mutating func before(_ sample: Sample) -> Bool {
        guard sample.pointerType != nvPointerTypeMouse else { return false }
        switch sample.event {
        case .pointerDown:
            down.remove(sample.id)  // its release was lost
            candidate = down.isEmpty ? Candidate(down: sample) : nil
            down.insert(sample.id)
        case .pointerMove:
            if let c = candidate, c.down.id == sample.id, !isNear(sample, c.down) { candidate = nil }
        case .pointerUp:
            down.remove(sample.id)
            guard let c = candidate, c.down.id == sample.id else { return false }
            candidate = nil
            return isNear(sample, c.down) && sample.timestampUs < c.down.timestampUs + longPressUs
        case .pointerCancel:
            down.remove(sample.id)
            candidate = nil
        default: break
        }
        return false
    }

    /// Whether `sample`, which the core answered with the `NV_POINTER_OUTCOME_*` bits `outcome`, is the press of a mouse that
    /// moves the focus.
    public mutating func after(_ sample: Sample, outcome: UInt32) -> Bool {
        let isTaken = outcome & (nvPointerOutcomeConsumed | nvPointerOutcomeModalBarrier) != 0
        guard sample.pointerType != nvPointerTypeMouse else {
            return sample.event == .pointerDown && sample.button == 0 && !isTaken
        }
        // What captures every contact that goes down still gets presses. What captures one later started a gesture.
        let isClaimed = outcome & nvPointerOutcomeClaimed != 0
        let wasCaptured = candidate?.isCaptured ?? isClaimed
        candidate?.isCaptured = wasCaptured
        if isTaken || (isClaimed && !wasCaptured) { candidate = nil }
        return false
    }

    /// Forgets all contacts: the OS took them away, or the surface is gone.
    public mutating func clear() {
        down.removeAll()
        candidate = nil
    }

    private func isNear(_ a: Sample, _ b: Sample) -> Bool {
        let (dx, dy) = (a.x - b.x, a.y - b.y)
        return dx * dx + dy * dy <= slop * slop
    }
}
