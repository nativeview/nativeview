// NVE host runtime: Direct-First Hybrid FFI C++20 prelude (`ModStatus`, `DirectError`,
// `BytesSinkCollector`, `invoke_bytes_sink`, `push_direct_event`, and `SurfaceToken` helpers).
#pragma once

#include <cstddef>
#include <cstdint>
#include <limits>
#include <span>
#include <stdexcept>
#include <string>
#include <string_view>
#include <utility>
#include <vector>

#include "../generated/nve_abi.generated.h"
#include "wire_codec.hpp"

namespace nve::host {

/// Canonicalizes a `NveSurfaceToken` at FFI ingress (`surface_id == 0 => {0, 0}`).
[[nodiscard]] constexpr NveSurfaceToken canonicalize_surface_token(NveSurfaceToken token) noexcept {
  return token.surface_id == 0u ? NveSurfaceToken{0u, 0u} : token;
}

/// Exception thrown by generated C++20 direct-FFI clients on negative status or protocol violations.
class DirectError : public std::runtime_error {
 public:
  DirectError(int32_t code, const std::string& detail)
      : std::runtime_error(detail), code_(code) {}

  [[nodiscard]] int32_t code() const noexcept { return code_; }

 private:
  int32_t code_;
};

/// Single-shot C-ABI `NveBytesSink` receiver enforcing the Delta 2.1 strict protocol matrix:
/// rejects corrupt `(nullptr, len > 0)` slices, duplicate calls, and re-entrant invocations.
class BytesSinkCollector {
 public:
  static void callback(void* user_ctx, const uint8_t* ptr, size_t len) noexcept {
    if (user_ctx == nullptr) return;
    auto* self = static_cast<BytesSinkCollector*>(user_ctx);
    if (self->in_flight_) {
      self->violated_ = true;
      return;
    }
    if (self->called_) {
      self->violated_ = true;
      return;
    }
    self->in_flight_ = true;
    self->called_ = true;
    if ((len > 0u && ptr == nullptr) ||
        len > static_cast<size_t>(std::numeric_limits<ptrdiff_t>::max())) {
      self->violated_ = true;
      self->in_flight_ = false;
      return;
    }
    if (len > 0u) {
      try {
        self->buf_.assign(ptr, ptr + len);
      } catch (...) {
        self->violated_ = true;
      }
    }
    self->in_flight_ = false;
  }

  [[nodiscard]] bool violated() const noexcept { return violated_; }
  [[nodiscard]] bool called() const noexcept { return called_; }
  [[nodiscard]] std::span<const uint8_t> bytes() const noexcept { return buf_; }

  [[nodiscard]] std::vector<uint8_t> take_bytes() noexcept { return std::move(buf_); }

  [[nodiscard]] std::string take_string() const {
    if (!buf_.empty() && !nve_utf8_valid(buf_.data(), buf_.size())) {
      throw DirectError(NVE_MOD_CODEC, "direct FFI sink returned invalid UTF-8");
    }
    return std::string(reinterpret_cast<const char*>(buf_.data()), buf_.size());
  }

 private:
  std::vector<uint8_t> buf_;
  bool called_ = false;
  bool in_flight_ = false;
  bool violated_ = false;
};

/// Invokes a C-ABI `NveBytesSink` normalizing empty spans to `(nullptr, 0)`.
inline int32_t invoke_bytes_sink(
    NveBytesSink cb, void* ctx, std::span<const uint8_t> data) noexcept {
  if (cb == nullptr) return NVE_MOD_INVALID_ARG;
  const uint8_t* ptr = data.empty() ? nullptr : data.data();
  cb(ctx, ptr, data.size());
  return NVE_MOD_OK;
}

/// Invokes a C-ABI `NveBytesSink` with a UTF-8 string view, normalizing empty strings to `(nullptr, 0)`.
inline int32_t invoke_str_sink(NveBytesSink cb, void* ctx, std::string_view text) noexcept {
  return invoke_bytes_sink(
      cb, ctx, {reinterpret_cast<const uint8_t*>(text.data()), text.size()});
}

/// Invokes a C-ABI `NveAsyncBytesDone` normalizing empty spans to `(nullptr, 0)`.
inline void invoke_async_done(
    NveAsyncBytesDone done,
    void* ctx,
    uint64_t request_id,
    int32_t status,
    std::span<const uint8_t> data) noexcept {
  if (done == nullptr) return;
  const uint8_t* ptr = data.empty() ? nullptr : data.data();
  done(ctx, request_id, status, ptr, data.size());
}

/// Pushes one typed direct event through `NveDirectEventSink` with canonicalized `target`.
inline int32_t push_direct_event(
    NveDirectEventSink sink,
    NveSurfaceToken target,
    NveHostServiceId service_id,
    uint32_t event_id,
    bool retained,
    std::span<const uint8_t> payload) noexcept {
  if (sink.emit_fn == nullptr) return NVE_MOD_UNSUPPORTED;
  const uint32_t flags = retained ? NVE_DIRECT_EVENT_FLAG_RETAINED : 0u;
  const uint8_t* ptr = payload.empty() ? nullptr : payload.data();
  return sink.emit_fn(
      sink.sink_ctx, canonicalize_surface_token(target), service_id, event_id, flags, ptr, payload.size());
}

}  // namespace nve::host
