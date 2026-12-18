// NV host runtime: C++20/C++23 `ServiceTransport` abstraction, `Expected<T, E>` (`std::expected`
// alias on C++23, standard-compatible drop-in on C++20), RAII `EventSubscription`, and
// `RuntimeRouterTransport` over `NvRuntimeApi::invoke_host_service`.
#pragma once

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
#include <variant>
#include <vector>

#if defined(__cpp_lib_expected) && __cpp_lib_expected >= 202202L
#include <expected>
#endif

#include "../generated/nv_runtime_abi.generated.h"
#include "direct_hybrid.hpp"
#include "runtime_session.hpp"

namespace nv::host {

#if defined(__cpp_lib_expected) && __cpp_lib_expected >= 202202L
template <typename T, typename E>
using Expected = std::expected<T, E>;

template <typename E>
using Unexpected = std::unexpected<E>;
#else
/// Standard-compatible C++20 `std::unexpected` drop-in (aliases `std::unexpected` on C++23).
template <typename E>
class Unexpected {
 public:
  constexpr explicit Unexpected(const E& err) : err_(err) {}
  constexpr explicit Unexpected(E&& err) : err_(std::move(err)) {}

  [[nodiscard]] constexpr const E& error() const& noexcept { return err_; }
  [[nodiscard]] constexpr E& error() & noexcept { return err_; }
  [[nodiscard]] constexpr E&& error() && noexcept { return std::move(err_); }

 private:
  E err_;
};

/// Standard-compatible C++20 `std::expected<T, E>` drop-in (aliases `std::expected` on C++23).
template <typename T, typename E>
class Expected {
 public:
  constexpr Expected(const T& val) : storage_(std::in_place_index<0>, val) {}
  constexpr Expected(T&& val) : storage_(std::in_place_index<0>, std::move(val)) {}
  constexpr Expected(const Unexpected<E>& unexp) : storage_(std::in_place_index<1>, unexp.error()) {}
  constexpr Expected(Unexpected<E>&& unexp)
      : storage_(std::in_place_index<1>, std::move(unexp).error()) {}

  [[nodiscard]] constexpr bool has_value() const noexcept { return storage_.index() == 0u; }
  [[nodiscard]] constexpr explicit operator bool() const noexcept { return has_value(); }

  [[nodiscard]] constexpr T& value() & {
    if (!has_value()) throw *std::get_if<1>(&storage_);
    return *std::get_if<0>(&storage_);
  }
  [[nodiscard]] constexpr const T& value() const& {
    if (!has_value()) throw *std::get_if<1>(&storage_);
    return *std::get_if<0>(&storage_);
  }
  [[nodiscard]] constexpr T&& value() && {
    if (!has_value()) throw std::move(*std::get_if<1>(&storage_));
    return std::move(*std::get_if<0>(&storage_));
  }

  [[nodiscard]] constexpr T& operator*() & noexcept { return *std::get_if<0>(&storage_); }
  [[nodiscard]] constexpr const T& operator*() const& noexcept { return *std::get_if<0>(&storage_); }
  [[nodiscard]] constexpr T&& operator*() && noexcept { return std::move(*std::get_if<0>(&storage_)); }
  [[nodiscard]] constexpr T* operator->() noexcept { return std::get_if<0>(&storage_); }
  [[nodiscard]] constexpr const T* operator->() const noexcept { return std::get_if<0>(&storage_); }

  [[nodiscard]] constexpr E& error() & noexcept { return *std::get_if<1>(&storage_); }
  [[nodiscard]] constexpr const E& error() const& noexcept { return *std::get_if<1>(&storage_); }
  [[nodiscard]] constexpr E&& error() && noexcept { return std::move(*std::get_if<1>(&storage_)); }

  template <typename U>
  [[nodiscard]] constexpr T value_or(U&& fallback) const& {
    return has_value() ? **this : static_cast<T>(std::forward<U>(fallback));
  }

 private:
  std::variant<T, E> storage_;
};

/// Specialization of `Expected<void, E>`.
template <typename E>
class Expected<void, E> {
 public:
  constexpr Expected() noexcept : err_(std::nullopt) {}
  constexpr Expected(const Unexpected<E>& unexp) : err_(unexp.error()) {}
  constexpr Expected(Unexpected<E>&& unexp) : err_(std::move(unexp).error()) {}

  [[nodiscard]] constexpr bool has_value() const noexcept { return !err_.has_value(); }
  [[nodiscard]] constexpr explicit operator bool() const noexcept { return has_value(); }

