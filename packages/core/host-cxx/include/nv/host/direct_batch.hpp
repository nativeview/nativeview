// NV host runtime: Direct-First Phase 5 (`#[batchable]`) Command-Buffer Runtime Support
// (`BatchError`, `BatchReplyToken`, `BatchReplyTable`, `OwnedBatchReplies`, `BatchReplyWriter`,
// `write_batch_header`, `read_batch_header`). Included by `nv/host/direct_hybrid.hpp`.
#pragma once

#include <atomic>
#include <cstddef>
#include <cstdint>
#include <optional>
#include <span>
#include <string>
#include <utility>
#include <vector>

namespace nv::host {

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
  /// `<= NV_DIRECT_BATCH_MAX_BYTES`, overflow-proof trailer bounds, and monotonic offsets.
  [[nodiscard]] static BatchReplyTable parse(
      std::span<const uint8_t> bytes, uint32_t batch_gen, uint32_t expected_replies) {
    if (bytes.size() > static_cast<size_t>(NV_DIRECT_BATCH_MAX_BYTES)) {
      throw BatchError(NV_MOD_CODEC, std::nullopt, "batch reply buffer exceeds max bytes");
    }
    if (bytes.empty()) {
      if (expected_replies == 0u) return empty(batch_gen);
      throw BatchError(NV_MOD_CODEC, std::nullopt, "missing batch reply trailer");
    }
    if (expected_replies == 0u || bytes.size() < 12u) {
      throw BatchError(NV_MOD_CODEC, std::nullopt, "unexpected or truncated batch reply buffer");
    }
    uint32_t reply_count = 0u;
    if (!detail::read_le_u32_at(bytes, bytes.size() - 4u, reply_count) ||
        reply_count == 0u ||
        reply_count > static_cast<uint32_t>(NV_DIRECT_BATCH_MAX_OPS) ||
        reply_count != expected_replies) {
      throw BatchError(NV_MOD_CODEC, std::nullopt, "batch reply count mismatch");
    }
    const size_t trailer_bytes = (static_cast<size_t>(reply_count) + 2u) * 4u;
    if (trailer_bytes > bytes.size()) {
      throw BatchError(NV_MOD_CODEC, std::nullopt, "batch reply trailer exceeds buffer");
    }
    const size_t trailer_start = bytes.size() - trailer_bytes;
    uint32_t first_off = 0u;
    if (!detail::read_le_u32_at(bytes, trailer_start, first_off) || first_off != 0u) {
      throw BatchError(NV_MOD_CODEC, std::nullopt, "invalid initial batch reply offset");
    }
    uint32_t prev = 0u;
    for (size_t i = 0u; i < static_cast<size_t>(reply_count); ++i) {
      uint32_t next = 0u;
      if (!detail::read_le_u32_at(bytes, trailer_start + (i + 1u) * 4u, next) ||
          next < prev + 2u || static_cast<size_t>(next) > trailer_start) {
        throw BatchError(NV_MOD_CODEC, std::nullopt, "non-monotonic batch reply offset");
      }
      prev = next;
    }
    if (static_cast<size_t>(prev) != trailer_start) {
      throw BatchError(NV_MOD_CODEC, std::nullopt, "batch reply end offset mismatch");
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
      throw BatchError(NV_MOD_CODEC, std::nullopt, "batch reply token does not match this batch", true);
    }
    if (tok.reply_idx >= reply_count_ || tok.decode == nullptr) {
      throw BatchError(NV_MOD_CODEC, std::nullopt, "batch reply token out of bounds");
    }
    uint32_t start = 0u;
    uint32_t end = 0u;
    const size_t idx = static_cast<size_t>(tok.reply_idx);
    if (!detail::read_le_u32_at(bytes_, trailer_start_ + idx * 4u, start) ||
        !detail::read_le_u32_at(bytes_, trailer_start_ + (idx + 1u) * 4u, end) ||
        end < start || static_cast<size_t>(end) > trailer_start_) {
      throw BatchError(NV_MOD_CODEC, std::nullopt, "corrupt batch reply offset slot");
    }
    WireReader r(bytes_.subspan(static_cast<size_t>(start), static_cast<size_t>(end - start)));
    const uint16_t opcode = r.read_u16();
    if (!r.ok() || opcode != tok.expected_opcode) {
      throw BatchError(NV_MOD_CODEC, std::nullopt, "batch reply opcode mismatch");
    }
    T val = tok.decode(r);
    if (!r.require_end()) {
      throw BatchError(NV_MOD_CODEC, std::nullopt, "batch reply payload decode failed");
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
    if (offsets_.size() >= static_cast<size_t>(NV_DIRECT_BATCH_MAX_OPS) ||
        writer_.size() > static_cast<size_t>(NV_DIRECT_BATCH_MAX_BYTES)) {
      overflow_ = true;
      return false;
    }
    offsets_.push_back(static_cast<uint32_t>(writer_.size()));
    writer_.put_u16(opcode);
    encode(writer_);
    if (!writer_.ok() || writer_.size() > static_cast<size_t>(NV_DIRECT_BATCH_MAX_BYTES)) {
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
        if (trailer_start > static_cast<size_t>(NV_DIRECT_BATCH_MAX_BYTES) ||
            trailer_bytes > static_cast<size_t>(NV_DIRECT_BATCH_MAX_BYTES) - trailer_start) {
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
  w.put_u8(static_cast<uint8_t>(NV_DIRECT_BATCH_VERSION));
  w.put_u8(0u);
  w.put_u16(0u);
  w.put_u32(op_count);
  w.put_u64(schema_hash);
}

/// Validates and parses the 16-byte `#[batchable]` command-buffer header.
/// Returns `NV_MOD_OK`, `NV_MOD_CODEC`, or `NV_MOD_SCHEMA_MISMATCH`.
[[nodiscard]] inline int32_t read_batch_header(
    std::span<const uint8_t> cmds,
    uint64_t expected_schema_hash,
    uint32_t& out_op_count,
    WireReader& out_reader) noexcept {
  if (cmds.size() > static_cast<size_t>(NV_DIRECT_BATCH_MAX_BYTES)) return NV_MOD_CODEC;
  if (cmds.empty()) {
    out_op_count = 0u;
    out_reader = WireReader({});
    return NV_MOD_OK;
  }
  if (cmds.size() < static_cast<size_t>(NV_DIRECT_BATCH_HEADER_SIZE)) return NV_MOD_CODEC;
  WireReader r(cmds);
  const uint8_t version = r.read_u8();
  const uint8_t flags = r.read_u8();
  const uint16_t reserved = r.read_u16();
  const uint32_t op_count = r.read_u32();
  const uint64_t schema_hash = r.read_u64();
  if (!r.ok() || version != static_cast<uint8_t>(NV_DIRECT_BATCH_VERSION) ||
      flags != 0u || reserved != 0u) {
    return NV_MOD_CODEC;
  }
  if (schema_hash != expected_schema_hash) return NV_MOD_SCHEMA_MISMATCH;
  if (op_count > static_cast<uint32_t>(NV_DIRECT_BATCH_MAX_OPS)) return NV_MOD_CODEC;
  if (static_cast<size_t>(op_count) * 2u > r.remaining()) return NV_MOD_CODEC;
  if (op_count == 0u && r.remaining() != 0u) return NV_MOD_CODEC;
  out_op_count = op_count;
  out_reader = r;
  return NV_MOD_OK;
}

}  // namespace nv::host
