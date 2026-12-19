// NV host runtime: positional little-endian binary codec (`WireWriter` / `WireReader`)
// bit-identical to Rust `nativeview-codec` (`ByteWriter` / `ByteReader`).
#pragma once

#include <bit>
#include <cmath>
#include <cstddef>
#include <cstdint>
#include <cstring>
#include <limits>
#include <optional>
#include <span>
#include <string>
#include <string_view>
#include <vector>

#include "utf8.h"

namespace nv::host {

enum class WireError : uint8_t {
  None = 0,
  Truncated = 1,
  TrailingBytes = 2,
  BadBool = 3,
  InvalidUtf8 = 4,
  InvalidEnum = 5,
  LenOverflow = 6,
  DepthExceeded = 7,
  InvalidHandle = 8,
};

inline constexpr size_t kWireDefaultMaxBytes = 16u * 1024u * 1024u;
inline constexpr uint32_t kWireDefaultMaxItems = 65536u;
inline constexpr uint32_t kWireDefaultMaxDepth = 64u;

inline uint32_t canonical_f32_bits(float v) noexcept {
  if (std::isnan(v)) return 0x7FC00000u;
  if (v == 0.0f) return 0u;
  return std::bit_cast<uint32_t>(v);
}

inline uint64_t canonical_f64_bits(double v) noexcept {
  if (std::isnan(v)) return 0x7FF8000000000000ULL;
  if (v == 0.0) return 0ULL;
  return std::bit_cast<uint64_t>(v);
}

/// Reusable positional little-endian binary writer (`nativeview-codec` parity) with a 256-byte
/// inline stack buffer (zero heap allocations for typical wire payloads <= 256 B).
class WireWriter {
 public:
  static constexpr size_t kInlineCap = 256u;

  WireWriter() noexcept = default;
  explicit WireWriter(size_t reserve_bytes) { reserve(reserve_bytes); }

  void clear() noexcept {
    inline_len_ = 0u;
    spilled_ = false;
    buf_.clear();
    err_ = WireError::None;
  }

  [[nodiscard]] bool ok() const noexcept { return err_ == WireError::None; }
  [[nodiscard]] WireError error() const noexcept { return err_; }
  [[nodiscard]] size_t size() const noexcept { return spilled_ ? buf_.size() : inline_len_; }

  void reserve(size_t cap) {
    if (cap > kInlineCap) {
      spill(cap);
    }
  }

  [[nodiscard]] std::span<const uint8_t> bytes() const noexcept {
    return spilled_ ? std::span<const uint8_t>(buf_)
                    : std::span<const uint8_t>(inline_, inline_len_);
  }

  [[nodiscard]] std::vector<uint8_t> take_bytes() {
    if (spilled_) {
      spilled_ = false;
      inline_len_ = 0u;
      return std::move(buf_);
    }
    std::vector<uint8_t> out(inline_, inline_ + inline_len_);
    inline_len_ = 0u;
    return out;
  }

  bool patch_u32(size_t offset, uint32_t v) noexcept {
    if (!ok()) return false;
    const size_t sz = size();
    if (offset > sz || sz - offset < 4u) {
      err_ = WireError::LenOverflow;
      return false;
    }
    uint8_t* dst = (spilled_ ? buf_.data() : inline_) + offset;
    dst[0] = static_cast<uint8_t>(v & 0xFFu);
    dst[1] = static_cast<uint8_t>((v >> 8u) & 0xFFu);
    dst[2] = static_cast<uint8_t>((v >> 16u) & 0xFFu);
    dst[3] = static_cast<uint8_t>((v >> 24u) & 0xFFu);
    return true;
  }

  void put_raw(std::span<const uint8_t> data) {
    if (!ok() || data.empty()) return;
    if (!spilled_ && data.size() <= kInlineCap - inline_len_) {
      std::memcpy(inline_ + inline_len_, data.data(), data.size());
      inline_len_ += data.size();
      return;
    }
    if (!spilled_) spill(inline_len_ + data.size());
    buf_.insert(buf_.end(), data.begin(), data.end());
  }

  void put_u8(uint8_t v) {
    if (!ok()) return;
    if (!spilled_ && inline_len_ < kInlineCap) {
      inline_[inline_len_++] = v;
      return;
    }
    if (!spilled_) spill(inline_len_ + 1u);
    buf_.push_back(v);
  }

  void put_bool(bool v) { put_u8(v ? 1u : 0u); }

  void put_u16(uint16_t v) {
    if (!ok()) return;
    const uint8_t b[2] = {
        static_cast<uint8_t>(v & 0xFFu),
        static_cast<uint8_t>((v >> 8u) & 0xFFu),
    };
    put_raw(b);
  }

  void put_u32(uint32_t v) {
    if (!ok()) return;
    const uint8_t b[4] = {
        static_cast<uint8_t>(v & 0xFFu),
        static_cast<uint8_t>((v >> 8u) & 0xFFu),
        static_cast<uint8_t>((v >> 16u) & 0xFFu),
        static_cast<uint8_t>((v >> 24u) & 0xFFu),
    };
    put_raw(b);
  }

