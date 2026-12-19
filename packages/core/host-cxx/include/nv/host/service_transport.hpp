// NV host runtime: C++20/C++23 `ServiceTransport` abstraction, RAII `EventSubscription`,
// `AsyncCallHandle`, and zero-copy `RuntimeRouterTransport` over `NvRuntimeApi::invoke_host_service`.
#pragma once

#include <array>
#include <atomic>
#include <condition_variable>
#include <cstddef>
#include <cstdint>
#include <cstring>
#include <functional>
#include <memory>
#include <mutex>
#include <span>
#include <string>
#include <string_view>
#include <thread>
#include <unordered_map>
#include <utility>
#include <vector>

#include "../generated/nv_runtime_abi.generated.h"
#include "direct_hybrid.hpp"
#include "expected.hpp"
#include "runtime_session.hpp"

namespace nv::host {

/// Move-only RAII event subscription handle; automatically unsubscribes on destruction.
class EventSubscription {
 public:
  EventSubscription() noexcept = default;
  explicit EventSubscription(std::function<void()> unsubscribe) noexcept
      : unsubscribe_(std::move(unsubscribe)) {}

  EventSubscription(const EventSubscription&) = delete;
  EventSubscription& operator=(const EventSubscription&) = delete;

  EventSubscription(EventSubscription&& other) noexcept
      : unsubscribe_(std::exchange(other.unsubscribe_, nullptr)) {}

  EventSubscription& operator=(EventSubscription&& other) noexcept {
    if (this != &other) {
      reset();
      unsubscribe_ = std::exchange(other.unsubscribe_, nullptr);
    }
    return *this;
  }

  ~EventSubscription() noexcept { reset(); }

  void reset() noexcept {
    if (unsubscribe_) {
      auto fn = std::exchange(unsubscribe_, nullptr);
      try {
        fn();
      } catch (...) {
      }
    }
  }

  [[nodiscard]] bool active() const noexcept { return static_cast<bool>(unsubscribe_); }

 private:
  std::function<void()> unsubscribe_;
};

/// Move-only cancellation handle for an in-flight asynchronous service call.
class AsyncCallHandle {
 public:
  AsyncCallHandle() noexcept = default;
  explicit AsyncCallHandle(std::function<void()> cancel_fn) noexcept
      : cancel_fn_(std::move(cancel_fn)) {}

  AsyncCallHandle(const AsyncCallHandle&) = delete;
  AsyncCallHandle& operator=(const AsyncCallHandle&) = delete;
  AsyncCallHandle(AsyncCallHandle&&) noexcept = default;
  AsyncCallHandle& operator=(AsyncCallHandle&&) noexcept = default;

  void cancel() noexcept {
    if (cancel_fn_) {
      auto fn = std::exchange(cancel_fn_, nullptr);
      try {
        fn();
      } catch (...) {
      }
    }
  }

  [[nodiscard]] bool cancellable() const noexcept { return static_cast<bool>(cancel_fn_); }

 private:
  std::function<void()> cancel_fn_;
};

/// Abstract byte-level transport shared by generated C++20 caller clients.
class ServiceTransport {
 public:
  using BorrowedReplyFn = Expected<void, DirectError> (*)(void* ctx, std::span<const uint8_t> reply);
  using BorrowedAsyncCallback =
      std::function<void(int32_t status, std::span<const uint8_t> reply, std::string_view err_msg)>;

  virtual ~ServiceTransport() = default;

  [[nodiscard]] virtual Expected<void, DirectError> verify_schema(
      uint32_t /*service_id*/, uint64_t /*schema_hash*/, std::string_view /*service_name*/) {
    return {};
  }

  [[nodiscard]] virtual Expected<std::vector<uint8_t>, DirectError> invoke_sync(
      uint32_t service_id, uint32_t method_id, std::span<const uint8_t> request) = 0;

