// NV host runtime: type-safe, DSO-safe, static-init-order-safe `ServiceRegistry` (lazy default
// module loaders, provider/event factories, and explicit overrides) plus `LocalEventHub` with
// C `NvDirectEventSink` bridging for standalone C++ modules.
#pragma once

#include <cstddef>
#include <cstdint>
#include <cstring>
#include <functional>
#include <memory>
#include <mutex>
#include <span>
#include <typeindex>
#include <unordered_map>
#include <unordered_set>
#include <utility>
#include <vector>

#if defined(__APPLE__) || defined(__linux__)
#include <dlfcn.h>
#endif

#include "../generated/nv_abi.generated.h"
#include "direct_hybrid.hpp"
#include "service_transport.hpp"

#ifndef NV_HOST_EXPORT
#if defined(_WIN32)
#define NV_HOST_EXPORT
#elif defined(__GNUC__) || defined(__clang__)
#define NV_HOST_EXPORT __attribute__((visibility("default")))
#else
#define NV_HOST_EXPORT
#endif
#endif

namespace nv::host {

class ServiceTransport;
class EventSubscription;

/// In-process `ServiceTransport` delivering push events (with retained snapshot replay) and
/// exposing a C `NvDirectEventSink` so native OS hosts can emit directly without a Rust runtime.
class LocalEventHub final : public ServiceTransport {
 public:
  using EventCallback =
      std::function<void(uint32_t event_id, uint32_t flags, std::span<const uint8_t> payload)>;

  LocalEventHub() = default;
  LocalEventHub(const LocalEventHub&) = delete;
  LocalEventHub& operator=(const LocalEventHub&) = delete;

  [[nodiscard]] Expected<std::vector<uint8_t>, DirectError> invoke_sync(
      uint32_t /*service_id*/, uint32_t /*method_id*/,
      std::span<const uint8_t> /*request*/) override {
    return Unexpected<DirectError>(
        DirectError(NV_MOD_UNSUPPORTED, "LocalEventHub only delivers events"));
  }

  AsyncCallHandle invoke_async(
      uint32_t /*service_id*/, uint32_t /*method_id*/, std::span<const uint8_t> /*request*/,
      std::function<void(Expected<std::vector<uint8_t>, DirectError>)> on_complete) override {
    if (on_complete) {
      on_complete(Unexpected<DirectError>(
          DirectError(NV_MOD_UNSUPPORTED, "LocalEventHub only delivers events")));
    }
    return {};
  }

  /// Publishes one raw event to all active subscribers for `service_id`, caching it if retained.
  void publish(uint32_t service_id, uint32_t event_id, uint32_t flags,
               std::span<const uint8_t> payload) noexcept {
    std::vector<EventCallback> targets;
    try {
      std::lock_guard<std::mutex> lock(mu_);
      if ((flags & NV_DIRECT_EVENT_FLAG_RETAINED) != 0u) {
        const uint64_t key = (static_cast<uint64_t>(service_id) << 32) | event_id;
        retained_[key] = Retained{service_id, event_id, flags,
                                  std::vector<uint8_t>(payload.begin(), payload.end())};
      }
      for (const auto& [_, sub] : subs_) {
        if (sub.service_id == service_id) targets.push_back(sub.callback);
      }
    } catch (...) {
      return;
    }
    for (const auto& fn : targets) {
      try {
        fn(event_id, flags, payload);
      } catch (...) {
      }
    }
  }

  [[nodiscard]] EventSubscription subscribe_events(uint32_t service_id,
                                                   EventCallback callback) override {
    if (!callback) return {};
    uint64_t id = 0u;
    std::vector<Retained> replay;
    {
      std::lock_guard<std::mutex> lock(mu_);
      id = ++next_id_;
      subs_.emplace(id, Subscriber{service_id, callback});
      for (const auto& [_, item] : retained_) {
        if (item.service_id == service_id) replay.push_back(item);
      }
    }
    for (const auto& item : replay) {
      try {
        callback(item.event_id, item.flags, item.payload);
      } catch (...) {
      }
    }
    auto alive = alive_;
    return EventSubscription([this, alive = std::move(alive), id]() {
      if (!alive || !*alive) return;
      std::lock_guard<std::mutex> lock(mu_);
      subs_.erase(id);
    });
  }

  /// Returns a C `NvDirectEventSink` bound to this hub (`this` must outlive the sink).
  [[nodiscard]] NvDirectEventSink direct_event_sink() noexcept {
    return NvDirectEventSink{this, &emit_trampoline};
  }

