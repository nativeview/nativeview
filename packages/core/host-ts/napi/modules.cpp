// Secondary Node-API bindings: dynamic module loading (`impl = "rust"` cdylibs), `libnv_os_modules`
// desktop OS host attachment, push-event / async-completion helpers, and telemetry stats.
#include "runtime.hpp"
#include "session.hpp"

#include <string>
#include <utility>
#include <vector>

namespace nv::napi_host {

namespace {

struct ModuleHandle {
  void* lib = nullptr;
  void (*unregister_fn)(void) = nullptr;
  bool disposed = false;

  void dispose() noexcept {
    if (disposed) return;
    disposed = true;
    if (unregister_fn != nullptr) {
      unregister_fn();
      unregister_fn = nullptr;
    }
    // Keep module dylib mapped to avoid dlclose races with any surviving thread-local destructors
    // or external buffers; `unregister_fn()` detaches all services from `libnv_runtime`.
  }
};

using OsModulesAttachFn = void* (*)(const NvRuntimeApi* api, RegisterWireBridgeFn wire_reg_fn,
                                    const char* clipboard_pasteboard_name,
                                    uint8_t watch_system_env);
using OsModulesDetachFn = void (*)(void* handle);

struct OsModulesHandle {
  void* lib = nullptr;
  void* attachment = nullptr;
  OsModulesDetachFn detach_fn = nullptr;
  bool disposed = false;