  /// Borrowing synchronous invocation: decodes the reply directly inside `on_reply` without
  /// allocating an intermediate `std::vector<uint8_t>` on native transports.
  [[nodiscard]] virtual Expected<void, DirectError> invoke_sync_borrowed(
      uint32_t service_id, uint32_t method_id, std::span<const uint8_t> request,
      BorrowedReplyFn on_reply, void* reply_ctx) {
    auto res = invoke_sync(service_id, method_id, request);
    if (!res) return Unexpected<DirectError>(std::move(res.error()));
    return on_reply != nullptr ? on_reply(reply_ctx, *res) : Expected<void, DirectError>{};
  }

  virtual AsyncCallHandle invoke_async(
      uint32_t service_id, uint32_t method_id, std::span<const uint8_t> request,
      std::function<void(Expected<std::vector<uint8_t>, DirectError>)> on_done) = 0;

  /// Borrowing asynchronous invocation: delivers a borrowed reply span valid for the callback
  /// duration (zero intermediate `std::vector<uint8_t>` copy on native transports).
  virtual AsyncCallHandle invoke_async_borrowed(
      uint32_t service_id, uint32_t method_id, std::span<const uint8_t> request,
      BorrowedAsyncCallback on_done) {
    return invoke_async(
        service_id, method_id, request,
        [cb = std::move(on_done)](Expected<std::vector<uint8_t>, DirectError> res) {
          if (!cb) return;
          if (res) {
            cb(NV_HOST_OK, *res, {});
          } else {
            cb(res.error().code(), {}, res.error().what());
          }
        });
  }

  [[nodiscard]] virtual EventSubscription subscribe_events(
      uint32_t service_id,
      std::function<void(uint32_t event_id, uint32_t flags, std::span<const uint8_t> payload)>
          on_event) = 0;
};

namespace detail {

/// Integer-ID async completion table with a 64-slot inline pool (zero map-node allocations in
/// steady state) and overflow map fallback.
class RouterAsyncTable final {
 public:
  using Callback = ServiceTransport::BorrowedAsyncCallback;
  static constexpr size_t kInlineSlots = 64u;

  static RouterAsyncTable& global() noexcept {
    static auto* const kInstance = new RouterAsyncTable();
    return *kInstance;
  }

  [[nodiscard]] void* insert(Callback cb) {
    std::lock_guard<std::mutex> lock(mu_);
    uintptr_t id = next_id_++;
    if (id == 0u) id = next_id_++;
    for (auto& slot : inline_slots_) {
      if (slot.id == 0u) {
        slot.id = id;
        slot.cb = std::move(cb);
        return reinterpret_cast<void*>(id);
      }
    }
    while (overflow_.find(id) != overflow_.end()) {
      id = next_id_++;
      if (id == 0u) id = next_id_++;
    }
    overflow_.emplace(id, std::move(cb));
    return reinterpret_cast<void*>(id);
  }

  [[nodiscard]] Callback take(void* raw) noexcept {
    if (raw == nullptr) return nullptr;
    const uintptr_t id = reinterpret_cast<uintptr_t>(raw);
    std::lock_guard<std::mutex> lock(mu_);
    for (auto& slot : inline_slots_) {
      if (slot.id == id) {
        slot.id = 0u;
        return std::exchange(slot.cb, nullptr);
      }
    }
    auto it = overflow_.find(id);
    if (it == overflow_.end()) return nullptr;
    auto cb = std::move(it->second);
    overflow_.erase(it);
    return cb;
  }

 private:
  struct Slot {
    uintptr_t id = 0u;
    Callback cb;
  };
  std::mutex mu_;
  uintptr_t next_id_ = 1u;
  std::array<Slot, kInlineSlots> inline_slots_{};
  std::unordered_map<uintptr_t, Callback> overflow_;
};

}  // namespace detail

/// `ServiceTransport` implementation routing calls through `NvRuntimeApi::invoke_host_service`,
/// `cancel_host_request`, and `set_host_event_callback` with automatic `owner_tag` cancellation
/// on destruction, zero-copy borrowed sync/async/event dispatch, and race-free retained replay.
class RuntimeRouterTransport final : public ServiceTransport {
 public:
  RuntimeRouterTransport(const NvRuntimeApi* api, NvRuntimeHandle handle,
                         uint64_t owner_tag = next_owner_tag())
      : api_(api),
        handle_(handle),
        owner_tag_(owner_tag),
        ev_state_(std::make_shared<EventState>(api, handle)) {}

