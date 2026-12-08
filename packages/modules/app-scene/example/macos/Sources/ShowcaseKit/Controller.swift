import AppSceneHybridAbi
import CNvAbi
import Foundation
import NativeViewAppSceneApple
import NativeViewHost
import SwiftUI

public struct ShowcaseEventEntry: Identifiable, Equatable, Sendable {
    public let id: Int
    public let event: DecodedAppSceneEvent
}

public struct TrackedSurface: Identifiable, Equatable, Sendable {
    public let id: UInt32
    public var key: String
    public var singleton: Bool
    public var role: SurfaceRole
    public var title: String
    public var bounds: ScreenRect
    public var state: SceneState
    public var closePending: Bool
    public var hibernateOnDismiss: Bool
}

private final class EventSinkBridge: @unchecked Sendable {
    private let lock = NSLock()
    private var handler: (@Sendable (UInt32, [UInt8]) -> Void)?

    func setHandler(_ handler: (@Sendable (UInt32, [UInt8]) -> Void)?) {
        lock.lock()
        self.handler = handler
        lock.unlock()
    }

    func emit(eventId: UInt32, payload: [UInt8]) {
        lock.lock()
        let fn = handler
        lock.unlock()
        fn?(eventId, payload)
    }
}

private let showcaseDirectEmitFn: NvDirectEventSinkFn = { ctx, _, _, eventId, _, ptr, len in
    guard let ctx else { return ModStatus.invalidArg.rawValue }
    let bridge = Unmanaged<EventSinkBridge>.fromOpaque(ctx).takeUnretainedValue()
    let bytes: [UInt8] = (ptr != nil && len > 0) ? Array(UnsafeBufferPointer(start: ptr!, count: len)) : []
    bridge.emit(eventId: eventId, payload: bytes)
    return ModStatus.ok.rawValue
}

@MainActor
public final class AppSceneShowcaseController: ObservableObject {
    @Published public private(set) var capabilities: AppSceneCapabilities = AppSceneCapabilities()
    @Published public private(set) var displays: [DisplayInfo] = []
    @Published public private(set) var policy: PolicySnapshot = PolicySnapshot.current()
    @Published public private(set) var presence: AppPresence = .standard
    @Published public private(set) var activationPolicyRaw: UInt8 = 0
    @Published public var badgeDraft: String = "3"
    @Published public private(set) var activeBadge: String? = nil

    @Published public private(set) var surfaces: [TrackedSurface] = []
    @Published public var selectedSurfaceId: UInt32? = nil
    @Published public var titleDraft: String = "AppScene Settings"
    @Published public var vetoCloseRequests: Bool = false
    @Published public var autoRespondCloseRequests: Bool = true

    @Published public private(set) var statusMessage: String = "Ready"
    @Published public private(set) var lastError: String? = nil
    @Published public private(set) var lastProbeSummary: String? = nil
    @Published public private(set) var events: [ShowcaseEventEntry] = []

    private let host: NvAppSceneAppleHost
    private let bridge: EventSinkBridge
    public let realizer: SurfaceRealizer
    private let surfaceToken = NvSurfaceToken(surface_id: ShowcasePresets.rootSurfaceId, reload_gen: 1)
    private var nextEventId: Int = 1
    private var boundsBumpCount: Int = 0
    private var reanchorToggle: Bool = false

    public init() {
        let bridge = EventSinkBridge()
        let realizer = SurfaceRealizer()
        self.bridge = bridge
        self.realizer = realizer
        self.host = NvAppSceneAppleHost(delegate: realizer)

        realizer.onUserCloseRequest = { [weak self] surfaceId in
            self?.closeSurface(surfaceId: surfaceId, force: false)
        }
        realizer.onPopoverClosed = { [weak self] surfaceId in
            self?.closeSurface(surfaceId: surfaceId, force: false)
        }

        bridge.setHandler { [weak self] eventId, payload in
            let decoded = AppSceneEventDecoder.decode(eventId: eventId, payload: payload)
            DispatchQueue.main.async {
                MainActor.assumeIsolated {
                    self?.handleDecodedEvent(decoded)
                }
            }
        }
        let sink = NvDirectEventSink(
            sink_ctx: Unmanaged.passUnretained(bridge).toOpaque(),
            emit_fn: showcaseDirectEmitFn
        )
        host.setEventSink(sink)

        refreshCapabilities()
        refreshDisplays()
        refreshHostIntrospection()
    }

