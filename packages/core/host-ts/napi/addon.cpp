// Core Node-API (`NAPI_VERSION 8`) addon entry points: runtime session lifecycle and zero-copy
// `invokeSync` / `invokeHostService` / `cancelHostRequest` / `setHostEventCallback`.
#include "runtime.hpp"
#include "session.hpp"

#include <cstring>
#include <memory>
#include <new>
#include <string>
#include <utility>

namespace nv::napi_host {

std::shared_ptr<SessionState> unwrap_session(napi_env env, napi_value val) noexcept {
  void* raw = nullptr;
  if (napi_get_value_external(env, val, &raw) != napi_ok || raw == nullptr) {
    napi_throw_type_error(env, "ERR_INVALID_ARG_TYPE", "Expected native runtime session handle");
    return nullptr;
  }
  return static_cast<SessionHandle*>(raw)->state;
}

namespace {

constexpr size_t kSyncStackCap = 4096u;
constexpr int kMaxBufferRetries = 3;

struct CompleteContext {
  SessionState* session;
  uintptr_t cb_token;
};

void finalize_session_handle(napi_env env, void* data, void*) noexcept {
  auto* h = static_cast<SessionHandle*>(data);
  if (h != nullptr) {
    if (h->state) h->state->dispose(env);
    delete h;
  }
}

napi_value throw_host_status_error(napi_env env, int32_t host_status, const char* msg,
                                   size_t msg_len) noexcept {
  napi_value msg_val = nullptr;
  if (msg != nullptr && msg_len > 0u) {
    (void)napi_create_string_utf8(env, msg, msg_len, &msg_val);
  } else {
    const std::string fallback = "invokeHostService failed: " + std::to_string(host_status);
    (void)napi_create_string_utf8(env, fallback.data(), fallback.size(), &msg_val);
  }
  napi_value err = nullptr;
  if (napi_create_error(env, nullptr, msg_val, &err) == napi_ok && err != nullptr) {
    napi_value code_val = nullptr;
    if (napi_create_int32(env, host_status, &code_val) == napi_ok) {
      (void)napi_set_named_property(env, err, "nvHostStatus", code_val);
    }
    (void)napi_throw(env, err);
  }
  return nullptr;
}

napi_value make_empty_u8(napi_env env, napi_ref empty_u8_ref) noexcept {
  napi_value out = nullptr;
  if (empty_u8_ref != nullptr && napi_get_reference_value(env, empty_u8_ref, &out) == napi_ok &&
      out != nullptr) {
    return out;
  }
  void* unused = nullptr;
  napi_value ab = nullptr;
  if (napi_create_arraybuffer(env, 0u, &unused, &ab) != napi_ok) return nullptr;
  if (napi_create_typedarray(env, napi_uint8_array, 0u, ab, 0u, &out) != napi_ok) return nullptr;
  return out;
}

napi_value copy_stack_reply(napi_env env, const uint8_t* ptr, size_t len,
                            napi_ref empty_u8_ref) noexcept {
  if (len == 0u) return make_empty_u8(env, empty_u8_ref);
  void* dst = nullptr;
  napi_value ab = nullptr;
  if (napi_create_arraybuffer(env, len, &dst, &ab) != napi_ok) return nullptr;
  if (dst != nullptr && ptr != nullptr) {
    std::memcpy(dst, ptr, len);
  }
  napi_value u8 = nullptr;
  if (napi_create_typedarray(env, napi_uint8_array, len, ab, 0u, &u8) != napi_ok) return nullptr;
  return u8;
}

/// Retries a `NV_HOST_BUFFER_TOO_SMALL` sync reply into a resident pooled buffer (`LargeBufPool`)
/// wrapped as a zero-copy external `ArrayBuffer` (zero kernel page faults, zero V8 `calloc`
/// zero-fill, zero extra copies), falling back cleanly under Electron's V8 sandbox.
napi_value retry_sync_into_arraybuffer(napi_env env, SessionState& s, uint64_t owner_tag,
                                       uint32_t service_id, uint32_t method_id,
                                       NvBufferSlice req_slice, size_t initial_need) noexcept {
  size_t need = initial_need;
  for (int attempt = 0; attempt < kMaxBufferRetries; ++attempt) {
    if (need == 0u) {
      return throw_host_status_error(env, NV_HOST_INTERNAL_ERROR, "invalid reply size", 18u);
    }
    global_stats().sync_buffer_retries.fetch_add(1u, std::memory_order_relaxed);
    auto* block = LargeBufPool::global().acquire(need);
    if (block == nullptr) {
      return throw_host_status_error(env, NV_HOST_INTERNAL_ERROR, "out of memory", 13u);
    }
    size_t actual_len = 0u;
    const int32_t rc = s.rt.api->invoke_host_service(
        s.handle, owner_tag, service_id, method_id, req_slice, block->data, block->cap,
        &actual_len, nullptr, nullptr, nullptr);
    if (rc == NV_HOST_OK) {
      s.update_reply_hint(service_id, method_id, actual_len > kSyncStackCap ? actual_len : 0u);
      if (actual_len == 0u) {
        LargeBufPool::release(block);
        return make_empty_u8(env, s.empty_u8_ref);
      }
      NvOwnedBuf owned{block->data, actual_len, &LargeBufPool::release, block};
      return owned_buf_to_uint8array(env, owned, s.empty_u8_ref);
    }
    LargeBufPool::release(block);
    if (rc != NV_HOST_BUFFER_TOO_SMALL) {
      return throw_host_status_error(env, rc, nullptr, 0u);
    }
    need = actual_len;
  }
  return throw_host_status_error(env, NV_HOST_INTERNAL_ERROR,
                                 "invokeHostService exceeded buffer resize retries", 48u);
}

napi_value js_open_runtime(napi_env env, napi_callback_info info) {
  size_t argc = 2u;
  napi_value argv[2];
  if (napi_get_cb_info(env, info, &argc, argv, nullptr, nullptr) != napi_ok || argc < 1u) {
    napi_throw_type_error(env, "ERR_INVALID_ARG_COUNT", "openRuntime(runtimePath[, externalHandle])");
    return nullptr;
  }
  std::string path;
  if (!get_utf8_string(env, argv[0], &path) || path.empty()) {
    napi_throw_type_error(env, "ERR_INVALID_ARG_TYPE", "runtimePath must be a non-empty string");
    return nullptr;
  }

  LoadedRuntime loaded{};
  std::string err;
  if (!RuntimeLibCache::global().open(path, &loaded, &err)) {
    napi_throw_error(env, "ERR_NV_RUNTIME_OPEN", err.c_str());
    return nullptr;
  }

  NvRuntimeHandle handle = nullptr;
  bool owns_handle = true;
  if (argc >= 2u) {
    napi_valuetype ty = napi_undefined;
    if (napi_typeof(env, argv[1], &ty) == napi_ok && ty != napi_undefined && ty != napi_null) {
      uint64_t raw_ptr = 0u;
      if (!get_u64_arg(env, argv[1], &raw_ptr) || raw_ptr == 0u) {
        napi_throw_type_error(env, "ERR_INVALID_ARG_TYPE", "externalHandle must be a non-zero bigint");
        return nullptr;
      }
      handle = reinterpret_cast<NvRuntimeHandle>(static_cast<uintptr_t>(raw_ptr));
      owns_handle = false;
    }
  }

  if (handle == nullptr) {
    NvRuntimeConfig cfg{};
    cfg.surface_id = 1u;
    cfg.width = 0.0f;
    cfg.height = 0.0f;
    cfg.scale_factor = 1.0f;
    cfg.flags = NV_RUNTIME_FLAG_HEADLESS;
    handle = loaded.api->create(&cfg);
    if (handle == nullptr) {
      napi_throw_error(env, "ERR_NV_RUNTIME_CREATE", "NvRuntimeApi::create returned NULL");
      return nullptr;
    }
  }

  auto state = std::make_shared<SessionState>();
  state->rt = loaded;
  state->handle = handle;
  state->owns_handle = owns_handle;
  if (!state->init_tsfns(env)) {
    state->dispose(env);
    napi_throw_error(env, "ERR_NV_NAPI_INIT", "failed to initialize N-API threadsafe functions");
    return nullptr;
  }

  auto* wrapper = new SessionHandle{std::move(state)};
  napi_value ext = nullptr;
  if (napi_create_external(env, wrapper, &finalize_session_handle, nullptr, &ext) != napi_ok) {
    wrapper->state->dispose(env);
    delete wrapper;
    return nullptr;
  }
  return ext;
}

napi_value js_dispose_session(napi_env env, napi_callback_info info) {
  size_t argc = 1u;
  napi_value argv[1];
  if (napi_get_cb_info(env, info, &argc, argv, nullptr, nullptr) != napi_ok || argc < 1u) {
    return nullptr;
  }
  if (auto state = unwrap_session(env, argv[0])) {
    state->dispose(env);
  }
  napi_value undef = nullptr;
  (void)napi_get_undefined(env, &undef);
  return undef;
}

/// Fast-path synchronous invocation: zero JS wrapper objects, zero-copy request borrow, 4 KiB
/// stack scratch for small replies, and uninitialized external `ArrayBuffer` retry for >4 KiB.
napi_value js_invoke_sync(napi_env env, napi_callback_info info) {
  size_t argc = 5u;
  napi_value argv[5];
  if (napi_get_cb_info(env, info, &argc, argv, nullptr, nullptr) != napi_ok || argc < 5u) {
    napi_throw_type_error(env, "ERR_INVALID_ARG_COUNT",
                          "invokeSync(session, ownerTag, serviceId, methodId, request)");
    return nullptr;
  }
  auto state = unwrap_session(env, argv[0]);
  if (!state) return nullptr;
  if (state->closed.load(std::memory_order_acquire) || state->handle == nullptr) {
    return throw_host_status_error(env, NV_HOST_CANCELLED, "transport closed", 16u);
  }

  uint64_t owner_tag = 0u;
  uint32_t service_id = 0u;
  uint32_t method_id = 0u;
  if (!get_u64_arg(env, argv[1], &owner_tag) ||
      napi_get_value_uint32(env, argv[2], &service_id) != napi_ok ||
      napi_get_value_uint32(env, argv[3], &method_id) != napi_ok) {
    napi_throw_type_error(env, "ERR_INVALID_ARG_TYPE", "invalid ownerTag/serviceId/methodId");
    return nullptr;
  }

  const uint8_t* req_ptr = nullptr;
  size_t req_len = 0u;
  if (!borrow_input_bytes(env, argv[4], &req_ptr, &req_len)) return nullptr;

  const NvBufferSlice req_slice{req_ptr, req_len};
  const size_t hint_cap = state->lookup_reply_hint(service_id, method_id);
  if (hint_cap > kSyncStackCap) {
    auto* block = LargeBufPool::global().acquire(hint_cap);
    if (block != nullptr) {
      size_t out_len = 0u;
      const int32_t rc = state->rt.api->invoke_host_service(
          state->handle, owner_tag, service_id, method_id, req_slice, block->data, block->cap,
          &out_len, nullptr, nullptr, nullptr);
      if (rc == NV_HOST_OK) {
        if (out_len <= kSyncStackCap) {
          state->update_reply_hint(service_id, method_id, 0u);
          napi_value small = copy_stack_reply(env, block->data, out_len, state->empty_u8_ref);
          LargeBufPool::release(block);
          return small;
        }
        state->update_reply_hint(service_id, method_id, out_len);
        NvOwnedBuf owned{block->data, out_len, &LargeBufPool::release, block};
        return owned_buf_to_uint8array(env, owned, state->empty_u8_ref);
      }
      LargeBufPool::release(block);
      if (rc == NV_HOST_BUFFER_TOO_SMALL) {
        return retry_sync_into_arraybuffer(env, *state, owner_tag, service_id, method_id, req_slice,
                                           out_len);
      }
      return throw_host_status_error(env, rc, nullptr, 0u);
    }
  }

  uint8_t stack_buf[kSyncStackCap];
  size_t out_len = 0u;
  const int32_t rc = state->rt.api->invoke_host_service(
      state->handle, owner_tag, service_id, method_id, req_slice, stack_buf, sizeof(stack_buf),
      &out_len, nullptr, nullptr, nullptr);

  if (rc == NV_HOST_OK) {
    return copy_stack_reply(env, stack_buf, out_len, state->empty_u8_ref);
  }
  if (rc == NV_HOST_BUFFER_TOO_SMALL) {
    return retry_sync_into_arraybuffer(env, *state, owner_tag, service_id, method_id, req_slice,
                                       out_len);
  }
  if (rc == NV_HOST_SCHEMA_MISMATCH && out_len > 0u) {
    return throw_host_status_error(env, rc, reinterpret_cast<const char*>(stack_buf), out_len);
  }
  return throw_host_status_error(env, rc, nullptr, 0u);
}

/// Full `NvRuntimeRouterBridge::invokeHostService` supporting sync, `BufferTooSmall`, and async
/// `NV_HOST_PENDING` with `NvOwnedBuf` zero-copy external `ArrayBuffer` completion delivery.
napi_value js_invoke_host_service(napi_env env, napi_callback_info info) {
  size_t argc = 7u;
  napi_value argv[7];
  if (napi_get_cb_info(env, info, &argc, argv, nullptr, nullptr) != napi_ok || argc < 6u) {
    napi_throw_type_error(
        env, "ERR_INVALID_ARG_COUNT",
        "invokeHostService(session, ownerTag, serviceId, methodId, request, outCap[, onComplete])");
    return nullptr;
  }
  auto state = unwrap_session(env, argv[0]);
  if (!state) return nullptr;
  if (state->closed.load(std::memory_order_acquire) || state->handle == nullptr) {
    napi_value obj = nullptr;
    napi_value st_val = nullptr;
    if (napi_create_object(env, &obj) != napi_ok ||
        napi_create_int32(env, NV_HOST_CANCELLED, &st_val) != napi_ok) {
      return nullptr;
    }
    (void)napi_set_named_property(env, obj, "status", st_val);
    return obj;
  }

  uint64_t owner_tag = 0u;
  uint32_t service_id = 0u;
  uint32_t method_id = 0u;
  uint32_t out_cap_u32 = 0u;
  if (!get_u64_arg(env, argv[1], &owner_tag) ||
      napi_get_value_uint32(env, argv[2], &service_id) != napi_ok ||
      napi_get_value_uint32(env, argv[3], &method_id) != napi_ok ||
      napi_get_value_uint32(env, argv[5], &out_cap_u32) != napi_ok) {
    napi_throw_type_error(env, "ERR_INVALID_ARG_TYPE", "invalid invokeHostService arguments");
    return nullptr;
  }
  const uint8_t* req_ptr = nullptr;
  size_t req_len = 0u;
  if (!borrow_input_bytes(env, argv[4], &req_ptr, &req_len)) return nullptr;

  bool has_cb = false;
  if (argc >= 7u) {
    napi_valuetype cb_ty = napi_undefined;
    if (napi_typeof(env, argv[6], &cb_ty) == napi_ok && cb_ty == napi_function) {
      has_cb = true;
    }
  }

  uintptr_t cb_token = 0u;
  CompleteContext* cb_ctx = nullptr;
  if (has_cb) {
    napi_ref cb_ref = nullptr;
    if (napi_create_reference(env, argv[6], 1u, &cb_ref) != napi_ok) return nullptr;
    cb_token = state->pending_callbacks.insert(cb_ref);
    cb_ctx = new (std::nothrow) CompleteContext{state.get(), cb_token};
    if (cb_ctx == nullptr) {
      napi_ref drop_ref = state->pending_callbacks.take(cb_token);
      if (drop_ref != nullptr) (void)napi_delete_reference(env, drop_ref);
      napi_throw_error(env, "ERR_OOM", "allocation failed");
      return nullptr;
    }
  }

  const size_t out_cap = static_cast<size_t>(out_cap_u32);
  uint8_t stack_buf[kSyncStackCap];
  void* direct_raw = nullptr;
  uint8_t* out_ptr = stack_buf;
  size_t actual_cap = out_cap;
  if (out_cap > sizeof(stack_buf)) {
    direct_raw = std::malloc(out_cap);
    if (direct_raw == nullptr) {
      if (cb_ctx != nullptr) {
        napi_ref drop_ref = state->pending_callbacks.take(cb_token);
        if (drop_ref != nullptr) (void)napi_delete_reference(env, drop_ref);
        delete cb_ctx;
      }
      napi_throw_error(env, "ERR_OOM", "allocation failed");
      return nullptr;
    }
    out_ptr = static_cast<uint8_t*>(direct_raw);
  }

  size_t out_len = 0u;
  NvHostRequestId req_id = 0u;
  const NvBufferSlice req_slice{req_ptr, req_len};
  const int32_t rc = state->rt.api->invoke_host_service(
      state->handle, owner_tag, service_id, method_id, req_slice, out_ptr, actual_cap, &out_len,
      has_cb ? &req_id : nullptr, has_cb ? &SessionState::on_complete_native : nullptr, cb_ctx);

  if (rc == NV_HOST_PENDING && has_cb) {
    state->retain_async_loop(env);
  }

  napi_value result = nullptr;
  napi_value status_val = nullptr;
  if (napi_create_object(env, &result) != napi_ok ||
      napi_create_int32(env, rc, &status_val) != napi_ok) {
    if (direct_raw != nullptr) std::free(direct_raw);
    if (rc != NV_HOST_PENDING && cb_ctx != nullptr) {
      napi_ref drop_ref = state->pending_callbacks.take(cb_token);
      if (drop_ref != nullptr) (void)napi_delete_reference(env, drop_ref);
      delete cb_ctx;
    }
    return nullptr;
  }
  (void)napi_set_named_property(env, result, "status", status_val);

  if (rc == NV_HOST_PENDING) {
    if (direct_raw != nullptr) std::free(direct_raw);
    napi_value req_id_val = nullptr;
    if (napi_create_bigint_uint64(env, req_id, &req_id_val) == napi_ok) {
      (void)napi_set_named_property(env, result, "requestId", req_id_val);
    }
    return result;
  }

  if (cb_ctx != nullptr) {
    napi_ref drop_ref = state->pending_callbacks.take(cb_token);
    if (drop_ref != nullptr) (void)napi_delete_reference(env, drop_ref);
    delete cb_ctx;
  }

  if (rc == NV_HOST_OK || (rc == NV_HOST_SCHEMA_MISMATCH && out_len > 0u)) {
    napi_value payload_val = nullptr;
    if (direct_raw != nullptr) {
      if (out_len == 0u) {
        std::free(direct_raw);
        payload_val = make_empty_u8(env, state->empty_u8_ref);
      } else {
        NvOwnedBuf owned{static_cast<const uint8_t*>(direct_raw), out_len, &malloc_buf_release,
                         direct_raw};
        payload_val = owned_buf_to_uint8array(env, owned, state->empty_u8_ref);
      }
    } else {
      payload_val = copy_stack_reply(env, stack_buf, out_len, state->empty_u8_ref);
    }
    if (payload_val != nullptr) {
      (void)napi_set_named_property(env, result, "payload", payload_val);
    }
  } else {
    if (direct_raw != nullptr) std::free(direct_raw);
    if (rc == NV_HOST_BUFFER_TOO_SMALL) {
      napi_value needed_val = nullptr;
      if (napi_create_uint32(env, static_cast<uint32_t>(out_len), &needed_val) == napi_ok) {
        (void)napi_set_named_property(env, result, "needed", needed_val);
      }
    }
  }
  return result;
}

napi_value js_cancel_host_request(napi_env env, napi_callback_info info) {
  size_t argc = 3u;
  napi_value argv[3];
  if (napi_get_cb_info(env, info, &argc, argv, nullptr, nullptr) != napi_ok || argc < 3u) {
    napi_throw_type_error(env, "ERR_INVALID_ARG_COUNT",
                          "cancelHostRequest(session, ownerTag, requestId)");
    return nullptr;
  }
  auto state = unwrap_session(env, argv[0]);
  if (!state) return nullptr;
  uint64_t owner_tag = 0u;
  uint64_t req_id = 0u;
  if (!get_u64_arg(env, argv[1], &owner_tag) || !get_u64_arg(env, argv[2], &req_id)) {
    napi_throw_type_error(env, "ERR_INVALID_ARG_TYPE", "ownerTag and requestId must be bigint/u64");
    return nullptr;
  }
  uint32_t cancelled = 0u;
  if (!state->closed.load(std::memory_order_acquire) && state->handle != nullptr) {
    cancelled = state->rt.api->cancel_host_request(state->handle, owner_tag, req_id);
  }
  napi_value out = nullptr;
  (void)napi_create_uint32(env, cancelled, &out);
  return out;
}

napi_value js_set_host_event_callback(napi_env env, napi_callback_info info) {
  size_t argc = 2u;
  napi_value argv[2];
  if (napi_get_cb_info(env, info, &argc, argv, nullptr, nullptr) != napi_ok || argc < 2u) {
    napi_throw_type_error(env, "ERR_INVALID_ARG_COUNT", "setHostEventCallback(session, cb | null)");
    return nullptr;
  }
  auto state = unwrap_session(env, argv[0]);
  if (!state) return nullptr;
  if (state->closed.load(std::memory_order_acquire) || state->handle == nullptr) {
    napi_value out = nullptr;
    (void)napi_create_int32(env, NV_RUNTIME_OK, &out);
    return out;
  }

  napi_valuetype ty = napi_undefined;
  if (napi_typeof(env, argv[1], &ty) != napi_ok) return nullptr;
  int32_t rc = NV_RUNTIME_OK;

  if (ty == napi_null || ty == napi_undefined) {
    if (state->event_cb_installed) {
      state->event_cb_installed = false;
      rc = state->rt.api->set_host_event_callback(state->handle, nullptr, nullptr);
    }
    if (state->event_cb_ref != nullptr) {
      (void)napi_delete_reference(env, state->event_cb_ref);
      state->event_cb_ref = nullptr;
    }
  } else if (ty == napi_function) {
    if (state->event_cb_installed) {
      state->event_cb_installed = false;
      (void)state->rt.api->set_host_event_callback(state->handle, nullptr, nullptr);
    }
    if (state->event_cb_ref != nullptr) {
      (void)napi_delete_reference(env, state->event_cb_ref);
      state->event_cb_ref = nullptr;
    }
    if (napi_create_reference(env, argv[1], 1u, &state->event_cb_ref) != napi_ok) {
      return nullptr;
    }
    state->event_cb_installed = true;
    if (state->rt.owned_event_trampoline != nullptr) {
      rc = state->rt.api->set_host_event_callback(state->handle, state->rt.owned_event_trampoline,
                                                  &state->event_trampoline_ctx);
    } else {
      rc = state->rt.api->set_host_event_callback(state->handle, &SessionState::on_event_native,
                                                  state.get());
    }
    if (rc != NV_RUNTIME_OK) {
      state->event_cb_installed = false;
      (void)napi_delete_reference(env, state->event_cb_ref);
      state->event_cb_ref = nullptr;
    }
  } else {
    napi_throw_type_error(env, "ERR_INVALID_ARG_TYPE", "callback must be a function or null");
    return nullptr;
  }

  napi_value out = nullptr;
  (void)napi_create_int32(env, rc, &out);
  return out;
}

napi_value init_addon(napi_env env, napi_value exports) {
  const napi_property_descriptor props[] = {
      {"openRuntime", nullptr, js_open_runtime, nullptr, nullptr, nullptr, napi_default, nullptr},
      {"disposeSession", nullptr, js_dispose_session, nullptr, nullptr, nullptr, napi_default,
       nullptr},
      {"invokeSync", nullptr, js_invoke_sync, nullptr, nullptr, nullptr, napi_default, nullptr},
      {"invokeHostService", nullptr, js_invoke_host_service, nullptr, nullptr, nullptr,
       napi_default, nullptr},
      {"cancelHostRequest", nullptr, js_cancel_host_request, nullptr, nullptr, nullptr,
       napi_default, nullptr},
      {"setHostEventCallback", nullptr, js_set_host_event_callback, nullptr, nullptr, nullptr,
       napi_default, nullptr},
      {"pushHostEvent", nullptr, js_push_host_event, nullptr, nullptr, nullptr, napi_default,
       nullptr},
      {"directEventEmit", nullptr, js_direct_event_emit, nullptr, nullptr, nullptr, napi_default,
       nullptr},
      {"completeHostRequest", nullptr, js_complete_host_request, nullptr, nullptr, nullptr,
       napi_default, nullptr},
      {"completeHostRequestOnWorker", nullptr, js_complete_host_request_on_worker, nullptr,
       nullptr, nullptr, napi_default, nullptr},
      {"setTestHostBackend", nullptr, js_set_test_host_backend, nullptr, nullptr, nullptr,
       napi_default, nullptr},
      {"loadModule", nullptr, js_load_module, nullptr, nullptr, nullptr, napi_default, nullptr},
      {"unloadModule", nullptr, js_unload_module, nullptr, nullptr, nullptr, napi_default, nullptr},
      {"attachOsModules", nullptr, js_attach_os_modules, nullptr, nullptr, nullptr, napi_default,
       nullptr},
      {"detachOsModules", nullptr, js_detach_os_modules, nullptr, nullptr, nullptr, napi_default,
       nullptr},
      {"getStats", nullptr, js_get_stats, nullptr, nullptr, nullptr, napi_default, nullptr},
      {"resetStats", nullptr, js_reset_stats, nullptr, nullptr, nullptr, napi_default, nullptr},
      {"setForceCopyExternalBuffers", nullptr, js_set_force_copy, nullptr, nullptr, nullptr,
       napi_default, nullptr},
      {"buildInfo", nullptr, js_build_info, nullptr, nullptr, nullptr, napi_default, nullptr},
  };
  (void)napi_define_properties(env, exports, sizeof(props) / sizeof(props[0]), props);
  return exports;
}

}  // namespace

}  // namespace nv::napi_host

NAPI_MODULE(nv_host_napi, nv::napi_host::init_addon)