  explicit RuntimeRouterTransport(const RuntimeSession& session,
                                  uint64_t owner_tag = next_owner_tag())
      : RuntimeRouterTransport(session.api(), session.handle(), owner_tag) {}

  RuntimeRouterTransport(const RuntimeRouterTransport&) = delete;
  RuntimeRouterTransport& operator=(const RuntimeRouterTransport&) = delete;

  ~RuntimeRouterTransport() override { shutdown(); }

  void shutdown() noexcept {
    if (ev_state_) {
      {
        std::unique_lock<std::mutex> lock(ev_state_->ev_mu);
        ev_state_->shutdown.store(true, std::memory_order_release);
        ev_state_->listeners.clear();
        ev_state_->listener_snap = std::make_shared<const ListenerVec>();
        ev_state_->retained.clear();
        ++ev_state_->hook_gen;
        ev_state_->cv.wait(lock, [this]() {
          return !ev_state_->sync_in_progress ||
                 ev_state_->sync_thread == std::this_thread::get_id();
        });
      }
      sync_event_hook(ev_state_);
    }
    if (api_ != nullptr && handle_ != nullptr && owner_tag_ != 0u) {
      (void)api_->cancel_host_request(handle_, owner_tag_, 0u);
    }
  }

  [[nodiscard]] uint64_t owner_tag() const noexcept { return owner_tag_; }

  static constexpr size_t kStackScratchCap = 4096u;
  static constexpr int kMaxBufferRetries = 3;

  [[nodiscard]] static constexpr int32_t map_host_error(int32_t rc) noexcept {
    return (rc == NV_HOST_BUFFER_TOO_SMALL || rc >= 0) ? NV_MOD_INTERNAL_ERROR : rc;
  }

  [[nodiscard]] Expected<void, DirectError> verify_schema(
      uint32_t service_id, uint64_t schema_hash, std::string_view service_name) override {
    if (api_ == nullptr || handle_ == nullptr) return {};
    if (ev_state_ && ev_state_->shutdown.load(std::memory_order_acquire)) {
      return Unexpected<DirectError>(DirectError(NV_MOD_CANCELLED, "transport shut down"));
    }
    {
      std::lock_guard<std::mutex> lock(schema_mu_);
      const auto it = verified_schemas_.find(service_id);
      if (it != verified_schemas_.end() && it->second == schema_hash) return {};
    }
    uint8_t req_stack[256];
    std::vector<uint8_t> req_heap;
    const size_t req_len = 8u + service_name.size();
    uint8_t* req_dst = req_stack;
    if (req_len > sizeof(req_stack)) {
      req_heap.resize(req_len);
      req_dst = req_heap.data();
    }
    for (size_t i = 0u; i < 8u; ++i) req_dst[i] = static_cast<uint8_t>((schema_hash >> (i * 8u)) & 0xFFu);
    if (!service_name.empty()) std::memcpy(req_dst + 8u, service_name.data(), service_name.size());
    uint8_t stack_buf[1024];
    size_t out_len = 0u;
    const NvBufferSlice req_slice{req_dst, req_len};
    const int32_t rc = api_->invoke_host_service(
        handle_, owner_tag_, service_id, NV_HOST_METHOD_VERIFY_SCHEMA, req_slice,
        stack_buf, sizeof(stack_buf), &out_len, nullptr, nullptr, nullptr);
    if (rc == NV_HOST_SCHEMA_MISMATCH) {
      std::string msg = out_len > 0u
          ? std::string(reinterpret_cast<const char*>(stack_buf), out_len)
          : std::string("service schema mismatch");
      return Unexpected<DirectError>(DirectError(NV_MOD_SCHEMA_MISMATCH, std::move(msg)));
    }
    if (rc == NV_HOST_OK) {
      std::lock_guard<std::mutex> lock(schema_mu_);
      verified_schemas_[service_id] = schema_hash;
    }
    return {};
  }