    deinit {
        bridge.setHandler(nil)
        host.setDelegate(nil)
        host.shutdown()
        let realizer = self.realizer
        if Thread.isMainThread {
            MainActor.assumeIsolated {
                realizer.onUserCloseRequest = nil
                realizer.onPopoverClosed = nil
                realizer.teardownAll()
            }
        } else {
            DispatchQueue.main.async {
                MainActor.assumeIsolated {
                    realizer.onUserCloseRequest = nil
                    realizer.onPopoverClosed = nil
                    realizer.teardownAll()
                }
            }
        }
    }

    public func activationPolicyForTesting() -> UInt8 {
        host.activationPolicyForTesting()
    }

    public func badgeLabelForTesting() -> String? {
        host.badgeLabelForTesting()
    }

    public var secondarySurfaceId: UInt32? {
        surfaces.first(where: { $0.role == .secondary })?.id
    }

    public var floatingSurfaceId: UInt32? {
        surfaces.first(where: { $0.role == .floatingPanel })?.id
    }

    public var flyoutSurfaceId: UInt32? {
        surfaces.first(where: { $0.role == .anchoredFlyout })?.id
    }

    public var sheetSurfaceId: UInt32? {
        surfaces.first(where: { $0.role == .sheet })?.id
    }

    public var selectedSurface: TrackedSurface? {
        guard let selectedSurfaceId else { return surfaces.first }
        return surfaces.first(where: { $0.id == selectedSurfaceId }) ?? surfaces.first
    }

    public func refreshCapabilities() {
        do {
            capabilities = try host.capabilities(surface: surfaceToken)
            lastError = nil
            statusMessage = "Loaded NvAppSceneAppleHost capabilities"
        } catch {
            lastError = "capabilities failed: \(error)"
        }
    }

    public func refreshDisplays() {
        do {
            displays = try host.listDisplays(surface: surfaceToken)
            lastError = nil
            statusMessage = "Listed \(displays.count) display(s) via NSScreen"
        } catch {
            lastError = "listDisplays failed: \(error)"
        }
    }

    public func setPresence(_ next: AppPresence) {
        do {
            try host.setAppPresence(surface: surfaceToken, presence: next)
            presence = next
            refreshHostIntrospection()
            lastError = nil
            statusMessage = "Applied AppPresence.\(ShowcasePresets.presenceLabel(next)) (NSApp: \(ShowcasePresets.activationPolicyLabel(activationPolicyRaw)))"
        } catch {
            lastError = "setAppPresence failed: \(error)"
        }
    }

    public func applyBadge(_ label: String?) {
        let normalized: String? = (label?.isEmpty == true) ? nil : label
        do {
            try host.setAppBadge(surface: surfaceToken, label: normalized)
            activeBadge = normalized
            refreshHostIntrospection()
            lastError = nil
            statusMessage = normalized == nil ? "Cleared Dock tile badge" : "Set Dock tile badge to \"\(normalized!)\""
        } catch {
            lastError = "setAppBadge failed: \(error)"
        }
    }

    @discardableResult
    public func openSecondary() -> UInt32? {
        openSurface(ShowcasePresets.secondarySpec())
    }

    @discardableResult
    public func toggleSecondary() -> UInt32? {
        toggleSurface(ShowcasePresets.secondarySpec())
    }

    @discardableResult
    public func openFloatingPanel() -> UInt32? {
        openSurface(ShowcasePresets.floatingPanelSpec())
    }

    @discardableResult
    public func toggleFloatingPanel() -> UInt32? {
        toggleSurface(ShowcasePresets.floatingPanelSpec())
    }

    @discardableResult
    public func toggleFlyout() -> UInt32? {
        toggleSurface(ShowcasePresets.flyoutSpec())
    }

