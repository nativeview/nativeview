import CNvUpdaterPolicy
import Foundation
#if canImport(Darwin)
import Darwin
#endif
#if os(iOS)
import StoreKit
import UIKit
#elseif os(macOS)
import AppKit
#endif

public enum AppleDistributionOrigin: UInt8, Sendable, Equatable {
    case standalone = 0, macAppStore = 1, iosAppStore = 2, homebrew = 6, appTranslocation = 7, testFlight = 100, enterprise = 101
}
public protocol NvSparkleAdapter: AnyObject, Sendable { func checkForUpdates() -> Bool; func presentUpdateSheet() -> Bool }
private final class SyncLookupBox: @unchecked Sendable {
    private let lock = NSLock(); private var timedOut = false; private var version: String?
    func complete(_ v: String?) { lock.withLock { if !timedOut { version = v } } }
    func finishOrTimeout() -> String? { lock.withLock { timedOut = true; return version } }
}

public final class AppleUpdaterHost: @unchecked Sendable {
    public static let shared = AppleUpdaterHost()
    typealias RegisterFn = @convention(c) (UnsafePointer<NvUpdatePlatformBridge>, NvUpdaterDestroyCtxFn?) -> UInt64
    typealias UnregisterGenFn = @convention(c) (UInt64) -> Bool

    private let lock = NSLock(), registrationLock = NSLock()
    private var appStoreId = "", bundleId = Bundle.main.bundleIdentifier ?? "", currentVersion = (Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String) ?? ""
    private var discoveredVersion: String?, sparkleAdapter: (any NvSparkleAdapter)?, urlSession: URLSession = .shared, bridgeGeneration: UInt64 = 0
    var registerBridgeOverride: RegisterFn?; var unregisterBridgeGenOverride: UnregisterGenFn?; var lookupTimeoutSeconds: TimeInterval = 5

    public init() {}
    public var latestStoreVersion: String? { lock.withLock { discoveredVersion } }
    public func registerSparkleBridge(_ adapter: (any NvSparkleAdapter)?) { lock.withLock { sparkleAdapter = adapter } }
    public func configure(appStoreId: String, bundleId: String? = nil, currentVersion: String? = nil, session: URLSession? = nil) {
        lock.withLock { self.appStoreId = appStoreId; self.discoveredVersion = nil; if let bundleId { self.bundleId = bundleId }; if let currentVersion { self.currentVersion = currentVersion }; if let session { self.urlSession = session } }
    }
    public static func isValidAppStoreId(_ id: String) -> Bool { !id.isEmpty && id.utf8.allSatisfy { $0 >= 48 && $0 <= 57 } }

    public static func classifyOrigin(isIOS: Bool, bundlePath: String, receiptLastComponent: String?, hasMasReceipt: Bool, hasEmbeddedProvision: Bool) -> AppleDistributionOrigin {
        if isIOS { return receiptLastComponent == "sandboxReceipt" ? .testFlight : (hasEmbeddedProvision ? .enterprise : .iosAppStore) }
        if bundlePath.contains("/AppTranslocation/") { return .appTranslocation }
        return hasMasReceipt ? .macAppStore : ((bundlePath.contains("/Caskroom/") || bundlePath.contains("/Cellar/")) ? .homebrew : .standalone)
    }

    public func detectOrigin(bundle: Bundle = .main) -> AppleDistributionOrigin {
        let p = bundle.bundlePath, mas = FileManager.default.fileExists(atPath: (p as NSString).appendingPathComponent("Contents/_MASReceipt/receipt")), prov = bundle.path(forResource: "embedded", ofType: "mobileprovision") != nil
        #if os(iOS)
        return Self.classifyOrigin(isIOS: true, bundlePath: p, receiptLastComponent: bundle.appStoreReceiptURL?.lastPathComponent, hasMasReceipt: mas, hasEmbeddedProvision: prov)
        #else
        return Self.classifyOrigin(isIOS: false, bundlePath: p, receiptLastComponent: bundle.appStoreReceiptURL?.lastPathComponent, hasMasReceipt: mas, hasEmbeddedProvision: prov)
        #endif
    }

    public static func storeURL(appStoreId: String, isIOS: Bool) -> URL? { isValidAppStoreId(appStoreId) ? URL(string: "\(isIOS ? "itms-apps" : "macappstore")://itunes.apple.com/app/id\(appStoreId)") : nil }
    public static func lookupURL(bundleId: String) -> URL? { guard !bundleId.isEmpty else { return nil }; var c = URLComponents(); c.scheme = "https"; c.host = "itunes.apple.com"; c.path = "/lookup"; c.queryItems = [URLQueryItem(name: "bundleId", value: bundleId)]; return c.url }

    public static func isNewerSemVer(_ candidate: String, than current: String) -> Bool {
        func parse(_ raw: String) -> ([UInt64], [String])? {
            let t = raw.trimmingCharacters(in: .whitespacesAndNewlines), noV = (t.first == "v" || t.first == "V") ? String(t.dropFirst()) : t
            let split = noV.split(separator: "+", maxSplits: 1)[0].split(separator: "-", maxSplits: 1, omittingEmptySubsequences: false)
            let parts = split[0].split(separator: "."), nums = parts.compactMap { UInt64($0) }; guard !nums.isEmpty, nums.count == parts.count, nums.count <= 3 else { return nil }
            return ([nums[0], nums.count > 1 ? nums[1] : 0, nums.count > 2 ? nums[2] : 0], split.count > 1 ? split[1].split(separator: ".").map(String.init) : [])
        }
        guard let (aCore, aPre) = parse(candidate), let (bCore, bPre) = parse(current) else { return false }
        for i in 0..<3 where aCore[i] != bCore[i] { return aCore[i] > bCore[i] }
        if aPre.isEmpty != bPre.isEmpty { return aPre.isEmpty }
        for (x, y) in zip(aPre, bPre) where x != y { switch (UInt64(x), UInt64(y)) { case let (nx?, ny?): return nx > ny; case (_?, nil): return false; case (nil, _?): return true; case (nil, nil): return x > y } }
        return aPre.count > bPre.count
    }

