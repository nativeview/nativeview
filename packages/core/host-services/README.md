<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-host-services`

[![crates.io](https://img.shields.io/crates/v/nativeview-host-services.svg)](https://crates.io/crates/nativeview-host-services)
[![docs.rs](https://docs.rs/nativeview-host-services/badge.svg)](https://docs.rs/nativeview-host-services)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-host-services) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/core/host-services)

Binary `NV_IFACE_HOST = 5` host-service transport, FFI client, binary codec, lock-free
[`ServiceSlots`](https://docs.rs/nativeview-host-services/latest/nativeview_host_services/?search=ServiceSlots), and composable [`HostServiceRegistry`](https://docs.rs/nativeview-host-services/latest/nativeview_host_services/?search=HostServiceRegistry).

`nativeview-host-services` decouples Native View Engine's core runtime from every platform
capability module (`packages/modules/*`). Each capability implements [`HostServiceHandler`](https://docs.rs/nativeview-host-services/latest/nativeview_host_services/?search=HostServiceHandler) for
its own service ID and registers onto [`HostServiceRegistry`](https://docs.rs/nativeview-host-services/latest/nativeview_host_services/?search=HostServiceRegistry), [`MemoryHostServices`](https://docs.rs/nativeview-host-services/latest/nativeview_host_services/?search=MemoryHostServices), or a
lock-free [`ServiceSlots`](https://docs.rs/nativeview-host-services/latest/nativeview_host_services/?search=ServiceSlots) snapshot without introducing core-to-module dependencies. Most
applications access these APIs through the [`nativeview`](https://crates.io/crates/nativeview)
umbrella crate (`nativeview::host_services`).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/module-platform-host-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/module-platform-host-light.svg">
  <img alt="Native View Engine Platform Host Services" src="https://nativeview.org/assets/docs/module-platform-host-light.svg">
</picture>

## Quick Start

Register a custom [`HostServiceHandler`](https://docs.rs/nativeview-host-services/latest/nativeview_host_services/?search=HostServiceHandler) on [`HostServiceRegistry`](https://docs.rs/nativeview-host-services/latest/nativeview_host_services/?search=HostServiceRegistry) and dispatch binary calls
synchronously (or asynchronously via [`CompletionSink`](https://docs.rs/nativeview-host-services/latest/nativeview_host_services/?search=CompletionSink)):

```rust
use nativeview_host_services::{
    CompletionSink, HandlerReply, HostServiceHandler, HostServiceProvider,
    HostServiceRegistry, InvokeResult, ServiceError,
};

struct EchoHandler;

impl HostServiceHandler for EchoHandler {
    fn service_id(&self) -> u32 {
        100
    }

    fn handle(
        &self,
        _method_id: u32,
        _request_id: u64,
        request: &[u8],
        _done: &CompletionSink,
    ) -> Result<HandlerReply, ServiceError> {
        Ok(HandlerReply::ready(request.to_vec()))
    }
}

let registry = HostServiceRegistry::new().with_handler(EchoHandler);
let reply = registry.invoke_raw(100, 1, b"ping").expect("invoke");
match reply {
    InvokeResult::Ready(buf) => assert_eq!(buf.as_slice(), b"ping"),
    InvokeResult::Pending { .. } => unreachable!(),
}
```

Or publish lock-free in-process typed services with [`ServiceSlots`](https://docs.rs/nativeview-host-services/latest/nativeview_host_services/?search=ServiceSlots):

```rust
use std::sync::Arc;
use nativeview_host_services::{ServiceSlot, ServiceSlotId, ServiceSlots, SLOT_USER_BASE};

struct Greeter(&'static str);
impl ServiceSlot for Greeter {
    const SLOT: ServiceSlotId = ServiceSlotId::from_const::<SLOT_USER_BASE>();
}

let slots = ServiceSlots::builder().set_value(Greeter("hello")).build();
assert_eq!(slots.get::<Greeter>().map(|g| g.0), Some("hello"));
```

## Key Types & Modules

- [`HostServiceRegistry`](https://docs.rs/nativeview-host-services/latest/nativeview_host_services/?search=HostServiceRegistry) & [`MemoryHostServices`](https://docs.rs/nativeview-host-services/latest/nativeview_host_services/?search=MemoryHostServices) — composable handler dispatch and deterministic in-memory test harness.
- [`HostServiceProvider`](https://docs.rs/nativeview-host-services/latest/nativeview_host_services/?search=HostServiceProvider) & [`HostServiceHandler`](https://docs.rs/nativeview-host-services/latest/nativeview_host_services/?search=HostServiceHandler) — transport-agnostic sync/async capability traits.
- [`FfiHostServices`](https://docs.rs/nativeview-host-services/latest/nativeview_host_services/?search=FfiHostServices) & [`HostCallbackBridge`](https://docs.rs/nativeview-host-services/latest/nativeview_host_services/?search=HostCallbackBridge) — C ABI `NV_IFACE_HOST = 5` client and host callback vtable bridge.
- [`CompletionSink`](https://docs.rs/nativeview-host-services/latest/nativeview_host_services/?search=CompletionSink) & [`HandlerReply`](https://docs.rs/nativeview-host-services/latest/nativeview_host_services/?search=HandlerReply) — bounded async completion queue and `NvHostEventBatch` drainage.
- [`ServiceSlots`](https://docs.rs/nativeview-host-services/latest/nativeview_host_services/?search=ServiceSlots), [`ServiceSlotsBuilder`](https://docs.rs/nativeview-host-services/latest/nativeview_host_services/?search=ServiceSlotsBuilder), & [`ServiceHandle`](https://docs.rs/nativeview-host-services/latest/nativeview_host_services/?search=ServiceHandle) — lock-free typed in-process service container.
- [`TypedEventBus`](https://docs.rs/nativeview-host-services/latest/nativeview_host_services/?search=TypedEventBus) & [`TypedAsyncTable`](https://docs.rs/nativeview-host-services/latest/nativeview_host_services/?search=TypedAsyncTable) — zero-serialization in-process typed events and completions.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
