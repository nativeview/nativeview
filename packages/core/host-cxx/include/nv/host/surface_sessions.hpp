// NV host runtime: surface-scoped session registry shared by every Direct-FFI module whose
// sessions belong to one surface (`NvSurfaceToken`): `surface_matches`, `SessionTable`, and the
// registry helpers hosts build their `closeSession` / `onSurfaceTeardown` from.
#pragma once

#include "direct_hybrid.hpp"

#include <cstddef>
#include <cstdint>
#include <memory>
#include <mutex>
#include <unordered_map>
#include <utility>
#include <vector>

namespace nv::host {

/// Returns `true` when `caller` may access a session owned by `owner`. The surface token
/// `{0, 0}` is the unscoped wildcard on either side (matching Apple and the Rust memory hosts).
[[nodiscard]] constexpr bool surface_matches(NvSurfaceToken owner, NvSurfaceToken caller) noexcept {
  if (caller.surface_id == 0u || owner.surface_id == 0u) return true;
  return owner.surface_id == caller.surface_id && owner.reload_gen == caller.reload_gen;
}

/// Thread-safe surface-scoped registry mapping non-zero `session_id` -> `std::shared_ptr<SessionT>`.
///
/// `SessionT` exposes `uint32_t session_id` and `NvSurfaceToken owner`. `kNotFound` is the
/// `NV_MOD_NOT_FOUND` message `require` / `take_required` throw for an unknown or foreign session.
template <class SessionT, const char* kNotFound>
class SessionTable final {
 public:
  using Ptr = std::shared_ptr<SessionT>;

  uint32_t insert(NvSurfaceToken owner, Ptr session) {
    std::lock_guard<std::mutex> lock(mu_);
    uint32_t id = next_id();
    while (sessions_.find(id) != sessions_.end()) id = next_id();
    session->session_id = id;
    session->owner = owner;
    sessions_.emplace(id, std::move(session));
    return id;
  }

  [[nodiscard]] Ptr find_any(uint32_t session_id) const {
    if (session_id == 0u) return nullptr;
    std::lock_guard<std::mutex> lock(mu_);
    const auto it = sessions_.find(session_id);
    return it != sessions_.end() ? it->second : nullptr;
  }

  [[nodiscard]] Ptr find_for_surface(NvSurfaceToken caller, uint32_t session_id) const {
    auto s = find_any(session_id);
    return s && surface_matches(s->owner, caller) ? s : nullptr;
  }

  /// `find_for_surface`, throwing `DirectError(NV_MOD_NOT_FOUND)` when absent.
  [[nodiscard]] Ptr require(NvSurfaceToken caller, uint32_t session_id) const {
    return or_not_found(find_for_surface(caller, session_id));
  }

  [[nodiscard]] Ptr take_for_surface(NvSurfaceToken caller, uint32_t session_id) {
    if (session_id == 0u) return nullptr;
    std::lock_guard<std::mutex> lock(mu_);
    const auto it = sessions_.find(session_id);
    if (it == sessions_.end() || !surface_matches(it->second->owner, caller)) return nullptr;
    auto out = std::move(it->second);
    sessions_.erase(it);
    return out;
  }

  /// `take_for_surface`, throwing `DirectError(NV_MOD_NOT_FOUND)` when absent.
  [[nodiscard]] Ptr take_required(NvSurfaceToken caller, uint32_t session_id) {
    return or_not_found(take_for_surface(caller, session_id));
  }

  /// Removes every session owned by exactly `surface` (the wildcard surface owns nothing).
  [[nodiscard]] std::vector<Ptr> take_by_surface(NvSurfaceToken surface) {
    return take_if([surface](const SessionT& s) {
      return surface.surface_id != 0u && s.owner.surface_id == surface.surface_id &&
             s.owner.reload_gen == surface.reload_gen;
    });
  }

  [[nodiscard]] std::vector<Ptr> take_all() {
    return take_if([](const SessionT&) { return true; });
  }

  [[nodiscard]] size_t count() const noexcept {
    std::lock_guard<std::mutex> lock(mu_);
    return sessions_.size();
  }

 private:
  uint32_t next_id() noexcept {
    uint32_t id = next_id_++;
    return id != 0u ? id : next_id_++;
  }

  [[nodiscard]] static Ptr or_not_found(Ptr s) {
    if (!s) throw DirectError(NV_MOD_NOT_FOUND, kNotFound);
    return s;
  }

  template <class Pred>
  [[nodiscard]] std::vector<Ptr> take_if(Pred pred) {
    std::vector<Ptr> removed;
    std::lock_guard<std::mutex> lock(mu_);
    for (auto it = sessions_.begin(); it != sessions_.end();) {
      if (pred(*it->second)) {
        removed.push_back(std::move(it->second));
        it = sessions_.erase(it);
      } else {
        ++it;
      }
    }
    return removed;
  }

  mutable std::mutex mu_;
  uint32_t next_id_ = 1u;
  std::unordered_map<uint32_t, Ptr> sessions_;
};

/// Registry operations of a host whose registry holds `sessions_` (a `SessionTable`) and tears a
/// removed session down with `teardown_session(const std::shared_ptr<SessionT>&)`.
struct SessionRegistryOps final {
  /// Removes `session_id` for `caller` and tears it down; throws `NV_MOD_NOT_FOUND` when absent.
  template <class Registry>
  static void close(Registry& registry, NvSurfaceToken caller, uint32_t session_id) {
    registry.teardown_session(registry.sessions_.take_required(caller, session_id));
  }

  /// Tears down every session `surface` owns (a null registry owns none).
  template <class Registry>
  static void teardown_surface(const std::shared_ptr<Registry>& registry,
                               NvSurfaceToken surface) noexcept {
    if (!registry) return;
    for (auto& s : registry->sessions_.take_by_surface(surface)) registry->teardown_session(s);
  }

  /// Tears down every remaining session (registry shutdown).
  template <class Registry>
  static void teardown_all(Registry& registry) noexcept {
    for (auto& s : registry.sessions_.take_all()) registry.teardown_session(s);
  }

  template <class Registry>
  [[nodiscard]] static size_t count(const std::shared_ptr<Registry>& registry) noexcept {
    return registry ? registry->sessions_.count() : 0u;
  }
};

}  // namespace nv::host
