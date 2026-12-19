import Foundation
import NativeViewHost
import NativeViewIconsDirect

/// Minimal wire `NvServiceTransport` for standalone execution without linking `libnv_runtime`.
/// In a NativeView app, load `IconsModule` and pass `NvRuntimeRouterTransport`.
private final class LocalIconsTransport: NvServiceTransport, @unchecked Sendable {
    func invokeSync(serviceId: UInt32, methodId: UInt32, request: [UInt8]) throws -> [UInt8] {
        guard serviceId == IconsDirectConstants.serviceId else {
            throw DirectError.status(ModStatus.unsupported.rawValue)
        }
        var w = WireWriter()
        switch methodId {
        case IconsDirectConstants.methodCreateRegistry:
            w.putU64(1)
            return w.bytes
        case IconsDirectConstants.methodDestroyRegistry:
            return []
        case IconsDirectConstants.methodBuildPack:
            return Array("NVIP".utf8) + [1, 0, 0, 0]
        case IconsDirectConstants.methodMountPack:
            try IconPackInfo(
                prefix: "lucide", licenseSpdx: "ISC", author: "Lucide", version: "0.460.0",
                iconCount: 2, hasNames: true
            ).encodeWire(into: &w)
            return w.bytes
        case IconsDirectConstants.methodResolve:
            w.putBool(true)
            try ResolvedIconData(
                fullId: "lucide:arrow-right", width: 24, height: 24, flags: 1,
                mirrorRtl: true, multicolor: false, svgWords: [1, 2],
                inlineSvg: #"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"></svg>"#
            ).encodeWire(into: &w)
            return w.bytes
        case IconsDirectConstants.methodSuggest:
            w.putU32(1)
            try w.putStr("search")
            return w.bytes
        case IconsDirectConstants.methodIsDirectionalName:
            let name = String(decoding: request, as: UTF8.self)
            w.putBool(name.hasSuffix("-right") || name.hasSuffix("-left"))
            return w.bytes
        default:
            throw DirectError.status(ModStatus.unsupported.rawValue)
        }
    }

    func invokeAsync(serviceId: UInt32, methodId: UInt32, request: [UInt8]) async throws -> [UInt8] {
        try invokeSync(serviceId: serviceId, methodId: methodId, request: request)
    }

    func events(serviceId: UInt32) -> AsyncStream<NvRawHostEvent> {
        AsyncStream { $0.finish() }
    }
}

@main
struct IconsSwiftExample {
    static func main() throws {
        NvServiceRegistry.shared.setDefaultTransport(LocalIconsTransport())

        // #region quickstart
        let icons = IconsClient()

        let pack = try icons.buildPack(
            IconPackBuildInput(
                prefix: "lucide",
                licenseSpdx: "ISC",
                includeNames: true,
                icons: [
                    IconSourceEntry(
                        name: "arrow-right",
                        svgMarkup: #"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M5 12h14"/></svg>"#,
                        flags: 1
                    ),
                ]
            )
        )

        let registry = try icons.createRegistry()
        defer { try? registry.close() }

        let mounted = try icons.mountPack(registry: registry, bytes: pack)
        precondition(mounted.prefix == "lucide")

        let resolved = try icons.resolve(
            registry: registry, fullId: "lucide:arrow-right", width: 24, height: 24, tintRgba: 0x38BD_F8FF
        )
        precondition(resolved?.mirrorRtl == true)

        let suggestions = try icons.suggest(registry: registry, prefix: "lucide", query: "serch", limit: 3)
        precondition(!suggestions.isEmpty)
        let isDirectional = try icons.isDirectionalName("arrow-right")
        precondition(isDirectional)
        // #endregion quickstart

        print("Swift IconsClient example passed: \(resolved?.fullId ?? "")")
    }
}
