import CNvAbi
import CoreLocation
import Foundation
import NativeViewHost
import NativeViewHostAbi

@MainActor
public final class AppleLocationHost: NSObject, LocationProvider, CLLocationManagerDelegate {
    public typealias Done<T> = @Sendable (Result<T, DirectError>) -> Void
    private final class ManagerBox: @unchecked Sendable { let manager = CLLocationManager() }
    private struct WatchStore: Sendable { var nextId: UInt32 = 1; var watches: [UInt32: WatchConfig] = [:]; var lastCoords: [UInt32: (lat: Double, lon: Double)] = [:] }
    private let box = ManagerBox(); private var manager: CLLocationManager { box.manager }
    private let onPosition: @Sendable (UInt32, LocationFix) -> Void
    private let onAuthChanged: @Sendable (AuthorizationStatus) -> Void
    private let onGeofence: @Sendable (String, GeofenceTransition, LocationFix) -> Void
    private let watchStore = NvLockedState(WatchStore()); private let statusCache = NvLockedState<AuthorizationStatus>(.notDetermined)
    private var authWaiters: [UInt64: Done<AuthorizationStatus>] = [:]; private var fixWaiters: [UInt64: Done<LocationFix>] = [:]
    private var geocoders: [UInt64: CLGeocoder] = [:]; private var cancelled = NvCancelTombstones()

    public init(
        position: @escaping @Sendable (UInt32, LocationFix) -> Void = { _, _ in },
        authorizationChanged: @escaping @Sendable (AuthorizationStatus) -> Void = { _ in },
        geofenceEvent: @escaping @Sendable (String, GeofenceTransition, LocationFix) -> Void = { _, _, _ in }
    ) {
        self.onPosition = position; self.onAuthChanged = authorizationChanged; self.onGeofence = geofenceEvent
        super.init(); manager.delegate = self; statusCache.value = translateStatus(manager.authorizationStatus)
    }

    deinit {
        let b = box
        DispatchQueue.main.async {
            b.manager.delegate = nil; b.manager.stopUpdatingLocation()
            #if os(iOS) || os(macOS)
            b.manager.monitoredRegions.forEach { b.manager.stopMonitoring(for: $0) }
            #endif
        }
    }

    private nonisolated func runMainSync<T: Sendable>(_ body: @MainActor () throws -> T) throws -> T {
        Thread.isMainThread ? try MainActor.assumeIsolated(body) : try DispatchQueue.main.sync { try MainActor.assumeIsolated(body) }
    }

    private func translateStatus(_ raw: CLAuthorizationStatus) -> AuthorizationStatus {
        switch raw {
        case .notDetermined: .notDetermined; case .restricted: .restricted; case .denied: .permanentlyDenied
        case .authorizedAlways: manager.accuracyAuthorization == .reducedAccuracy ? .limited : .granted
        #if os(iOS) || os(watchOS)
        case .authorizedWhenInUse: manager.accuracyAuthorization == .reducedAccuracy ? .limited : .granted
        #endif
        @unknown default: .unsupported
        }
    }

    private static func mapAccuracy(_ a: Accuracy) -> CLLocationAccuracy {
        switch a { case .coarse: kCLLocationAccuracyKilometer; case .balanced: kCLLocationAccuracyHundredMeters
        case .high: kCLLocationAccuracyBest; case .navigation: kCLLocationAccuracyBestForNavigation }
    }

    private nonisolated static func toFix(_ loc: CLLocation) -> LocationFix {
        LocationFix(latitude: loc.coordinate.latitude, longitude: loc.coordinate.longitude,
            altitudeM: loc.verticalAccuracy >= 0 ? loc.altitude : .nan, horizontalAccuracyM: loc.horizontalAccuracy,
            verticalAccuracyM: loc.verticalAccuracy, speedMps: loc.speed, headingDeg: loc.course,
            timestampMs: Int64(loc.timestamp.timeIntervalSince1970 * 1000.0))
    }

    private func syncManagerSettings() {
        let active = watchStore.withLock { Array($0.watches.values) }
        guard !active.isEmpty else { manager.stopUpdatingLocation(); return }
        manager.desiredAccuracy = Self.mapAccuracy(active.map(\.accuracy).max(by: { $0.rawValue < $1.rawValue }) ?? .balanced)
        let minDist = active.map(\.distanceFilterM).min() ?? 0.0
        manager.distanceFilter = minDist > 0 ? minDist : kCLDistanceFilterNone; manager.startUpdatingLocation()
    }