    @discardableResult
    public func openSheet() -> UInt32? {
        let parentId = secondarySurfaceId ?? ShowcasePresets.rootSurfaceId
        return openSurface(ShowcasePresets.sheetSpec(parentSurfaceId: parentId))
    }

    @discardableResult
    public func openSurface(_ spec: SurfaceOpenSpec) -> UInt32? {
        do {
            let sid = try host.openSurface(surface: surfaceToken, spec: spec)
            let tracked = upsertTrackedSurface(surfaceId: sid, spec: spec)
            selectedSurfaceId = sid
            titleDraft = tracked.title
            refreshHostIntrospection()
            lastError = nil
            statusMessage = "Opened \(ShowcasePresets.roleLabel(spec.role)) \"\(spec.surfaceKey)\" (#\(sid))"
            return sid
        } catch {
            lastError = "openSurface(\(spec.surfaceKey)) failed: \(error)"
            return nil
        }
    }

    @discardableResult
    public func toggleSurface(_ spec: SurfaceOpenSpec) -> UInt32? {
        do {
            let maybeId = try host.toggleSurface(surface: surfaceToken, spec: spec)
            if let sid = maybeId {
                let tracked = upsertTrackedSurface(surfaceId: sid, spec: spec, singletonOverride: true)
                selectedSurfaceId = sid
                titleDraft = tracked.title
                statusMessage = "Toggled ON \(ShowcasePresets.roleLabel(spec.role)) \"\(spec.surfaceKey)\" (#\(sid))"
            } else {
                if let idx = surfaces.firstIndex(where: { $0.singleton && $0.key == spec.surfaceKey }) {
                    if surfaces[idx].hibernateOnDismiss {
                        surfaces[idx].state = .hibernated
                    } else {
                        surfaces.remove(at: idx)
                        syncSelection()
                    }
                }
                statusMessage = "Toggled OFF \(ShowcasePresets.roleLabel(spec.role)) \"\(spec.surfaceKey)\""
            }
            refreshHostIntrospection()
            lastError = nil
            return maybeId
        } catch {
            lastError = "toggleSurface(\(spec.surfaceKey)) failed: \(error)"
            return nil
        }
    }

    public func focusSurface(_ surfaceId: UInt32) {
        do {
            try host.focusSurface(surface: surfaceToken, surfaceId: surfaceId)
            selectedSurfaceId = surfaceId
            lastError = nil
            statusMessage = "Focused surface #\(surfaceId)"
        } catch {
            lastError = "focusSurface(#\(surfaceId)) failed: \(error)"
        }
    }

    public func updateTitle(surfaceId: UInt32, title: String) {
        do {
            try host.setSurfaceTitle(surface: surfaceToken, surfaceId: surfaceId, title: title)
            if let idx = surfaces.firstIndex(where: { $0.id == surfaceId }) {
                surfaces[idx].title = title
            }
            lastError = nil
            statusMessage = "Updated surface #\(surfaceId) title to \"\(title)\""
        } catch {
            lastError = "setSurfaceTitle(#\(surfaceId)) failed: \(error)"
        }
    }

    public func updateBounds(surfaceId: UInt32, bounds: ScreenRect) {
        do {
            try host.setSurfaceBounds(surface: surfaceToken, surfaceId: surfaceId, bounds: bounds)
            if let idx = surfaces.firstIndex(where: { $0.id == surfaceId }) {
                surfaces[idx].bounds = bounds
            }
            lastError = nil
            statusMessage = "Updated surface #\(surfaceId) bounds to \(Int(bounds.x)),\(Int(bounds.y)) \(Int(bounds.width))x\(Int(bounds.height))"
        } catch {
            lastError = "setSurfaceBounds(#\(surfaceId)) failed: \(error)"
        }
    }

    public func bumpBounds(surfaceId: UInt32) {
        boundsBumpCount += 1
        let offset = Float((boundsBumpCount % 4) * 24)
        let rect = ScreenRect(
            x: 100 + offset,
            y: 100 + offset,
            width: 440 + offset,
            height: 300 + offset / 2
        )
        updateBounds(surfaceId: surfaceId, bounds: rect)
    }

