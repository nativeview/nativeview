// Shared static auto-registration helper for Direct-FFI OS module leaves (`ServiceRegistry`).
#pragma once

#include <nv/host/service_registry.hpp>

#include <condition_variable>
#include <cstdint>
#include <memory>
#include <mutex>
#include <thread>

namespace nv::os_modules {

/// Event-hub wiring mode for `AutoRegisterOsModule`.
enum class AutoRegisterEventMode : uint8_t {
  /// Register only the lazy singleton provider factory (no event transport).
  None,
  /// Register a fresh `Host` factory and an independent `LocalEventHub` transport.
  StatelessWithHub,
  /// Lazy singleton `Host` wired to a shared `LocalEventHub`. When `attach` is provided, `Host` is
  /// constructed with an empty sink under lock and `attach(*host, hub->direct_event_sink())` runs
  /// once outside the lock so synchronous initial emissions never deadlock or double-fire.
  SharedHubCtor,
  /// Lazy default-constructed `Host` singleton; event transport creates a shared `LocalEventHub`
  /// and runs `attach(*host, hub->direct_event_sink())` once outside the lock.
  BindSinkAfterCreate,
};

/// Static-init registrar for an OS module leaf's default `ServiceRegistry` provider and optional
/// `LocalEventHub` event transport.
template <class Provider, class Host, uint32_t ServiceId,
          AutoRegisterEventMode Mode = AutoRegisterEventMode::None>
struct AutoRegisterOsModule final {
  using AttachSinkFn = void (*)(Host&, NvDirectEventSink);

  explicit AutoRegisterOsModule(AttachSinkFn attach = nullptr) {
    (void)attach;
    if constexpr (Mode == AutoRegisterEventMode::StatelessWithHub) {
      nv::host::ServiceRegistry::register_default_provider_factory<Provider>(
          ServiceId, []() -> std::shared_ptr<Provider> { return std::make_shared<Host>(); });
      nv::host::ServiceRegistry::register_default_event_transport_factory(
          ServiceId, []() -> std::shared_ptr<nv::host::ServiceTransport> {
            return std::make_shared<nv::host::LocalEventHub>();
          });
    } else {
      auto state = std::make_shared<SharedState>();
      nv::host::ServiceRegistry::register_default_provider_factory<Provider>(
          ServiceId, [state, attach]() -> std::shared_ptr<Provider> {
            (void)attach;
            if constexpr (Mode == AutoRegisterEventMode::SharedHubCtor) {
              if (attach != nullptr) {
                std::shared_ptr<Host> host;
                std::shared_ptr<nv::host::LocalEventHub> hub;
                {
                  std::lock_guard<std::mutex> lock(state->mu);
                  if (!state->hub) state->hub = std::make_shared<nv::host::LocalEventHub>();
                  if (!state->host) {
                    state->host = std::make_shared<Host>(NvDirectEventSink{nullptr, nullptr});
                  }
                  host = state->host;
                  hub = state->hub;
                }
                ensure_attached(state, attach, *host, *hub);
                // Alias `state` so the retained `LocalEventHub` always outlives any returned `Provider`.
                return std::shared_ptr<Provider>(state, host.get());
              }
              const std::thread::id self = std::this_thread::get_id();
              std::unique_lock<std::mutex> lock(state->mu);
              if (!state->hub) state->hub = std::make_shared<nv::host::LocalEventHub>();
              while (!state->host && state->host_creating) {
                if (state->host_owner == self) return nullptr;
                state->cv.wait(lock);
              }
              if (!state->host) {
                state->host_creating = true;
                state->host_owner = self;
                auto hub = state->hub;
                lock.unlock();
                std::shared_ptr<Host> created;
                try {
                  created = std::make_shared<Host>(hub->direct_event_sink());
                } catch (...) {
                  lock.lock();
                  state->host_creating = false;
                  state->host_owner = {};
                  lock.unlock();
                  state->cv.notify_all();
                  throw;
                }
                lock.lock();
                state->host = std::move(created);
                state->host_creating = false;
                state->host_owner = {};
                auto* raw = state->host.get();
                lock.unlock();
                state->cv.notify_all();
                return std::shared_ptr<Provider>(state, raw);
              }
              return std::shared_ptr<Provider>(state, state->host.get());
            } else {
              std::lock_guard<std::mutex> lock(state->mu);
              if (!state->host) state->host = std::make_shared<Host>();
              return std::shared_ptr<Provider>(state, state->host.get());
            }
          });
      if constexpr (Mode == AutoRegisterEventMode::SharedHubCtor ||
                    Mode == AutoRegisterEventMode::BindSinkAfterCreate) {
        nv::host::ServiceRegistry::register_default_event_transport_factory(
            ServiceId, [state, attach]() -> std::shared_ptr<nv::host::ServiceTransport> {
              std::shared_ptr<Host> host;
              std::shared_ptr<nv::host::LocalEventHub> hub;
              {
                std::lock_guard<std::mutex> lock(state->mu);
                if (!state->hub) state->hub = std::make_shared<nv::host::LocalEventHub>();
                if constexpr (Mode == AutoRegisterEventMode::BindSinkAfterCreate) {
                  if (!state->host) state->host = std::make_shared<Host>();
                }
                host = state->host;
                hub = state->hub;
              }
              if (host) ensure_attached(state, attach, *host, *hub);
              return hub;
            });
      }
    }
  }

 private:
  enum class AttachState : uint8_t { Idle, InProgress, Done };

  struct SharedState {
    std::mutex mu;
    std::condition_variable cv;
    // Declared before `host` so teardown always destroys `host` before `hub`.
    std::shared_ptr<nv::host::LocalEventHub> hub;
    std::shared_ptr<Host> host;
    bool host_creating = false;
    std::thread::id host_owner{};
    AttachState attach_state = AttachState::Idle;
    std::thread::id attach_owner{};
  };

  static void ensure_attached(const std::shared_ptr<SharedState>& state, AttachSinkFn attach,
                              Host& host, nv::host::LocalEventHub& hub) {
    if (attach == nullptr) return;
    const std::thread::id self = std::this_thread::get_id();
    std::unique_lock<std::mutex> lock(state->mu);
    while (state->attach_state == AttachState::InProgress) {
      if (state->attach_owner == self) return;
      state->cv.wait(lock);
    }
    if (state->attach_state == AttachState::Done) return;
    state->attach_state = AttachState::InProgress;
    state->attach_owner = self;
    lock.unlock();
    try {
      attach(host, hub.direct_event_sink());
    } catch (...) {
      lock.lock();
      state->attach_state = AttachState::Idle;
      state->attach_owner = {};
      lock.unlock();
      state->cv.notify_all();
      throw;
    }
    lock.lock();
    state->attach_state = AttachState::Done;
    state->attach_owner = {};
    lock.unlock();
    state->cv.notify_all();
  }
};

}  // namespace nv::os_modules
