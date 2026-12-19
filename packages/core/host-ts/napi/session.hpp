// Thread-safe N-API runtime session state: inline-first async completion callback table,
// `napi_threadsafe_function` cross-thread dispatch with `NvOwnedBuf` zero-copy delivery,
// deterministic `dispose()`, and optional C-level test host backend for benchmarks and stress tests.
#pragma once

#include "runtime.hpp"

#include <array>
#include <atomic>
#include <cstdint>
#include <memory>
#include <mutex>
#include <thread>
#include <unordered_map>
#include <vector>

namespace nv::napi_host {

struct SessionState;

struct CompleteMsg {
  uintptr_t cb_token = 0u;
  uint64_t request_id = 0u;
  int32_t status = NV_HOST_INTERNAL_ERROR;
  OwnedBufGuard payload;
};

struct EventMsg {
  uint32_t service_id = 0u;
  uint32_t event_id = 0u;
  uint32_t flags = 0u;
  OwnedBufGuard payload;
};

/// Inline-first mutex-guarded token -> `napi_ref` table (64 inline slots, overflow map).
class PendingCallbackTable final {
 public:
  static constexpr size_t kInlineSlots = 64u;

  uintptr_t insert(napi_ref ref);
  napi_ref take(uintptr_t token) noexcept;
  std::vector<napi_ref> take_all();

 private:
  struct Slot {
    uintptr_t id = 0u;
    napi_ref ref = nullptr;
  };
  std::mutex mu_;
  uintptr_t next_id_ = 1u;
  std::array<Slot, kInlineSlots> inline_slots_{};
  std::unordered_map<uintptr_t, napi_ref> overflow_;
};

struct SessionState : public std::enable_shared_from_this<SessionState> {
  LoadedRuntime rt{};
  NvRuntimeHandle handle = nullptr;
  bool owns_handle = true;
  std::atomic<bool> closed{false};
  std::thread::id js_thread_id{};
  napi_env js_env = nullptr;

  napi_ref empty_u8_ref = nullptr;
  napi_ref event_cb_ref = nullptr;
  bool event_cb_installed = false;
  bool test_backend_installed = false;
  bool cleanup_hook_registered = false;

  std::mutex tsfn_mu;
  napi_threadsafe_function completion_tsfn = nullptr;
  napi_threadsafe_function event_tsfn = nullptr;
  std::atomic<int64_t> pending_async_refs{0};

  OwnedTrampolineCtx complete_trampoline_ctx{};
  OwnedTrampolineCtx event_trampoline_ctx{};
  PendingCallbackTable pending_callbacks;

  std::mutex worker_mu;
  std::vector<std::thread> workers;

  /// Small 4-entry adaptive reply-size hint cache (JS-thread-only) so repeated `> 4 KiB` sync
  /// calls (e.g., `storage.get(64 KiB)`, `echo(1 MiB)`) allocate a pooled buffer on the first try
  /// without double-executing the service method on `NV_HOST_BUFFER_TOO_SMALL`.
  struct ReplyHint {
    uint64_t key = 0u;
    size_t cap = 0u;
  };
  std::array<ReplyHint, 4u> reply_hints_{};
  size_t reply_hint_cursor_ = 0u;

  size_t lookup_reply_hint(uint32_t service_id, uint32_t method_id) const noexcept {
    const uint64_t k = (static_cast<uint64_t>(service_id) << 32u) | method_id;
    for (const auto& h : reply_hints_) {
      if (h.key == k) return h.cap;
    }
    return 0u;
  }

  void update_reply_hint(uint32_t service_id, uint32_t method_id, size_t cap) noexcept {
    const uint64_t k = (static_cast<uint64_t>(service_id) << 32u) | method_id;
    for (auto& h : reply_hints_) {
      if (h.key == k) {
        h.cap = cap;
        return;
      }
    }
    if (cap == 0u) return;
    reply_hints_[reply_hint_cursor_ & 3u] = ReplyHint{k, cap};
    ++reply_hint_cursor_;
  }

  bool init_tsfns(napi_env env);
  void retain_async_loop(napi_env env) noexcept;
  void release_async_loop(napi_env env) noexcept;
  void dispose(napi_env env) noexcept;
  ~SessionState() noexcept;

  static void on_complete_native(void* raw_ctx, NvHostRequestId req_id, int32_t status,
                                 NvOwnedBuf payload) noexcept;
  static void on_event_native(void* raw_ctx, NvHostServiceId service_id, uint32_t event_id,
                              uint32_t flags, NvOwnedBuf payload) noexcept;

  static void call_js_complete(napi_env env, napi_value js_cb, void* context, void* data) noexcept;
  static void call_js_event(napi_env env, napi_value js_cb, void* context, void* data) noexcept;
  static void finalize_tsfn_holder(napi_env env, void* finalize_data, void* finalize_hint) noexcept;
  static void on_env_cleanup(void* arg) noexcept;

  int32_t set_test_backend(bool enabled) noexcept;
  void complete_on_worker(uint64_t request_id, int32_t status, std::vector<uint8_t> payload,
                          uint32_t delay_us);
};

struct SessionHandle {
  std::shared_ptr<SessionState> state;
};

std::shared_ptr<SessionState> unwrap_session(napi_env env, napi_value val) noexcept;

// Secondary N-API entry points defined in `modules.cpp`.
napi_value js_push_host_event(napi_env env, napi_callback_info info);
napi_value js_direct_event_emit(napi_env env, napi_callback_info info);
napi_value js_complete_host_request(napi_env env, napi_callback_info info);
napi_value js_complete_host_request_on_worker(napi_env env, napi_callback_info info);
napi_value js_set_test_host_backend(napi_env env, napi_callback_info info);
napi_value js_load_module(napi_env env, napi_callback_info info);
napi_value js_unload_module(napi_env env, napi_callback_info info);
napi_value js_attach_os_modules(napi_env env, napi_callback_info info);
napi_value js_detach_os_modules(napi_env env, napi_callback_info info);
napi_value js_get_stats(napi_env env, napi_callback_info info);
napi_value js_reset_stats(napi_env env, napi_callback_info info);
napi_value js_set_force_copy(napi_env env, napi_callback_info info);
napi_value js_build_info(napi_env env, napi_callback_info info);

}  // namespace nv::napi_host
