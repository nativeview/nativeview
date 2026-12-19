import NativeViewHost

private let _nvDefaultWidgetsHost = NvLockedState<AppleWidgetsHost?>(nil)

private func _nvSharedDefaultWidgetsHost() -> AppleWidgetsHost {
    _nvDefaultWidgetsHost.withLock { slot in
        if let existing = slot { return existing }
        let host = AppleWidgetsHost()
        slot = host
        return host
    }
}

private let _nvRegisterWidgetsHostOnce: Void = {
    NvServiceRegistry.shared.registerDefaultProviderFactory(for: WidgetsHostDirectConstants.serviceId) {
        _nvSharedDefaultWidgetsHost()
    }
    NvServiceRegistry.shared.registerDefaultEventTransportFactory(for: WidgetsHostDirectConstants.serviceId) {
        let hub = NvLocalEventHub()
        _nvSharedDefaultWidgetsHost().attachEventSink(hub.directEventSink)
        return hub
    }
}()

@inline(__always)
internal func _nvEnsureWidgetsHostRegistered() {
    _ = _nvRegisterWidgetsHostOnce
}