  constexpr void value() const {
    if (err_.has_value()) throw *err_;
  }
  [[nodiscard]] constexpr E& error() & noexcept { return *err_; }
  [[nodiscard]] constexpr const E& error() const& noexcept { return *err_; }
  [[nodiscard]] constexpr E&& error() && noexcept { return std::move(*err_); }

 private:
  std::optional<E> err_;
};
#endif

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
  virtual ~ServiceTransport() = default;

  [[nodiscard]] virtual Expected<void, DirectError> verify_schema(
      uint32_t /*service_id*/, uint64_t /*schema_hash*/, std::string_view /*service_name*/) {
    return {};
  }

  [[nodiscard]] virtual Expected<std::vector<uint8_t>, DirectError> invoke_sync(
      uint32_t service_id, uint32_t method_id, std::span<const uint8_t> request) = 0;

  virtual AsyncCallHandle invoke_async(
      uint32_t service_id, uint32_t method_id, std::span<const uint8_t> request,
      std::function<void(Expected<std::vector<uint8_t>, DirectError>)> on_done) = 0;

  [[nodiscard]] virtual EventSubscription subscribe_events(
      uint32_t service_id,
      std::function<void(uint32_t event_id, uint32_t flags, std::span<const uint8_t> payload)>
          on_event) = 0;
};

namespace detail {

class RouterAsyncTable final {
 public:
  using Callback = std::function<void(Expected<std::vector<uint8_t>, DirectError>)>;

  static RouterAsyncTable& global() noexcept {
    static auto* const kInstance = new RouterAsyncTable();
    return *kInstance;
  }

  [[nodiscard]] void* insert(Callback cb) {
    std::lock_guard<std::mutex> lock(mu_);
    uintptr_t id = next_id_++;
    if (id == 0u) id = next_id_++;
    while (entries_.find(id) != entries_.end()) {
      id = next_id_++;
      if (id == 0u) id = next_id_++;
    }
    entries_.emplace(id, std::move(cb));
    return reinterpret_cast<void*>(id);
  }

  [[nodiscard]] Callback take(void* raw) noexcept {
    if (raw == nullptr) return nullptr;
    const uintptr_t id = reinterpret_cast<uintptr_t>(raw);
    std::lock_guard<std::mutex> lock(mu_);
    auto it = entries_.find(id);
    if (it == entries_.end()) return nullptr;
    auto cb = std::move(it->second);
    entries_.erase(it);
    return cb;
  }

 private:
  std::mutex mu_;
  uintptr_t next_id_ = 1u;
  std::unordered_map<uintptr_t, Callback> entries_;
};

}  // namespace detail