  void dispose() noexcept {
    if (disposed) return;
    disposed = true;
    if (attachment != nullptr && detach_fn != nullptr) {
      detach_fn(attachment);
      attachment = nullptr;
    }
  }
};

void finalize_module_handle(napi_env, void* data, void*) noexcept {
  auto* h = static_cast<ModuleHandle*>(data);
  if (h != nullptr) {
    h->dispose();
    delete h;
  }
}

void finalize_os_modules_handle(napi_env, void* data, void*) noexcept {
  auto* h = static_cast<OsModulesHandle*>(data);
  if (h != nullptr) {
    h->dispose();
    delete h;
  }
}

}  // namespace

napi_value js_push_host_event(napi_env env, napi_callback_info info) {
  size_t argc = 4u;
  napi_value argv[4];
  if (napi_get_cb_info(env, info, &argc, argv, nullptr, nullptr) != napi_ok || argc < 4u) {
    napi_throw_type_error(env, "ERR_INVALID_ARG_COUNT",
                          "pushHostEvent(session, serviceId, eventId, payload)");
    return nullptr;
  }
  auto state = unwrap_session(env, argv[0]);
  if (!state) return nullptr;
  uint32_t service_id = 0u;
  uint32_t event_id = 0u;
  if (napi_get_value_uint32(env, argv[1], &service_id) != napi_ok ||
      napi_get_value_uint32(env, argv[2], &event_id) != napi_ok) {
    napi_throw_type_error(env, "ERR_INVALID_ARG_TYPE", "invalid serviceId/eventId");
    return nullptr;
  }
  const uint8_t* ptr = nullptr;
  size_t len = 0u;
  if (!borrow_input_bytes(env, argv[3], &ptr, &len)) return nullptr;
  int32_t rc = NV_RUNTIME_INVALID_ARG;
  if (!state->closed.load(std::memory_order_acquire) && state->handle != nullptr) {
    rc = state->rt.api->push_host_event(state->handle, service_id, event_id,
                                        NvBufferSlice{ptr, len});
  }
  napi_value out = nullptr;
  (void)napi_create_int32(env, rc, &out);
  return out;
}

napi_value js_direct_event_emit(napi_env env, napi_callback_info info) {
  size_t argc = 5u;
  napi_value argv[5];
  if (napi_get_cb_info(env, info, &argc, argv, nullptr, nullptr) != napi_ok || argc < 5u) {
    napi_throw_type_error(env, "ERR_INVALID_ARG_COUNT",
                          "directEventEmit(session, serviceId, eventId, flags, payload)");
    return nullptr;
  }
  auto state = unwrap_session(env, argv[0]);
  if (!state) return nullptr;
  uint32_t service_id = 0u;
  uint32_t event_id = 0u;
  uint32_t flags = 0u;
  if (napi_get_value_uint32(env, argv[1], &service_id) != napi_ok ||
      napi_get_value_uint32(env, argv[2], &event_id) != napi_ok ||
      napi_get_value_uint32(env, argv[3], &flags) != napi_ok) {
    napi_throw_type_error(env, "ERR_INVALID_ARG_TYPE", "invalid serviceId/eventId/flags");
    return nullptr;
  }
  const uint8_t* ptr = nullptr;
  size_t len = 0u;
  if (!borrow_input_bytes(env, argv[4], &ptr, &len)) return nullptr;
  int32_t rc = NV_RUNTIME_INVALID_ARG;
  if (!state->closed.load(std::memory_order_acquire) && state->handle != nullptr) {
    const NvSurfaceToken surf{0u, 0u};
    rc = state->rt.api->direct_event_emit(nullptr, surf, service_id, event_id, flags, ptr, len);
  }
  napi_value out = nullptr;
  (void)napi_create_int32(env, rc, &out);
  return out;
}

napi_value js_complete_host_request(napi_env env, napi_callback_info info) {
  size_t argc = 4u;
  napi_value argv[4];
  if (napi_get_cb_info(env, info, &argc, argv, nullptr, nullptr) != napi_ok || argc < 4u) {
    napi_throw_type_error(env, "ERR_INVALID_ARG_COUNT",
                          "completeHostRequest(session, requestId, status, payload)");
    return nullptr;
  }
  auto state = unwrap_session(env, argv[0]);
  if (!state) return nullptr;
  uint64_t req_id = 0u;
  int32_t status = 0;
  if (!get_u64_arg(env, argv[1], &req_id) ||
      napi_get_value_int32(env, argv[2], &status) != napi_ok) {
    napi_throw_type_error(env, "ERR_INVALID_ARG_TYPE", "invalid requestId/status");
    return nullptr;
  }
  const uint8_t* ptr = nullptr;
  size_t len = 0u;
  if (!borrow_input_bytes(env, argv[3], &ptr, &len)) return nullptr;
  int32_t rc = NV_RUNTIME_INVALID_ARG;
  if (!state->closed.load(std::memory_order_acquire) && state->handle != nullptr) {
    rc = state->rt.api->complete_host_request(state->handle, req_id, status,
                                              NvBufferSlice{ptr, len});
  }
  napi_value out = nullptr;
  (void)napi_create_int32(env, rc, &out);
  return out;
}

napi_value js_complete_host_request_on_worker(napi_env env, napi_callback_info info) {
  size_t argc = 5u;
  napi_value argv[5];
  if (napi_get_cb_info(env, info, &argc, argv, nullptr, nullptr) != napi_ok || argc < 4u) {
    napi_throw_type_error(
        env, "ERR_INVALID_ARG_COUNT",
        "completeHostRequestOnWorker(session, requestId, status, payload[, delayUs])");
    return nullptr;
  }
  auto state = unwrap_session(env, argv[0]);
  if (!state) return nullptr;
  uint64_t req_id = 0u;
  int32_t status = 0;
  uint32_t delay_us = 0u;
  if (!get_u64_arg(env, argv[1], &req_id) ||
      napi_get_value_int32(env, argv[2], &status) != napi_ok) {
    napi_throw_type_error(env, "ERR_INVALID_ARG_TYPE", "invalid requestId/status");
    return nullptr;
  }
  if (argc >= 5u) {
    napi_valuetype ty = napi_undefined;
    if (napi_typeof(env, argv[4], &ty) == napi_ok && ty == napi_number) {
      (void)napi_get_value_uint32(env, argv[4], &delay_us);
    }
  }
  const uint8_t* ptr = nullptr;
  size_t len = 0u;
  if (!borrow_input_bytes(env, argv[3], &ptr, &len)) return nullptr;
  std::vector<uint8_t> copy;
  if (len > 0u && ptr != nullptr) copy.assign(ptr, ptr + len);
  state->complete_on_worker(req_id, status, std::move(copy), delay_us);
  napi_value undef = nullptr;
  (void)napi_get_undefined(env, &undef);
  return undef;
}

napi_value js_set_test_host_backend(napi_env env, napi_callback_info info) {
  size_t argc = 2u;
  napi_value argv[2];
  if (napi_get_cb_info(env, info, &argc, argv, nullptr, nullptr) != napi_ok || argc < 2u) {
    napi_throw_type_error(env, "ERR_INVALID_ARG_COUNT", "setTestHostBackend(session, enabled)");
    return nullptr;
  }
  auto state = unwrap_session(env, argv[0]);
  if (!state) return nullptr;
  bool enabled = false;
  if (napi_get_value_bool(env, argv[1], &enabled) != napi_ok) {
    napi_throw_type_error(env, "ERR_INVALID_ARG_TYPE", "enabled must be a boolean");
    return nullptr;
  }
  const int32_t rc = state->set_test_backend(enabled);
  napi_value out = nullptr;
  (void)napi_create_int32(env, rc, &out);
  return out;
}

napi_value js_load_module(napi_env env, napi_callback_info info) {
  size_t argc = 3u;
  napi_value argv[3];
  if (napi_get_cb_info(env, info, &argc, argv, nullptr, nullptr) != napi_ok || argc < 1u) {
    napi_throw_type_error(env, "ERR_INVALID_ARG_COUNT",
                          "loadModule(path[, reregisterSymbol, unregisterSymbol])");
    return nullptr;
  }
  std::string path;
  if (!get_utf8_string(env, argv[0], &path) || path.empty()) {
    napi_throw_type_error(env, "ERR_INVALID_ARG_TYPE", "path must be a non-empty string");
    return nullptr;
  }
  std::string rereg_sym;
  std::string unreg_sym;
  if (argc >= 2u) {
    napi_valuetype ty = napi_undefined;
    if (napi_typeof(env, argv[1], &ty) == napi_ok && ty == napi_string) {
      (void)get_utf8_string(env, argv[1], &rereg_sym);
    }
  }
  if (argc >= 3u) {
    napi_valuetype ty = napi_undefined;
    if (napi_typeof(env, argv[2], &ty) == napi_ok && ty == napi_string) {
      (void)get_utf8_string(env, argv[2], &unreg_sym);
    }
  }

  std::string err;
  void* lib = open_dylib(path.c_str(), /*global_symbols=*/false, &err);
  if (lib == nullptr) {
    napi_throw_error(env, "ERR_NV_MODULE_LOAD", err.c_str());
    return nullptr;
  }

  if (!rereg_sym.empty()) {
    using ReregFn = int32_t (*)(void);
    if (auto fn = reinterpret_cast<ReregFn>(lookup_symbol(lib, rereg_sym.c_str()))) {
      const int32_t rc = fn();
      if (rc < 0) {
        const std::string msg = "module reregister failed with status " + std::to_string(rc);
        napi_throw_error(env, "ERR_NV_MODULE_REGISTER", msg.c_str());
        return nullptr;
      }
    }
  }

  auto* h = new ModuleHandle{};
  h->lib = lib;
  if (!unreg_sym.empty()) {
    h->unregister_fn = reinterpret_cast<void (*)(void)>(lookup_symbol(lib, unreg_sym.c_str()));
  }

  napi_value ext = nullptr;
  if (napi_create_external(env, h, &finalize_module_handle, nullptr, &ext) != napi_ok) {
    h->dispose();
    delete h;
    return nullptr;
  }
  return ext;
}

napi_value js_unload_module(napi_env env, napi_callback_info info) {
  size_t argc = 1u;
  napi_value argv[1];
  if (napi_get_cb_info(env, info, &argc, argv, nullptr, nullptr) != napi_ok || argc < 1u) {
    return nullptr;
  }
  void* raw = nullptr;
  if (napi_get_value_external(env, argv[0], &raw) == napi_ok && raw != nullptr) {
    static_cast<ModuleHandle*>(raw)->dispose();
  }
  napi_value undef = nullptr;
  (void)napi_get_undefined(env, &undef);
  return undef;
}

napi_value js_attach_os_modules(napi_env env, napi_callback_info info) {
  size_t argc = 4u;
  napi_value argv[4];
  if (napi_get_cb_info(env, info, &argc, argv, nullptr, nullptr) != napi_ok || argc < 2u) {
    napi_throw_type_error(
        env, "ERR_INVALID_ARG_COUNT",
        "attachOsModules(session, osModulesPath[, clipboardPasteboardName, watchSystemEnv])");
    return nullptr;
  }
  auto state = unwrap_session(env, argv[0]);
  if (!state) return nullptr;
  std::string path;
  if (!get_utf8_string(env, argv[1], &path) || path.empty()) {
    napi_throw_type_error(env, "ERR_INVALID_ARG_TYPE", "osModulesPath must be a non-empty string");
    return nullptr;
  }
  std::string pb_name;
  if (argc >= 3u) {
    napi_valuetype ty = napi_undefined;
    if (napi_typeof(env, argv[2], &ty) == napi_ok && ty == napi_string) {
      (void)get_utf8_string(env, argv[2], &pb_name);
    }
  }
  bool watch_system_env = false;
  if (argc >= 4u) {
    napi_valuetype ty = napi_undefined;
    if (napi_typeof(env, argv[3], &ty) == napi_ok && ty == napi_boolean) {
      (void)napi_get_value_bool(env, argv[3], &watch_system_env);
    }
  }

  std::string err;
  void* lib = open_dylib(path.c_str(), /*global_symbols=*/false, &err);
  if (lib == nullptr) {
    napi_throw_error(env, "ERR_NV_OS_MODULES_LOAD", err.c_str());
    return nullptr;
  }
  auto attach_fn = reinterpret_cast<OsModulesAttachFn>(
      lookup_symbol(lib, "nv_os_modules_runtime_attach"));
  auto detach_fn = reinterpret_cast<OsModulesDetachFn>(
      lookup_symbol(lib, "nv_os_modules_runtime_detach"));
  if (attach_fn == nullptr || detach_fn == nullptr) {
    napi_throw_error(env, "ERR_NV_OS_MODULES_SYMBOL",
                     "libnv_os_modules missing nv_os_modules_runtime_attach/detach");
    return nullptr;
  }
  void* attachment = attach_fn(
      state->rt.api, state->rt.register_wire_bridge,
      pb_name.empty() ? nullptr : pb_name.c_str(), watch_system_env ? 1u : 0u);
  if (attachment == nullptr) {
    napi_throw_error(env, "ERR_NV_OS_MODULES_ATTACH", "nv_os_modules_runtime_attach failed");
    return nullptr;
  }
  auto* h = new OsModulesHandle{lib, attachment, detach_fn, false};
  napi_value ext = nullptr;
  if (napi_create_external(env, h, &finalize_os_modules_handle, nullptr, &ext) != napi_ok) {
    h->dispose();
    delete h;
    return nullptr;
  }
  return ext;
}

napi_value js_detach_os_modules(napi_env env, napi_callback_info info) {
  size_t argc = 1u;
  napi_value argv[1];
  if (napi_get_cb_info(env, info, &argc, argv, nullptr, nullptr) != napi_ok || argc < 1u) {
    return nullptr;
  }
  void* raw = nullptr;
  if (napi_get_value_external(env, argv[0], &raw) == napi_ok && raw != nullptr) {
    static_cast<OsModulesHandle*>(raw)->dispose();
  }
  napi_value undef = nullptr;
  (void)napi_get_undefined(env, &undef);
  return undef;
}

napi_value js_get_stats(napi_env env, napi_callback_info) {
  const auto& st = global_stats();
  napi_value obj = nullptr;
  if (napi_create_object(env, &obj) != napi_ok) return nullptr;
  auto set_u64 = [&](const char* key, uint64_t v) {
    napi_value val = nullptr;
    if (napi_create_double(env, static_cast<double>(v), &val) == napi_ok) {
      (void)napi_set_named_property(env, obj, key, val);
    }
  };
  set_u64("externalBuffersCreated", st.external_buffers_created.load(std::memory_order_relaxed));
  set_u64("externalBuffersReleased", st.external_buffers_released.load(std::memory_order_relaxed));
  set_u64("forcedCopies", st.forced_copies.load(std::memory_order_relaxed));
  set_u64("syncBufferRetries", st.sync_buffer_retries.load(std::memory_order_relaxed));
  return obj;
}

napi_value js_reset_stats(napi_env env, napi_callback_info) {
  auto& st = global_stats();
  st.external_buffers_created.store(0u, std::memory_order_relaxed);
  st.external_buffers_released.store(0u, std::memory_order_relaxed);
  st.forced_copies.store(0u, std::memory_order_relaxed);
  st.sync_buffer_retries.store(0u, std::memory_order_relaxed);
  napi_value undef = nullptr;
  (void)napi_get_undefined(env, &undef);
  return undef;
}

napi_value js_set_force_copy(napi_env env, napi_callback_info info) {
  size_t argc = 1u;
  napi_value argv[1];
  if (napi_get_cb_info(env, info, &argc, argv, nullptr, nullptr) != napi_ok || argc < 1u) {
    return nullptr;
  }
  bool enabled = false;
  if (napi_get_value_bool(env, argv[0], &enabled) != napi_ok) {
    napi_throw_type_error(env, "ERR_INVALID_ARG_TYPE", "enabled must be a boolean");
    return nullptr;
  }
  global_stats().force_copy_external_buffers.store(enabled, std::memory_order_relaxed);
  napi_value undef = nullptr;
  (void)napi_get_undefined(env, &undef);
  return undef;
}

napi_value js_build_info(napi_env env, napi_callback_info) {
  napi_value obj = nullptr;
  if (napi_create_object(env, &obj) != napi_ok) return nullptr;
  napi_value napi_v = nullptr;
  napi_value abi_v = nullptr;
  if (napi_create_uint32(env, NAPI_VERSION, &napi_v) == napi_ok) {
    (void)napi_set_named_property(env, obj, "napiVersion", napi_v);
  }
  if (napi_create_uint32(env, NV_RUNTIME_ABI_VERSION, &abi_v) == napi_ok) {
    (void)napi_set_named_property(env, obj, "abiVersion", abi_v);
  }
  return obj;
}

}  // namespace nv::napi_host
