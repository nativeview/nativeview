// NVE host runtime: Direct-First Hybrid FFI C++20 prelude (`ModStatus`, `DirectError`,
// `BytesSinkCollector`, `invoke_bytes_sink`, `push_direct_event`, and `SurfaceToken` helpers).
#pragma once

#include <atomic>
#include <cstddef>
#include <cstdint>
#include <cstring>
#include <limits>
#include <memory>
#include <mutex>
#include <optional>
#include <span>
#include <stdexcept>
#include <string>
#include <string_view>
#include <unordered_map>
#include <utility>
#include <vector>

#include "../generated/nve_abi.generated.h"
#include "wire_codec.hpp"

namespace nve::host {

/// Canonicalizes a `NveSurfaceToken` at FFI ingress (`surface_id == 0 => {0, 0}`).
[[nodiscard]] constexpr NveSurfaceToken canonicalize_surface_token(NveSurfaceToken token) noexcept {
  return token.surface_id == 0u ? NveSurfaceToken{0u, 0u} : token;
}

/// Validates a foreign `(ptr, len)` byte slice against null-with-nonzero-length and `PTRDIFF_MAX`.
[[nodiscard]] constexpr bool valid_slice(const uint8_t* ptr, size_t len) noexcept {
  return (len == 0u || ptr != nullptr) &&
         len <= static_cast<size_t>(std::numeric_limits<ptrdiff_t>::max());
}

/// Returns `true` iff `raw` is a valid `NveModStatus` discriminant.
[[nodiscard]] constexpr bool is_valid_mod_status(int32_t raw) noexcept {
  return raw >= NVE_MOD_CODEC && raw <= NVE_MOD_OK_NONE;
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

/// Decodes a raw `uint8_t` boolean across FFI, rejecting values `> 1`.
[[nodiscard]] inline bool decode_bool_abi(uint8_t raw) {
  if (raw > 1u) {
    throw DirectError(NVE_MOD_CODEC, "direct FFI received invalid bool byte");
  }
  return raw != 0u;
}

/// Decodes a raw `int32_t` into `NveModStatus`, rejecting unknown discriminants.
[[nodiscard]] inline NveModStatus decode_mod_status_abi(int32_t raw) {
  if (!is_valid_mod_status(raw)) {
    throw DirectError(NVE_MOD_CODEC, "direct FFI received invalid NveModStatus");
  }
  return static_cast<NveModStatus>(raw);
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

  /// C-ABI `NveAsyncBytesDone` trampoline: claims the handle at most once and delivers outside lock.
  static void trampoline(
      void* raw_ctx, uint64_t req_id, int32_t status, const uint8_t* ptr, size_t len) noexcept {
    auto box = detail::DirectAsyncRegistry::global().take(raw_ctx);
    if (box) {
      box->deliver_raw(req_id, status, ptr, len);
    }
  }

  /// Finishes the synchronous start call: if `start_rc != NVE_MOD_OK`, maps positive invalid
  /// statuses to `NVE_MOD_CODEC`, claims `raw_ctx` iff `trampoline` did not already claim it, and
  /// delivers the error at most once.
  void finish_start(void* raw_ctx, uint64_t req_id, int32_t start_rc) noexcept {
    if (start_rc == NVE_MOD_OK) return;
    const int32_t err_st = start_rc < 0 ? start_rc : NVE_MOD_CODEC;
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
    if (!valid_slice(ptr, len)) {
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

  [[nodiscard]] std::string take_string() {
    if (!buf_.empty() && !nve_utf8_valid(buf_.data(), buf_.size())) {
      throw DirectError(NVE_MOD_CODEC, "direct FFI sink returned invalid UTF-8");
    }
    std::string out(reinterpret_cast<const char*>(buf_.data()), buf_.size());
    buf_.clear();
    return out;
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

/// Process-wide cancellation-safe `Option<T>` async wire adapter for C++ `wire_to_direct_*`.
class WireOptionAsyncRegistry final {
 public:
  static WireOptionAsyncRegistry& global() noexcept {
    static auto* const kInstance = new WireOptionAsyncRegistry();
    return *kInstance;
  }

  void insert(uint64_t request_id, NveAsyncBytesDone on_done, void* done_ctx) {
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
    if (status == NVE_MOD_OK_NONE) {
      static constexpr uint8_t kNone = 0u;
      invoke_async_done(entry.on_done, entry.done_ctx, request_id, NVE_MOD_OK, {&kNone, 1u});
      return;
    }
    if (status < 0) {
      const std::span<const uint8_t> sp =
          valid_slice(ptr, len) && len > 0u ? std::span<const uint8_t>(ptr, len) : std::span<const uint8_t>{};
      invoke_async_done(entry.on_done, entry.done_ctx, request_id, status, sp);
      return;
    }
    if (status != NVE_MOD_OK) {
      invoke_async_done(entry.on_done, entry.done_ctx, request_id, NVE_MOD_CODEC, {});
      return;
    }
    if (!valid_slice(ptr, len)) {
      invoke_async_done(entry.on_done, entry.done_ctx, request_id, NVE_MOD_CODEC, {});
      return;
    }
    try {
      std::vector<uint8_t> framed(1u + len);
      framed[0] = 1u;
      if (len > 0u) std::memcpy(framed.data() + 1u, ptr, len);
      invoke_async_done(entry.on_done, entry.done_ctx, request_id, NVE_MOD_OK, framed);
    } catch (...) {
      invoke_async_done(entry.on_done, entry.done_ctx, request_id, NVE_MOD_INTERNAL_ERROR, {});
    }
  }

 private:
  struct Entry {
    NveAsyncBytesDone on_done = nullptr;
    void* done_ctx = nullptr;
  };
  std::mutex mu_;
  std::unordered_map<uint64_t, Entry> entries_;
};

// ============================================================================
// Direct-First Phase 5 (`#[batchable]`) Command-Buffer Runtime Support
// ============================================================================

/// Allocates a process-unique non-zero batch generation token (`0` is skipped on wrap).
[[nodiscard]] inline uint32_t next_batch_gen() noexcept {
  static std::atomic<uint32_t> next_gen{1u};
  for (;;) {
    const uint32_t g = next_gen.fetch_add(1u, std::memory_order_relaxed);
    if (g != 0u) return g;
  }
}

/// Lossless fail-fast exception thrown by generated C++20 `#[batchable]` clients and reply readers.
class BatchError : public DirectError {
 public:
  BatchError(
      int32_t code,
      std::optional<uint32_t> op_index,
      const std::string& detail,
      bool wrong_batch = false)
      : DirectError(code, detail), op_index_(op_index), wrong_batch_(wrong_batch) {}

  [[nodiscard]] std::optional<uint32_t> op_index() const noexcept { return op_index_; }
  [[nodiscard]] bool is_wrong_batch() const noexcept { return wrong_batch_; }

 private:
  std::optional<uint32_t> op_index_;
  bool wrong_batch_ = false;
};

/// Typed, trivially copyable handle indexing one non-void reply inside a `BatchReplyTable`.
template <typename T>
struct BatchReplyToken {
  uint32_t reply_idx = 0u;
  uint32_t batch_gen = 0u;
  uint16_t expected_opcode = 0u;
  T (*decode)(WireReader&) = nullptr;
};

namespace detail {

[[nodiscard]] inline bool read_le_u32_at(
    std::span<const uint8_t> bytes, size_t offset, uint32_t& out) noexcept {
  if (offset > bytes.size() || bytes.size() - offset < 4u) return false;
  out = static_cast<uint32_t>(bytes[offset]) |
        (static_cast<uint32_t>(bytes[offset + 1u]) << 8u) |
        (static_cast<uint32_t>(bytes[offset + 2u]) << 16u) |
        (static_cast<uint32_t>(bytes[offset + 3u]) << 24u);
  return true;
}

}  // namespace detail

class OwnedBatchReplies;

/// Non-owning validated view over a trailer-indexed batch reply buffer.
class BatchReplyTable {
 public:
  BatchReplyTable() = default;

  [[nodiscard]] static BatchReplyTable empty(uint32_t batch_gen) noexcept {
    BatchReplyTable t;
    t.batch_gen_ = batch_gen;
    return t;
  }

  /// Validates `bytes` in a single pass enforcing `actual_reply_count == expected_replies`,
  /// `<= NVE_DIRECT_BATCH_MAX_BYTES`, overflow-proof trailer bounds, and monotonic offsets.
  [[nodiscard]] static BatchReplyTable parse(
      std::span<const uint8_t> bytes, uint32_t batch_gen, uint32_t expected_replies) {
    if (bytes.size() > static_cast<size_t>(NVE_DIRECT_BATCH_MAX_BYTES)) {
      throw BatchError(NVE_MOD_CODEC, std::nullopt, "batch reply buffer exceeds max bytes");
    }
    if (bytes.empty()) {
      if (expected_replies == 0u) return empty(batch_gen);
      throw BatchError(NVE_MOD_CODEC, std::nullopt, "missing batch reply trailer");
    }
    if (expected_replies == 0u || bytes.size() < 12u) {
      throw BatchError(NVE_MOD_CODEC, std::nullopt, "unexpected or truncated batch reply buffer");
    }
    uint32_t reply_count = 0u;
    if (!detail::read_le_u32_at(bytes, bytes.size() - 4u, reply_count) ||
        reply_count == 0u ||
        reply_count > static_cast<uint32_t>(NVE_DIRECT_BATCH_MAX_OPS) ||
        reply_count != expected_replies) {
      throw BatchError(NVE_MOD_CODEC, std::nullopt, "batch reply count mismatch");
    }
    const size_t trailer_bytes = (static_cast<size_t>(reply_count) + 2u) * 4u;
    if (trailer_bytes > bytes.size()) {
      throw BatchError(NVE_MOD_CODEC, std::nullopt, "batch reply trailer exceeds buffer");
    }
    const size_t trailer_start = bytes.size() - trailer_bytes;
    uint32_t first_off = 0u;
    if (!detail::read_le_u32_at(bytes, trailer_start, first_off) || first_off != 0u) {
      throw BatchError(NVE_MOD_CODEC, std::nullopt, "invalid initial batch reply offset");
    }
    uint32_t prev = 0u;
    for (size_t i = 0u; i < static_cast<size_t>(reply_count); ++i) {
      uint32_t next = 0u;
      if (!detail::read_le_u32_at(bytes, trailer_start + (i + 1u) * 4u, next) ||
          next < prev + 2u || static_cast<size_t>(next) > trailer_start) {
        throw BatchError(NVE_MOD_CODEC, std::nullopt, "non-monotonic batch reply offset");
      }
      prev = next;
    }
    if (static_cast<size_t>(prev) != trailer_start) {
      throw BatchError(NVE_MOD_CODEC, std::nullopt, "batch reply end offset mismatch");
    }
    BatchReplyTable t;
    t.bytes_ = bytes;
    t.trailer_start_ = trailer_start;
    t.reply_count_ = reply_count;
    t.batch_gen_ = batch_gen;
    return t;
  }

  [[nodiscard]] uint32_t len() const noexcept { return reply_count_; }
  [[nodiscard]] bool empty() const noexcept { return reply_count_ == 0u; }
  [[nodiscard]] uint32_t batch_gen() const noexcept { return batch_gen_; }
  [[nodiscard]] std::span<const uint8_t> bytes() const noexcept { return bytes_; }

  template <typename T>
  [[nodiscard]] T read(BatchReplyToken<T> tok) const {
    if (tok.batch_gen != batch_gen_) {
      throw BatchError(NVE_MOD_CODEC, std::nullopt, "batch reply token does not match this batch", true);
    }
    if (tok.reply_idx >= reply_count_ || tok.decode == nullptr) {
      throw BatchError(NVE_MOD_CODEC, std::nullopt, "batch reply token out of bounds");
    }
    uint32_t start = 0u;
    uint32_t end = 0u;
    const size_t idx = static_cast<size_t>(tok.reply_idx);
    if (!detail::read_le_u32_at(bytes_, trailer_start_ + idx * 4u, start) ||
        !detail::read_le_u32_at(bytes_, trailer_start_ + (idx + 1u) * 4u, end) ||
        end < start || static_cast<size_t>(end) > trailer_start_) {
      throw BatchError(NVE_MOD_CODEC, std::nullopt, "corrupt batch reply offset slot");
    }
    WireReader r(bytes_.subspan(static_cast<size_t>(start), static_cast<size_t>(end - start)));
    const uint16_t opcode = r.read_u16();
    if (!r.ok() || opcode != tok.expected_opcode) {
      throw BatchError(NVE_MOD_CODEC, std::nullopt, "batch reply opcode mismatch");
    }
    T val = tok.decode(r);
    if (!r.require_end()) {
      throw BatchError(NVE_MOD_CODEC, std::nullopt, "batch reply payload decode failed");
    }
    return val;
  }

 private:
  friend class OwnedBatchReplies;
  std::span<const uint8_t> bytes_{};
  size_t trailer_start_ = 0u;
  uint32_t reply_count_ = 0u;
  uint32_t batch_gen_ = 0u;
};

/// Owned, validated trailer-indexed batch reply buffer returned by `submitBatch`.
class OwnedBatchReplies {
 public:
  OwnedBatchReplies() = default;

  [[nodiscard]] static OwnedBatchReplies empty(uint32_t batch_gen) noexcept {
    OwnedBatchReplies out;
    out.batch_gen_ = batch_gen;
    return out;
  }

  [[nodiscard]] static OwnedBatchReplies from_bytes(
      std::vector<uint8_t> bytes, uint32_t batch_gen, uint32_t expected_replies) {
    const auto parsed = BatchReplyTable::parse(bytes, batch_gen, expected_replies);
    OwnedBatchReplies out;
    out.bytes_ = std::move(bytes);
    out.trailer_start_ = parsed.trailer_start_;
    out.reply_count_ = parsed.reply_count_;
    out.batch_gen_ = batch_gen;
    return out;
  }

  [[nodiscard]] BatchReplyTable as_table() const noexcept {
    BatchReplyTable t;
    t.bytes_ = bytes_;
    t.trailer_start_ = trailer_start_;
    t.reply_count_ = reply_count_;
    t.batch_gen_ = batch_gen_;
    return t;
  }

  template <typename T>
  [[nodiscard]] T read(BatchReplyToken<T> tok) const {
    return as_table().read(tok);
  }

  [[nodiscard]] uint32_t len() const noexcept { return reply_count_; }
  [[nodiscard]] bool empty() const noexcept { return reply_count_ == 0u; }
  [[nodiscard]] uint32_t batch_gen() const noexcept { return batch_gen_; }

 private:
  std::vector<uint8_t> bytes_;
  size_t trailer_start_ = 0u;
  uint32_t reply_count_ = 0u;
  uint32_t batch_gen_ = 0u;
};

/// Single-pass trailer-indexed batch reply encoder for C++ hosts.
class BatchReplyWriter {
 public:
  BatchReplyWriter() = default;

  [[nodiscard]] bool ok() const noexcept { return writer_.ok() && !overflow_; }
  [[nodiscard]] size_t reply_count() const noexcept { return offsets_.size(); }

  template <typename Fn>
  bool write_reply(uint16_t opcode, Fn&& encode) {
    if (!ok() || finished_) return false;
    if (offsets_.size() >= static_cast<size_t>(NVE_DIRECT_BATCH_MAX_OPS) ||
        writer_.size() > static_cast<size_t>(NVE_DIRECT_BATCH_MAX_BYTES)) {
      overflow_ = true;
      return false;
    }
    offsets_.push_back(static_cast<uint32_t>(writer_.size()));
    writer_.put_u16(opcode);
    encode(writer_);
    if (!writer_.ok() || writer_.size() > static_cast<size_t>(NVE_DIRECT_BATCH_MAX_BYTES)) {
      overflow_ = true;
      return false;
    }
    return true;
  }

  [[nodiscard]] bool finish() {
    if (!ok()) return false;
    if (!finished_) {
      if (!offsets_.empty()) {
        const size_t trailer_start = writer_.size();
        const size_t trailer_bytes = (offsets_.size() + 2u) * 4u;
        if (trailer_start > static_cast<size_t>(NVE_DIRECT_BATCH_MAX_BYTES) ||
            trailer_bytes > static_cast<size_t>(NVE_DIRECT_BATCH_MAX_BYTES) - trailer_start) {
          overflow_ = true;
          return false;
        }
        for (const uint32_t off : offsets_) writer_.put_u32(off);
        writer_.put_u32(static_cast<uint32_t>(trailer_start));
        writer_.put_u32(static_cast<uint32_t>(offsets_.size()));
        if (!writer_.ok()) {
          overflow_ = true;
          return false;
        }
      }
      finished_ = true;
    }
    return ok();
  }

  [[nodiscard]] std::span<const uint8_t> bytes() const noexcept { return writer_.bytes(); }

 private:
  WireWriter writer_;
  std::vector<uint32_t> offsets_;
  bool overflow_ = false;
  bool finished_ = false;
};

/// Writes the 16-byte `#[batchable]` command-buffer header `[version=1, flags=0, reserved=0, op_count, schema_hash]`.
inline void write_batch_header(WireWriter& w, uint32_t op_count, uint64_t schema_hash) {
  w.put_u8(static_cast<uint8_t>(NVE_DIRECT_BATCH_VERSION));
  w.put_u8(0u);
  w.put_u16(0u);
  w.put_u32(op_count);
  w.put_u64(schema_hash);
}

/// Validates and parses the 16-byte `#[batchable]` command-buffer header.
/// Returns `NVE_MOD_OK`, `NVE_MOD_CODEC`, or `NVE_MOD_SCHEMA_MISMATCH`.
[[nodiscard]] inline int32_t read_batch_header(
    std::span<const uint8_t> cmds,
    uint64_t expected_schema_hash,
    uint32_t& out_op_count,
    WireReader& out_reader) noexcept {
  if (cmds.size() > static_cast<size_t>(NVE_DIRECT_BATCH_MAX_BYTES)) return NVE_MOD_CODEC;
  if (cmds.empty()) {
    out_op_count = 0u;
    out_reader = WireReader({});
    return NVE_MOD_OK;
  }
  if (cmds.size() < static_cast<size_t>(NVE_DIRECT_BATCH_HEADER_SIZE)) return NVE_MOD_CODEC;
  WireReader r(cmds);
  const uint8_t version = r.read_u8();
  const uint8_t flags = r.read_u8();
  const uint16_t reserved = r.read_u16();
  const uint32_t op_count = r.read_u32();
  const uint64_t schema_hash = r.read_u64();
  if (!r.ok() || version != static_cast<uint8_t>(NVE_DIRECT_BATCH_VERSION) ||
      flags != 0u || reserved != 0u) {
    return NVE_MOD_CODEC;
  }
  if (schema_hash != expected_schema_hash) return NVE_MOD_SCHEMA_MISMATCH;
  if (op_count > static_cast<uint32_t>(NVE_DIRECT_BATCH_MAX_OPS)) return NVE_MOD_CODEC;
  if (static_cast<size_t>(op_count) * 2u > r.remaining()) return NVE_MOD_CODEC;
  if (op_count == 0u && r.remaining() != 0u) return NVE_MOD_CODEC;
  out_op_count = op_count;
  out_reader = r;
  return NVE_MOD_OK;
}

}  // namespace nve::host