  [[nodiscard]] Expected<void, DirectError> invoke_sync_borrowed(
      uint32_t service_id, uint32_t method_id, std::span<const uint8_t> request,
      BorrowedReplyFn on_reply, void* reply_ctx) override {
    if (api_ == nullptr || handle_ == nullptr) {
      return Unexpected<DirectError>(DirectError(NV_MOD_NULL_HANDLE, "null runtime handle"));
    }
    if (ev_state_ && ev_state_->shutdown.load(std::memory_order_acquire)) {
      return Unexpected<DirectError>(DirectError(NV_MOD_CANCELLED, "transport shut down"));
    }
    uint8_t stack_buf[kStackScratchCap];
    size_t out_len = 0u;
    const NvBufferSlice req_slice{request.empty() ? nullptr : request.data(), request.size()};
    const int32_t rc = api_->invoke_host_service(
        handle_, owner_tag_, service_id, method_id, req_slice,
        stack_buf, sizeof(stack_buf), &out_len, nullptr, nullptr, nullptr);
    if (rc == NV_HOST_OK) {
      const std::span<const uint8_t> sp =
          out_len > 0u ? std::span<const uint8_t>(stack_buf, out_len) : std::span<const uint8_t>{};
      return on_reply != nullptr ? on_reply(reply_ctx, sp) : Expected<void, DirectError>{};
    }
    if (rc == NV_HOST_BUFFER_TOO_SMALL) {
      return retry_buffer_too_small_borrowed(service_id, method_id, req_slice, out_len, on_reply, reply_ctx);
    }
    if (rc == NV_HOST_SCHEMA_MISMATCH && out_len > 0u) {
      return Unexpected<DirectError>(DirectError(
          NV_MOD_SCHEMA_MISMATCH, std::string(reinterpret_cast<const char*>(stack_buf), out_len)));
    }
    return Unexpected<DirectError>(DirectError(map_host_error(rc), "invoke_host_service failed"));
  }

  [[nodiscard]] Expected<std::vector<uint8_t>, DirectError> invoke_sync(
      uint32_t service_id, uint32_t method_id, std::span<const uint8_t> request) override {
    std::vector<uint8_t> out;
    auto st = invoke_sync_borrowed(
        service_id, method_id, request,
        +[](void* ctx, std::span<const uint8_t> sp) -> Expected<void, DirectError> {
          if (!sp.empty()) static_cast<std::vector<uint8_t>*>(ctx)->assign(sp.begin(), sp.end());
          return {};
        },
        &out);
    if (!st) return Unexpected<DirectError>(std::move(st.error()));
    return out;
  }

