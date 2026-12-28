import CNvAbi
import Foundation
import NativeViewHost
import NativeViewHostAbi
#if os(macOS)
import AppKit
#elseif canImport(UIKit)
import UIKit
#endif
#if canImport(BackgroundTasks) && !os(macOS)
@preconcurrency import BackgroundTasks
#endif

/// Apple lifecycle provider: AppKit/UIKit foreground-background notifications, unload-guard
/// tracking, and iOS/tvOS/visionOS `BGTaskScheduler` with periodic rescheduling.
public final class AppleAppLifecycleHost: AppLifecycleProvider, @unchecked Sendable {
    public typealias StateHandler = @Sendable (LifecycleSnapshot) -> Void
    public typealias PageHandler = @Sendable (PageTransitionEvent) -> Void
    public typealias TaskHandler = @Sendable (BackgroundTaskEvent) -> Void

    private struct Token: @unchecked Sendable { let raw: NSObjectProtocol }
    private struct Storage {
        var snapshot: LifecycleSnapshot
        var nextGuardId: UInt64 = 1
        var guards: [UInt64: String] = [:]
        var nextExecId: UInt64 = 1
        var tokens: [Token] = []
        #if canImport(BackgroundTasks) && !os(macOS)
        var activeTasks: [UInt64: (String, BGTask)] = [:]
        var periodic: [String: BackgroundTaskRequest] = [:]
        var registered: Set<String> = []
        #endif
    }

    private let state: NvLockedState<Storage>
    private let onStateChanged: StateHandler
    private let onPageTransition: PageHandler
    private let onBackgroundTask: TaskHandler

    public init(
        stateChanged: @escaping StateHandler = { _ in },
        pageTransition: @escaping PageHandler = { _ in },
        backgroundTask: @escaping TaskHandler = { _ in }
    ) {
        self.onStateChanged = stateChanged
        self.onPageTransition = pageTransition
        self.onBackgroundTask = backgroundTask
        let initial = LifecycleSnapshot(state: .active, visibility: .visible)
        self.state = NvLockedState(Storage(snapshot: initial))
        installObservers()
        #if canImport(BackgroundTasks) && !os(macOS)
        registerPermittedBackgroundTasksFromInfoPlist()
        #endif
        onStateChanged(initial)
    }

    deinit {
        let tokens = state.withLock { s -> [Token] in let t = s.tokens; s.tokens.removeAll(); return t }
        tokens.forEach { NotificationCenter.default.removeObserver($0.raw) }
    }

    public func hasActiveUnloadGuards() -> Bool { state.withLock { !$0.guards.isEmpty } }

    public func activeUnloadGuardReasons() -> [String] {
        state.withLock { s in s.guards.keys.sorted().compactMap { s.guards[$0] } }
    }

    #if canImport(BackgroundTasks) && !os(macOS)
    @discardableResult
    public func registerBackgroundTaskIdentifier(_ taskId: String, kind: BackgroundTaskKind = .appRefresh) -> Bool {
        if state.withLock({ $0.registered.contains(taskId) }) { return true }
        let ok = BGTaskScheduler.shared.register(forTaskWithIdentifier: taskId, using: nil) { [weak self] task in
            let resolved: BackgroundTaskKind = task is BGProcessingTask ? .processing : kind
            self?.handleSystemTask(task, taskId: taskId, kind: resolved)
        }
        if ok { state.withLock { _ = $0.registered.insert(taskId) } }
        return ok
    }

    private func registerPermittedBackgroundTasksFromInfoPlist() {
        let ids = Bundle.main.object(forInfoDictionaryKey: "BGTaskSchedulerPermittedIdentifiers") as? [String] ?? []
        for id in ids { _ = registerBackgroundTaskIdentifier(id) }
    }

    private func handleSystemTask(_ task: BGTask, taskId: String, kind: BackgroundTaskKind) {
        let execId = state.withLock { s -> UInt64 in
            let id = s.nextExecId; s.nextExecId = s.nextExecId &+ 1 == 0 ? 1 : s.nextExecId &+ 1
            s.activeTasks[id] = (taskId, task)
            return id
        }
        task.expirationHandler = { [weak self] in
            self?.onBackgroundTask(BackgroundTaskEvent(taskId: taskId, executionId: execId, kind: kind, expiring: true))
        }
        onBackgroundTask(BackgroundTaskEvent(taskId: taskId, executionId: execId, kind: kind, expiring: false))
    }

