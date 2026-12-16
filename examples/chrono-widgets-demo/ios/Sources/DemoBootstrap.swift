import Foundation
import NativeViewWidgetsChronoExperimentalApple

@_silgen_name("nv_chrono_demo_splice")
private func nvChronoDemoSplice(
    _ dummyPtr: UnsafePointer<UInt8>?,
    _ dummyLen: Int,
    _ kindUtf8: UnsafePointer<CChar>?,
    _ stateDirUtf8: UnsafePointer<CChar>?,
    _ outPtr: UnsafeMutablePointer<UnsafeMutablePointer<UInt8>?>?,
    _ outLen: UnsafeMutablePointer<Int>?,
    _ outCap: UnsafeMutablePointer<Int>?
) -> Int32

@_silgen_name("nv_chrono_demo_free")
private func nvChronoDemoFree(_ ptr: UnsafeMutablePointer<UInt8>?, _ len: Int, _ cap: Int)

@_silgen_name("nv_chrono_demo_dispatch_action")
private func nvChronoDemoDispatchAction(
    _ actionIdUtf8: UnsafePointer<CChar>?,
    _ payloadUtf8: UnsafePointer<CChar>?,
    _ stateDirUtf8: UnsafePointer<CChar>?
) -> Int32

public enum ChronoDeliveryMode: String, CaseIterable, Sendable {
    case onDevice = "on-device"
    case serverStreaming = "server"

    public var label: String {
        switch self {
        case .onDevice: return "On-Device Rust"
        case .serverStreaming: return "Server Streaming"
        }
    }
}

/// Shared runtime configuration and hook installer for both the main `.app` and WidgetKit `.appex`.
public enum ChronoDemoBootstrap {
    public static let appGroupId = "group.io.github.nativeview.chrono-widgets-demo"
    public static let kindHolo = "holo_studio"
    public static let kindGlass = "live_glass"
    public static let kindMetaballs = "metaballs"
    public static let defaultServerURL = "http://127.0.0.1:18787"

    public static func stateDirectory() -> URL {
        if let url = FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: appGroupId) {
            let dir = url.appendingPathComponent("nv-chrono-demo", isDirectory: true)
            try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
            return dir
        }
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("nv-chrono-demo", isDirectory: true)
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        return dir
    }

    private static func configURL() -> URL {
        stateDirectory().appendingPathComponent("chrono-demo-config.txt")
    }

    private static func readConfigMap() -> [String: String] {
        guard let text = try? String(contentsOf: configURL(), encoding: .utf8) else { return [:] }
        var out: [String: String] = [:]
        for line in text.split(separator: "\n") {
            if let eq = line.firstIndex(of: "=") {
                let k = String(line[..<eq]).trimmingCharacters(in: .whitespaces)
                let v = String(line[line.index(after: eq)...]).trimmingCharacters(in: .whitespaces)
                out[k] = v
            }
        }
        return out
    }

    private static func writeConfigMap(_ map: [String: String]) {
        let content = map.sorted(by: { $0.key < $1.key }).map { "\($0.key)=\($0.value)" }.joined(separator: "\n") + "\n"
        try? content.write(to: configURL(), atomically: true, encoding: .utf8)
    }

    public static func currentMode() -> ChronoDeliveryMode {
        let raw = readConfigMap()["mode"] ?? ChronoDeliveryMode.onDevice.rawValue
        return ChronoDeliveryMode(rawValue: raw) ?? .onDevice
    }

    public static func setMode(_ mode: ChronoDeliveryMode) {
        var m = readConfigMap()
        m["mode"] = mode.rawValue
        writeConfigMap(m)
    }

    public static func currentServerURLString() -> String {
        let raw = readConfigMap()["server_url"] ?? defaultServerURL
        return raw.isEmpty ? defaultServerURL : raw
    }

    public static func setServerURLString(_ url: String) {
        var m = readConfigMap()
        m["server_url"] = url
        writeConfigMap(m)
    }

    public static func readStateText() -> String {
        let p = stateDirectory().appendingPathComponent("chrono-demo-state.txt")
        return (try? String(contentsOf: p, encoding: .utf8)) ?? "edition=7\nrefract=1\nmetaball=1\nholo_tab=0\n"
    }

    /// Maps an action identifier to the specific widget kind it affects so sibling widgets do not reload.
    public static func reloadKind(for actionId: String) -> String? {
        switch actionId {
        case "mint_edition", "switch_tab":
            return kindHolo
        case "cycle_refract":
            return kindGlass
        case "cycle_metaball":
            return kindMetaballs
        default:
            return nil
        }
    }

    /// Dispatches a discrete action either locally via Rust FFI or to the streaming server
    /// (falling back to on-device state mutation when the streaming server is unreachable).
    public static func dispatchAction(actionId: String, payload: String) async {
        if currentMode() == .serverStreaming,
           let url = URL(string: currentServerURLString())
        {
            let client = NvChronoStreamingClient(baseURL: url)
            if await client.dispatchActionOverHTTP(actionId: actionId, payload: payload) {
                return
            }
        }
        let dirPath = stateDirectory().path
        actionId.withCString { aid in
            payload.withCString { pay in
                dirPath.withCString { dir in
                    _ = nvChronoDemoDispatchAction(aid, pay, dir)
                }
            }
        }
    }

    private static let installedOnce: Bool = {
        NvChronoActionRouter.register { actionId, payload in
            await dispatchAction(actionId: actionId, payload: payload)
            return reloadKind(for: actionId)
        }
        return NvChronoExperimentalHook.install { request in
            let kind = request.widgetKind ?? ""
            switch currentMode() {
            case .serverStreaming:
                if let url = URL(string: currentServerURLString()) {
                    let client = NvChronoStreamingClient(baseURL: url)
                    if let streamed = client.spliceOverHTTP(request) {
                        return streamed
                    }
                }
                // Fall back to on-device compilation if localhost server is stopped.
                return spliceOnDevice(dummy: request.dummyArchive, kind: kind)
            case .onDevice:
                return spliceOnDevice(dummy: request.dummyArchive, kind: kind)
            }
        }
    }()

    @discardableResult
    public static func ensureInstalled() -> Bool {
        installedOnce
    }

    private static func spliceOnDevice(dummy: Data, kind: String) -> Data? {
        let dirPath = stateDirectory().path
        return dummy.withUnsafeBytes { raw in
            guard let base = raw.baseAddress?.assumingMemoryBound(to: UInt8.self) else {
                return nil
            }
            return kind.withCString { kindC in
                dirPath.withCString { dirC in
                    var outPtr: UnsafeMutablePointer<UInt8>?
                    var outLen: Int = 0
                    var outCap: Int = 0
                    let rc = nvChronoDemoSplice(base, dummy.count, kindC, dirC, &outPtr, &outLen, &outCap)
                    defer {
                        if let outPtr, outCap > 0 {
                            nvChronoDemoFree(outPtr, outLen, outCap)
                        }
                    }
                    guard rc == 0, let outPtr, outLen >= 8 else { return nil }
                    return Data(bytes: outPtr, count: outLen)
                }
            }
        }
    }
}
