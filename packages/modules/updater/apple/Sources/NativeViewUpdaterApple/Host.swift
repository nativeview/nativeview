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

/// Classified Apple distribution channel for the running app bundle.
public enum AppleDistributionOrigin: UInt8, Sendable, Equatable {
    case standalone = 0, macAppStore = 1, iosAppStore = 2, homebrew = 6, appTranslocation = 7, testFlight = 100, enterprise = 101
}

/// Optional Sparkle 2 SPI adapter protocol for macOS apps without forcing a hard Sparkle dependency.
public protocol NvSparkleAdapter: AnyObject, Sendable {
    func checkForUpdates() -> Bool
    func presentUpdateSheet() -> Bool
}

/// Thin Apple updater bridge for iOS (StoreKit/TestFlight/App Store; zero Mach-O download/exec)
/// and macOS (MAS/Homebrew/optional Sparkle 2 SPI).
public final class AppleUpdaterHost: @unchecked Sendable {
    public static let shared = AppleUpdaterHost()
    private let lock = NSLock(), registrationLock = NSLock()
    private var appStoreId = "", sparkleAdapter: (any NvSparkleAdapter)?, retainedBridgeCtx: UnsafeMutableRawPointer?

    public init() {}
    public func registerSparkleBridge(_ adapter: (any NvSparkleAdapter)?) { lock.withLock { sparkleAdapter = adapter } }
    public func configure(appStoreId: String) { lock.withLock { self.appStoreId = appStoreId } }
    public static func isValidAppStoreId(_ id: String) -> Bool { !id.isEmpty && id.utf8.allSatisfy { $0 >= 48 && $0 <= 57 } }

    public static func classifyOrigin(
        isIOS: Bool, bundlePath: String, receiptLastComponent: String?, hasMasReceipt: Bool, hasEmbeddedProvision: Bool
    ) -> AppleDistributionOrigin {
        if isIOS { return receiptLastComponent == "sandboxReceipt" ? .testFlight : (hasEmbeddedProvision ? .enterprise : .iosAppStore) }
        if bundlePath.contains("/AppTranslocation/") { return .appTranslocation }
        if hasMasReceipt { return .macAppStore }
        return (bundlePath.contains("/Caskroom/") || bundlePath.contains("/Cellar/")) ? .homebrew : .standalone
    }

    public func detectOrigin(bundle: Bundle = .main) -> AppleDistributionOrigin {
        let p = bundle.bundlePath
        let mas = FileManager.default.fileExists(atPath: (p as NSString).appendingPathComponent("Contents/_MASReceipt/receipt"))
        let prov = bundle.path(forResource: "embedded", ofType: "mobileprovision") != nil
        #if os(iOS)
        let isIOS = true
        #else
        let isIOS = false
        #endif
        return Self.classifyOrigin(isIOS: isIOS, bundlePath: p, receiptLastComponent: bundle.appStoreReceiptURL?.lastPathComponent, hasMasReceipt: mas, hasEmbeddedProvision: prov)
    }

    public static func storeURL(appStoreId: String, isIOS: Bool) -> URL? {
        isValidAppStoreId(appStoreId) ? URL(string: "\(isIOS ? "itms-apps" : "macappstore")://itunes.apple.com/app/id\(appStoreId)") : nil
    }

    public static func lookupURL(bundleId: String) -> URL? {
        guard !bundleId.isEmpty else { return nil }
        var c = URLComponents(); c.scheme = "https"; c.host = "itunes.apple.com"; c.path = "/lookup"
        c.queryItems = [URLQueryItem(name: "bundleId", value: bundleId)]
        return c.url
    }