  void put_i32(int32_t v) { put_u32(static_cast<uint32_t>(v)); }

  void put_u64(uint64_t v) {
    put_u32(static_cast<uint32_t>(v & 0xFFFFFFFFu));
    put_u32(static_cast<uint32_t>(v >> 32u));
  }

  void put_i64(int64_t v) { put_u64(static_cast<uint64_t>(v)); }
  void put_f32(float v) { put_u32(canonical_f32_bits(v)); }
  void put_f64(double v) { put_u64(canonical_f64_bits(v)); }

  void put_len(size_t n) {
    if (!ok()) return;
    if (n > static_cast<size_t>(std::numeric_limits<uint32_t>::max())) {
      err_ = WireError::LenOverflow;
      return;
    }
    put_u32(static_cast<uint32_t>(n));
  }

  void put_bytes(std::span<const uint8_t> data) {
    if (!ok()) return;
    if (data.size() > kWireDefaultMaxBytes) {
      err_ = WireError::LenOverflow;
      return;
    }
    put_len(data.size());
    put_raw(data);
  }

  void put_str(std::string_view s) {
    if (!ok()) return;
    if (s.size() > kWireDefaultMaxBytes) {
      err_ = WireError::LenOverflow;
      return;
    }
    const auto* p = reinterpret_cast<const uint8_t*>(s.data());
    if (s.size() > 0 && !nv_utf8_valid(p, s.size())) {
      err_ = WireError::InvalidUtf8;
      return;
    }
    put_len(s.size());
    put_raw({p, s.size()});
  }

 private:
  void spill(size_t cap) {
    if (spilled_) {
      if (cap > buf_.capacity()) buf_.reserve(cap);
      return;
    }
    buf_.reserve(cap > kInlineCap * 2u ? cap : kInlineCap * 2u);
    buf_.assign(inline_, inline_ + inline_len_);
    spilled_ = true;
  }

  uint8_t inline_[kInlineCap]{};
  size_t inline_len_ = 0u;
  bool spilled_ = false;
  std::vector<uint8_t> buf_;
  WireError err_ = WireError::None;
};

/// Sticky-error, zero-exception positional little-endian binary reader (`nativeview-codec` parity).
class WireReader {
 public:
  explicit WireReader(std::span<const uint8_t> data) noexcept : data_(data) {}

  [[nodiscard]] bool ok() const noexcept { return err_ == WireError::None; }
  [[nodiscard]] WireError error() const noexcept { return err_; }
  [[nodiscard]] size_t pos() const noexcept { return pos_; }
  [[nodiscard]] size_t remaining() const noexcept { return data_.size() - pos_; }

  void fail(WireError e) noexcept {
    if (err_ == WireError::None) err_ = e;
  }

  [[nodiscard]] bool enter_depth() noexcept {
    if (!ok()) return false;
    if (depth_ >= kWireDefaultMaxDepth) {
      err_ = WireError::DepthExceeded;
      return false;
    }
    ++depth_;
    return true;
  }

  void leave_depth() noexcept {
    if (depth_ > 0u) --depth_;
  }

  [[nodiscard]] bool require_end() noexcept {
    if (ok() && pos_ != data_.size()) {
      err_ = WireError::TrailingBytes;
    }
    return ok();
  }

  [[nodiscard]] std::span<const uint8_t> read_exact(size_t n) noexcept {
    if (!ok()) return {};
    if (n > remaining()) {
      err_ = WireError::Truncated;
      return {};
    }
    const auto out = data_.subspan(pos_, n);
    pos_ += n;
    return out;
  }

  [[nodiscard]] uint8_t read_u8() noexcept {
    const auto s = read_exact(1);
    return s.empty() ? 0u : s[0];
  }

  [[nodiscard]] bool read_bool() noexcept {
    const uint8_t b = read_u8();
    if (!ok()) return false;
    if (b == 0u) return false;
    if (b == 1u) return true;
    err_ = WireError::BadBool;
    return false;
  }

  [[nodiscard]] uint16_t read_u16() noexcept {
    const auto s = read_exact(2);
    if (s.empty()) return 0u;
    return static_cast<uint16_t>(static_cast<uint16_t>(s[0]) | (static_cast<uint16_t>(s[1]) << 8u));
  }

  [[nodiscard]] uint32_t read_u32() noexcept {
    const auto s = read_exact(4);
    if (s.empty()) return 0u;
    return static_cast<uint32_t>(s[0]) | (static_cast<uint32_t>(s[1]) << 8u) |
           (static_cast<uint32_t>(s[2]) << 16u) | (static_cast<uint32_t>(s[3]) << 24u);
  }

  [[nodiscard]] int32_t read_i32() noexcept { return static_cast<int32_t>(read_u32()); }

  [[nodiscard]] uint64_t read_u64() noexcept {
    const uint64_t lo = read_u32();
    const uint64_t hi = read_u32();
    return lo | (hi << 32u);
  }

  [[nodiscard]] int64_t read_i64() noexcept { return static_cast<int64_t>(read_u64()); }

  [[nodiscard]] float read_f32() noexcept {
    const float v = std::bit_cast<float>(read_u32());
    return std::bit_cast<float>(canonical_f32_bits(v));
  }

