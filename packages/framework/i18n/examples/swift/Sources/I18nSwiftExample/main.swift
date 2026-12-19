import Foundation
import NativeViewHost
import NativeViewI18nDirect

private final class LocalI18nTransport: NvServiceTransport, @unchecked Sendable {
    private let state = NvLockedState<(UInt64, Set<UInt64>)>((1, []))

    func invokeSync(serviceId: UInt32, methodId: UInt32, request: [UInt8]) throws -> [UInt8] {
        guard serviceId == I18nDirectConstants.serviceId else {
            throw DirectError.status(ModStatus.unsupported.rawValue)
        }
        var w = WireWriter()
        switch methodId {
        case I18nDirectConstants.methodCreateTranslator:
            var r = WireReader(request)
            _ = try r.readStr(); _ = try r.readStr()
            try r.requireEnd()
            let id = state.withLock { s -> UInt64 in
                let next = s.0
                s.0 += 1
                s.1.insert(next)
                return next
            }
            w.putU64(id)
            return w.bytes
        case I18nDirectConstants.methodDestroyTranslator:
            var r = WireReader(request)
            let id = try r.readU64()
            try r.requireEnd()
            let removed = state.withLock { $0.1.remove(id) != nil }
            if !removed { throw DirectError.status(ModStatus.nullHandle.rawValue) }
            return []
        case I18nDirectConstants.methodInsertMessages:
            var r = WireReader(request)
            let id = try r.readU64(); _ = try r.readStr()
            let n = try r.readU32()
            for _ in 0..<n { _ = try MessageEntry.decodeWire(from: &r) }
            try r.requireEnd()
            guard state.withLock({ $0.1.contains(id) }) else {
                throw DirectError.status(ModStatus.nullHandle.rawValue)
            }
            return []
        case I18nDirectConstants.methodTranslate:
            var r = WireReader(request)
            let id = try r.readU64(); _ = try r.readStr()
            let n = try r.readU32()
            var user = ""
            var count: Int64 = 0
            for _ in 0..<n {
                switch try MessageArg.decodeWire(from: &r) {
                case let .text(name, value) where name == "user": user = value
                case let .integer(name, value) where name == "count": count = value
                default: break
                }
            }
            try r.requireEnd()
            guard state.withLock({ $0.1.contains(id) }) else {
                throw DirectError.status(ModStatus.nullHandle.rawValue)
            }
            return Array("Hi \(user), \(count) items".utf8)
        case I18nDirectConstants.methodPluralCategoryInt:
            var r = WireReader(request)
            _ = try r.readStr(); _ = try r.readU32(); let v = try r.readI64()
            try r.requireEnd()
            w.putU32((v == 1 ? PluralCategory.one : PluralCategory.few).rawValue)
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
struct I18nSwiftExample {
    static func main() throws {
        NvServiceRegistry.shared.setDefaultTransport(LocalI18nTransport())

        // #region quickstart
        let i18n = I18nClient()

        let tr = try i18n.createTranslator(defaultLocale: "en-US", activeLocale: "en-US")
        try i18n.insertMessages(handle: tr, locale: "en-US", entries: [
            MessageEntry(
                key: "items",
                template: "Hi {user}, {count, plural, =0 {no items} one {# item} other {# items}}"
            ),
        ])

        let text = try i18n.translate(handle: tr, key: "items", args: [
            .text(name: "user", value: "Ada"),
            .integer(name: "count", value: 3),
        ])
        precondition(text == "Hi Ada, 3 items")

        let plural = try i18n.pluralCategoryInt(locale: "pl-PL", kind: .cardinal, value: 3)
        precondition(plural == .few)
        // #endregion quickstart

        print("Swift I18nClient example passed: \(text)")
    }
}
