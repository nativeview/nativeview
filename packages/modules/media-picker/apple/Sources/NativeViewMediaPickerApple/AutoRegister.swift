import NativeViewHost

private let _nvRegisterMediaPickerOnce: Void = {
    NvServiceRegistry.shared.registerDefaultProviderFactory(for: MediaPickerDirectConstants.serviceId) {
        AppleMediaPickerHost()
    }
    NvServiceRegistry.shared.registerDefaultEventTransportFactory(for: MediaPickerDirectConstants.serviceId) {
        NvLocalEventHub()
    }
}()

@inline(__always)
internal func _nvEnsureMediaPickerRegistered() {
    _ = _nvRegisterMediaPickerOnce
}