    private static func parseLookupVersion(_ data: Data, currentVersion: String) -> String? { guard let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any], let v = (obj["results"] as? [[String: Any]])?.first?["version"] as? String else { return nil }; return isNewerSemVer(v, than: currentVersion) ? v : nil }

    public func lookupAppStoreVersion(bundleId: String, currentVersion: String, session: URLSession? = nil) async throws -> String? {
        guard let url = Self.lookupURL(bundleId: bundleId) else { return nil }
        let (data, _) = try await (session ?? lock.withLock { urlSession }).data(from: url)
        let newer = Self.parseLookupVersion(data, currentVersion: currentVersion); lock.withLock { discoveredVersion = newer }; return newer
    }

    public func checkStoreUpdate() -> Bool {
        let (sparkle, bid, cur, cached, sess) = lock.withLock { (sparkleAdapter, bundleId, currentVersion, discoveredVersion, urlSession) }
        if let sparkle { return sparkle.checkForUpdates() }
        if let cached, Self.isNewerSemVer(cached, than: cur) { return true }
        guard !bid.isEmpty, !cur.isEmpty, let url = Self.lookupURL(bundleId: bid) else { return false }
        if Thread.isMainThread { Task { _ = try? await self.lookupAppStoreVersion(bundleId: bid, currentVersion: cur, session: sess) }; return false }
        let sem = DispatchSemaphore(value: 0), box = SyncLookupBox()
        let task = sess.dataTask(with: url) { data, _, _ in box.complete(data.flatMap { Self.parseLookupVersion($0, currentVersion: cur) }); sem.signal() }
        task.resume(); let waitRes = sem.wait(timeout: .now() + lookupTimeoutSeconds); let found = box.finishOrTimeout()
        if waitRes == .timedOut { task.cancel() }; lock.withLock { discoveredVersion = found }; return found != nil
    }

    @discardableResult public func presentStoreSheet() -> Bool {
        let (id, sparkle) = lock.withLock { (appStoreId, sparkleAdapter) }
        if let sparkle { return sparkle.presentUpdateSheet() }
        #if os(iOS)
        guard let url = Self.storeURL(appStoreId: id, isIOS: true), let numId = Int(id) else { return false }
        DispatchQueue.main.async {
            if let root = UIApplication.shared.connectedScenes.compactMap({ $0 as? UIWindowScene }).first?.windows.first(where: \.isKeyWindow)?.rootViewController {
                let sheet = SKStoreProductViewController()
                sheet.loadProduct(withParameters: [SKStoreProductParameterITunesItemIdentifier: NSNumber(value: numId)]) { ok, _ in
                    DispatchQueue.main.async { if ok { root.present(sheet, animated: true) } else { UIApplication.shared.open(url) } }
                }
            } else { UIApplication.shared.open(url) }
        }; return true
        #elseif os(macOS)
        guard let url = Self.storeURL(appStoreId: id, isIOS: false) else { return false }
        DispatchQueue.main.async { NSWorkspace.shared.open(url) }; return true
        #else
        return false
        #endif
    }

    @discardableResult public func registerPlatformBridge() -> Bool {
        registrationLock.withLock {
            let regFn: RegisterFn
            if let fn = registerBridgeOverride { regFn = fn }
            else if let sym = dlsym(UnsafeMutableRawPointer(bitPattern: -2), "nv_updater_register_platform_bridge_with_destructor") { regFn = unsafeBitCast(sym, to: RegisterFn.self) }
            else { return false }
            if bridgeGeneration != 0 { _ = unregisterLocked() }
            let retained = Unmanaged.passRetained(self).toOpaque()
            let destroyCtx: NvUpdaterDestroyCtxFn = { if let p = $0 { Unmanaged<AppleUpdaterHost>.fromOpaque(p).release() } }
            var vtable = NvUpdatePlatformBridge(ctx: retained,
                check_store_update: { $0.map { Unmanaged<AppleUpdaterHost>.fromOpaque($0).takeUnretainedValue().checkStoreUpdate() ? 1 : 0 } ?? -1 },
                present_store_sheet: { $0.map { Unmanaged<AppleUpdaterHost>.fromOpaque($0).takeUnretainedValue().presentStoreSheet() ? 0 : -1 } ?? -1 },
                verify_os_signature: nil)
            let gen = withUnsafePointer(to: &vtable) { regFn($0, destroyCtx) }
            if gen != 0 { bridgeGeneration = gen; return true }
            Unmanaged<AppleUpdaterHost>.fromOpaque(retained).release(); return false
        }
    }

    @discardableResult public func unregisterPlatformBridge() -> Bool { registrationLock.withLock { unregisterLocked() } }

    private func unregisterLocked() -> Bool {
        let gen = bridgeGeneration; bridgeGeneration = 0; guard gen != 0 else { return false }
        if let fn = unregisterBridgeGenOverride { return fn(gen) }
        if let sym = dlsym(UnsafeMutableRawPointer(bitPattern: -2), "nv_updater_unregister_platform_bridge_gen") { return unsafeBitCast(sym, to: UnregisterGenFn.self)(gen) }
        return false
    }
}
