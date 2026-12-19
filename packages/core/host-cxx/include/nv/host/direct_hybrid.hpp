// NV host runtime: Direct-First Hybrid FFI C++20 prelude (`ModStatus`, `DirectError`,
// `BytesSinkCollector`, `invoke_bytes_sink`, `push_direct_event`, and `SurfaceToken` helpers).
#pragma once

#include <atomic>
#include <cstddef>
#include <cstdint>
#include <cstring>
#include <exception>
#include <limits>
#include <memory>
#include <mutex>
#include <optional>
#include <span>
#include <stdexcept>
#include <string>
#include <string_view>
#include <type_traits>
#include <unordered_map>
#include <utility>
#include <vector>

#include "../generated/nv_abi.generated.h"
#include "box.hpp"
#include "wire_codec.hpp"

namespace nv::host {

/// Canonicalizes a `NvSurfaceToken` at FFI ingress (`surface_id == 0 => {0, 0}`).
[[nodiscard]] constexpr NvSurfaceToken canonicalize_surface_token(NvSurfaceToken token) noexcept {
  return token.surface_id == 0u ? NvSurfaceToken{0u, 0u} : token;
}

/// Validates a foreign `(ptr, len)` byte slice against null-with-nonzero-length and `PTRDIFF_MAX`.
[[nodiscard]] constexpr bool valid_slice(const uint8_t* ptr, size_t len) noexcept {
  return (len == 0u || ptr != nullptr) &&
         len <= static_cast<size_t>(std::numeric_limits<ptrdiff_t>::max());
}

/// Returns `true` iff `raw` is a valid `NvModStatus` discriminant.
[[nodiscard]] constexpr bool is_valid_mod_status(int32_t raw) noexcept {
  return raw >= NV_MOD_CODEC && raw <= NV_MOD_OK_NONE;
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

/// Throws `DirectError` for an OS core status other than `NV_MOD_OK` (a non-negative non-OK
/// status is not an error code a client understands, so it surfaces as `NV_MOD_INTERNAL_ERROR`).
inline void throw_if_status_error(int32_t rc, const char* context) {
  if (rc != NV_MOD_OK) throw DirectError(rc < 0 ? rc : NV_MOD_INTERNAL_ERROR, context);
}

/// `s` as a C `(ptr, len)` byte pointer: `nullptr` for an empty view.
[[nodiscard]] inline const uint8_t* bytes_or_null(std::string_view s) noexcept {
  return s.empty() ? nullptr : reinterpret_cast<const uint8_t*>(s.data());
}

/// Decodes a raw `uint8_t` boolean across FFI, rejecting values `> 1`.
[[nodiscard]] inline bool decode_bool_abi(uint8_t raw) {
  if (raw > 1u) {
    throw DirectError(NV_MOD_CODEC, "direct FFI received invalid bool byte");
  }
  return raw != 0u;
}

/// Decodes a raw `int32_t` into `NvModStatus`, rejecting unknown discriminants.
[[nodiscard]] inline NvModStatus decode_mod_status_abi(int32_t raw) {
  if (!is_valid_mod_status(raw)) {
    throw DirectError(NV_MOD_CODEC, "direct FFI received invalid NvModStatus");
  }
  return static_cast<NvModStatus>(raw);
}

namespace detail {

class DirectAsyncBoxBase {
 public:
  virtual ~DirectAsyncBoxBase() = default;
  virtual void deliver_raw(
      uint64_t req_id, int32_t status, const uint8_t* ptr, size_t len) noexcept = 0;
};

/// Process-wide mutex-guarded integer-handle registry for `DirectAsyncBox`.
/// Passing opaque monotonic `uintptr_t` IDs (never raw heap pointers) across C `done_ctx`
/// eliminates concurrent double-free and UAF races between `trampoline`, `finish_start`,
/// duplicate completions, and late foreign callbacks.
class DirectAsyncRegistry final {
 public:
  static DirectAsyncRegistry& global() noexcept {
    static auto* const kInstance = new DirectAsyncRegistry();
    return *kInstance;
  }

  [[nodiscard]] void* insert(std::shared_ptr<DirectAsyncBoxBase> box) {
    std::lock_guard<std::mutex> lock(mu_);
    uintptr_t id = next_id_++;
    if (id == 0u) id = next_id_++;
    while (entries_.find(id) != entries_.end()) {
      id = next_id_++;
      if (id == 0u) id = next_id_++;
    }
    entries_.emplace(id, std::move(box));
    return reinterpret_cast<void*>(id);
  }

  [[nodiscard]] std::shared_ptr<DirectAsyncBoxBase> take(void* raw_ctx) noexcept {
    if (raw_ctx == nullptr) return nullptr;
    const uintptr_t id = reinterpret_cast<uintptr_t>(raw_ctx);
    std::lock_guard<std::mutex> lock(mu_);
    auto it = entries_.find(id);
    if (it == entries_.end()) return nullptr;
    auto box = std::move(it->second);
    entries_.erase(it);
    return box;
  }

 private:
  std::mutex mu_;
  uintptr_t next_id_ = 1u;
  std::unordered_map<uintptr_t, std::shared_ptr<DirectAsyncBoxBase>> entries_;
};

}  // namespace detail

/// Thread-safe, single-shot, exception-safe async completion owner for C++20 direct-FFI clients.
/// Guarantees at-most-once callback invocation and zero double-free/UAF/leak across synchronous
/// completions, concurrent background-thread completions, duplicate/late foreign callbacks,
/// throwing user callbacks, and non-zero start codes.
template <typename Fn>
class DirectAsyncBox final : public detail::DirectAsyncBoxBase {
 public:
  explicit DirectAsyncBox(Fn fn) : fn_(std::move(fn)) {}

  [[nodiscard]] static std::shared_ptr<DirectAsyncBox> create(Fn fn) {
    return std::make_shared<DirectAsyncBox>(std::move(fn));
  }

  /// Registers `box` in the process-wide integer-ID table and returns its non-dereferenced handle
  /// to pass as `done_ctx` to an async C-ABI entry point.
  [[nodiscard]] static void* retain_raw(const std::shared_ptr<DirectAsyncBox>& box) {
    return detail::DirectAsyncRegistry::global().insert(box);
  }

  /// C-ABI `NvAsyncBytesDone` trampoline: claims the handle at most once and delivers outside lock.
  static void trampoline(
      void* raw_ctx, uint64_t req_id, int32_t status, const uint8_t* ptr, size_t len) noexcept {
    auto box = detail::DirectAsyncRegistry::global().take(raw_ctx);
    if (box) {
      box->deliver_raw(req_id, status, ptr, len);
    }
  }

  /// Finishes the synchronous start call: if `start_rc != NV_MOD_OK`, maps positive invalid
  /// statuses to `NV_MOD_CODEC`, claims `raw_ctx` iff `trampoline` did not already claim it, and
  /// delivers the error at most once.
  void finish_start(void* raw_ctx, uint64_t req_id, int32_t start_rc) noexcept {
    if (start_rc == NV_MOD_OK) return;
    const int32_t err_st = start_rc < 0 ? start_rc : NV_MOD_CODEC;
    auto box = detail::DirectAsyncRegistry::global().take(raw_ctx);
    if (box) {
      box->deliver_raw(req_id, err_st, nullptr, 0u);
    }
  }

 private:
  void deliver_raw(
      uint64_t req_id, int32_t status, const uint8_t* ptr, size_t len) noexcept override {
    if (!done_.test_and_set(std::memory_order_acq_rel)) {
      invoke_safe(req_id, status, ptr, len);
    }
  }

  void invoke_safe(uint64_t req_id, int32_t status, const uint8_t* ptr, size_t len) noexcept {
    try {
      auto fn = std::move(fn_);
      fn(req_id, status, ptr, len);
    } catch (...) {
    }
  }

  std::atomic_flag done_ = ATOMIC_FLAG_INIT;
  Fn fn_;
};

/// Delta 2.1 strict single-shot / non-reentrant / valid-slice protocol state machine shared by
/// `BorrowedBytesSink` (zero-copy visitor) and `BytesSinkCollector` (owning buffer).
namespace detail {

struct BytesSinkProtocol {
  bool called = false;
  bool in_flight = false;
  bool violated = false;

  [[nodiscard]] bool begin(const uint8_t* ptr, size_t len) noexcept {
    if (in_flight || called) {
      violated = true;
      return false;
    }
    in_flight = true;
    called = true;
    if (!valid_slice(ptr, len)) {
      violated = true;
      in_flight = false;
      return false;
    }
    return true;
  }

  void end() noexcept { in_flight = false; }
};

}  // namespace detail

/// Zero-copy, zero-allocation single-shot C-ABI `NvBytesSink` receiver enforcing the Delta 2.1
/// strict protocol matrix (rejects corrupt `(nullptr, len > 0)` slices, duplicate calls, and
/// re-entrant invocations). Invokes `fn(std::span<const uint8_t>)` synchronously on the caller's
/// stack directly over the borrowed native buffer without copying or heap-allocating an
/// intermediate buffer. Any exception thrown by `fn` is captured inside the `noexcept` C callback
/// and rethrown via `rethrow_if_exception()` once the C call returns.
template <typename Fn>
class BorrowedBytesSink {
 public:
  explicit BorrowedBytesSink(Fn fn) noexcept(std::is_nothrow_constructible_v<Fn, Fn&&>)
      : fn_(std::forward<Fn>(fn)) {}

  static void callback(void* user_ctx, const uint8_t* ptr, size_t len) noexcept {
    if (user_ctx == nullptr) return;
    auto* self = static_cast<BorrowedBytesSink*>(user_ctx);
    if (!self->proto_.begin(ptr, len)) return;
    const std::span<const uint8_t> view =
        len == 0u ? std::span<const uint8_t>{} : std::span<const uint8_t>(ptr, len);
    try {
      self->fn_(view);
    } catch (...) {
      self->exception_ = std::current_exception();
    }
    self->proto_.end();
  }

  [[nodiscard]] bool violated() const noexcept { return proto_.violated; }
  [[nodiscard]] bool called() const noexcept { return proto_.called; }
  [[nodiscard]] bool has_exception() const noexcept { return exception_ != nullptr; }
  void rethrow_if_exception() const {
    if (exception_) std::rethrow_exception(exception_);
  }

 private:
  Fn fn_;
  std::exception_ptr exception_{};
  detail::BytesSinkProtocol proto_{};
};

template <typename Fn>
BorrowedBytesSink(Fn) -> BorrowedBytesSink<Fn>;

/// Invokes a synchronous C-ABI entry point `call(NvBytesSink cb, void* ctx) -> int32_t` with zero
/// intermediate copy or heap allocation, forwarding the borrowed native `std::span<const uint8_t>`
/// straight to `visit`. Enforces the Delta 2.1 strict protocol matrix (single-shot, non-reentrant,
/// valid slice, `NV_MOD_OK` requires a sink call, `NV_MOD_OK_NONE` forbids a sink call) and
/// rethrows any exception thrown by `visit` after the C call returns.
template <typename Call, typename Visitor>
[[nodiscard]] inline int32_t invoke_borrow(Call&& call, Visitor&& visit) {
  BorrowedBytesSink<Visitor&> sink(visit);
  const int32_t st = std::forward<Call>(call)(&BorrowedBytesSink<Visitor&>::callback, &sink);
  if (sink.violated()) return NV_MOD_CODEC;
  sink.rethrow_if_exception();
  if (st == NV_MOD_OK && !sink.called()) return NV_MOD_CODEC;
  if (st == NV_MOD_OK_NONE && sink.called()) return NV_MOD_CODEC;
  return st;
}

/// Single-shot C-ABI `NvBytesSink` receiver enforcing the Delta 2.1 strict protocol matrix:
/// rejects corrupt `(nullptr, len > 0)` slices, duplicate calls, and re-entrant invocations.
/// Prefer `invoke_borrow` / `BorrowedBytesSink` whenever the caller decodes or consumes the
/// payload synchronously, avoiding intermediate copies and heap allocations.
class BytesSinkCollector {
 public:
  static void callback(void* user_ctx, const uint8_t* ptr, size_t len) noexcept {
    if (user_ctx == nullptr) return;
    auto* self = static_cast<BytesSinkCollector*>(user_ctx);
    if (!self->proto_.begin(ptr, len)) return;
    if (len > 0u) {
      if (len <= kInlineCap) {
        std::memcpy(self->inline_, ptr, len);
        self->inline_len_ = len;
        self->used_heap_ = false;
      } else {
        try {
          self->buf_.assign(ptr, ptr + len);
          self->used_heap_ = true;
        } catch (...) {
          self->proto_.violated = true;
        }
      }
    }
    self->proto_.end();
  }

  [[nodiscard]] bool violated() const noexcept { return proto_.violated; }
  [[nodiscard]] bool called() const noexcept { return proto_.called; }
  [[nodiscard]] std::span<const uint8_t> bytes() const noexcept {
    return used_heap_ ? std::span<const uint8_t>(buf_)
                      : std::span<const uint8_t>(inline_, inline_len_);
  }

  [[nodiscard]] std::vector<uint8_t> take_bytes() {
    if (used_heap_) {
      used_heap_ = false;
      return std::move(buf_);
    }
    std::vector<uint8_t> out(inline_, inline_ + inline_len_);
    inline_len_ = 0u;
    return out;
  }

  [[nodiscard]] std::string take_string() {
    const auto sp = bytes();
    if (!sp.empty() && !nv_utf8_valid(sp.data(), sp.size())) {
      throw DirectError(NV_MOD_CODEC, "direct FFI sink returned invalid UTF-8");
    }
    std::string out(reinterpret_cast<const char*>(sp.data()), sp.size());
    buf_.clear();
    inline_len_ = 0u;
    used_heap_ = false;
    return out;
  }

 private:
  static constexpr size_t kInlineCap = 256u;
  uint8_t inline_[kInlineCap];  // uninitialized until `inline_len_` bytes are written
  size_t inline_len_ = 0u;
  bool used_heap_ = false;
  std::vector<uint8_t> buf_;
  detail::BytesSinkProtocol proto_{};
};

/// Invokes a C-ABI `NvBytesSink` normalizing empty spans to `(nullptr, 0)`.
inline int32_t invoke_bytes_sink(
    NvBytesSink cb, void* ctx, std::span<const uint8_t> data) noexcept {
  if (cb == nullptr) return NV_MOD_INVALID_ARG;
  const uint8_t* ptr = data.empty() ? nullptr : data.data();
  cb(ctx, ptr, data.size());
  return NV_MOD_OK;
}

/// Invokes a C-ABI `NvBytesSink` with a UTF-8 string view, normalizing empty strings to `(nullptr, 0)`.
inline int32_t invoke_str_sink(NvBytesSink cb, void* ctx, std::string_view text) noexcept {
  return invoke_bytes_sink(
      cb, ctx, {reinterpret_cast<const uint8_t*>(text.data()), text.size()});
}

/// Invokes a C-ABI `NvAsyncBytesDone` normalizing empty spans to `(nullptr, 0)`.
inline void invoke_async_done(
    NvAsyncBytesDone done,
    void* ctx,
    uint64_t request_id,
    int32_t status,
    std::span<const uint8_t> data) noexcept {
  if (done == nullptr) return;
  const uint8_t* ptr = data.empty() ? nullptr : data.data();
  done(ctx, request_id, status, ptr, data.size());
}

/// Pushes one typed direct event through `NvDirectEventSink` with canonicalized `target`.
inline int32_t push_direct_event(
    NvDirectEventSink sink,
    NvSurfaceToken target,
    NvHostServiceId service_id,
    uint32_t event_id,
    bool retained,
    std::span<const uint8_t> payload) noexcept {
  if (sink.emit_fn == nullptr) return NV_MOD_UNSUPPORTED;
  const uint32_t flags = retained ? NV_DIRECT_EVENT_FLAG_RETAINED : 0u;
  const uint8_t* ptr = payload.empty() ? nullptr : payload.data();
  return sink.emit_fn(
      sink.sink_ctx, canonicalize_surface_token(target), service_id, event_id, flags, ptr, payload.size());
}

/// Process-wide cancellation-safe `Option<T>` async wire adapter for C++ `wire_to_direct_*`.
class WireOptionAsyncRegistry final {
 public:
  static WireOptionAsyncRegistry& global() noexcept {
    static auto* const kInstance = new WireOptionAsyncRegistry();
    return *kInstance;
  }

  void insert(uint64_t request_id, NvAsyncBytesDone on_done, void* done_ctx) {
    std::lock_guard<std::mutex> lock(mu_);
    entries_[request_id] = Entry{on_done, done_ctx};
  }

  void cancel(uint64_t request_id) noexcept {
    std::lock_guard<std::mutex> lock(mu_);
    entries_.erase(request_id);
  }

  static void trampoline(
      void* /*user_ctx*/, uint64_t request_id, int32_t status, const uint8_t* ptr, size_t len) noexcept {
    Entry entry{};
    {
      auto& self = global();
      std::lock_guard<std::mutex> lock(self.mu_);
      const auto it = self.entries_.find(request_id);
      if (it == self.entries_.end()) return;
      entry = it->second;
      self.entries_.erase(it);
    }
    if (entry.on_done == nullptr) return;
    if (status == NV_MOD_OK_NONE) {
      static constexpr uint8_t kNone = 0u;
      invoke_async_done(entry.on_done, entry.done_ctx, request_id, NV_MOD_OK, {&kNone, 1u});
      return;
    }
    if (status < 0) {
      const std::span<const uint8_t> sp =
          valid_slice(ptr, len) && len > 0u ? std::span<const uint8_t>(ptr, len) : std::span<const uint8_t>{};
      invoke_async_done(entry.on_done, entry.done_ctx, request_id, status, sp);
      return;
    }
    if (status != NV_MOD_OK) {
      invoke_async_done(entry.on_done, entry.done_ctx, request_id, NV_MOD_CODEC, {});
      return;
    }
    if (!valid_slice(ptr, len)) {
      invoke_async_done(entry.on_done, entry.done_ctx, request_id, NV_MOD_CODEC, {});
      return;
    }
    try {
      if (1u + len <= 256u) {
        uint8_t stack[256];
        stack[0] = 1u;
        if (len > 0u) std::memcpy(stack + 1u, ptr, len);
        invoke_async_done(entry.on_done, entry.done_ctx, request_id, NV_MOD_OK, {stack, 1u + len});
      } else {
        std::vector<uint8_t> framed(1u + len);
        framed[0] = 1u;
        if (len > 0u) std::memcpy(framed.data() + 1u, ptr, len);
        invoke_async_done(entry.on_done, entry.done_ctx, request_id, NV_MOD_OK, framed);
      }
    } catch (...) {
      invoke_async_done(entry.on_done, entry.done_ctx, request_id, NV_MOD_INTERNAL_ERROR, {});
    }
  }

 private:
  struct Entry {
    NvAsyncBytesDone on_done = nullptr;
    void* done_ctx = nullptr;
  };
  std::mutex mu_;
  std::unordered_map<uint64_t, Entry> entries_;
};

}  // namespace nv::host

#include "detail/direct_batch.hpp"