  [[nodiscard]] double read_f64() noexcept {
    const double v = std::bit_cast<double>(read_u64());
    return std::bit_cast<double>(canonical_f64_bits(v));
  }

  [[nodiscard]] std::span<const uint8_t> read_bytes() noexcept {
    const uint32_t len = read_u32();
    if (!ok()) return {};
    if (static_cast<size_t>(len) > kWireDefaultMaxBytes) {
      err_ = WireError::LenOverflow;
      return {};
    }
    return read_exact(static_cast<size_t>(len));
  }

  [[nodiscard]] std::string_view read_str() noexcept {
    const auto bytes = read_bytes();
    if (!ok()) return {};
    if (!bytes.empty() && !nv_utf8_valid(bytes.data(), bytes.size())) {
      err_ = WireError::InvalidUtf8;
      return {};
    }
    return {reinterpret_cast<const char*>(bytes.data()), bytes.size()};
  }

 private:
  std::span<const uint8_t> data_;
  size_t pos_ = 0;
  uint32_t depth_ = 0;
  WireError err_ = WireError::None;
};

/// Decodes a raw UTF-8 reply/event payload, returning `false` on invalid UTF-8.
[[nodiscard]] inline bool decode_raw_str(std::span<const uint8_t> bytes, std::string& out) {
  if (!bytes.empty() && !nv_utf8_valid(bytes.data(), bytes.size())) return false;
  out.assign(reinterpret_cast<const char*>(bytes.data()), bytes.size());
  return true;
}

/// Decodes an `OptRawStr` payload (`[0]` -> `nullopt`, `[1, utf8...]` -> string), rejecting
/// empty payloads, trailing bytes after `0`, unknown tags, and invalid UTF-8.
[[nodiscard]] inline bool decode_opt_raw_str(
    std::span<const uint8_t> bytes, std::optional<std::string>& out) {
  if (bytes.empty()) return false;
  if (bytes[0] == 0u) {
    if (bytes.size() != 1u) return false;
    out.reset();
    return true;
  }
  if (bytes[0] != 1u) return false;
  const auto tail = bytes.subspan(1u);
  if (!tail.empty() && !nv_utf8_valid(tail.data(), tail.size())) return false;
  out.emplace(reinterpret_cast<const char*>(tail.data()), tail.size());
  return true;
}

/// Decodes an `OptRawBytes` payload (`[0]` -> `nullopt`, `[1, bytes...]` -> `vector<uint8_t>`).
[[nodiscard]] inline bool decode_opt_raw_bytes(
    std::span<const uint8_t> bytes, std::optional<std::vector<uint8_t>>& out) {
  if (bytes.empty()) return false;
  if (bytes[0] == 0u) {
    if (bytes.size() != 1u) return false;
    out.reset();
    return true;
  }
  if (bytes[0] != 1u) return false;
  const auto tail = bytes.subspan(1u);
  out.emplace(tail.begin(), tail.end());
  return true;
}

/// Encodes an `OptRawStr` payload (`[0]` or `[1, utf8...]`) into `w` (stack-first <= 255 B),
/// returning `false` on invalid UTF-8.
[[nodiscard]] inline bool encode_opt_raw_str_into(
    const std::optional<std::string_view>& value, WireWriter& w) {
  if (!value.has_value()) {
    w.put_u8(0u);
    return w.ok();
  }
  const auto* p = reinterpret_cast<const uint8_t*>(value->data());
  if (!value->empty() && !nv_utf8_valid(p, value->size())) return false;
  w.put_u8(1u);
  if (!value->empty()) w.put_raw({p, value->size()});
  return w.ok();
}

/// Encodes an `OptRawBytes` payload (`[0]` or `[1, bytes...]`) into `w` (stack-first <= 255 B).
inline void encode_opt_raw_bytes_into(
    const std::optional<std::span<const uint8_t>>& value, WireWriter& w) {
  if (!value.has_value()) {
    w.put_u8(0u);
    return;
  }
  w.put_u8(1u);
  if (!value->empty()) w.put_raw(*value);
}

/// Encodes an `OptRawStr` payload (`[0]` or `[1, utf8...]`).
[[nodiscard]] inline std::vector<uint8_t> encode_opt_raw_str(
    const std::optional<std::string_view>& value) {
  if (!value.has_value()) return {0u};
  std::vector<uint8_t> out;
  out.reserve(1u + value->size());
  out.push_back(1u);
  const auto* p = reinterpret_cast<const uint8_t*>(value->data());
  out.insert(out.end(), p, p + value->size());
  return out;
}

/// Encodes an `OptRawBytes` payload (`[0]` or `[1, bytes...]`).
[[nodiscard]] inline std::vector<uint8_t> encode_opt_raw_bytes(
    const std::optional<std::span<const uint8_t>>& value) {
  if (!value.has_value()) return {0u};
  std::vector<uint8_t> out;
  out.reserve(1u + value->size());
  out.push_back(1u);
  out.insert(out.end(), value->begin(), value->end());
  return out;
}

}  // namespace nv::host
