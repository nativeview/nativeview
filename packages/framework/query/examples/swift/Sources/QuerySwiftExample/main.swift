import CNvAbi
import Darwin
import Foundation
import NativeViewHost
import NativeViewHostAbi
import NativeViewQueryDirect

typealias NvRuntimeGetInterfaceFn = @convention(c) (UInt32) -> UnsafePointer<NvRuntimeApi>?

private func findRepoRoot(from file: String = #filePath) -> URL {
    var cur = URL(fileURLWithPath: file).deletingLastPathComponent()
    while cur.path != "/" {
        if FileManager.default.fileExists(atPath: cur.appendingPathComponent("Cargo.lock").path) {
            return cur
        }
        cur.deleteLastPathComponent()
    }
    fatalError("Could not locate repo root")
}

let repoRoot = findRepoRoot()
let rtPath = ProcessInfo.processInfo.environment["NV_RUNTIME_LIB"]
    ?? repoRoot.appendingPathComponent("target/debug/libnv_runtime.dylib").path
let modPath = ProcessInfo.processInfo.environment["NV_QUERY_DYLIB"]
    ?? repoRoot.appendingPathComponent("target/debug/libnativeview_query.dylib").path

guard let rtHandle = dlopen(rtPath, RTLD_NOW | RTLD_GLOBAL),
      let sym = dlsym(rtHandle, "nv_runtime_get_interface") else {
    fatalError("Failed to load libnv_runtime")
}
let getApi = unsafeBitCast(sym, to: NvRuntimeGetInterfaceFn.self)
guard let api = getApi(NV_RUNTIME_ABI_VERSION) else {
    fatalError("nv_runtime_get_interface returned nil")
}
let queryMod = try QueryModule.load(path: modPath)

var rtCfg = NvRuntimeConfig()
rtCfg.surface_id = 1
rtCfg.width = 390
rtCfg.height = 844
rtCfg.scale_factor = 2
rtCfg.flags = 0
guard let runtimeHandle = api.pointee.create(&rtCfg) else {
    fatalError("nv_runtime create returned nil")
}
defer { api.pointee.destroy(runtimeHandle) }

let router = NvRuntimeRouterTransport(api: api, handle: runtimeHandle)
defer {
    router.shutdown()
    queryMod.unregister()
}

// #region quickstart
let query = QueryClient(transport: router)
let client = try query.createClient(QueryClientConfig(
    baseUrl: "https://api.example.com",
    rpcPrefix: "/rpc",
    defaultStaleTimeMs: 60_000,
    defaultGcTimeMs: 300_000,
    bearerToken: nil,
    allowLoopback: false,
    timeoutMs: 10_000
))

let opts = QueryOptions(
    staleTimeMs: 60_000,
    gcTimeMs: 300_000,
    retryCount: 0,
    refetchOnFocus: true,
    refetchOnReconnect: true
)
let slot = try query.subscribe(
    client: client,
    procName: "app.v1.Users/Get",
    argBytes: Array("id=42".utf8),
    tags: ["users"],
    opts: opts
)
try query.setQueryData(
    client: client,
    procName: "app.v1.Users/Get",
    argBytes: Array("id=42".utf8),
    dataBytes: Array("alice".utf8)
)

let snap = try query.read(client: client, slotHandle: slot)
let invalidated = try query.invalidateTag(client: client, tag: "users")
let snapshotBytes = try query.dehydrate(client)
try query.destroyClient(client)
// #endregion quickstart

precondition(snap.state == .fresh)
precondition(invalidated == 1)
precondition(Array(snapshotBytes.prefix(4)) == Array("NV0Q".utf8))
print("Swift QueryClient example passed")
