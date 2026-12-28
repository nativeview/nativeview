import CNvAbi
import Foundation
import NativeViewHost
import NativeViewHostAbi
import AVFoundation
import Contacts
import EventKit
#if os(iOS)
import CoreMotion
#endif
import CoreBluetooth
import CoreLocation
import Photos
import UserNotifications
#if os(macOS)
import AppKit
#else
import UIKit
#endif

/// Keep this provider alive for the lifetime of the app's permission requests.
@MainActor
public final class ApplePermissionsHost: NSObject, PermissionsProvider, CLLocationManagerDelegate, CBCentralManagerDelegate {
    public typealias Answer = @Sendable (Result<PermissionState, DirectError>) -> Void
    private var waiters: [Permission: [UInt64: Answer]] = [:]
    private var states: [Permission: PermissionState] = [:]
    private let changed: @Sendable (Permission, PermissionState) -> Void
    private var location: CLLocationManager?
    private var bluetooth: CBCentralManager?
    private var cancelled = NvCancelTombstones()

    public init(changed: @escaping @Sendable (Permission, PermissionState) -> Void = { _, _ in }) {
        self.changed = changed
        super.init()
        #if os(macOS)
        let active = NSApplication.didBecomeActiveNotification
        #else
        let active = UIApplication.didBecomeActiveNotification
        #endif
        NotificationCenter.default.addObserver(self, selector: #selector(refresh), name: active, object: nil)
    }

    // CoreLocation and CoreBluetooth hold their delegates weakly.
    deinit { NotificationCenter.default.removeObserver(self) }

    @objc private func refresh() {
        for key in states.keys where waiters[key] == nil { Task { _ = await read(key) } }
    }

    private func state<T: Equatable>(_ value: T, _ grant: T, _ denied: T, _ restricted: T) -> PermissionState {
        if value == grant { return .granted }
        if value == denied { return .permanentlyDenied }
        return value == restricted ? .restricted : .notDetermined
    }

    private func read(_ key: Permission) async -> PermissionState {
        let value: PermissionState
        switch key {
        case .camera, .microphone:
            value = state(AVCaptureDevice.authorizationStatus(for: key == .camera ? .video : .audio), .authorized, .denied, .restricted)
        case .notifications:
            guard Bundle.main.bundleIdentifier != nil else { return .unsupported }
            value = switch await UNUserNotificationCenter.current().notificationSettings().authorizationStatus {
            case .authorized: .granted
            case .denied: .permanentlyDenied
            case .provisional: .provisional
            #if os(iOS)
            case .ephemeral: .limited
            #endif
            default: .notDetermined
            }
        case .contacts:
            let status = CNContactStore.authorizationStatus(for: .contacts)
            #if os(iOS)
            if #available(iOS 18, *), status == .limited { value = .limited }
            else { value = state(status, .authorized, .denied, .restricted) }
            #else
            value = state(status, .authorized, .denied, .restricted)
            #endif
        case .localNetwork: return .unsupported
        case .motion:
            #if os(iOS)
            guard CMMotionActivityManager.isActivityAvailable() else { return .unsupported }
            value = state(CMMotionActivityManager.authorizationStatus(), .authorized, .denied, .restricted)
            #else
            return .unsupported
            #endif
        case .calendars:
            guard #available(iOS 17, macOS 14, *) else { return .unsupported }
            let status = EKEventStore.authorizationStatus(for: .event)
            value = status == .writeOnly ? .limited : state(status, .fullAccess, .denied, .restricted)
        case .photos, .photosAdd:
            let status = PHPhotoLibrary.authorizationStatus(for: key == .photos ? .readWrite : .addOnly)
            value = status == .limited ? .limited : state(status, .authorized, .denied, .restricted)
        case .location, .locationAlways:
            let manager = location ?? CLLocationManager()
            if location == nil { location = manager; manager.delegate = self }
            value = switch manager.authorizationStatus {
            #if os(iOS)
            case .authorizedWhenInUse where key == .locationAlways: .limited
            #endif
            case .denied: .permanentlyDenied
            case .restricted: .restricted
            case .notDetermined: .notDetermined
            default: manager.accuracyAuthorization == .reducedAccuracy ? .limited : .granted
            }
        case .bluetooth:
            value = state(CBManager.authorization, .allowedAlways, .denied, .restricted)
        }
        if let old = states.updateValue(value, forKey: key), old != value { changed(key, value) }
        return value
    }

    public nonisolated func check(surface: NvSurfaceToken, requestId: UInt64, permission: Permission, completion: @escaping Answer) {
        Task { @MainActor in
            let result = await read(permission)
            if !cancelled.consume(requestId) { completion(.success(result)) }
        }
    }

    public nonisolated func request(surface: NvSurfaceToken, requestId: UInt64, permission: Permission,
                                    completion: @escaping Answer) {
        Task { @MainActor in
            guard !cancelled.consume(requestId) else { return }
            let start = waiters[permission] == nil
            waiters[permission, default: [:]][requestId] = completion
            guard start else { return }
            let state = await read(permission)
            guard state == .notDetermined || (permission == .locationAlways && state == .limited), waiters[permission]?.isEmpty == false else {
                finish(permission, state)
                return
            }
            let usage: [Permission: String] = [
                .camera: "NSCameraUsageDescription", .microphone: "NSMicrophoneUsageDescription",
                .location: "NSLocationWhenInUseUsageDescription", .locationAlways: "NSLocationAlwaysAndWhenInUseUsageDescription",
                .bluetooth: "NSBluetoothAlwaysUsageDescription", .contacts: "NSContactsUsageDescription",
                .photos: "NSPhotoLibraryUsageDescription", .photosAdd: "NSPhotoLibraryAddUsageDescription",
                .motion: "NSMotionUsageDescription", .calendars: "NSCalendarsFullAccessUsageDescription"]
            if let key = usage[permission], Bundle.main.object(forInfoDictionaryKey: key) == nil,
               !(permission == .calendars && Bundle.main.object(forInfoDictionaryKey: "NSCalendarsUsageDescription") != nil) {
                finish(permission, .restricted)
                return
            }
            do {
                switch permission {
                case .camera, .microphone:
                    _ = await AVCaptureDevice.requestAccess(for: permission == .camera ? .video : .audio)
                case .notifications:
                    _ = try await UNUserNotificationCenter.current().requestAuthorization(options: [.alert, .sound, .badge])
                case .contacts:
                    _ = try await CNContactStore().requestAccess(for: .contacts)
                case .calendars:
                    if #available(macOS 14, iOS 17, *) { _ = try await EKEventStore().requestFullAccessToEvents() }
                case .motion:
                    #if os(iOS)
                    let motion = CMMotionActivityManager()
                    await withCheckedContinuation { (done: CheckedContinuation<Void, Never>) in
                        motion.queryActivityStarting(from: Date(), to: Date(), to: .main) { _, _ in done.resume() }
                    }
                    #endif
                case .localNetwork: finish(permission, .unsupported); return
                case .photos, .photosAdd:
                    _ = await PHPhotoLibrary.requestAuthorization(for: permission == .photos ? .readWrite : .addOnly)
                case .location, .locationAlways:
                    #if os(iOS)
                    if permission == .locationAlways { location?.requestAlwaysAuthorization() }
                    else { location?.requestWhenInUseAuthorization() }
                    #else
                    location?.requestWhenInUseAuthorization()
                    #endif
                    expire(permission, requestId)
                    return
                case .bluetooth:
                    expire(permission, requestId)
                    bluetooth = CBCentralManager(delegate: self, queue: .main,
                        options: [CBCentralManagerOptionShowPowerAlertKey: false])
                    return
                }
            } catch {
                if await read(permission) == .notDetermined {
                    let callbacks = waiters.removeValue(forKey: permission)
                    callbacks?.values.forEach { $0(.failure(.status(ModStatus.ioError.rawValue))) }
                    return
                }
            }
            finish(permission, await read(permission))
        }
    }

    private func expire(_ key: Permission, _ id: UInt64) {
        Task { @MainActor [weak self] in
            try? await Task.sleep(for: .seconds(60))
            guard let self, self.waiters[key]?[id] != nil else { return }
            self.finish(key, await self.read(key))
        }
    }

    private func finish(_ permission: Permission, _ state: PermissionState) {
        let callbacks = waiters.removeValue(forKey: permission)
        callbacks?.values.forEach { $0(.success(state)) }
    }

    public nonisolated func locationManagerDidChangeAuthorization(_ manager: CLLocationManager) {
        Task { @MainActor in
            let state = await read(.location)
            if state != .notDetermined {
                finish(.location, state)
                finish(.locationAlways, await read(.locationAlways))
            }
        }
    }

    public nonisolated func centralManagerDidUpdateState(_ central: CBCentralManager) {
        Task { @MainActor in
            let state = await read(.bluetooth)
            if bluetooth?.state == .unsupported { finish(.bluetooth, .unsupported) }
            else if state != .notDetermined || bluetooth?.state == .poweredOff { finish(.bluetooth, state) }
        }
    }

    public nonisolated func openAppSettings(surface: NvSurfaceToken, requestId: UInt64,
        completion: @escaping @Sendable (Result<Bool, DirectError>) -> Void) {
        Task { @MainActor in
            guard !cancelled.consume(requestId) else { return }
            #if os(macOS)
            let opened = URL(string: "x-apple.systempreferences:com.apple.preference.security?Privacy").map { NSWorkspace.shared.open($0) } ?? false
            #else
            guard let url = URL(string: UIApplication.openSettingsURLString) else { completion(.success(false)); return }
            let opened = await UIApplication.shared.open(url)
            #endif
            completion(.success(opened))
        }
    }

    public nonisolated func cancel(surface: NvSurfaceToken, requestId: UInt64) {
        Task { @MainActor in
            for key in waiters.keys where waiters[key]?.removeValue(forKey: requestId) != nil {
                if waiters[key]?.isEmpty == true { waiters[key] = nil }
                else { expire(key, waiters[key]?.keys.first ?? requestId) }
                return
            }
            cancelled.insert(requestId)
        }
    }
}

extension ApplePermissionsHost {
    /// Install a provider and route its updates through the generated event encoder.
    public static func install() {
        let hub = NvLocalEventHub()
        let provider = ApplePermissionsHost { permission, state in
            _ = PermissionsHostRegistration.emitChanged(sink: hub.directEventSink,
                target: NvSurfaceToken(surface_id: 0, reload_gen: 0), permission: permission, state: state)
        }
        let id = PermissionsDirectConstants.serviceId
        NvServiceRegistry.shared.registerEventTransport(hub, for: id)
        NvServiceRegistry.shared.registerProvider(provider, for: id)
    }
}
