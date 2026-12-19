import NativeViewHost

private let _nvDefaultWebViewHost = NvLockedState<AppleWebViewHost?>(nil)

private func _nvSharedDefaultWebViewHost() -> AppleWebViewHost {
    _nvDefaultWebViewHost.withLock { slot in
        if let existing = slot { return existing }
        let host = AppleWebViewHost()
        slot = host
        return host
    }
}

private let _nvRegisterWebViewOnce: Void = {
    NvServiceRegistry.shared.registerDefaultProviderFactory(for: WebViewDirectConstants.serviceId) {
        _nvSharedDefaultWebViewHost()
    }
    NvServiceRegistry.shared.registerDefaultEventTransportFactory(for: WebViewDirectConstants.serviceId) {
        let hub = NvLocalEventHub()
        _nvSharedDefaultWebViewHost().setEventSink(hub.directEventSink)
        return hub
    }
}()

@inline(__always)
internal func _nvEnsureWebViewRegistered() {
    _ = _nvRegisterWebViewOnce
}