  AsyncCallHandle invoke_async_borrowed(
      uint32_t service_id, uint32_t method_id, std::span<const uint8_t> request,
      BorrowedAsyncCallback on_done) override {
    if (api_ == nullptr || handle_ == nullptr) {
      if (on_done) on_done(NV_MOD_NULL_HANDLE, {}, "null runtime handle");
      return {};
    }
    if (ev_state_ && ev_state_->shutdown.load(std::memory_order_acquire)) {
      if (on_done) on_done(NV_MOD_CANCELLED, {}, "transport shut down");
      return {};
    }
    void* ctx = detail::RouterAsyncTable::global().insert(std::move(on_done));
    uint8_t stack_buf[kStackScratchCap];
    size_t out_len = 0u;
    uint64_t req_id = 0u;
    const NvBufferSlice req_slice{request.empty() ? nullptr : request.data(), request.size()};
    const int32_t rc = api_->invoke_host_service(
        handle_, owner_tag_, service_id, method_id, req_slice,
        stack_buf, sizeof(stack_buf), &out_len, &req_id, &on_complete_trampoline, ctx);
    if (rc == NV_HOST_PENDING) {
      std::weak_ptr<EventState> weak_state = ev_state_;
      const uint64_t owner = owner_tag_;
      return AsyncCallHandle([weak_state = std::move(weak_state), owner, req_id]() {
        auto st = weak_state.lock();
        if (st && !st->shutdown.load(std::memory_order_acquire) &&
            st->api != nullptr && st->handle != nullptr && req_id != 0u) {
          (void)st->api->cancel_host_request(st->handle, owner, req_id);
        }
      });
    }
    auto cb = detail::RouterAsyncTable::global().take(ctx);
    if (!cb) return {};
    if (rc == NV_HOST_OK) {
      const std::span<const uint8_t> sp =
          out_len > 0u ? std::span<const uint8_t>(stack_buf, out_len) : std::span<const uint8_t>{};
      cb(NV_HOST_OK, sp, {});
    } else if (rc == NV_HOST_BUFFER_TOO_SMALL) {
      auto r = retry_buffer_too_small_borrowed(
          service_id, method_id, req_slice, out_len,
          +[](void* c, std::span<const uint8_t> sp) -> Expected<void, DirectError> {
            (*static_cast<BorrowedAsyncCallback*>(c))(NV_HOST_OK, sp, {});
            return {};
          },
          &cb);
      if (!r) cb(r.error().code(), {}, r.error().what());
    } else if (rc == NV_HOST_SCHEMA_MISMATCH && out_len > 0u) {
      cb(NV_MOD_SCHEMA_MISMATCH, {}, std::string_view(reinterpret_cast<const char*>(stack_buf), out_len));
    } else {
      cb(map_host_error(rc), {}, "invoke_host_service failed");
    }
    return {};
  }

  AsyncCallHandle invoke_async(
      uint32_t service_id, uint32_t method_id, std::span<const uint8_t> request,
      std::function<void(Expected<std::vector<uint8_t>, DirectError>)> on_done) override {
    return invoke_async_borrowed(
        service_id, method_id, request,
        [cb = std::move(on_done)](int32_t status, std::span<const uint8_t> sp, std::string_view msg) {
          if (!cb) return;
          if (status == NV_HOST_OK) {
            cb(std::vector<uint8_t>(sp.begin(), sp.end()));
          } else {
            cb(Unexpected<DirectError>(DirectError(status, std::string(msg))));
          }
        });
  }

  [[nodiscard]] EventSubscription subscribe_events(
      uint32_t service_id,
      std::function<void(uint32_t event_id, uint32_t flags, std::span<const uint8_t> payload)>
          on_event) override {
    if (!ev_state_ || api_ == nullptr || handle_ == nullptr || !on_event) return {};
    uint64_t sub_id = 0u;
    std::shared_ptr<ListenerNode> node;
    std::vector<RetainedEvent> to_replay;
    {
      std::lock_guard<std::mutex> lock(ev_state_->ev_mu);
      if (ev_state_->shutdown.load(std::memory_order_acquire)) return {};
      sub_id = ++ev_state_->next_sub_id;
      node = std::make_shared<ListenerNode>(sub_id, service_id, std::move(on_event));
      if (!ev_state_->cb_installed) {
        ++ev_state_->hook_gen;
      }
      for (const auto& kv : ev_state_->retained) {
        if (kv.second.service_id == service_id) to_replay.push_back(kv.second);
      }
      ev_state_->listeners.push_back(node);
      ev_state_->listener_snap = std::make_shared<const ListenerVec>(ev_state_->listeners);
    }
    sync_event_hook(ev_state_);
    for (const auto& ev : to_replay) {
      try {
        node->fn(ev.event_id, ev.flags, ev.payload);
      } catch (...) {
      }
    }
    std::weak_ptr<EventState> weak_state = ev_state_;
    return EventSubscription([weak_state = std::move(weak_state), sub_id]() {
      auto state = weak_state.lock();
      if (!state) return;
      {
        std::lock_guard<std::mutex> lock(state->ev_mu);
        for (size_t i = 0u; i < state->listeners.size(); ++i) {
          if (state->listeners[i]->id == sub_id) {
            state->listeners.erase(state->listeners.begin() + static_cast<ptrdiff_t>(i));
            break;
          }
        }
        state->listener_snap = std::make_shared<const ListenerVec>(state->listeners);
        if (state->listeners.empty()) {
          state->retained.clear();
          ++state->hook_gen;
        }
      }
      sync_event_hook(state);
    });
  }

