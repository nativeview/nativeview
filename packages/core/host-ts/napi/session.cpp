#include "session.hpp"

#include <chrono>
#include <cstring>
#include <new>
#include <utility>

namespace nv::napi_host {

namespace {

constexpr uint32_t kTestServiceId = 0x5241u;
constexpr uint32_t kTestMethodEcho = 1u;
constexpr uint32_t kTestMethodAsync = 2u;
constexpr uint32_t kTestMethodDenied = 3u;
constexpr uint32_t kTestMethodAlwaysTooSmall = 4u;
constexpr uint32_t kTestMethodEmitEvent = 5u;
constexpr uint32_t kTestMethodAsyncWorker = 6u;

int32_t test_backend_invoke(void* host_ctx, uint32_t service_id, uint32_t method_id,
                            uint64_t request_id, NvBufferSlice request, uint8_t* out_buf,
                            size_t out_cap, size_t* out_len) noexcept {
  auto* s = static_cast<SessionState*>(host_ctx);
  if (s == nullptr || service_id != kTestServiceId) return NV_HOST_UNSUPPORTED;
  if (method_id == kTestMethodEcho) {
    if (out_len != nullptr) *out_len = request.len;
    if (request.len > out_cap) return NV_HOST_BUFFER_TOO_SMALL;
    if (request.len > 0u && request.ptr != nullptr && out_buf != nullptr) {
      std::memcpy(out_buf, request.ptr, request.len);
    }
    return NV_HOST_OK;
  }
  if (method_id == kTestMethodAsync) {
    if (out_len != nullptr) *out_len = 0u;
    return NV_HOST_PENDING;
  }
  if (method_id == kTestMethodDenied) {
    if (out_len != nullptr) *out_len = 0u;
    return NV_HOST_PERMISSION_DENIED;
  }
  if (method_id == kTestMethodAlwaysTooSmall) {
    if (out_len != nullptr) *out_len = out_cap + 64u;
    return NV_HOST_BUFFER_TOO_SMALL;
  }
  if (method_id == kTestMethodEmitEvent) {
    if (out_len != nullptr) *out_len = 0u;
    const NvSurfaceToken surf{0u, 0u};
    return s->rt.api->direct_event_emit(nullptr, surf, kTestServiceId, 42u, 0u, request.ptr,
                                        request.len);
  }
  if (method_id == kTestMethodAsyncWorker) {
    if (out_len != nullptr) *out_len = 0u;
    std::vector<uint8_t> copy;
    if (request.len > 0u && request.ptr != nullptr) {
      copy.assign(request.ptr, request.ptr + request.len);
    }
    s->complete_on_worker(request_id, NV_HOST_OK, std::move(copy), 0u);
    return NV_HOST_PENDING;
  }
  return NV_HOST_UNSUPPORTED;
}

void deliver_event_on_js_thread(napi_env env, SessionState* s, uint32_t service_id,
                                uint32_t event_id, uint32_t flags, NvOwnedBuf payload) noexcept {
  if (env == nullptr || s == nullptr || s->closed.load(std::memory_order_acquire) ||
      s->event_cb_ref == nullptr) {
    OwnedBufGuard guard(payload);
    return;
  }
  napi_handle_scope scope = nullptr;
  if (napi_open_handle_scope(env, &scope) != napi_ok) {
    OwnedBufGuard guard(payload);
    return;
  }
  napi_value cb = nullptr;
  if (napi_get_reference_value(env, s->event_cb_ref, &cb) != napi_ok || cb == nullptr) {
    OwnedBufGuard guard(payload);
    (void)napi_close_handle_scope(env, scope);
    return;
  }
  napi_value u8 = owned_buf_to_uint8array(env, payload, s->empty_u8_ref);
  if (u8 != nullptr) {
    napi_value args[4];
    if (napi_create_uint32(env, service_id, &args[0]) == napi_ok &&
        napi_create_uint32(env, event_id, &args[1]) == napi_ok &&
        napi_create_uint32(env, flags, &args[2]) == napi_ok) {
      args[3] = u8;
      napi_value global = nullptr;
      (void)napi_get_undefined(env, &global);
      (void)napi_call_function(env, global, cb, 4u, args, nullptr);
    }
  }
  clear_pending_exception(env);
  (void)napi_close_handle_scope(env, scope);
}

struct TsfnHolder {
  std::shared_ptr<SessionState> session;
  napi_threadsafe_function SessionState::* slot;
};

}  // namespace

uintptr_t PendingCallbackTable::insert(napi_ref ref) {
  std::lock_guard<std::mutex> lock(mu_);
  uintptr_t id = next_id_++;
  if (id == 0u) id = next_id_++;
  for (auto& slot : inline_slots_) {
    if (slot.id == 0u) {
      slot.id = id;
      slot.ref = ref;
      return id;
    }
  }
  while (overflow_.find(id) != overflow_.end()) {
    id = next_id_++;
    if (id == 0u) id = next_id_++;
  }
  overflow_.emplace(id, ref);
  return id;
}

napi_ref PendingCallbackTable::take(uintptr_t token) noexcept {
  if (token == 0u) return nullptr;
  std::lock_guard<std::mutex> lock(mu_);
  for (auto& slot : inline_slots_) {
    if (slot.id == token) {
      slot.id = 0u;
      return std::exchange(slot.ref, nullptr);
    }
  }
  const auto it = overflow_.find(token);
  if (it == overflow_.end()) return nullptr;
  napi_ref ref = it->second;
  overflow_.erase(it);
  return ref;
}

std::vector<napi_ref> PendingCallbackTable::take_all() {
  std::vector<napi_ref> out;
  std::lock_guard<std::mutex> lock(mu_);
  for (auto& slot : inline_slots_) {
    if (slot.id != 0u) {
      slot.id = 0u;
      if (slot.ref != nullptr) out.push_back(std::exchange(slot.ref, nullptr));
    }
  }
  for (auto& kv : overflow_) {
    if (kv.second != nullptr) out.push_back(kv.second);
  }
  overflow_.clear();
  return out;
}

bool SessionState::init_tsfns(napi_env env) {
  js_thread_id = std::this_thread::get_id();
  js_env = env;

  napi_value empty_ab = nullptr;
  void* unused = nullptr;
  napi_value empty_u8 = nullptr;
  if (napi_create_arraybuffer(env, 0u, &unused, &empty_ab) != napi_ok ||
      napi_create_typedarray(env, napi_uint8_array, 0u, empty_ab, 0u, &empty_u8) != napi_ok ||
      napi_create_reference(env, empty_u8, 1u, &empty_u8_ref) != napi_ok) {
    return false;
  }

  napi_value res_complete = nullptr;
  napi_value res_event = nullptr;
  if (napi_create_string_utf8(env, "nv_host_complete", NAPI_AUTO_LENGTH, &res_complete) !=
          napi_ok ||
      napi_create_string_utf8(env, "nv_host_event", NAPI_AUTO_LENGTH, &res_event) != napi_ok) {
    return false;
  }

  auto* complete_holder = new TsfnHolder{shared_from_this(), &SessionState::completion_tsfn};
  if (napi_create_threadsafe_function(env, nullptr, nullptr, res_complete, 0u, 1u, complete_holder,
                                      &SessionState::finalize_tsfn_holder, this,
                                      &SessionState::call_js_complete,
                                      &completion_tsfn) != napi_ok) {
    delete complete_holder;
    return false;
  }
  (void)napi_unref_threadsafe_function(env, completion_tsfn);

  auto* event_holder = new TsfnHolder{shared_from_this(), &SessionState::event_tsfn};
  if (napi_create_threadsafe_function(env, nullptr, nullptr, res_event, 0u, 1u, event_holder,
                                      &SessionState::finalize_tsfn_holder, this,
                                      &SessionState::call_js_event, &event_tsfn) != napi_ok) {
    delete event_holder;
    napi_threadsafe_function to_release = std::exchange(completion_tsfn, nullptr);
    if (to_release != nullptr) {
      (void)napi_release_threadsafe_function(to_release, napi_tsfn_abort);
    }
    return false;
  }
  (void)napi_unref_threadsafe_function(env, event_tsfn);

  if (napi_add_env_cleanup_hook(env, &SessionState::on_env_cleanup, this) == napi_ok) {
    cleanup_hook_registered = true;
  }

  event_trampoline_ctx.inner_cb = reinterpret_cast<void*>(&SessionState::on_event_native);
  event_trampoline_ctx.inner_ctx = this;
  return true;
}

void SessionState::retain_async_loop(napi_env env) noexcept {
  const int64_t prev = pending_async_refs.fetch_add(1, std::memory_order_acq_rel);
  if (prev == 0 && completion_tsfn != nullptr && env != nullptr) {
    (void)napi_ref_threadsafe_function(env, completion_tsfn);
  }
}

void SessionState::release_async_loop(napi_env env) noexcept {
  const int64_t prev = pending_async_refs.fetch_sub(1, std::memory_order_acq_rel);
  if (prev == 1 && completion_tsfn != nullptr && env != nullptr) {
    (void)napi_unref_threadsafe_function(env, completion_tsfn);
  }
}

void SessionState::finalize_tsfn_holder(napi_env, void* finalize_data, void*) noexcept {
  auto* holder = static_cast<TsfnHolder*>(finalize_data);
  if (holder == nullptr) return;
  if (holder->session) {
    std::lock_guard<std::mutex> lock(holder->session->tsfn_mu);
    holder->session.get()->*(holder->slot) = nullptr;
  }
  delete holder;
}

void SessionState::on_env_cleanup(void* arg) noexcept {
  auto* s = static_cast<SessionState*>(arg);
  if (s == nullptr) return;
  s->cleanup_hook_registered = false;
  s->dispose(s->js_env);
}

void SessionState::on_complete_native(void* raw_ctx, NvHostRequestId req_id, int32_t status,
                                      NvOwnedBuf payload) noexcept {
  // `raw_ctx` is a heap-allocated `std::pair<SessionState*, uintptr_t>*` created per async call
  // (or owned by `complete_trampoline_ctx` when trampoline wraps it). Wait: to avoid a heap alloc
  // per call on the hot path, `raw_ctx` points to a tiny `CompleteContext` freed right here!
  struct CompleteContext {
    SessionState* session;
    uintptr_t cb_token;
  };
  std::unique_ptr<CompleteContext> ctx(static_cast<CompleteContext*>(raw_ctx));
  OwnedBufGuard guard(payload);
  if (!ctx || ctx->session == nullptr) return;
  SessionState* s = ctx->session;

  if (s->closed.load(std::memory_order_acquire) || s->completion_tsfn == nullptr) {
    return;
  }

  NvOwnedBuf owned{};
  int32_t final_status = status;
  if (!promote_to_owned(guard.release_ownership(), &owned)) {
    final_status = NV_HOST_INTERNAL_ERROR;
    owned = NvOwnedBuf{nullptr, 0u, nullptr, nullptr};
  }
  auto* msg = new (std::nothrow) CompleteMsg{ctx->cb_token, req_id, final_status, OwnedBufGuard(owned)};
  if (msg == nullptr) {
    OwnedBufGuard drop_owned(owned);
    return;
  }
  std::lock_guard<std::mutex> lock(s->tsfn_mu);
  if (s->completion_tsfn == nullptr ||
      napi_call_threadsafe_function(s->completion_tsfn, msg, napi_tsfn_nonblocking) != napi_ok) {
    delete msg;
  }
}

void SessionState::on_event_native(void* raw_ctx, NvHostServiceId service_id, uint32_t event_id,
                                   uint32_t flags, NvOwnedBuf payload) noexcept {
  auto* s = static_cast<SessionState*>(raw_ctx);
  if (s == nullptr || s->closed.load(std::memory_order_acquire)) {
    OwnedBufGuard drop_buf(payload);
    return;
  }
  if (std::this_thread::get_id() == s->js_thread_id && s->js_env != nullptr) {
    deliver_event_on_js_thread(s->js_env, s, service_id, event_id, flags, payload);
    return;
  }
  OwnedBufGuard guard(payload);
  NvOwnedBuf owned{};
  if (!promote_to_owned(guard.release_ownership(), &owned)) {
    return;
  }
  auto* msg = new (std::nothrow) EventMsg{service_id, event_id, flags, OwnedBufGuard(owned)};
  if (msg == nullptr) {
    OwnedBufGuard drop_owned(owned);
    return;
  }
  std::lock_guard<std::mutex> lock(s->tsfn_mu);
  if (s->event_tsfn == nullptr ||
      napi_call_threadsafe_function(s->event_tsfn, msg, napi_tsfn_nonblocking) != napi_ok) {
    delete msg;
  }
}

void SessionState::call_js_complete(napi_env env, napi_value, void* context, void* data) noexcept {
  std::unique_ptr<CompleteMsg> msg(static_cast<CompleteMsg*>(data));
  auto* s = static_cast<SessionState*>(context);
  if (!msg || s == nullptr) return;
  napi_ref ref = s->pending_callbacks.take(msg->cb_token);
  if (env == nullptr || s->closed.load(std::memory_order_acquire)) {
    if (ref != nullptr && env != nullptr) {
      (void)napi_delete_reference(env, ref);
    }
    return;
  }
  s->release_async_loop(env);
  if (ref == nullptr) return;

  napi_value cb = nullptr;
  const napi_status ref_st = napi_get_reference_value(env, ref, &cb);
  (void)napi_delete_reference(env, ref);
  if (ref_st != napi_ok || cb == nullptr) return;

  napi_value u8 = owned_buf_to_uint8array(env, msg->payload.release_ownership(), s->empty_u8_ref);
  if (u8 != nullptr) {
    napi_value args[3];
    if (napi_create_bigint_uint64(env, msg->request_id, &args[0]) == napi_ok &&
        napi_create_int32(env, msg->status, &args[1]) == napi_ok) {
      args[2] = u8;
      napi_value undef = nullptr;
      (void)napi_get_undefined(env, &undef);
      (void)napi_call_function(env, undef, cb, 3u, args, nullptr);
    }
  }
  clear_pending_exception(env);
}

void SessionState::call_js_event(napi_env env, napi_value, void* context, void* data) noexcept {
  std::unique_ptr<EventMsg> msg(static_cast<EventMsg*>(data));
  auto* s = static_cast<SessionState*>(context);
  if (!msg || s == nullptr) return;
  deliver_event_on_js_thread(env, s, msg->service_id, msg->event_id, msg->flags,
                             msg->payload.release_ownership());
}

int32_t SessionState::set_test_backend(bool enabled) noexcept {
  if (closed.load(std::memory_order_acquire) || handle == nullptr || rt.api == nullptr) {
    return NV_RUNTIME_INVALID_ARG;
  }
  if (!enabled) {
    test_backend_installed = false;
    return rt.api->set_host_callbacks(handle, nullptr);
  }
  NvHostCallbacks cb{};
  cb.host_ctx = this;
  cb.invoke = &test_backend_invoke;
  const int32_t rc = rt.api->set_host_callbacks(handle, &cb);
  if (rc == NV_RUNTIME_OK) {
    test_backend_installed = true;
  }
  return rc;
}

void SessionState::complete_on_worker(uint64_t request_id, int32_t status,
                                      std::vector<uint8_t> payload, uint32_t delay_us) {
  auto self = shared_from_this();
  std::lock_guard<std::mutex> lock(worker_mu);
  if (closed.load(std::memory_order_acquire)) return;
  workers.emplace_back([self = std::move(self), request_id, status,
                        payload = std::move(payload), delay_us]() {
    if (delay_us > 0u) {
      std::this_thread::sleep_for(std::chrono::microseconds(delay_us));
    }
    if (self->closed.load(std::memory_order_acquire) || self->handle == nullptr) return;
    NvBufferSlice slice{payload.empty() ? nullptr : payload.data(), payload.size()};
    (void)self->rt.api->complete_host_request(self->handle, request_id, status, slice);
  });
}

void SessionState::dispose(napi_env env) noexcept {
  if (closed.exchange(true, std::memory_order_acq_rel)) return;

  if (cleanup_hook_registered && env != nullptr) {
    cleanup_hook_registered = false;
    (void)napi_remove_env_cleanup_hook(env, &SessionState::on_env_cleanup, this);
  }

  if (handle != nullptr && rt.api != nullptr) {
    if (event_cb_installed) {
      event_cb_installed = false;
      (void)rt.api->set_host_event_callback(handle, nullptr, nullptr);
    }
    if (test_backend_installed) {
      test_backend_installed = false;
      (void)rt.api->set_host_callbacks(handle, nullptr);
    }
  }

  {
    std::vector<std::thread> to_join;
    {
      std::lock_guard<std::mutex> lock(worker_mu);
      to_join.swap(workers);
    }
    for (auto& t : to_join) {
      if (t.joinable()) t.join();
    }
  }

  if (handle != nullptr && rt.api != nullptr) {
    if (owns_handle) {
      rt.api->destroy(handle);
    }
    handle = nullptr;
  }

  napi_threadsafe_function comp_to_release = nullptr;
  napi_threadsafe_function ev_to_release = nullptr;
  {
    std::lock_guard<std::mutex> lock(tsfn_mu);
    comp_to_release = std::exchange(completion_tsfn, nullptr);
    ev_to_release = std::exchange(event_tsfn, nullptr);
  }
  if (comp_to_release != nullptr) {
    (void)napi_release_threadsafe_function(comp_to_release, napi_tsfn_abort);
  }
  if (ev_to_release != nullptr) {
    (void)napi_release_threadsafe_function(ev_to_release, napi_tsfn_abort);
  }

  if (env != nullptr) {
    if (event_cb_ref != nullptr) {
      (void)napi_delete_reference(env, event_cb_ref);
      event_cb_ref = nullptr;
    }
    if (empty_u8_ref != nullptr) {
      (void)napi_delete_reference(env, empty_u8_ref);
      empty_u8_ref = nullptr;
    }
    for (napi_ref ref : pending_callbacks.take_all()) {
      (void)napi_delete_reference(env, ref);
    }
  }
  js_env = nullptr;
}

SessionState::~SessionState() noexcept {
  // Handle already drained/destroyed in `dispose()` or finalize; clean up any stragglers.
  if (handle != nullptr && rt.api != nullptr) {
    if (event_cb_installed) {
      (void)rt.api->set_host_event_callback(handle, nullptr, nullptr);
    }
    if (test_backend_installed) {
      (void)rt.api->set_host_callbacks(handle, nullptr);
    }
    if (owns_handle) {
      rt.api->destroy(handle);
    }
    handle = nullptr;
  }
}

}  // namespace nv::napi_host