    public nonisolated func authorizationStatus(surface: NvSurfaceToken) throws -> AuthorizationStatus { statusCache.value }

    public nonisolated func requestAuthorization(surface: NvSurfaceToken, requestId: UInt64, always: Bool, completion: @escaping Done<AuthorizationStatus>) {
        Task { @MainActor in
            guard !cancelled.consume(requestId) else { return }
            let cur = translateStatus(manager.authorizationStatus); statusCache.value = cur
            guard cur == .notDetermined || (always && cur == .limited) else { completion(.success(cur)); return }
            let key = always ? "NSLocationAlwaysAndWhenInUseUsageDescription" : "NSLocationWhenInUseUsageDescription"
            guard Bundle.main.object(forInfoDictionaryKey: key) != nil else { completion(.success(.restricted)); return }
            authWaiters[requestId] = completion
            #if os(iOS) || os(watchOS)
            if always { manager.requestAlwaysAuthorization() } else { manager.requestWhenInUseAuthorization() }
            #else
            manager.requestWhenInUseAuthorization()
            #endif
        }
    }

    public nonisolated func currentPosition(surface: NvSurfaceToken, requestId: UInt64, accuracy: Accuracy, timeoutMs: UInt32, completion: @escaping Done<LocationFix>) {
        Task { @MainActor in
            guard !cancelled.consume(requestId) else { return }
            let cur = translateStatus(manager.authorizationStatus)
            guard cur == .granted || cur == .limited else { completion(.failure(.status(ModStatus.permissionDenied.rawValue))); return }
            fixWaiters[requestId] = completion
            if watchStore.withLock({ $0.watches.isEmpty }) { manager.desiredAccuracy = Self.mapAccuracy(accuracy); manager.requestLocation() }
            if timeoutMs > 0 {
                Task { @MainActor [weak self = self] in
                    try? await Task.sleep(for: .milliseconds(Int(timeoutMs)))
                    self?.fixWaiters.removeValue(forKey: requestId)?(.failure(.status(ModStatus.cancelled.rawValue)))
                }
            }
        }
    }

    public nonisolated func startWatch(surface: NvSurfaceToken, config: WatchConfig) throws -> UInt32 {
        guard config.distanceFilterM.isFinite, config.distanceFilterM >= 0 else { throw DirectError.status(ModStatus.invalidArg.rawValue) }
        guard statusCache.value == .granted || statusCache.value == .limited else { throw DirectError.status(ModStatus.permissionDenied.rawValue) }
        let id = watchStore.withLock { s -> UInt32 in let id = s.nextId; s.nextId = s.nextId == .max ? 1 : s.nextId + 1; s.watches[id] = config; return id }
        Task { @MainActor in self.syncManagerSettings() }; return id
    }

    public nonisolated func stopWatch(surface: NvSurfaceToken, watchId: UInt32) throws {
        guard watchId != 0 else { throw DirectError.status(ModStatus.invalidArg.rawValue) }
        guard watchStore.withLock({ s in s.lastCoords.removeValue(forKey: watchId); return s.watches.removeValue(forKey: watchId) != nil }) else { throw DirectError.status(ModStatus.notFound.rawValue) }
        Task { @MainActor in self.syncManagerSettings() }
    }

    public nonisolated func addGeofence(surface: NvSurfaceToken, region: GeofenceRegion) throws {
        guard !region.id.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty, region.radiusM.isFinite, region.radiusM >= 1.0,
              (-90.0...90.0).contains(region.latitude), (-180.0...180.0).contains(region.longitude),
              region.notifyOnEntry || region.notifyOnExit else { throw DirectError.status(ModStatus.invalidArg.rawValue) }
        #if os(iOS) || os(macOS)
        try runMainSync {
            guard CLLocationManager.isMonitoringAvailable(for: CLCircularRegion.self) else { throw DirectError.status(ModStatus.unsupported.rawValue) }
            let c = CLCircularRegion(center: .init(latitude: region.latitude, longitude: region.longitude),
                radius: min(region.radiusM, manager.maximumRegionMonitoringDistance), identifier: region.id)
            c.notifyOnEntry = region.notifyOnEntry; c.notifyOnExit = region.notifyOnExit; manager.startMonitoring(for: c)
        }
        #else
        throw DirectError.status(ModStatus.unsupported.rawValue)
        #endif
    }

