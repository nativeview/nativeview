// NV host runtime: C++20/C++23 `ServiceTransport` abstraction, `Expected<T, E>` (`std::expected`
// alias on C++23, standard-compatible drop-in on C++20), RAII `EventSubscription`, and
// `RuntimeRouterTransport` over `NvRuntimeApi::invoke_host_service`.
#pragma once

#include <atomic>
#include <cstddef>
#include <cstdint>
#include <cstring>
#include <functional>
#include <memory>
#include <mutex>
#include <span>
#include <string>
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

  [[nodiscard]] constexpr T& value() & { return std::get<0>(storage_); }
  [[nodiscard]] constexpr const T& value() const& { return std::get<0>(storage_); }
  [[nodiscard]] constexpr T&& value() && { return std::get<0>(std::move(storage_)); }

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
                         uint64_t owner_tag = next_owner_tag()) noexcept
      : api_(api), handle_(handle), owner_tag_(owner_tag) {}

  explicit RuntimeRouterTransport(const RuntimeSession& session,
                                  uint64_t owner_tag = next_owner_tag()) noexcept
      : api_(session.api()), handle_(session.handle()), owner_tag_(owner_tag) {}

  RuntimeRouterTransport(const RuntimeRouterTransport&) = delete;
  RuntimeRouterTransport& operator=(const RuntimeRouterTransport&) = delete;

  ~RuntimeRouterTransport() override { shutdown(); }

  void shutdown() noexcept {
    if (api_ != nullptr && handle_ != nullptr) {
      if (event_cb_installed_.exchange(false, std::memory_order_acq_rel)) {
        (void)api_->set_host_event_callback(handle_, nullptr, nullptr);
      }
      if (owner_tag_ != 0u) {
        (void)api_->cancel_host_request(handle_, owner_tag_, 0u);
      }
    }
    std::lock_guard<std::mutex> lock(ev_mu_);
    listeners_.clear();
  }

  [[nodiscard]] uint64_t owner_tag() const noexcept { return owner_tag_; }

  [[nodiscard]] Expected<std::vector<uint8_t>, DirectError> invoke_sync(
      uint32_t service_id, uint32_t method_id, std::span<const uint8_t> request) override {
    if (api_ == nullptr || handle_ == nullptr) {
      return Unexpected<DirectError>(DirectError(NV_MOD_NULL_HANDLE, "null runtime handle"));
    }
    std::array<uint8_t, 256> stack_buf{};
    size_t out_len = 0u;
    const NvBufferSlice req_slice{request.empty() ? nullptr : request.data(), request.size()};
    int32_t rc = api_->invoke_host_service(handle_, owner_tag_, service_id, method_id, req_slice,
                                           stack_buf.data(), stack_buf.size(), &out_len, nullptr,
                                           nullptr, nullptr);
    if (rc == NV_HOST_OK) {
      return std::vector<uint8_t>(stack_buf.data(), stack_buf.data() + out_len);
    }
    if (rc == NV_HOST_BUFFER_TOO_SMALL) {
      std::vector<uint8_t> heap_buf(out_len);
      size_t retry_len = 0u;
      rc = api_->invoke_host_service(handle_, owner_tag_, service_id, method_id, req_slice,
                                     heap_buf.empty() ? nullptr : heap_buf.data(), heap_buf.size(),
                                     &retry_len, nullptr, nullptr, nullptr);
      if (rc == NV_HOST_OK) {
        heap_buf.resize(retry_len);
        return heap_buf;
      }
    }
    return Unexpected<DirectError>(DirectError(rc < 0 ? rc : NV_MOD_INTERNAL_ERROR,
                                               "invoke_host_service failed"));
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
    std::array<uint8_t, 256> stack_buf{};
    size_t out_len = 0u;
    uint64_t req_id = 0u;
    const NvBufferSlice req_slice{request.empty() ? nullptr : request.data(), request.size()};
    int32_t rc = api_->invoke_host_service(handle_, owner_tag_, service_id, method_id, req_slice,
                                           stack_buf.data(), stack_buf.size(), &out_len, &req_id,
                                           &on_complete_trampoline, ctx);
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
      cb(std::vector<uint8_t>(stack_buf.data(), stack_buf.data() + out_len));
    } else if (rc == NV_HOST_BUFFER_TOO_SMALL) {
      std::vector<uint8_t> heap_buf(out_len);
      size_t retry_len = 0u;
      rc = api_->invoke_host_service(handle_, owner_tag_, service_id, method_id, req_slice,
                                     heap_buf.empty() ? nullptr : heap_buf.data(), heap_buf.size(),
                                     &retry_len, nullptr, nullptr, nullptr);
      if (rc == NV_HOST_OK) {
        heap_buf.resize(retry_len);
        cb(std::move(heap_buf));
      } else {
        cb(Unexpected<DirectError>(DirectError(rc < 0 ? rc : NV_MOD_INTERNAL_ERROR,
                                               "invoke_host_service retry failed")));
      }
    } else {
      cb(Unexpected<DirectError>(
          DirectError(rc < 0 ? rc : NV_MOD_INTERNAL_ERROR, "invoke_host_service failed")));
    }
    return {};
  }

  [[nodiscard]] EventSubscription subscribe_events(
      uint32_t service_id,
      std::function<void(uint32_t event_id, uint32_t flags, std::span<const uint8_t> payload)>
          on_event) override {
    if (api_ == nullptr || handle_ == nullptr || !on_event) return {};
    uint64_t sub_id = 0u;
    bool need_install = false;
    {
      std::lock_guard<std::mutex> lock(ev_mu_);
      sub_id = ++next_sub_id_;
      listeners_.push_back(ListenerEntry{sub_id, service_id, std::move(on_event)});
      need_install = !event_cb_installed_.exchange(true, std::memory_order_acq_rel);
    }
    if (need_install) {
      (void)api_->set_host_event_callback(handle_, &on_event_trampoline, this);
    }
    return EventSubscription([this, sub_id]() {
      bool should_clear = false;
      {
        std::lock_guard<std::mutex> lock(ev_mu_);
        for (size_t i = 0u; i < listeners_.size(); ++i) {
          if (listeners_[i].id == sub_id) {
            listeners_.erase(listeners_.begin() + static_cast<ptrdiff_t>(i));
            break;
          }
        }
        if (listeners_.empty() && event_cb_installed_.exchange(false, std::memory_order_acq_rel)) {
          should_clear = true;
        }
      }
      if (should_clear && api_ != nullptr && handle_ != nullptr) {
        (void)api_->set_host_event_callback(handle_, nullptr, nullptr);
      }
    });
  }

 private:
  struct ListenerEntry {
    uint64_t id;
    uint32_t service_id;
    std::function<void(uint32_t, uint32_t, std::span<const uint8_t>)> fn;
  };

  static uint64_t next_owner_tag() noexcept {
    static std::atomic<uint64_t> counter{1u};
    uint64_t tag = counter.fetch_add(1u, std::memory_order_relaxed);
    return tag == 0u ? counter.fetch_add(1u, std::memory_order_relaxed) : tag;
  }

  static void on_complete_trampoline(void* ctx, NvHostRequestId /*req_id*/, int32_t status,
                                     NvBufferSlice payload) noexcept {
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
            DirectError(status < 0 ? status : NV_MOD_INTERNAL_ERROR, "host async call failed")));
      }
    } catch (...) {
    }
  }

  static void on_event_trampoline(void* ctx, NvHostServiceId service_id, uint32_t event_id,
                                  uint32_t flags, NvBufferSlice payload) noexcept {
    auto* self = static_cast<RuntimeRouterTransport*>(ctx);
    if (self == nullptr) return;
    std::vector<std::function<void(uint32_t, uint32_t, std::span<const uint8_t>)>> matched;
    {
      std::lock_guard<std::mutex> lock(self->ev_mu_);
      for (const auto& l : self->listeners_) {
        if (l.service_id == service_id) matched.push_back(l.fn);
      }
    }
    const std::span<const uint8_t> bytes =
        (payload.len > 0u && payload.ptr != nullptr)
            ? std::span<const uint8_t>(payload.ptr, payload.len)
            : std::span<const uint8_t>{};
    for (const auto& fn : matched) {
      try {
        fn(event_id, flags, bytes);
      } catch (...) {
      }
    }
  }

  const NvRuntimeApi* api_ = nullptr;
  NvRuntimeHandle handle_ = nullptr;
  uint64_t owner_tag_ = 0u;
  std::atomic<bool> event_cb_installed_{false};
  std::mutex ev_mu_;
  uint64_t next_sub_id_ = 0u;
  std::vector<ListenerEntry> listeners_;
};

}  // namespace nv::host