 private:
  struct ListenerNode {
    ListenerNode(uint64_t i, uint32_t sid,
                 std::function<void(uint32_t, uint32_t, std::span<const uint8_t>)> f)
        : id(i), service_id(sid), fn(std::move(f)) {}
    uint64_t id;
    uint32_t service_id;
    std::function<void(uint32_t, uint32_t, std::span<const uint8_t>)> fn;
  };
  using ListenerVec = std::vector<std::shared_ptr<ListenerNode>>;

  struct RetainedEvent {
    uint32_t service_id = 0u;
    uint32_t event_id = 0u;
    uint32_t flags = 0u;
    std::vector<uint8_t> payload;
  };

  struct EventState {
    EventState(const NvRuntimeApi* a, NvRuntimeHandle h)
        : api(a), handle(h), listener_snap(std::make_shared<const ListenerVec>()) {}
    const NvRuntimeApi* api = nullptr;
    NvRuntimeHandle handle = nullptr;
    std::mutex ev_mu;
    std::condition_variable cv;
    bool cb_installed = false;
    bool sync_in_progress = false;
    std::thread::id sync_thread{};
    uint64_t hook_gen = 0u;
    std::atomic<bool> shutdown{false};
    uint64_t next_sub_id = 0u;
    ListenerVec listeners;
    std::shared_ptr<const ListenerVec> listener_snap;
    std::unordered_map<uint64_t, RetainedEvent> retained;
  };

  [[nodiscard]] Expected<void, DirectError> retry_buffer_too_small_borrowed(
      uint32_t service_id, uint32_t method_id, NvBufferSlice req_slice, size_t initial_need,
      BorrowedReplyFn on_reply, void* reply_ctx) const {
    size_t need = initial_need;
    for (int attempt = 0; attempt < kMaxBufferRetries; ++attempt) {
      if (need == 0u) {
        return Unexpected<DirectError>(DirectError(NV_MOD_INTERNAL_ERROR, "invalid reply size"));
      }
      std::vector<uint8_t> heap_buf(need);
      size_t retry_len = 0u;
      const int32_t rc = api_->invoke_host_service(
          handle_, owner_tag_, service_id, method_id, req_slice,
          heap_buf.data(), heap_buf.size(), &retry_len, nullptr, nullptr, nullptr);
      if (rc == NV_HOST_OK) {
        const std::span<const uint8_t> sp =
            retry_len > 0u ? std::span<const uint8_t>(heap_buf.data(), retry_len)
                           : std::span<const uint8_t>{};
        return on_reply != nullptr ? on_reply(reply_ctx, sp) : Expected<void, DirectError>{};
      }
      if (rc != NV_HOST_BUFFER_TOO_SMALL) {
        return Unexpected<DirectError>(
            DirectError(map_host_error(rc), "invoke_host_service retry failed"));
      }
      need = retry_len;
    }
    return Unexpected<DirectError>(
        DirectError(NV_MOD_INTERNAL_ERROR, "invoke_host_service exceeded buffer resize retries"));
  }