    public func setSurfaceState(surfaceId: UInt32, state: SceneState) {
        do {
            try host.setSurfaceState(surface: surfaceToken, surfaceId: surfaceId, state: state)
            if let idx = surfaces.firstIndex(where: { $0.id == surfaceId }) {
                surfaces[idx].state = state
            }
            refreshHostIntrospection()
            lastError = nil
            statusMessage = "Set surface #\(surfaceId) state to \(ShowcasePresets.sceneStateLabel(state))"
        } catch {
            lastError = "setSurfaceState(#\(surfaceId)) failed: \(error)"
        }
    }

    public func reanchorFlyout() {
        guard let sid = flyoutSurfaceId else {
            lastError = "Open the anchored flyout first."
            return
        }
        reanchorToggle.toggle()
        let rect = reanchorToggle
            ? ScreenRect(x: 520, y: 24, width: 28, height: 24)
            : ScreenRect(x: 320, y: 24, width: 28, height: 24)
        do {
            try host.reanchorFlyout(surface: surfaceToken, spec: ShowcasePresets.reanchorSpec(surfaceId: sid, anchor: rect))
            lastError = nil
            statusMessage = "Reanchored flyout #\(sid) to (\(Int(rect.x)), \(Int(rect.y)))"
        } catch {
            lastError = "reanchorFlyout(#\(sid)) failed: \(error)"
        }
    }

    public func closeSurface(surfaceId: UInt32, force: Bool) {
        do {
            try host.closeSurface(surface: surfaceToken, surfaceId: surfaceId, force: force)
            if let idx = surfaces.firstIndex(where: { $0.id == surfaceId }) {
                if force {
                    surfaces.remove(at: idx)
                    syncSelection()
                    statusMessage = "Force-closed surface #\(surfaceId)"
                } else if surfaces[idx].hibernateOnDismiss {
                    surfaces[idx].state = .hibernated
                    statusMessage = "Hibernated surface #\(surfaceId)"
                } else {
                    surfaces[idx].closePending = true
                    statusMessage = "Requested close for surface #\(surfaceId) (veto=\(vetoCloseRequests))"
                }
            }
            refreshHostIntrospection()
            lastError = nil
        } catch {
            lastError = "closeSurface(#\(surfaceId), force=\(force)) failed: \(error)"
        }
    }

    public func respondCloseRequest(surfaceId: UInt32, allow: Bool) {
        do {
            try host.respondCloseRequest(surface: surfaceToken, surfaceId: surfaceId, allow: allow)
            if let idx = surfaces.firstIndex(where: { $0.id == surfaceId }) {
                if allow {
                    surfaces.remove(at: idx)
                    syncSelection()
                } else {
                    surfaces[idx].closePending = false
                }
            }
            refreshHostIntrospection()
            lastError = nil
            statusMessage = allow
                ? "Allowed close for surface #\(surfaceId)"
                : "Vetoed close for surface #\(surfaceId)"
        } catch {
            lastError = "respondCloseRequest(#\(surfaceId), allow=\(allow)) failed: \(error)"
        }
    }

