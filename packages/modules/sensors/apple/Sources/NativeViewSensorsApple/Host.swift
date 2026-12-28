import CNvAbi
import Foundation
import NativeViewHost
import NativeViewHostAbi
#if os(iOS) || os(watchOS)
import CoreMotion
#endif

/// OS-backed Apple sensor host (`CMMotionManager` / `CMPedometer` on iOS/watchOS; honest
/// `Unsupported` on desktop macOS lacking IMU hardware).
public final class AppleSensorsHost: SensorsProvider, Sendable {
    public typealias Done<T> = @Sendable (Result<T, DirectError>) -> Void
    private let onVec3: @Sendable (UInt32, SensorKind, Vec3Sample) -> Void
    private let onAttitude: @Sendable (UInt32, AttitudeSample) -> Void
    private let onPedometer: @Sendable (UInt32, PedometerSample) -> Void

    #if os(iOS) || os(watchOS)
    private struct Sub: Sendable { var kind: SensorKind; var intervalMs: UInt32 }
    private struct Store: Sendable { var nextId: UInt32 = 1; var subs: [UInt32: Sub] = [:] }
    private let store = NvLockedState(Store())
    private let motion = NvLockedState(CMMotionManager())
    private let pedometer = NvLockedState(CMPedometer())
    private let queue: OperationQueue = { let q = OperationQueue(); q.maxConcurrentOperationCount = 1; return q }()
    private static let g = 9.80665
    #endif

    public init(
        vec3: @escaping @Sendable (UInt32, SensorKind, Vec3Sample) -> Void = { _, _, _ in },
        attitude: @escaping @Sendable (UInt32, AttitudeSample) -> Void = { _, _ in },
        pedometer: @escaping @Sendable (UInt32, PedometerSample) -> Void = { _, _ in }
    ) {
        self.onVec3 = vec3
        self.onAttitude = attitude
        self.onPedometer = pedometer
    }

    deinit {
        #if os(iOS) || os(watchOS)
        motion.withLock { m in
            m.stopAccelerometerUpdates()
            m.stopGyroUpdates()
            m.stopMagnetometerUpdates()
            m.stopDeviceMotionUpdates()
        }
        pedometer.withLock { $0.stopUpdates() }
        #endif
    }

    public func capabilities(surface: NvSurfaceToken) throws -> SensorCapabilities {
        #if os(iOS) || os(watchOS)
        return motion.withLock { m in
            SensorCapabilities(
                accelerometer: m.isAccelerometerAvailable,
                gyroscope: m.isGyroAvailable,
                magnetometer: m.isMagnetometerAvailable,
                attitude: m.isDeviceMotionAvailable,
                pedometer: CMPedometer.isStepCountingAvailable(),
                reserved0: 0, reserved1: 0, reserved2: 0
            )
        }
        #else
        return SensorCapabilities(accelerometer: false, gyroscope: false, magnetometer: false,
                                  attitude: false, pedometer: false, reserved0: 0, reserved1: 0, reserved2: 0)
        #endif
    }

    public func availability(surface: NvSurfaceToken, kind: SensorKind) throws -> SensorAvailability {
        #if os(iOS) || os(watchOS)
        let caps = try capabilities(surface: surface)
        switch kind {
        case .accelerometer: return caps.accelerometer ? .available : .unsupported
        case .gyroscope: return caps.gyroscope ? .available : .unsupported
        case .magnetometer: return caps.magnetometer ? .available : .unsupported
        case .attitude: return caps.attitude ? .available : .unsupported
        case .pedometer:
            guard caps.pedometer else { return .unsupported }
            return switch CMPedometer.authorizationStatus() {
            case .authorized: .available
            case .notDetermined: .permissionRequired
            case .denied, .restricted: .denied
            @unknown default: .unsupported
            }
        }
        #else
        return .unsupported
        #endif
    }

    public func requestPermission(surface: NvSurfaceToken, requestId: UInt64, kind: SensorKind, completion: @escaping Done<SensorAvailability>) {
        #if os(iOS) || os(watchOS)
        let status = (try? availability(surface: surface, kind: kind)) ?? .unsupported
        guard kind == .pedometer, status == .permissionRequired else { completion(.success(status)); return }
        let now = Date()
        pedometer.withLock { p in
            p.queryPedometerData(from: now, to: now) { [weak self] _, _ in
                let next = (try? self?.availability(surface: surface, kind: .pedometer)) ?? .denied
                completion(.success(next))
            }
        }
        #else
        completion(.success(.unsupported))
        #endif
    }

    #if os(iOS) || os(watchOS)
    private func normalizeInterval(_ ms: UInt32) throws -> UInt32 {
        if ms == 0 { return 20 }
        guard ms <= 60_000 else { throw DirectError.status(ModStatus.invalidArg.rawValue) }
        return ms
    }

    private func ids(for kind: SensorKind) -> [UInt32] {
        store.withLock { $0.subs.compactMap { $0.value.kind == kind ? $0.key : nil } }
    }