  static void sync_event_hook(const std::shared_ptr<EventState>& state) noexcept {
    if (!state || state->api == nullptr || state->handle == nullptr) return;
    const auto me = std::this_thread::get_id();
    for (;;) {
      bool want = false;
      uint64_t target_gen = 0u;
      {
        std::unique_lock<std::mutex> lock(state->ev_mu);
        while (state->sync_in_progress) {
          if (state->sync_thread == me) return;
          state->cv.wait(lock);
        }
        want = !state->shutdown.load(std::memory_order_acquire) && !state->listeners.empty();
        if (want == state->cb_installed) return;
        state->sync_in_progress = true;
        state->sync_thread = me;
        target_gen = state->hook_gen;
      }
      if (want) {
        (void)state->api->set_host_event_callback(state->handle, &on_event_trampoline, state.get());
      } else {
        (void)state->api->set_host_event_callback(state->handle, nullptr, nullptr);
      }
      {
        std::lock_guard<std::mutex> lock(state->ev_mu);
        state->cb_installed = want;
        state->sync_in_progress = false;
        state->sync_thread = std::thread::id{};
        state->cv.notify_all();
        const bool now_want =
            !state->shutdown.load(std::memory_order_acquire) && !state->listeners.empty();
        if (now_want == state->cb_installed && state->hook_gen == target_gen) return;
      }
    }
  }

  static uint64_t next_owner_tag() noexcept {
    static std::atomic<uint64_t> counter{1u};
    uint64_t tag = counter.fetch_add(1u, std::memory_order_relaxed);
    return tag == 0u ? counter.fetch_add(1u, std::memory_order_relaxed) : tag;
  }

  struct OwnedBufGuard {
    NvOwnedBuf buf;
    ~OwnedBufGuard() noexcept {
      if (buf.release != nullptr) buf.release(buf.release_ctx);
    }
  };

  static void on_complete_trampoline(void* ctx, NvHostRequestId /*req_id*/, int32_t status,
                                     NvOwnedBuf payload) noexcept {
    OwnedBufGuard guard{payload};
    auto cb = detail::RouterAsyncTable::global().take(ctx);
    if (!cb) return;
    try {
      if (status == NV_HOST_OK) {
        const std::span<const uint8_t> sp =
            (payload.len > 0u && payload.ptr != nullptr)
                ? std::span<const uint8_t>(payload.ptr, payload.len)
                : std::span<const uint8_t>{};
        cb(NV_HOST_OK, sp, {});
      } else {
        cb(map_host_error(status), {}, "host async call failed");
      }
    } catch (...) {
    }
  }

  static void on_event_trampoline(void* ctx, NvHostServiceId service_id, uint32_t event_id,
                                  uint32_t flags, NvOwnedBuf payload) noexcept {
    OwnedBufGuard guard{payload};
    auto* state = static_cast<EventState*>(ctx);
    if (state == nullptr) return;
    try {
      const std::span<const uint8_t> bytes =
          (payload.len > 0u && payload.ptr != nullptr)
              ? std::span<const uint8_t>(payload.ptr, payload.len)
              : std::span<const uint8_t>{};
      std::shared_ptr<const ListenerVec> snap;
      {
        std::lock_guard<std::mutex> lock(state->ev_mu);
        if ((flags & NV_DIRECT_EVENT_FLAG_RETAINED) != 0u) {
          const uint64_t key = (static_cast<uint64_t>(service_id) << 32u) | event_id;
          state->retained[key] = RetainedEvent{
              service_id, event_id, flags, std::vector<uint8_t>(bytes.begin(), bytes.end())};
        }
        snap = state->listener_snap;
      }
      if (!snap) return;
      for (const auto& node : *snap) {
        if (node->service_id != service_id) continue;
        try {
          node->fn(event_id, flags, bytes);
        } catch (...) {
        }
      }
    } catch (...) {
    }
  }

  const NvRuntimeApi* api_ = nullptr;
  NvRuntimeHandle handle_ = nullptr;
  uint64_t owner_tag_ = 0u;
  std::shared_ptr<EventState> ev_state_;
  std::mutex schema_mu_;
  std::unordered_map<uint32_t, uint64_t> verified_schemas_;
};

}  // namespace nv::host

#include "service_registry.hpp"
