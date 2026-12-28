import Foundation
import NativeViewHost
import NativeViewShortcutsDirect

private final class LocalShortcutsTransport: NvServiceTransport, @unchecked Sendable {
    private var nextScope: UInt32 = 0
    private var nextBinding: UInt32 = 0
    private var bindings: [(UInt32, ShortcutSpec)] = []

    func invokeSync(serviceId: UInt32, methodId: UInt32, request: [UInt8]) throws -> [UInt8] {
        var w = WireWriter()
        switch methodId {
        case ShortcutsDirectConstants.methodPushScope:
            var r = WireReader(request)
            _ = try r.readI32(); _ = try r.readBool(); _ = try r.readBool()
            try r.requireEnd()
            nextScope += 1
            w.putU32(nextScope)
            return w.bytes
        case ShortcutsDirectConstants.methodRegister:
            var r = WireReader(request)
            _ = try r.readU32()
            let spec = try ShortcutSpec.decodeWire(from: &r)
            try r.requireEnd()
            nextBinding += 1
            bindings.append((nextBinding, spec))
            w.putU32(nextBinding)
            return w.bytes
        case ShortcutsDirectConstants.methodFormatHint:
            var r = WireReader(request)
            _ = try ShortcutSpec.decodeWire(from: &r)
            let plat = try PlatformKeyStyle(rawValue: r.readU32()) ?? .standard
            try r.requireEnd()
            return Array((plat == .apple ? "⌘K" : "Ctrl+K").utf8)
        case ShortcutsDirectConstants.methodResolve:
            var r = WireReader(request)
            let inp = try ShortcutInput.decodeWire(from: &r)
            _ = try r.readU32()
            try r.requireEnd()
            let hit = bindings.first { _, s in
                if case .physical(.keyK) = s.trigger { return inp.code == "KeyK" && inp.meta }
                return false
            }?.0
            if let hit {
                w.putBool(true)
                w.putU32(hit)
            } else {
                w.putBool(false)
            }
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

NvServiceRegistry.shared.setDefaultTransport(LocalShortcutsTransport())

// #region quickstart
let shortcuts = ShortcutsClient()

let scope = try shortcuts.pushScope(priority: 0, active: true, blocksLowerScopes: false)
let cmdK = ShortcutSpec(
    mods: 1, // PRIMARY
    trigger: .physical(.keyK),
    inputPolicy: .allowInTextInput,
    controlPolicy: .blockOnInteractiveControl,
    preventDefault: true,
    allowRepeat: false
)
let bindingId = try shortcuts.register(scopeId: scope, spec: cmdK)

let hint = try shortcuts.formatHint(spec: cmdK, platform: .apple)
precondition(hint == "⌘K")

let input = ShortcutInput(
    key: "k",
    code: "KeyK",
    ctrl: false,
    meta: true,
    shift: false,
    alt: false,
    repeat: false,
    inTextInput: true,
    inInteractiveControl: false,
    isComposing: false,
    keyCode: 0
)
let matched = try shortcuts.resolve(input: input, platform: .apple)
precondition(matched == bindingId)
// #endregion quickstart

print("Swift ShortcutsClient example passed: \(hint)")
