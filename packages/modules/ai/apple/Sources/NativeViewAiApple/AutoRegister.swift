import NativeViewHost

private let _nvRegisterAiOnce: Void = {
    NvServiceRegistry.shared.registerDefaultProviderFactory(for: AiDirectConstants.serviceId) {
        AppleAiHost()
    }
}()

@inline(__always)
internal func _nvEnsureAiRegistered() {
    _ = _nvRegisterAiOnce
}
