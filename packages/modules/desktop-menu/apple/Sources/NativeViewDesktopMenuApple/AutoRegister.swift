import NativeViewHost

private let _nvDefaultDesktopMenuHost = NvLockedState<NvDesktopMenuAppleHost?>(nil)

private func _nvSharedDefaultDesktopMenuHost() -> NvDesktopMenuAppleHost {
    _nvDefaultDesktopMenuHost.withLock { slot in
        if let existing = slot { return existing }
        let host = NvDesktopMenuAppleHost()
        slot = host
        return host
    }
}

private let _nvRegisterDesktopMenuOnce: Void = {
    NvServiceRegistry.shared.registerDefaultProviderFactory(for: DesktopMenuDirectConstants.serviceId) {
        _nvSharedDefaultDesktopMenuHost()
    }
    NvServiceRegistry.shared.registerDefaultEventTransportFactory(for: DesktopMenuDirectConstants.serviceId) {
        let hub = NvLocalEventHub()
        _nvSharedDefaultDesktopMenuHost().setEventSink(hub.directEventSink)
        return hub
    }
}()

@inline(__always)
internal func _nvEnsureDesktopMenuRegistered() {
    _ = _nvRegisterDesktopMenuOnce
}
