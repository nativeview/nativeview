//! Load-time dynamic registration macro for `impl = "rust"` module `cdylib`s.

/// Exports load-time automatic registration against the dynamically linked shared `libnv_runtime`
/// for an `impl = "rust"` module `cdylib`.
///
/// Emits:
/// - `#[link(name = "nv_runtime")]` dynamic imports for `nv_runtime_register_host_ops`,
///   `nv_runtime_unregister_host_ops`, and `nv_runtime_register_wire_bridge`;
/// - Platform load-time constructor (`__DATA,__mod_init_func` on Apple, `.init_array` on
///   Linux/Android, `.CRT$XCU` on Windows) invoking `$register_fn` automatically on library load;
/// - Explicit idempotent C-ABI entry points `$register_fn`, `$unregister_fn`, and `$reregister_fn`
///   for static-linked targets or runtime reconfiguration (e.g. changing storage directory in tests).
#[macro_export]
macro_rules! export_rust_module_runtime {
    (
        register = $register_fn:ident,
        unregister = $unregister_fn:ident,
        reregister = $reregister_fn:ident,
        factory = $factory:expr $(,)?
    ) => {
        #[cfg(not(target_arch = "wasm32"))]
        mod __nv_rust_module_runtime_exports {
            use super::*;
            use ::core::ffi::c_void;
            use $crate::{InterfaceId, NvDirectWireBridgeFn, RuntimeServiceSlot};

            #[link(name = "nv_runtime")]
            unsafe extern "C" {
                fn nv_runtime_register_host_ops(
                    interface_id: InterfaceId,
                    schema_hash: u64,
                    ops: *const c_void,
                    ops_size: usize,
                ) -> i32;
                fn nv_runtime_unregister_host_ops(
                    interface_id: InterfaceId,
                    schema_hash: u64,
                    ops: *const c_void,
                ) -> u32;
                fn nv_runtime_register_wire_bridge(
                    interface_id: InterfaceId,
                    schema_hash: u64,
                    bridge_fn: NvDirectWireBridgeFn,
                ) -> i32;
                fn nv_runtime_direct_event_sink() -> $crate::NvDirectEventSink;
            }

            static SLOT: RuntimeServiceSlot = RuntimeServiceSlot::new();

            /// Registers this module's default Rust service on `libnv_runtime` (idempotent).
            #[unsafe(no_mangle)]
            pub extern "C" fn $register_fn() -> i32 {
                // SAFETY: Dynamically linked `libnv_runtime` exports these C-ABI symbols.
                unsafe {
                    $crate::set_rust_module_event_sink(nv_runtime_direct_event_sink());
                    SLOT.register_once(
                        nv_runtime_register_host_ops,
                        nv_runtime_register_wire_bridge,
                        $factory,
                    )
                    .as_i32()
                }
            }

            /// Unregisters this module's Rust service from `libnv_runtime` and drains leases.
            #[unsafe(no_mangle)]
            pub extern "C" fn $unregister_fn() {
                // SAFETY: Dynamically linked `libnv_runtime` exports `nv_runtime_unregister_host_ops`.
                unsafe {
                    SLOT.unregister(nv_runtime_unregister_host_ops);
                }
            }

            /// Unregisters any prior service instance and registers a freshly built instance.
            #[unsafe(no_mangle)]
            pub extern "C" fn $reregister_fn() -> i32 {
                // SAFETY: Dynamically linked `libnv_runtime` exports these C-ABI symbols.
                unsafe {
                    SLOT.reregister(
                        nv_runtime_unregister_host_ops,
                        nv_runtime_register_host_ops,
                        nv_runtime_register_wire_bridge,
                        $factory,
                    )
                    .as_i32()
                }
            }

            extern "C" fn __nv_module_on_load() {
                let _ = $register_fn();
            }

            #[cfg(any(
                target_os = "macos",
                target_os = "ios",
                target_os = "tvos",
                target_os = "watchos",
                target_os = "visionos"
            ))]
            #[used]
            #[unsafe(link_section = "__DATA,__mod_init_func")]
            static __NV_MODULE_CTOR: extern "C" fn() = __nv_module_on_load;

            #[cfg(any(target_os = "linux", target_os = "android", target_os = "freebsd"))]
            #[used]
            #[unsafe(link_section = ".init_array")]
            static __NV_MODULE_CTOR: extern "C" fn() = __nv_module_on_load;

            #[cfg(target_os = "windows")]
            #[used]
            #[unsafe(link_section = ".CRT$XCU")]
            static __NV_MODULE_CTOR: extern "C" fn() = __nv_module_on_load;
        }
        #[cfg(not(target_arch = "wasm32"))]
        #[allow(unused_imports)]
        pub use __nv_rust_module_runtime_exports::{$register_fn, $reregister_fn, $unregister_fn};
    };
}