    public nonisolated func removeGeofence(surface: NvSurfaceToken, id: String) throws {
        guard !id.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { throw DirectError.status(ModStatus.invalidArg.rawValue) }
        #if os(iOS) || os(macOS)
        try runMainSync {
            let matches = manager.monitoredRegions.filter { $0.identifier == id }
            guard !matches.isEmpty else { throw DirectError.status(ModStatus.notFound.rawValue) }
            matches.forEach { manager.stopMonitoring(for: $0) }
        }
        #else
        throw DirectError.status(ModStatus.unsupported.rawValue)
        #endif
    }

    public nonisolated func reverseGeocode(surface: NvSurfaceToken, requestId: UInt64, latitude: Double, longitude: Double, completion: @escaping Done<Placemark>) {
        guard (-90.0...90.0).contains(latitude), (-180.0...180.0).contains(longitude) else { completion(.failure(.status(ModStatus.invalidArg.rawValue))); return }
        Task { @MainActor in
            guard !cancelled.consume(requestId) else { return }
            let g = CLGeocoder(); geocoders[requestId] = g
            g.reverseGeocodeLocation(CLLocation(latitude: latitude, longitude: longitude)) { [weak self = self] pms, err in
                Task { @MainActor in
                    guard let self, self.geocoders.removeValue(forKey: requestId) != nil else { return }
                    guard let p = pms?.first else { completion(.failure(.status((err != nil ? ModStatus.ioError : ModStatus.notFound).rawValue))); return }
                    completion(.success(Placemark(name: p.name ?? "", street: p.thoroughfare ?? "", locality: p.locality ?? "",
                        region: p.administrativeArea ?? "", postalCode: p.postalCode ?? "", country: p.country ?? "", isoCountryCode: p.isoCountryCode ?? "")))
                }
            }
        }
    }

    public nonisolated func cancel(surface: NvSurfaceToken, requestId: UInt64) {
        Task { @MainActor in
            if let g = geocoders.removeValue(forKey: requestId) { g.cancelGeocode(); return }
            if authWaiters.removeValue(forKey: requestId) == nil && fixWaiters.removeValue(forKey: requestId) == nil { cancelled.insert(requestId) }
        }
    }

    public nonisolated func locationManagerDidChangeAuthorization(_ manager: CLLocationManager) {
        Task { @MainActor in
            let next = translateStatus(self.manager.authorizationStatus); let prev = statusCache.value; statusCache.value = next
            if prev != next { onAuthChanged(next) }
            if next != .notDetermined { let pending = authWaiters; authWaiters.removeAll(); pending.values.forEach { $0(.success(next)) } }
        }
    }

    public nonisolated func locationManager(_ manager: CLLocationManager, didUpdateLocations locations: [CLLocation]) {
        guard let latest = locations.last else { return }; let fix = Self.toFix(latest)
        Task { @MainActor in
            let pending = fixWaiters; fixWaiters.removeAll(); pending.values.forEach { $0(.success(fix)) }
            let cur = CLLocation(latitude: fix.latitude, longitude: fix.longitude)
            watchStore.withLock { s in s.watches.compactMap { id, cfg -> UInt32? in
                let prev = s.lastCoords[id].map { CLLocation(latitude: $0.lat, longitude: $0.lon) }
                guard cfg.distanceFilterM <= 0 || prev.map({ cur.distance(from: $0) >= cfg.distanceFilterM }) ?? true else { return nil }
                s.lastCoords[id] = (fix.latitude, fix.longitude); return id
            } }.forEach { onPosition($0, fix) }
        }
    }

    public nonisolated func locationManager(_ manager: CLLocationManager, didFailWithError error: Error) {
        Task { @MainActor in
            let code = (error as? CLError)?.code == .denied ? ModStatus.permissionDenied : ModStatus.ioError
            let pending = fixWaiters; fixWaiters.removeAll(); pending.values.forEach { $0(.failure(.status(code.rawValue))) }
        }
    }

    #if os(iOS) || os(macOS)
    public nonisolated func locationManager(_ manager: CLLocationManager, didEnterRegion region: CLRegion) { emitFence(region.identifier, .entered) }
    public nonisolated func locationManager(_ manager: CLLocationManager, didExitRegion region: CLRegion) { emitFence(region.identifier, .exited) }
    private nonisolated func emitFence(_ id: String, _ transition: GeofenceTransition) {
        Task { @MainActor in onGeofence(id, transition, manager.location.map(Self.toFix) ?? LocationFix(latitude: 0, longitude: 0, altitudeM: .nan, horizontalAccuracyM: -1, verticalAccuracyM: -1, speedMps: -1, headingDeg: -1, timestampMs: 0)) }
    }
    #endif
}
