import NativeViewHost

private let _nvDefaultVideoHost = NvLockedState<AppleVideoHost?>(nil)

private func _nvSharedDefaultVideoHost() -> AppleVideoHost {
    _nvDefaultVideoHost.withLock { slot in
        if let existing = slot { return existing }
        let host = AppleVideoHost()
        slot = host
        return host
    }
}

private let _nvRegisterVideoOnce: Void = {
    NvServiceRegistry.shared.registerDefaultProviderFactory(for: VideoDirectConstants.serviceId) {
        _nvSharedDefaultVideoHost()
    }
    NvServiceRegistry.shared.registerDefaultEventTransportFactory(for: VideoDirectConstants.serviceId) {
        let hub = NvLocalEventHub()
        _nvSharedDefaultVideoHost().setEventSink(hub.directEventSink)
        return hub
    }
}()

@inline(__always)
internal func _nvEnsureVideoRegistered() {
    _ = _nvRegisterVideoOnce
}