    private func submitBgRequest(_ request: BackgroundTaskRequest, delaySecs: UInt32) throws -> Bool {
        let bg: BGTaskRequest
        if request.kind == .processing {
            let p = BGProcessingTaskRequest(identifier: request.taskId)
            p.requiresNetworkConnectivity = request.requiresNetwork
            p.requiresExternalPower = request.requiresCharging
            bg = p
        } else {
            bg = BGAppRefreshTaskRequest(identifier: request.taskId)
        }
        if delaySecs > 0 { bg.earliestBeginDate = Date(timeIntervalSinceNow: TimeInterval(delaySecs)) }
        do {
            try BGTaskScheduler.shared.submit(bg)
            return true
        } catch let err as NSError where err.domain == BGTaskScheduler.errorDomain
            && err.code == BGTaskScheduler.Error.Code.unavailable.rawValue {
            return false
        } catch {
            throw DirectError.status(ModStatus.ioError.rawValue)
        }
    }
    #endif

    private func installObservers() {
        let nc = NotificationCenter.default
        let pairs: [(Notification.Name, AppState, VisibilityState, PageTransitionKind?)]
        #if os(macOS)
        pairs = [
            (NSApplication.didBecomeActiveNotification, .active, .visible, .pageShow),
            (NSApplication.didResignActiveNotification, .inactive, .visible, nil),
            (NSApplication.didHideNotification, .background, .hidden, .pageHide),
            (NSApplication.didUnhideNotification, .active, .visible, .pageShow),
            (NSApplication.willTerminateNotification, .detached, .hidden, .pageHide),
        ]
        #elseif canImport(UIKit)
        pairs = [
            (UIApplication.didBecomeActiveNotification, .active, .visible, .pageShow),
            (UIApplication.willResignActiveNotification, .inactive, .visible, nil),
            (UIApplication.didEnterBackgroundNotification, .background, .hidden, .pageHide),
            (UIApplication.willEnterForegroundNotification, .inactive, .visible, .pageShow),
            (UIApplication.willTerminateNotification, .detached, .hidden, .pageHide),
        ]
        #else
        pairs = []
        #endif
        let installed = pairs.map { (name, st, vis, page) in
            Token(raw: nc.addObserver(forName: name, object: nil, queue: .main) { [weak self] _ in
                self?.applyTransition(appState: st, visibility: vis, page: page)
            })
        }
        state.withLock { $0.tokens = installed }
    }

    private func applyTransition(appState: AppState, visibility: VisibilityState, page: PageTransitionKind?) {
        if let page { onPageTransition(PageTransitionEvent(kind: page, persisted: false)) }
        let changed: LifecycleSnapshot? = state.withLock { s in
            let next = LifecycleSnapshot(
                state: appState, visibility: visibility, persisted: s.snapshot.persisted,
                hasUnloadGuard: s.snapshot.hasUnloadGuard, activeGuardCount: s.snapshot.activeGuardCount
            )
            guard next != s.snapshot else { return nil }
            s.snapshot = next
            return next
        }
        if let changed { onStateChanged(changed) }
    }

    public func capabilities(surface: NvSurfaceToken) throws -> LifecycleCapabilities {
        #if canImport(BackgroundTasks) && !os(macOS)
        return LifecycleCapabilities(supportsVisibility: true, supportsPageTransition: true, supportsBeforeUnload: false, supportsBackgroundTasks: true, supportsBfcache: false)
        #else
        return LifecycleCapabilities(supportsVisibility: true, supportsPageTransition: true, supportsBeforeUnload: true, supportsBackgroundTasks: false, supportsBfcache: false)
        #endif
    }

    public func state(surface: NvSurfaceToken) throws -> LifecycleSnapshot { state.withLock { $0.snapshot } }

    public func registerUnloadGuard(surface: NvSurfaceToken, reason: String) throws -> UInt64 {
        let (id, snap) = state.withLock { s -> (UInt64, LifecycleSnapshot) in
            let id = s.nextGuardId; s.nextGuardId = s.nextGuardId &+ 1 == 0 ? 1 : s.nextGuardId &+ 1
            s.guards[id] = reason
            let c = UInt32(min(s.guards.count, Int(UInt32.max)))
            s.snapshot = LifecycleSnapshot(state: s.snapshot.state, visibility: s.snapshot.visibility, persisted: s.snapshot.persisted, hasUnloadGuard: c > 0, activeGuardCount: c)
            return (id, s.snapshot)
        }
        onStateChanged(snap)
        return id
    }

