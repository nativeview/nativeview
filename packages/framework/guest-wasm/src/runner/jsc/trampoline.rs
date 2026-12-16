//! Inline JavaScript bootstrap trampoline evaluated once per `JSGlobalContextRef`.
//!
//! Uses a 64-byte `ArrayBuffer` + `BigUint64Array` scratch slot so 64-bit `u64`/`i64` values
//! (including bit 63 set) round-trip losslessly across JS↔WASM on iOS 15+ / macOS 12+ /
//! tvOS 16+ / visionOS 1+ without requiring iOS 18's `JSBigIntCreateWithUInt64`.

use core::ffi::CStr;

/// Prefix embedded in JS compile errors so Rust maps `WebAssembly.Module` failures to
/// `GuestLoadError::Compile` and instantiation failures to `GuestLoadError::Instantiate`.
pub(crate) const COMPILE_ERR_PREFIX: &str = "NV_COMPILE:";

/// Inline JS helper compiling raw WASM bytes into an immutable `WebAssembly.Module`.
pub(crate) const COMPILE_MODULE_JS: &CStr = c"(function(wasmBytes) {
  'use strict';
  try {
    return new WebAssembly.Module(wasmBytes);
  } catch (e) {
    throw new Error('NV_COMPILE:' + String(e));
  }
})";

/// Inline JS bootstrap expression evaluating to `(wasmModule, rawHost) => { ... }`.
pub(crate) const BOOTSTRAP_JS: &CStr = c"(function(wasmModule, rawHost) {
  'use strict';
  const u64Buf = new ArrayBuffer(64);
  const u64 = new BigUint64Array(u64Buf);

  const nv_host = {
    nv_host_call(svc, schema, method, reqPtr, reqLen, respPtr, respCap, respLenOut, asyncReqId) {
      u64[0] = BigInt.asUintN(64, schema);
      u64[1] = BigInt.asUintN(64, asyncReqId);
      return rawHost.call(svc, method, reqPtr, reqLen, respPtr, respCap, respLenOut);
    },
    nv_host_take_reply(ptr, len) {
      return rawHost.take_reply(ptr, len);
    },
    nv_host_wake() {
      rawHost.wake();
    },
    nv_host_clock_ms(kind) {
      rawHost.clock_ms(kind);
      return u64[0];
    },
    nv_host_log(level, ptr, len) {
      rawHost.log(level, ptr, len);
    },
  };

  const inst = new WebAssembly.Instance(wasmModule, { nv_host });
  const ex = inst.exports;

  const wrappers = {
    render(handle) {
      u64[0] = BigInt.asUintN(64, ex.nv_guest_render(handle, u64[0]));
    },
    drain_captures(handle) {
      u64[0] = BigInt.asUintN(64, ex.nv_guest_drain_captures(handle));
    },
    tick(handle, phaseFlags) {
      u64[0] = BigInt.asUintN(64, ex.nv_guest_tick(handle, u64[0], phaseFlags));
    },
    collect_overrides(handle) {
      u64[0] = BigInt.asUintN(64, ex.nv_guest_collect_overrides(handle, u64[0]));
    },
    snapshot(handle) {
      u64[0] = BigInt.asUintN(64, ex.nv_guest_snapshot(handle));
    },
    direct_msg(handle, msgKind, statusOrEvent, flags, ptr, len) {
      return ex.nv_guest_direct_msg(handle, msgKind, u64[0], statusOrEvent, flags, ptr, len);
    },
    drain_emitted: typeof ex.nv_guest_drain_emitted === 'function'
      ? function(handle) {
          u64[0] = BigInt.asUintN(64, ex.nv_guest_drain_emitted(handle));
        }
      : null,
    set_fuel: typeof ex.__nv_set_fuel === 'function'
      ? function() {
          ex.__nv_set_fuel(u64[0]);
        }
      : null,
    get_fuel: typeof ex.__nv_get_fuel === 'function'
      ? function() {
          u64[0] = BigInt.asUintN(64, ex.__nv_get_fuel());
        }
      : null,
  };

  return {
    memory: ex.memory,
    u64Buf,
    exports: ex,
    wrappers,
  };
})";