    /// SemVer 2.0.0 comparison (prereleases `<` release; ignores `+build` metadata).
    public static func isNewerSemVer(_ candidate: String, than current: String) -> Bool {
        func parse(_ raw: String) -> ([UInt64], [String])? {
            let t = raw.trimmingCharacters(in: .whitespacesAndNewlines)
            let noV = (t.first == "v" || t.first == "V") ? String(t.dropFirst()) : t
            let split = noV.split(separator: "+", maxSplits: 1)[0].split(separator: "-", maxSplits: 1, omittingEmptySubsequences: false)
            let parts = split[0].split(separator: "."), nums = parts.compactMap { UInt64($0) }
            guard !nums.isEmpty, nums.count == parts.count, nums.count <= 3 else { return nil }
            return ([nums[0], nums.count > 1 ? nums[1] : 0, nums.count > 2 ? nums[2] : 0], split.count > 1 ? split[1].split(separator: ".").map(String.init) : [])
        }
        guard let (aCore, aPre) = parse(candidate), let (bCore, bPre) = parse(current) else { return false }
        for i in 0..<3 where aCore[i] != bCore[i] { return aCore[i] > bCore[i] }
        if aPre.isEmpty != bPre.isEmpty { return aPre.isEmpty }
        for (x, y) in zip(aPre, bPre) where x != y {
            switch (UInt64(x), UInt64(y)) {
            case let (nx?, ny?): return nx > ny
            case (_?, nil): return false
            case (nil, _?): return true
            case (nil, nil): return x > y
            }
        }
        return aPre.count > bPre.count
    }

    /// Queries the App Store iTunes Lookup API for a newer version than `currentVersion`.
    public func lookupAppStoreVersion(bundleId: String, currentVersion: String, session: URLSession = .shared) async throws -> String? {
        guard let url = Self.lookupURL(bundleId: bundleId) else { return nil }
        let (data, _) = try await session.data(from: url)
        guard let obj = try JSONSerialization.jsonObject(with: data) as? [String: Any],
              let v = (obj["results"] as? [[String: Any]])?.first?["version"] as? String else { return nil }
        return Self.isNewerSemVer(v, than: currentVersion) ? v : nil
    }

    public func checkStoreUpdate() -> Bool { lock.withLock({ sparkleAdapter })?.checkForUpdates() ?? false }

    @discardableResult
    public func presentStoreSheet() -> Bool {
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
        }
        return true
        #elseif os(macOS)
        return Self.storeURL(appStoreId: id, isIOS: false).map { NSWorkspace.shared.open($0) } ?? false
        #else
        return false
        #endif
    }

    @discardableResult
    public func registerPlatformBridge() -> Bool {
        registrationLock.withLock {
            typealias RegisterFn = @convention(c) (UnsafePointer<NvUpdatePlatformBridge>) -> Int32
            guard let sym = dlsym(UnsafeMutableRawPointer(bitPattern: -2), "nv_updater_register_platform_bridge") else { return false }
            if retainedBridgeCtx != nil { unregisterLocked() }
            let retained = Unmanaged.passRetained(self).toOpaque()
            var vtable = NvUpdatePlatformBridge(
                ctx: retained,
                check_store_update: { $0.map { Unmanaged<AppleUpdaterHost>.fromOpaque($0).takeUnretainedValue().checkStoreUpdate() ? 1 : 0 } ?? -1 },
                present_store_sheet: { $0.map { Unmanaged<AppleUpdaterHost>.fromOpaque($0).takeUnretainedValue().presentStoreSheet() ? 0 : -1 } ?? -1 },
                verify_os_signature: nil
            )
            let ok = withUnsafePointer(to: &vtable) { unsafeBitCast(sym, to: RegisterFn.self)($0) == 0 }
            if ok { retainedBridgeCtx = retained } else { Unmanaged<AppleUpdaterHost>.fromOpaque(retained).release() }
            return ok
        }
    }

    public func unregisterPlatformBridge() { registrationLock.withLock { unregisterLocked() } }

    private func unregisterLocked() {
        typealias UnregFn = @convention(c) () -> Int32
        if let sym = dlsym(UnsafeMutableRawPointer(bitPattern: -2), "nv_updater_unregister_platform_bridge") { _ = unsafeBitCast(sym, to: UnregFn.self)() }
        if let ctx = retainedBridgeCtx { retainedBridgeCtx = nil; Unmanaged<AppleUpdaterHost>.fromOpaque(ctx).release() }
    }
}