/// `ServiceTransport` implementation routing calls through `NvRuntimeApi::invoke_host_service`,
/// `cancel_host_request`, and `set_host_event_callback` with automatic `owner_tag` cancellation
/// on destruction.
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
        ev_state_->shutdown = true;
        ev_state_->listeners.clear();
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

  [[nodiscard]] Expected<std::vector<uint8_t>, DirectError> retry_buffer_too_small(
      uint32_t service_id, uint32_t method_id, NvBufferSlice req_slice, size_t initial_need) const {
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
        heap_buf.resize(retry_len);
        return heap_buf;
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

  [[nodiscard]] Expected<void, DirectError> verify_schema(
      uint32_t service_id, uint64_t schema_hash, std::string_view service_name) override {
    if (api_ == nullptr || handle_ == nullptr) return {};
    {
      std::lock_guard<std::mutex> lock(schema_mu_);
      const auto it = verified_schemas_.find(service_id);
      if (it != verified_schemas_.end() && it->second == schema_hash) return {};
    }
    std::vector<uint8_t> req(8u + service_name.size());
    for (size_t i = 0u; i < 8u; ++i) req[i] = static_cast<uint8_t>((schema_hash >> (i * 8u)) & 0xFFu);
    if (!service_name.empty()) std::memcpy(req.data() + 8u, service_name.data(), service_name.size());
    uint8_t stack_buf[1024];
    size_t out_len = 0u;
    const NvBufferSlice req_slice{req.data(), req.size()};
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

  [[nodiscard]] Expected<std::vector<uint8_t>, DirectError> invoke_sync(
      uint32_t service_id, uint32_t method_id, std::span<const uint8_t> request) override {
    if (api_ == nullptr || handle_ == nullptr) {
      return Unexpected<DirectError>(DirectError(NV_MOD_NULL_HANDLE, "null runtime handle"));
    }
    uint8_t stack_buf[kStackScratchCap];
    size_t out_len = 0u;
    const NvBufferSlice req_slice{request.empty() ? nullptr : request.data(), request.size()};
    const int32_t rc = api_->invoke_host_service(
        handle_, owner_tag_, service_id, method_id, req_slice,
        stack_buf, sizeof(stack_buf), &out_len, nullptr, nullptr, nullptr);
    if (rc == NV_HOST_OK) {
      return std::vector<uint8_t>(stack_buf, stack_buf + out_len);
    }
    if (rc == NV_HOST_BUFFER_TOO_SMALL) {
      return retry_buffer_too_small(service_id, method_id, req_slice, out_len);
    }
    if (rc == NV_HOST_SCHEMA_MISMATCH && out_len > 0u) {
      return Unexpected<DirectError>(DirectError(
          NV_MOD_SCHEMA_MISMATCH, std::string(reinterpret_cast<const char*>(stack_buf), out_len)));
    }
    return Unexpected<DirectError>(DirectError(map_host_error(rc), "invoke_host_service failed"));
  }

  AsyncCallHandle invoke_async(
      uint32_t service_id, uint32_t method_id, std::span<const uint8_t> request,
      std::function<void(Expected<std::vector<uint8_t>, DirectError>)> on_done) override {
    if (api_ == nullptr || handle_ == nullptr) {
      if (on_done) {
        on_done(Unexpected<DirectError>(DirectError(NV_MOD_NULL_HANDLE, "null runtime handle")));
      }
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
      const NvRuntimeApi* api = api_;
      NvRuntimeHandle handle = handle_;
      const uint64_t owner = owner_tag_;
      return AsyncCallHandle([api, handle, owner, req_id]() {
        if (api != nullptr && handle != nullptr && req_id != 0u) {
          (void)api->cancel_host_request(handle, owner, req_id);
        }
      });
    }
    auto cb = detail::RouterAsyncTable::global().take(ctx);
    if (!cb) return {};
    if (rc == NV_HOST_OK) {
      cb(std::vector<uint8_t>(stack_buf, stack_buf + out_len));
    } else if (rc == NV_HOST_BUFFER_TOO_SMALL) {
      cb(retry_buffer_too_small(service_id, method_id, req_slice, out_len));
    } else if (rc == NV_HOST_SCHEMA_MISMATCH && out_len > 0u) {
      cb(Unexpected<DirectError>(DirectError(
          NV_MOD_SCHEMA_MISMATCH, std::string(reinterpret_cast<const char*>(stack_buf), out_len))));
    } else {
      cb(Unexpected<DirectError>(DirectError(map_host_error(rc), "invoke_host_service failed")));
    }
    return {};
  }

  [[nodiscard]] EventSubscription subscribe_events(
      uint32_t service_id,
      std::function<void(uint32_t event_id, uint32_t flags, std::span<const uint8_t> payload)>
          on_event) override {
    if (!ev_state_ || api_ == nullptr || handle_ == nullptr || !on_event) return {};
    uint64_t sub_id = 0u;
    std::vector<RetainedEvent> to_replay;
    std::function<void(uint32_t, uint32_t, std::span<const uint8_t>)> replay_cb;
    {
      std::lock_guard<std::mutex> lock(ev_state_->ev_mu);
      if (ev_state_->shutdown) return {};
      sub_id = ++ev_state_->next_sub_id;
      if (ev_state_->cb_installed) {
        replay_cb = on_event;
        for (const auto& kv : ev_state_->retained) {
          if (kv.second.service_id == service_id) to_replay.push_back(kv.second);
        }
      } else {
        ++ev_state_->hook_gen;
      }
      ev_state_->listeners.push_back(ListenerEntry{sub_id, service_id, std::move(on_event)});
    }
    sync_event_hook(ev_state_);
    for (const auto& ev : to_replay) {
      try {
        replay_cb(ev.event_id, ev.flags, ev.payload);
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
          if (state->listeners[i].id == sub_id) {
            state->listeners.erase(state->listeners.begin() + static_cast<ptrdiff_t>(i));
            break;
          }
        }
        if (state->listeners.empty()) {
          state->retained.clear();
          ++state->hook_gen;
        }
      }
      sync_event_hook(state);
    });
  }

 private:
  struct ListenerEntry {
    uint64_t id;
    uint32_t service_id;
    std::function<void(uint32_t, uint32_t, std::span<const uint8_t>)> fn;
  };

  struct RetainedEvent {
    uint32_t service_id = 0u;
    uint32_t event_id = 0u;
    uint32_t flags = 0u;
    std::vector<uint8_t> payload;
  };

  struct EventState {
    EventState(const NvRuntimeApi* a, NvRuntimeHandle h) noexcept : api(a), handle(h) {}
    const NvRuntimeApi* api = nullptr;
    NvRuntimeHandle handle = nullptr;
    std::mutex ev_mu;
    std::condition_variable cv;
    bool cb_installed = false;
    bool sync_in_progress = false;
    std::thread::id sync_thread{};
    uint64_t hook_gen = 0u;
    bool shutdown = false;
    uint64_t next_sub_id = 0u;
    std::vector<ListenerEntry> listeners;
    std::unordered_map<uint64_t, RetainedEvent> retained;
  };

  static void sync_event_hook(const std::shared_ptr<EventState>& state) noexcept {
    if (!state || state->api == nullptr || state->handle == nullptr) return;
    for (;;) {
      bool want = false;
      uint64_t target_gen = 0u;
      {
        std::lock_guard<std::mutex> lock(state->ev_mu);
        if (state->sync_in_progress) return;
        want = !state->shutdown && !state->listeners.empty();
        if (want == state->cb_installed) return;
        state->sync_in_progress = true;
        state->sync_thread = std::this_thread::get_id();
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
        const bool now_want = !state->shutdown && !state->listeners.empty();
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
        if (payload.len > 0u && payload.ptr != nullptr) {
          cb(std::vector<uint8_t>(payload.ptr, payload.ptr + payload.len));
        } else {
          cb(std::vector<uint8_t>{});
        }
      } else {
        cb(Unexpected<DirectError>(
            DirectError(map_host_error(status), "host async call failed")));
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
      std::vector<std::function<void(uint32_t, uint32_t, std::span<const uint8_t>)>> matched;
      {
        std::lock_guard<std::mutex> lock(state->ev_mu);
        if ((flags & NV_DIRECT_EVENT_FLAG_RETAINED) != 0u) {
          const uint64_t key = (static_cast<uint64_t>(service_id) << 32u) | event_id;
          state->retained[key] = RetainedEvent{
              service_id, event_id, flags, std::vector<uint8_t>(bytes.begin(), bytes.end())};
        }
        for (const auto& l : state->listeners) {
          if (l.service_id == service_id) matched.push_back(l.fn);
        }
      }
      for (const auto& fn : matched) {
        try {
          fn(event_id, flags, bytes);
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

/// Process-wide registry of in-process module providers and the default `ServiceTransport` used by
/// zero-argument generated client constructors (`<Name>Client{}`).
class ServiceRegistry final {
 public:
  static void register_provider(uint32_t service_id, std::shared_ptr<void> provider) {
    auto& st = state();
    std::lock_guard<std::mutex> lock(st.mu);
    if (provider) st.providers[service_id] = std::move(provider);
    else st.providers.erase(service_id);
  }
  static void unregister_provider(uint32_t service_id) {
    auto& st = state();
    std::lock_guard<std::mutex> lock(st.mu);
    st.providers.erase(service_id);
  }
  template <typename T>
  [[nodiscard]] static std::shared_ptr<T> provider(uint32_t service_id) {
    auto& st = state();
    std::lock_guard<std::mutex> lock(st.mu);
    const auto it = st.providers.find(service_id);
    return it == st.providers.end() ? nullptr : std::static_pointer_cast<T>(it->second);
  }
  static void set_default_transport(std::shared_ptr<ServiceTransport> transport) {
    auto& st = state();
    std::lock_guard<std::mutex> lock(st.mu);
    st.default_transport = std::move(transport);
  }
  [[nodiscard]] static std::shared_ptr<ServiceTransport> default_transport() {
    auto& st = state();
    std::lock_guard<std::mutex> lock(st.mu);
    return st.default_transport;
  }
  static void clear() {
    auto& st = state();
    std::lock_guard<std::mutex> lock(st.mu);
    st.providers.clear();
    st.default_transport.reset();
  }

 private:
  struct State {
    std::mutex mu;
    std::unordered_map<uint32_t, std::shared_ptr<void>> providers;
    std::shared_ptr<ServiceTransport> default_transport;
  };
  static State& state() noexcept { static State s; return s; }
};

}  // namespace nv::host