  ~LocalEventHub() override {
    std::lock_guard<std::mutex> lock(mu_);
    *alive_ = false;
    subs_.clear();
  }

 private:
  struct Subscriber {
    uint32_t service_id = 0u;
    EventCallback callback;
  };
  struct Retained {
    uint32_t service_id = 0u;
    uint32_t event_id = 0u;
    uint32_t flags = 0u;
    std::vector<uint8_t> payload;
  };

  static int32_t emit_trampoline(void* ctx, NvSurfaceToken /*target*/, uint32_t service_id,
                                 uint32_t event_id, uint32_t flags, const uint8_t* ptr,
                                 size_t len) noexcept {
    auto* self = static_cast<LocalEventHub*>(ctx);
    if (self == nullptr) return NV_MOD_OK;
    if (len > 0u && ptr == nullptr) return NV_MOD_INVALID_ARG;
    const std::span<const uint8_t> bytes =
        len > 0u ? std::span<const uint8_t>(ptr, len) : std::span<const uint8_t>{};
    self->publish(service_id, event_id, flags, bytes);
    return NV_MOD_OK;
  }

  std::mutex mu_;
  std::shared_ptr<bool> alive_ = std::make_shared<bool>(true);
  uint64_t next_id_ = 0u;
  std::unordered_map<uint64_t, Subscriber> subs_;
  std::unordered_map<uint64_t, Retained> retained_;
};

/// Process-wide, type-safe, leaky-singleton registry of in-process module providers, lazy module
/// loaders, per-service local event hubs, and the default `ServiceTransport` used by `<Name>Client{}`.
class ServiceRegistry final {
 public:
  /// Registers a lazy one-time module loader invoked on first `<Name>Client{}` construction.
  static void register_default_module_loader(uint32_t service_id, std::function<void()> loader) {
    auto& st = state();
    std::lock_guard<std::mutex> lock(st.mu);
    if (loader && st.default_module_loaders.find(service_id) == st.default_module_loaders.end()) {
      st.default_module_loaders.emplace(service_id, std::move(loader));
    }
  }

  /// Invokes any registered default module loader for `service_id` at most once.
  static void ensure_module_loaded(uint32_t service_id) {
    std::function<void()> loader;
    {
      auto& st = state();
      std::lock_guard<std::mutex> lock(st.mu);
      if (st.defaults_cleared || st.loaded_modules.count(service_id) != 0u) return;
      const auto it = st.default_module_loaders.find(service_id);
      if (it == st.default_module_loaders.end()) return;
      st.loaded_modules.insert(service_id);
      loader = it->second;
    }
    if (loader) loader();
  }

  /// Registers an explicit in-process provider override for `service_id` with runtime type safety.
  /// Always pass the exact interface type `T` (e.g. `register_provider<ClipboardProvider>(id, p)`).
  template <typename T>
  static void register_provider(uint32_t service_id, std::shared_ptr<T> provider) {
    auto& st = state();
    std::lock_guard<std::mutex> lock(st.mu);
    if (provider) {
      st.providers.insert_or_assign(
          service_id, TypedProvider{std::type_index(typeid(T)),
                                    std::static_pointer_cast<void>(std::move(provider))});
    } else {
      st.providers.erase(service_id);
    }
  }

  /// Removes any explicit in-process provider override for `service_id` (leaving defaults intact).
  static void unregister_provider(uint32_t service_id) {
    auto& st = state();
    std::lock_guard<std::mutex> lock(st.mu);
    st.providers.erase(service_id);
  }

  /// Registers a lazy default provider factory for interface type `T`.
  template <typename T>
  static void register_default_provider_factory(
      uint32_t service_id, std::function<std::shared_ptr<T>()> factory) {
    auto& st = state();
    std::lock_guard<std::mutex> lock(st.mu);
    if (factory &&
        st.default_provider_factories.find(service_id) == st.default_provider_factories.end()) {
      st.default_provider_factories.emplace(
          service_id,
          TypedFactory{std::type_index(typeid(T)),
                       [fn = std::move(factory)]() -> std::shared_ptr<void> {
                         return std::static_pointer_cast<void>(fn());
                       }});
    }
  }

