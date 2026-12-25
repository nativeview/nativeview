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
    case standalone = 0, macAppStore = 1, iosAppStore = 2, homebrew = 6, appTranslocation = 7
    case testFlight = 100, enterprise = 101
}

/// Optional Sparkle 2 SPI adapter protocol for macOS apps without forcing a hard Sparkle dependency.
public protocol NvSparkleAdapter: AnyObject, Sendable {
    func checkForUpdates() -> Bool
    func presentUpdateSheet() -> Bool
}

private struct CPlatformBridge {
    var ctx: UnsafeMutableRawPointer?
    var checkStoreUpdate: (@convention(c) (UnsafeMutableRawPointer?) -> Int32)?
    var presentStoreSheet: (@convention(c) (UnsafeMutableRawPointer?) -> Int32)?
    var verifyOsSignature: (@convention(c) (UnsafeMutableRawPointer?, UnsafePointer<UInt8>?, Int) -> Int32)?
}

/// Thin Apple updater bridge for iOS (StoreKit/TestFlight/App Store; zero Mach-O download/exec)
/// and macOS (MAS/Homebrew/optional Sparkle 2 SPI).
public final class AppleUpdaterHost: @unchecked Sendable {
    public static let shared = AppleUpdaterHost()
    private let lock = NSLock()
    private var appStoreId = ""
    private var sparkleAdapter: (any NvSparkleAdapter)?

    public init() {}
    public func registerSparkleBridge(_ adapter: (any NvSparkleAdapter)?) { lock.withLock { sparkleAdapter = adapter } }
    public func configure(appStoreId: String) { lock.withLock { self.appStoreId = appStoreId } }

    public static func classifyOrigin(
        isIOS: Bool, bundlePath: String, receiptLastComponent: String?, hasMasReceipt: Bool, hasEmbeddedProvision: Bool
    ) -> AppleDistributionOrigin {
        if isIOS {
            if receiptLastComponent == "sandboxReceipt" { return .testFlight }
            return hasEmbeddedProvision ? .enterprise : .iosAppStore
        }
        if bundlePath.contains("/AppTranslocation/") { return .appTranslocation }
        if hasMasReceipt { return .macAppStore }
        return (bundlePath.contains("/Caskroom/") || bundlePath.contains("/Cellar/")) ? .homebrew : .standalone
    }

    public func detectOrigin(bundle: Bundle = .main) -> AppleDistributionOrigin {
        let p = bundle.bundlePath
        let mas = FileManager.default.fileExists(atPath: (p as NSString).appendingPathComponent("Contents/_MASReceipt/receipt"))
        let prov = bundle.path(forResource: "embedded", ofType: "mobileprovision") != nil
        #if os(iOS)
        return Self.classifyOrigin(isIOS: true, bundlePath: p, receiptLastComponent: bundle.appStoreReceiptURL?.lastPathComponent, hasMasReceipt: mas, hasEmbeddedProvision: prov)
        #else
        return Self.classifyOrigin(isIOS: false, bundlePath: p, receiptLastComponent: bundle.appStoreReceiptURL?.lastPathComponent, hasMasReceipt: mas, hasEmbeddedProvision: prov)
        #endif
    }

    public static func storeURL(appStoreId: String, isIOS: Bool) -> URL? {
        guard !appStoreId.isEmpty else { return nil }
        return URL(string: "\(isIOS ? "itms-apps" : "macappstore")://itunes.apple.com/app/id\(appStoreId)")
    }

    /// Queries the App Store iTunes Lookup API for a newer version than `currentVersion`.
    public func lookupAppStoreVersion(bundleId: String, currentVersion: String, session: URLSession = .shared) async throws -> String? {
        guard let q = bundleId.addingPercentEncoding(withAllowedCharacters: .urlQueryAllowed),
              let url = URL(string: "https://itunes.apple.com/lookup?bundleId=\(q)") else { return nil }
        let (data, _) = try await session.data(from: url)
        guard let obj = try JSONSerialization.jsonObject(with: data) as? [String: Any],
              let v = (obj["results"] as? [[String: Any]])?.first?["version"] as? String else { return nil }
        return v.compare(currentVersion, options: .numeric) == .orderedDescending ? v : nil
    }

    public func checkStoreUpdate() -> Bool { lock.withLock({ sparkleAdapter })?.checkForUpdates() ?? false }

    @discardableResult
    public func presentStoreSheet() -> Bool {
        let (id, sparkle) = lock.withLock { (appStoreId, sparkleAdapter) }
        if let sparkle { return sparkle.presentUpdateSheet() }
        #if os(iOS)
        guard let url = Self.storeURL(appStoreId: id, isIOS: true) else { return false }
        DispatchQueue.main.async {
            if let root = UIApplication.shared.connectedScenes.compactMap({ $0 as? UIWindowScene }).first?.windows.first(where: \.isKeyWindow)?.rootViewController,
               let numId = Int(id) {
                let sheet = SKStoreProductViewController()
                sheet.loadProduct(withParameters: [SKStoreProductParameterITunesItemIdentifier: NSNumber(value: numId)]) { ok, _ in
                    if ok { root.present(sheet, animated: true) } else { UIApplication.shared.open(url) }
                }
            } else { UIApplication.shared.open(url) }
        }
        return true
        #elseif os(macOS)
        guard let url = Self.storeURL(appStoreId: id, isIOS: false) else { return false }
        return NSWorkspace.shared.open(url)
        #else
        return false
        #endif
    }

    @discardableResult
    public func registerPlatformBridge() -> Bool {
        typealias RegisterFn = @convention(c) (UnsafeRawPointer) -> Int32
        guard let sym = dlsym(UnsafeMutableRawPointer(bitPattern: -2), "nv_updater_register_platform_bridge") else { return false }
        let fn = unsafeBitCast(sym, to: RegisterFn.self)
        var vtable = CPlatformBridge(
            ctx: Unmanaged.passUnretained(self).toOpaque(),
            checkStoreUpdate: { raw in raw.map { Unmanaged<AppleUpdaterHost>.fromOpaque($0).takeUnretainedValue().checkStoreUpdate() ? 1 : 0 } ?? -1 },
            presentStoreSheet: { raw in raw.map { Unmanaged<AppleUpdaterHost>.fromOpaque($0).takeUnretainedValue().presentStoreSheet() ? 0 : -1 } ?? -1 },
            verifyOsSignature: nil
        )
        return withUnsafeBytes(of: &vtable) { buf in buf.baseAddress.map { fn($0) == 0 } ?? false }
    }

    public func unregisterPlatformBridge() {
        typealias UnregFn = @convention(c) () -> Int32
        guard let sym = dlsym(UnsafeMutableRawPointer(bitPattern: -2), "nv_updater_unregister_platform_bridge") else { return }
        _ = unsafeBitCast(sym, to: UnregFn.self)()
    }
}
