// NV host runtime: move-only, zero-per-call-allocation RAII typed handle (`nv::host::Handle<Tag>`)
// for serializable `HybridType::Handle` (`u64` on the wire, EXT-4).
#pragma once

#include <cstdint>
#include <memory>
#include <string>
#include <utility>

#include "service_transport.hpp"

namespace nv::host {

/// Move-only RAII wrapper around a non-zero `uint64_t` opaque handle ID.
///
/// Zero per-call allocation: `require_raw()` is a single branch, and the optional closer uses an
/// erased `(owner, fn)` pair rather than `std::function` to avoid per-handle heap allocation.
template <typename Tag>
class Handle final {
 public:
  using CloseFn = void (*)(void* owner, uint64_t raw) noexcept;

  Handle() noexcept = default;

  explicit Handle(uint64_t raw, std::shared_ptr<void> owner = {}, CloseFn close_fn = nullptr) noexcept
      : raw_(raw), owner_(std::move(owner)), close_fn_(close_fn) {}

  Handle(const Handle&) = delete;
  Handle& operator=(const Handle&) = delete;

  Handle(Handle&& other) noexcept
      : raw_(std::exchange(other.raw_, 0u)),
        owner_(std::move(other.owner_)),
        close_fn_(std::exchange(other.close_fn_, nullptr)) {}

  Handle& operator=(Handle&& other) noexcept {
    if (this != &other) {
      close_if_open();
      raw_ = std::exchange(other.raw_, 0u);
      owner_ = std::move(other.owner_);
      close_fn_ = std::exchange(other.close_fn_, nullptr);
    }
    return *this;
  }

  ~Handle() noexcept { close_if_open(); }

  [[nodiscard]] bool is_closed() const noexcept { return raw_ == 0u; }

  [[nodiscard]] bool operator==(const Handle& other) const noexcept { return raw_ == other.raw_; }

  /// Returns the underlying non-zero handle ID without allocating, or `NV_MOD_NULL_HANDLE` if closed.
  [[nodiscard]] Expected<uint64_t, DirectError> require_raw() const noexcept {
    if (raw_ == 0u) {
      return Unexpected<DirectError>(
          DirectError(NV_MOD_NULL_HANDLE, std::string(Tag::kName) + " already closed"));
    }
    return raw_;
  }

  /// Atomically marks this handle closed and returns its raw ID (used when explicitly invoking a
  /// service's destroy method so the destructor will not double-close).
  [[nodiscard]] Expected<uint64_t, DirectError> take_raw() noexcept {
    if (raw_ == 0u) {
      return Unexpected<DirectError>(
          DirectError(NV_MOD_NULL_HANDLE, std::string(Tag::kName) + " already closed"));
    }
    const uint64_t id = std::exchange(raw_, 0u);
    owner_.reset();
    close_fn_ = nullptr;
    return id;
  }

  /// Explicitly closes this handle and invokes its bound closer. Calling `close()` twice returns
  /// `Unexpected(DirectError(NV_MOD_NULL_HANDLE, ...))`.
  [[nodiscard]] Expected<void, DirectError> close() noexcept {
    if (raw_ == 0u) {
      return Unexpected<DirectError>(
          DirectError(NV_MOD_NULL_HANDLE, std::string(Tag::kName) + " already closed"));
    }
    const uint64_t id = std::exchange(raw_, 0u);
    auto owner = std::move(owner_);
    const CloseFn fn = std::exchange(close_fn_, nullptr);
    if (fn != nullptr) {
      fn(owner.get(), id);
    }
    return {};
  }

  /// Binds (or replaces) the RAII closer invoked by `close()` and `~Handle()`.
  void bind_closer(std::shared_ptr<void> owner, CloseFn close_fn) noexcept {
    if (raw_ == 0u) return;
    owner_ = std::move(owner);
    close_fn_ = close_fn;
  }

 private:
  void close_if_open() noexcept {
    if (raw_ != 0u) {
      const uint64_t id = std::exchange(raw_, 0u);
      auto owner = std::move(owner_);
      const CloseFn fn = std::exchange(close_fn_, nullptr);
      if (fn != nullptr) {
        fn(owner.get(), id);
      }
    }
  }

  uint64_t raw_ = 0u;
  std::shared_ptr<void> owner_{};
  CloseFn close_fn_ = nullptr;
};

}  // namespace nv::host