  /// Returns the registered provider for `service_id` iff its registered type matches `T`.
  template <typename T>
  [[nodiscard]] static std::shared_ptr<T> provider(uint32_t service_id) {
    const std::type_index want(typeid(T));
    std::function<std::shared_ptr<void>()> factory;
    {
      auto& st = state();
      std::lock_guard<std::mutex> lock(st.mu);
      if (const auto it = st.providers.find(service_id); it != st.providers.end()) {
        return it->second.type == want ? std::static_pointer_cast<T>(it->second.ptr) : nullptr;
      }
      if (st.defaults_cleared) return nullptr;
      if (const auto it = st.default_providers.find(service_id); it != st.default_providers.end()) {
        return it->second.type == want ? std::static_pointer_cast<T>(it->second.ptr) : nullptr;
      }
      const auto fit = st.default_provider_factories.find(service_id);
      if (fit == st.default_provider_factories.end() || fit->second.type != want) return nullptr;
      factory = fit->second.fn;
    }
    auto created = factory();
    if (!created) return nullptr;
    auto& st = state();
    std::lock_guard<std::mutex> lock(st.mu);
    if (const auto it = st.providers.find(service_id); it != st.providers.end()) {
      return it->second.type == want ? std::static_pointer_cast<T>(it->second.ptr) : nullptr;
    }
    if (st.defaults_cleared) return nullptr;
    auto [it, _] = st.default_providers.try_emplace(service_id, TypedProvider{want, std::move(created)});
    return it->second.type == want ? std::static_pointer_cast<T>(it->second.ptr) : nullptr;
  }

  static void set_default_transport(std::shared_ptr<ServiceTransport> transport) {
    auto& st = state();
    std::lock_guard<std::mutex> lock(st.mu);
    st.default_transport = std::move(transport);
  }

  /// Clears the default transport only if it matches `expected`.
  static void clear_default_transport_if(const std::shared_ptr<ServiceTransport>& expected) {
    auto& st = state();
    std::lock_guard<std::mutex> lock(st.mu);
    if (st.default_transport == expected) st.default_transport.reset();
  }

  [[nodiscard]] static std::shared_ptr<ServiceTransport> default_transport() {
    auto& st = state();
    std::lock_guard<std::mutex> lock(st.mu);
    return st.default_transport;
  }

  static void register_event_transport(uint32_t service_id,
                                       std::shared_ptr<ServiceTransport> transport) {
    auto& st = state();
    std::lock_guard<std::mutex> lock(st.mu);
    if (transport) {
      st.event_transports[service_id] = std::move(transport);
    } else {
      st.event_transports.erase(service_id);
    }
  }

  static void unregister_event_transport(uint32_t service_id) {
    auto& st = state();
    std::lock_guard<std::mutex> lock(st.mu);
    st.event_transports.erase(service_id);
  }

  static void register_default_event_transport_factory(
      uint32_t service_id, std::function<std::shared_ptr<ServiceTransport>()> factory) {
    auto& st = state();
    std::lock_guard<std::mutex> lock(st.mu);
    if (factory && st.default_event_factories.find(service_id) == st.default_event_factories.end()) {
      st.default_event_factories.emplace(service_id, std::move(factory));
    }
  }

  [[nodiscard]] static std::shared_ptr<ServiceTransport> event_transport(uint32_t service_id) {
    std::function<std::shared_ptr<ServiceTransport>()> factory;
    {
      auto& st = state();
      std::lock_guard<std::mutex> lock(st.mu);
      if (st.default_transport) return st.default_transport;
      if (const auto it = st.event_transports.find(service_id); it != st.event_transports.end()) {
        return it->second;
      }
      if (st.defaults_cleared) return nullptr;
      if (const auto it = st.default_event_transports.find(service_id);
          it != st.default_event_transports.end()) {
        return it->second;
      }
      const auto fit = st.default_event_factories.find(service_id);
      if (fit == st.default_event_factories.end()) return nullptr;
      factory = fit->second;
    }
    auto created = factory();
    if (!created) return nullptr;
    auto& st = state();
    std::lock_guard<std::mutex> lock(st.mu);
    if (st.default_transport) return st.default_transport;
    if (const auto it = st.event_transports.find(service_id); it != st.event_transports.end()) {
      return it->second;
    }
    if (st.defaults_cleared) return nullptr;
    auto [it, _] = st.default_event_transports.try_emplace(service_id, std::move(created));
    return it->second;
  }

  /// Clears active providers, transports, and suppresses defaults until `restore_defaults()`.
  static void clear() {
    auto& st = state();
    std::lock_guard<std::mutex> lock(st.mu);
    st.providers.clear();
    st.default_providers.clear();
    st.loaded_modules.clear();
    st.default_transport.reset();
    st.event_transports.clear();
    st.default_event_transports.clear();
    st.defaults_cleared = true;
  }

  /// Re-enables module-registered default loaders and factories after `clear()`.
  static void restore_defaults() {
    auto& st = state();
    std::lock_guard<std::mutex> lock(st.mu);
    st.defaults_cleared = false;
  }