    private func syncKind(_ kind: SensorKind) {
        let minMs = store.withLock { $0.subs.values.filter { $0.kind == kind }.map(\.intervalMs).min() }
        guard let ms = minMs else {
            motion.withLock { m in
                switch kind {
                case .accelerometer: m.stopAccelerometerUpdates()
                case .gyroscope: m.stopGyroUpdates()
                case .magnetometer: m.stopMagnetometerUpdates()
                case .attitude: m.stopDeviceMotionUpdates()
                case .pedometer: break
                }
            }
            if kind == .pedometer { pedometer.withLock { $0.stopUpdates() } }
            return
        }
        let sec = Double(ms) / 1000.0
        switch kind {
        case .accelerometer:
            motion.withLock { m in
                m.accelerometerUpdateInterval = sec
                if !m.isAccelerometerActive {
                    m.startAccelerometerUpdates(to: queue) { [weak self] data, _ in
                        guard let self, let d = data else { return }
                        let s = Vec3Sample(x: d.acceleration.x * Self.g, y: d.acceleration.y * Self.g,
                                           z: d.acceleration.z * Self.g, timestampNs: Int64(d.timestamp * 1e9))
                        self.ids(for: .accelerometer).forEach { self.onVec3($0, .accelerometer, s) }
                    }
                }
            }
        case .gyroscope:
            motion.withLock { m in
                m.gyroUpdateInterval = sec
                if !m.isGyroActive {
                    m.startGyroUpdates(to: queue) { [weak self] data, _ in
                        guard let self, let d = data else { return }
                        let s = Vec3Sample(x: d.rotationRate.x, y: d.rotationRate.y, z: d.rotationRate.z,
                                           timestampNs: Int64(d.timestamp * 1e9))
                        self.ids(for: .gyroscope).forEach { self.onVec3($0, .gyroscope, s) }
                    }
                }
            }
        case .magnetometer:
            motion.withLock { m in
                m.magnetometerUpdateInterval = sec
                if !m.isMagnetometerActive {
                    m.startMagnetometerUpdates(to: queue) { [weak self] data, _ in
                        guard let self, let d = data else { return }
                        let s = Vec3Sample(x: d.magneticField.x, y: d.magneticField.y, z: d.magneticField.z,
                                           timestampNs: Int64(d.timestamp * 1e9))
                        self.ids(for: .magnetometer).forEach { self.onVec3($0, .magnetometer, s) }
                    }
                }
            }
        case .attitude:
            motion.withLock { m in
                m.deviceMotionUpdateInterval = sec
                if !m.isDeviceMotionActive {
                    m.startDeviceMotionUpdates(to: queue) { [weak self] data, _ in
                        guard let self, let d = data else { return }
                        let q = d.attitude.quaternion
                        let s = AttitudeSample(qx: q.x, qy: q.y, qz: q.z, qw: q.w, timestampNs: Int64(d.timestamp * 1e9))
                        self.ids(for: .attitude).forEach { self.onAttitude($0, s) }
                    }
                }
            }
        case .pedometer:
            pedometer.withLock { p in
                p.startUpdates(from: Date()) { [weak self] data, _ in
                    guard let self, let d = data else { return }
                    let spm = d.currentCadence.map { $0.doubleValue * 60.0 } ?? .nan
                    let s = PedometerSample(steps: d.numberOfSteps.uint64Value,
                        distanceM: d.distance?.doubleValue ?? .nan, cadenceSpm: spm,
                        timestampNs: Int64(d.endDate.timeIntervalSince1970 * 1e9))
                    self.ids(for: .pedometer).forEach { self.onPedometer($0, s) }
                }
            }
        }
    }
    #endif

    public func subscribe(surface: NvSurfaceToken, kind: SensorKind, intervalMs: UInt32) throws -> UInt32 {
        #if os(iOS) || os(watchOS)
        let norm = try normalizeInterval(intervalMs)
        let avail = try availability(surface: surface, kind: kind)
        guard avail == .available else {
            throw DirectError.status((avail == .unsupported ? ModStatus.unsupported : ModStatus.permissionDenied).rawValue)
        }
        let id = store.withLock { s -> UInt32 in
            let id = s.nextId; s.nextId = s.nextId == .max ? 1 : s.nextId + 1
            s.subs[id] = Sub(kind: kind, intervalMs: norm); return id
        }
        syncKind(kind)
        return id
        #else
        throw DirectError.status(ModStatus.unsupported.rawValue)
        #endif
    }

    public func setInterval(surface: NvSurfaceToken, subscriptionId: UInt32, intervalMs: UInt32) throws {
        #if os(iOS) || os(watchOS)
        guard subscriptionId != 0 else { throw DirectError.status(ModStatus.invalidArg.rawValue) }
        let norm = try normalizeInterval(intervalMs)
        let kind = store.withLock { s -> SensorKind? in
            guard var entry = s.subs[subscriptionId] else { return nil }
            entry.intervalMs = norm; s.subs[subscriptionId] = entry; return entry.kind
        }
        guard let kind else { throw DirectError.status(ModStatus.notFound.rawValue) }
        syncKind(kind)
        #else
        throw DirectError.status(ModStatus.unsupported.rawValue)
        #endif
    }

    public func unsubscribe(surface: NvSurfaceToken, subscriptionId: UInt32) throws {
        #if os(iOS) || os(watchOS)
        guard subscriptionId != 0 else { throw DirectError.status(ModStatus.invalidArg.rawValue) }
        let kind = store.withLock { $0.subs.removeValue(forKey: subscriptionId)?.kind }
        guard let kind else { throw DirectError.status(ModStatus.notFound.rawValue) }
        syncKind(kind)
        #else
        throw DirectError.status(ModStatus.unsupported.rawValue)
        #endif
    }
}
