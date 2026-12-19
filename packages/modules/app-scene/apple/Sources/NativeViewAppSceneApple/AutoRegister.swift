import NativeViewHost

private let _nvDefaultAppSceneHost = NvLockedState<NvAppSceneAppleHost?>(nil)

private func _nvSharedDefaultAppSceneHost() -> NvAppSceneAppleHost {
    _nvDefaultAppSceneHost.withLock { slot in
        if let existing = slot { return existing }
        let host = NvAppSceneAppleHost()
        slot = host
        return host
    }
}

private let _nvRegisterAppSceneOnce: Void = {
    NvServiceRegistry.shared.registerDefaultProviderFactory(for: AppSceneDirectConstants.serviceId) {
        _nvSharedDefaultAppSceneHost()
    }
    NvServiceRegistry.shared.registerDefaultEventTransportFactory(for: AppSceneDirectConstants.serviceId) {
        let hub = NvLocalEventHub()
        _nvSharedDefaultAppSceneHost().setEventSink(hub.directEventSink)
        return hub
    }
}()

@inline(__always)
internal func _nvEnsureAppSceneRegistered() {
    _ = _nvRegisterAppSceneOnce
}