  /// Ensures `default_transport()` is populated for standalone `impl = "rust"` modules when no
  /// UI `RuntimeSession` was created yet, using `api` to create one process-wide headless session.
  [[nodiscard]] static std::shared_ptr<ServiceTransport> ensure_headless_runtime_transport(
      const NvRuntimeApi* api) {
    auto& st = state();
    std::lock_guard<std::mutex> lock(st.mu);
    if (st.default_transport) return st.default_transport;
    if (st.headless_transport) {
      st.default_transport = st.headless_transport;
      return st.default_transport;
    }
    if (api == nullptr) return nullptr;
    auto session = RuntimeSession::create(api, RuntimeSession::default_config(0u, 1.0f, 1.0f, 1.0f));
    if (!session.has_value()) return nullptr;
    auto owned = std::make_shared<RuntimeSession>(std::move(*session));
    auto tx = std::make_shared<RuntimeRouterTransport>(*owned);
    st.headless_session = std::move(owned);
    st.headless_transport = tx;
    st.default_transport = tx;
    return st.default_transport;
  }

  /// Probes `nv_runtime_get_interface` in the current process image (unless `clear()` suppressed
  /// defaults) and installs a shared headless `RuntimeRouterTransport` when no default is set.
  [[nodiscard]] static std::shared_ptr<ServiceTransport> ensure_linked_runtime_transport() {
    {
      auto& st = state();
      std::lock_guard<std::mutex> lock(st.mu);
      if (st.default_transport) return st.default_transport;
      if (st.defaults_cleared) return nullptr;
    }
#if defined(__APPLE__) || defined(__linux__)
    void* sym = dlsym(RTLD_DEFAULT, "nv_runtime_get_interface");
    if (sym == nullptr) return nullptr;
    using GetIfaceFn = const NvRuntimeApi* (*)(uint32_t);
    GetIfaceFn get_iface = nullptr;
    std::memcpy(&get_iface, &sym, sizeof(get_iface));
    if (get_iface == nullptr) return nullptr;
    return ensure_headless_runtime_transport(get_iface(NV_RUNTIME_ABI_VERSION));
#else
    return nullptr;
#endif
  }

 private:
  struct TypedProvider {
    std::type_index type;
    std::shared_ptr<void> ptr;
  };
  struct TypedFactory {
    std::type_index type;
    std::function<std::shared_ptr<void>()> fn;
  };
  struct State {
    std::mutex mu;
    std::unordered_map<uint32_t, TypedProvider> providers;
    std::unordered_map<uint32_t, TypedFactory> default_provider_factories;
    std::unordered_map<uint32_t, TypedProvider> default_providers;
    std::unordered_map<uint32_t, std::function<void()>> default_module_loaders;
    std::unordered_set<uint32_t> loaded_modules;
    std::shared_ptr<ServiceTransport> default_transport;
    std::unordered_map<uint32_t, std::shared_ptr<ServiceTransport>> event_transports;
    std::unordered_map<uint32_t, std::function<std::shared_ptr<ServiceTransport>()>>
        default_event_factories;
    std::unordered_map<uint32_t, std::shared_ptr<ServiceTransport>> default_event_transports;
    std::shared_ptr<RuntimeSession> headless_session;
    std::shared_ptr<ServiceTransport> headless_transport;
    bool defaults_cleared = false;
  };

  NV_HOST_EXPORT static State& state() noexcept {
    static State* s = new State();
    return *s;
  }
};

/// RAII guard installing a `RuntimeRouterTransport` on `ServiceRegistry` for a live
/// `RuntimeSession` and cleanly shutting it down before the session is destroyed.
class DefaultTransportGuard final {
 public:
  DefaultTransportGuard() noexcept = default;
  explicit DefaultTransportGuard(const RuntimeSession& session) {
    if (session.valid()) {
      tx_ = std::make_shared<RuntimeRouterTransport>(session);
      ServiceRegistry::set_default_transport(tx_);
    }
  }
  ~DefaultTransportGuard() noexcept { reset(); }
  DefaultTransportGuard(const DefaultTransportGuard&) = delete;
  DefaultTransportGuard& operator=(const DefaultTransportGuard&) = delete;
  void reset() noexcept {
    if (tx_) {
      ServiceRegistry::clear_default_transport_if(tx_);
      tx_->shutdown();
      tx_.reset();
    }
  }

 private:
  std::shared_ptr<RuntimeRouterTransport> tx_;
};

}  // namespace nv::host
