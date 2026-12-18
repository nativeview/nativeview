import CNvAbi
import Foundation
import NativeViewHost
import NativeViewNotificationsApple

final class DemoNotificationsProvider: NotificationsProvider, @unchecked Sendable {
    private let delivered = NvLockedState<[String]>([])
    func capabilities(surface _: NvSurfaceToken) throws -> NotificationsCapabilities { NotificationsCapabilities() }
    func checkPermission(surface _: NvSurfaceToken) throws -> NotificationPermission { .granted }
    func requestPermission(surface _: NvSurfaceToken, requestId _: UInt64, completion onDone: @escaping @Sendable (Result<NotificationPermission, DirectError>) -> Void) {
        onDone(.success(.granted))
    }
    func scheduleOrShow(surface _: NvSurfaceToken, request: NotificationRequest) throws {
        delivered.withLock { $0.append(request.id) }
    }
    func cancelNotification(surface _: NvSurfaceToken, id: String) throws {
        delivered.withLock { $0.removeAll { $0 == id } }
    }
    func cancelAll(surface _: NvSurfaceToken) throws { delivered.withLock { $0.removeAll() } }
    func cancelAllPackage(surface _: NvSurfaceToken) throws { delivered.withLock { $0.removeAll() } }
    func listPending(surface _: NvSurfaceToken) throws -> [PendingNotificationInfo] { [] }
    func listDelivered(surface _: NvSurfaceToken) throws -> [String] { delivered.withLock { $0 } }
    func upsertChannel(surface _: NvSurfaceToken, channel _: NotificationChannelSpec) throws {}
    func deleteChannel(surface _: NvSurfaceToken, channelId _: String) throws {}
    func setBadgeCount(surface _: NvSurfaceToken, count _: UInt32?) throws {}
    func setForegroundPresentation(surface _: NvSurfaceToken, policy _: ForegroundPresentation) throws {}
    func registerPush(surface _: NvSurfaceToken, requestId _: UInt64, config _: PushRegisterConfig, completion onDone: @escaping @Sendable (Result<PushRegistration, DirectError>) -> Void) {
        onDone(.failure(.status(ModStatus.unsupported.rawValue)))
    }
    func unregisterPush(surface _: NvSurfaceToken, requestId _: UInt64, completion onDone: @escaping @Sendable (Result<Void, DirectError>) -> Void) {
        onDone(.success(()))
    }
    func currentPushRegistration(surface _: NvSurfaceToken) throws -> PushRegistration? { nil }
    func pollEvents(surface _: NvSurfaceToken) throws -> [NotificationEventRecord] { [] }
    func pollPushMessages(surface _: NvSurfaceToken) throws -> [PushMessageRecord] { [] }
}

func runQuickstart() async throws -> [String] {
    // #region quickstart
    let notifications = NotificationsClient()
    let permission = try await notifications.requestPermission()
    if permission == .granted {
        try notifications.scheduleOrShow(NotificationRequest(
            id: "sync-done",
            title: "Sync complete",
            body: "All files are up to date."
        ))
    }
    let delivered = try notifications.listDelivered()
    // #endregion quickstart
    return delivered
}

let provider = DemoNotificationsProvider()
NvServiceRegistry.shared.registerProvider(provider, for: NotificationsDirectConstants.serviceId)
defer { NvServiceRegistry.shared.unregisterProvider(for: NotificationsDirectConstants.serviceId) }

let delivered = try await runQuickstart()
precondition(delivered == ["sync-done"])
print("Swift NotificationsClient example passed: \(delivered.joined(separator: ","))")