    public func unregisterUnloadGuard(surface: NvSurfaceToken, guardId: UInt64) throws -> Bool {
        guard guardId != 0 else { throw DirectError.status(ModStatus.invalidArg.rawValue) }
        let (removed, snap) = state.withLock { s -> (Bool, LifecycleSnapshot?) in
            guard s.guards.removeValue(forKey: guardId) != nil else { return (false, nil) }
            let c = UInt32(min(s.guards.count, Int(UInt32.max)))
            s.snapshot = LifecycleSnapshot(state: s.snapshot.state, visibility: s.snapshot.visibility, persisted: s.snapshot.persisted, hasUnloadGuard: c > 0, activeGuardCount: c)
            return (true, s.snapshot)
        }
        if let snap { onStateChanged(snap) }
        return removed
    }

    public func scheduleBackgroundTask(surface: NvSurfaceToken, request: BackgroundTaskRequest) throws -> Bool {
        #if canImport(BackgroundTasks) && !os(macOS)
        let ok = try submitBgRequest(request, delaySecs: request.earliestBeginDelaySecs)
        if ok, request.periodicIntervalSecs > 0 { state.withLock { $0.periodic[request.taskId] = request } }
        return ok
        #else
        return false
        #endif
    }

    public func cancelBackgroundTask(surface: NvSurfaceToken, taskId: String) throws -> Bool {
        #if canImport(BackgroundTasks) && !os(macOS)
        state.withLock { $0.periodic.removeValue(forKey: taskId) }
        BGTaskScheduler.shared.cancel(taskRequestWithIdentifier: taskId)
        return true
        #else
        return false
        #endif
    }

    public func cancelAllBackgroundTasks(surface: NvSurfaceToken) throws {
        #if canImport(BackgroundTasks) && !os(macOS)
        state.withLock { $0.periodic.removeAll() }
        BGTaskScheduler.shared.cancelAllTaskRequests()
        #endif
    }

    public func completeBackgroundTask(surface: NvSurfaceToken, executionId: UInt64, outcome: BackgroundTaskOutcome) throws {
        guard executionId != 0 else { throw DirectError.status(ModStatus.invalidArg.rawValue) }
        #if canImport(BackgroundTasks) && !os(macOS)
        let (entry, repeatReq) = state.withLock { s -> ((String, BGTask)?, BackgroundTaskRequest?) in
            let e = s.activeTasks.removeValue(forKey: executionId)
            return (e, e.flatMap { s.periodic[$0.0] })
        }
        if let repeatReq, outcome == .completed || outcome == .retry {
            _ = try? submitBgRequest(repeatReq, delaySecs: repeatReq.periodicIntervalSecs)
        }
        entry?.1.setTaskCompleted(success: outcome == .completed)
        #endif
    }
}

extension AppleAppLifecycleHost {
    /// Installs a shared provider, event hub, and optional `BGTaskScheduler` identifiers.
    public static func install(taskIdentifiers: [(String, BackgroundTaskKind)] = []) {
        let hub = NvLocalEventHub()
        let zero = NvSurfaceToken(surface_id: 0, reload_gen: 0)
        let provider = AppleAppLifecycleHost(
            stateChanged: { _ = AppLifecycleHostRegistration.emitStateChanged(sink: hub.directEventSink, target: zero, snapshot: $0) },
            pageTransition: { _ = AppLifecycleHostRegistration.emitPageTransition(sink: hub.directEventSink, target: zero, transition: $0) },
            backgroundTask: { _ = AppLifecycleHostRegistration.emitBackgroundTask(sink: hub.directEventSink, target: zero, event: $0) }
        )
        #if canImport(BackgroundTasks) && !os(macOS)
        for (id, kind) in taskIdentifiers { provider.registerBackgroundTaskIdentifier(id, kind: kind) }
        #endif
        let id = AppLifecycleDirectConstants.serviceId
        NvServiceRegistry.shared.registerEventTransport(hub, for: id)
        NvServiceRegistry.shared.registerProvider(provider, for: id)
    }
}