    @discardableResult
    public func runValidationProbe(_ probe: ValidationProbe) -> Int32 {
        do {
            switch probe {
            case .emptySurfaceKey:
                var spec = ShowcasePresets.secondarySpec(key: "", singleton: false)
                spec.surfaceKey = ""
                _ = try host.openSurface(surface: surfaceToken, spec: spec)
            case .oversizedSurfaceKey:
                let key = String(repeating: "k", count: Int(nv_app_scene_max_surface_key_bytes()) + 1)
                _ = try host.openSurface(surface: surfaceToken, spec: ShowcasePresets.secondarySpec(key: key, singleton: false))
            case .controlCharSurfaceKey:
                _ = try host.openSurface(surface: surfaceToken, spec: ShowcasePresets.secondarySpec(key: "bad\u{07}key", singleton: false))
            case .oversizedTitle:
                let title = String(repeating: "t", count: Int(nv_app_scene_max_window_title_bytes()) + 1)
                _ = try host.openSurface(surface: surfaceToken, spec: ShowcasePresets.secondarySpec(key: "probe-title", title: title, singleton: false))
            case .nulTitle:
                _ = try host.openSurface(surface: surfaceToken, spec: ShowcasePresets.secondarySpec(key: "probe-nul", title: "a\0b", singleton: false))
            case .unknownWindowFlags:
                var spec = ShowcasePresets.secondarySpec(key: "probe-flags", singleton: false)
                spec.flags = 1 << 16
                _ = try host.openSurface(surface: surfaceToken, spec: spec)
            case .zeroWidthBounds:
                var spec = ShowcasePresets.secondarySpec(key: "probe-zero", singleton: false)
                spec.initialBounds.width = 0
                _ = try host.openSurface(surface: surfaceToken, spec: spec)
            case .nanBounds:
                var spec = ShowcasePresets.secondarySpec(key: "probe-nan", singleton: false)
                spec.initialBounds.x = .nan
                _ = try host.openSurface(surface: surfaceToken, spec: spec)
            case .minExceedsMaxSize:
                var spec = ShowcasePresets.secondarySpec(key: "probe-minmax", singleton: false)
                spec.minSize = Size2f(width: 500, height: 400)
                spec.maxSize = Size2f(width: 300, height: 300)
                _ = try host.openSurface(surface: surfaceToken, spec: spec)
            case .sheetMissingParent:
                _ = try host.openSurface(surface: surfaceToken, spec: ShowcasePresets.sheetSpec(parentSurfaceId: 0, key: "probe-sheet"))
            case .flyoutMissingAnchor:
                var spec = ShowcasePresets.flyoutSpec(key: "probe-flyout")
                spec.anchorKind = .none
                _ = try host.openSurface(surface: surfaceToken, spec: spec)
            case .oversizedAppBadge:
                let badge = String(repeating: "9", count: Int(nv_app_scene_max_app_badge_bytes()) + 1)
                try host.setAppBadge(surface: surfaceToken, label: badge)
            case .controlCharAppBadge:
                try host.setAppBadge(surface: surfaceToken, label: "1\u{07}")
            case .zeroSurfaceIdFocus:
                try host.focusSurface(surface: surfaceToken, surfaceId: 0)
            case .zeroSurfaceIdTitle:
                try host.setSurfaceTitle(surface: surfaceToken, surfaceId: 0, title: "Title")
            case .reanchorNoneAnchor:
                try host.reanchorFlyout(
                    surface: surfaceToken,
                    spec: FlyoutReanchorSpec(surfaceId: 2, anchorKind: .none, anchorId: 0, anchorRect: nil, preferredEdge: .auto)
                )
            }
            lastError = "Probe \(probe.label) unexpectedly succeeded"
            lastProbeSummary = "FAIL: \(probe.label) succeeded unexpectedly"
            return ModStatus.ok.rawValue
        } catch let err as DirectError {
            if case let .status(code) = err {
                if code == ModStatus.invalidArg.rawValue {
                    lastError = nil
                    lastProbeSummary = "PASS: \(probe.label) rejected with INVALID_ARG (\(code))"
                    statusMessage = lastProbeSummary!
                } else {
                    lastError = "Probe \(probe.label) returned unexpected status=\(code)"
                    lastProbeSummary = "FAIL: \(probe.label) returned status=\(code)"
                }
                return code
            }
            lastError = "Probe \(probe.label) threw unexpected DirectError: \(err)"
            return ModStatus.internalError.rawValue
        } catch {
            lastError = "Probe \(probe.label) threw unexpected error: \(error)"
            return ModStatus.internalError.rawValue
        }
    }

    @discardableResult
    public func runAllValidationProbes() -> Bool {
        var allPassed = true
        for probe in ValidationProbe.allCases {
            if runValidationProbe(probe) != ModStatus.invalidArg.rawValue {
                allPassed = false
                break
            }
        }
        if allPassed {
            lastError = nil
            lastProbeSummary = "PASS: All \(ValidationProbe.allCases.count) APP_SCENE_POLICY probes rejected with INVALID_ARG"
            statusMessage = lastProbeSummary!
        }
        return allPassed
    }

    public func clearEvents() {
        events.removeAll()
    }

    public func shutdown() {
        bridge.setHandler(nil)
        for surface in surfaces {
            try? host.closeSurface(surface: surfaceToken, surfaceId: surface.id, force: true)
        }
        realizer.onUserCloseRequest = nil
        realizer.onPopoverClosed = nil
        realizer.teardownAll()
        host.setDelegate(nil)
        try? host.setAppBadge(surface: surfaceToken, label: nil)
        try? host.setAppPresence(surface: surfaceToken, presence: .standard)
        surfaces.removeAll()
        selectedSurfaceId = nil
        activeBadge = nil
        presence = .standard
        host.shutdown()
        statusMessage = "Host shut down cleanly"
    }

    private func upsertTrackedSurface(
        surfaceId: UInt32,
        spec: SurfaceOpenSpec,
        singletonOverride: Bool? = nil
    ) -> TrackedSurface {
        if let idx = surfaces.firstIndex(where: { $0.id == surfaceId }) {
            surfaces[idx].state = .normal
            surfaces[idx].closePending = false
            return surfaces[idx]
        } else {
            let entry = TrackedSurface(
                id: surfaceId,
                key: spec.surfaceKey,
                singleton: singletonOverride ?? spec.singleton,
                role: spec.role,
                title: spec.title,
                bounds: spec.initialBounds,
                state: .normal,
                closePending: false,
                hibernateOnDismiss: spec.hibernateOnDismiss
            )
            surfaces.append(entry)
            return entry
        }
    }

    private func syncSelection() {
        if let selectedSurfaceId, surfaces.contains(where: { $0.id == selectedSurfaceId }) {
            return
        }
        selectedSurfaceId = surfaces.first?.id
    }

    private func refreshHostIntrospection() {
        activationPolicyRaw = host.activationPolicyForTesting()
        activeBadge = host.badgeLabelForTesting()
    }

    private func handleDecodedEvent(_ event: DecodedAppSceneEvent) {
        events.insert(ShowcaseEventEntry(id: nextEventId, event: event), at: 0)
        nextEventId += 1
        if events.count > 60 {
            events.removeLast(events.count - 60)
        }

        switch event {
        case let .displaysChanged(updated):
            displays = updated
        case let .presenceChanged(updated):
            presence = updated
            refreshHostIntrospection()
        case let .surfaceStateChanged(surfaceId, state):
            if let idx = surfaces.firstIndex(where: { $0.id == surfaceId }) {
                surfaces[idx].state = state
            }
        case let .surfaceBoundsChanged(update):
            if let idx = surfaces.firstIndex(where: { $0.id == update.surfaceId }) {
                surfaces[idx].bounds = ScreenRect(
                    x: update.x,
                    y: update.y,
                    width: update.width,
                    height: update.height
                )
            }
        case let .surfaceLifecycle(surfaceId, kind):
            if kind == .closeRequested {
                if let idx = surfaces.firstIndex(where: { $0.id == surfaceId }) {
                    surfaces[idx].closePending = true
                }
                if autoRespondCloseRequests {
                    respondCloseRequest(surfaceId: surfaceId, allow: !vetoCloseRequests)
                }
            } else if kind == .closed {
                surfaces.removeAll { $0.id == surfaceId }
                syncSelection()
                refreshHostIntrospection()
            } else if kind == .hibernated {
                if let idx = surfaces.firstIndex(where: { $0.id == surfaceId }) {
                    surfaces[idx].state = .hibernated
                }
            } else if kind == .shown {
                if let idx = surfaces.firstIndex(where: { $0.id == surfaceId }) {
                    surfaces[idx].state = .normal
                }
            }
        case let .decodeError(eventId, detail):
            lastError = "Event decode failed (eventId=\(eventId)): \(detail)"
        case .unknown:
            break
        }
    }
}
