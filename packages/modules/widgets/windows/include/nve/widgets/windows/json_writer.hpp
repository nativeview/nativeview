// Zero-dependency streaming RFC 8259 JSON writer for Windows Adaptive Cards 1.5
// (`[INV:zero-runtime-serde-json]`). Satisfies the `JsonSink` concept expected by every Slice 5A
// Windows module leaf (`svg`, `gauge`, `progress`, `date-text`, `toggle`) with locale-independent
// `std::to_chars` formatting, strict control-character escaping, container-state validation, and a
// bounded maximum output size (`MAX_ADAPTIVE_CARD_BYTES = 24 KiB`).
#pragma once

#include <charconv>
#include <cmath>
#include <cstddef>
#include <cstdint>
#include <string>
#include <string_view>
#include <vector>

namespace nve::widgets_windows {

/// Windows 11 Widgets Board Adaptive Card JSON size cap (`24 KiB`, `docs/design/widgets.md` §3.1).
inline constexpr size_t MAX_ADAPTIVE_CARD_BYTES = 24u * 1024u;

/// Maximum JSON container nesting depth permitted by `JsonWriter`.
inline constexpr size_t MAX_JSON_NESTING_DEPTH = 64u;

/// Sticky error reported by `JsonWriter`.
enum class JsonWriteError : uint8_t {
  None = 0u,
  CapacityExceeded = 1u,
  InvalidState = 2u,
  NonFiniteNumber = 3u,
  DepthExceeded = 4u,
};

/// Zero-dependency streaming RFC 8259 JSON writer with bounded output capacity and checkpointing.
class JsonWriter {
 public:
  struct Checkpoint {
    size_t buf_len = 0u;
    size_t stack_len = 0u;
    uint8_t top_state = 0u;
    bool has_root = false;
  };

  explicit JsonWriter(size_t max_bytes = MAX_ADAPTIVE_CARD_BYTES) : max_bytes_(max_bytes) {
    buf_.reserve(max_bytes < 1024u ? max_bytes : 1024u);
    stack_.reserve(16u);
  }

  void reset(size_t max_bytes = MAX_ADAPTIVE_CARD_BYTES) {
    buf_.clear();
    stack_.clear();
    max_bytes_ = max_bytes;
    error_ = JsonWriteError::None;
    has_root_ = false;
  }

  [[nodiscard]] bool ok() const noexcept { return error_ == JsonWriteError::None; }
  [[nodiscard]] bool finished() const noexcept { return ok() && has_root_ && stack_.empty(); }
  [[nodiscard]] JsonWriteError error() const noexcept { return error_; }
  [[nodiscard]] size_t size() const noexcept { return buf_.size(); }
  [[nodiscard]] size_t max_bytes() const noexcept { return max_bytes_; }
  [[nodiscard]] std::string_view view() const noexcept { return ok() ? std::string_view(buf_) : std::string_view{}; }

  [[nodiscard]] std::string take_string() {
    if (!finished()) return {};
    std::string out = std::move(buf_);
    reset(max_bytes_);
    return out;
  }

  [[nodiscard]] Checkpoint checkpoint() const noexcept {
    const uint8_t top = stack_.empty() ? 0u : static_cast<uint8_t>(stack_.back());
    return Checkpoint{buf_.size(), stack_.size(), top, has_root_};
  }

  void rollback(Checkpoint cp) noexcept {
    if (cp.buf_len > buf_.size() || cp.stack_len > stack_.size()) return;
    buf_.resize(cp.buf_len);
    stack_.resize(cp.stack_len);
    if (!stack_.empty()) stack_.back() = static_cast<FrameState>(cp.top_state);
    has_root_ = cp.has_root;
    error_ = JsonWriteError::None;
  }

  void begin_object() {
    if (!begin_value()) return;
    if (stack_.size() >= MAX_JSON_NESTING_DEPTH) {
      fail(JsonWriteError::DepthExceeded);
      return;
    }
    if (!push_char('{')) return;
    stack_.push_back(FrameState::ObjectStart);
  }

  void end_object() {
    if (!ok()) return;
    if (stack_.empty() ||
        (stack_.back() != FrameState::ObjectStart && stack_.back() != FrameState::ObjectAfterValue)) {
      fail(JsonWriteError::InvalidState);
      return;
    }
    if (!push_char('}')) return;
    stack_.pop_back();
  }

  void begin_array() {
    if (!begin_value()) return;
    if (stack_.size() >= MAX_JSON_NESTING_DEPTH) {
      fail(JsonWriteError::DepthExceeded);
      return;
    }
    if (!push_char('[')) return;
    stack_.push_back(FrameState::ArrayStart);
  }

  void end_array() {
    if (!ok()) return;
    if (stack_.empty() ||
        (stack_.back() != FrameState::ArrayStart && stack_.back() != FrameState::ArrayAfterValue)) {
      fail(JsonWriteError::InvalidState);
      return;
    }
    if (!push_char(']')) return;
    stack_.pop_back();
  }

  void key(std::string_view k) {
    if (!ok()) return;
    if (stack_.empty()) {
      fail(JsonWriteError::InvalidState);
      return;
    }
    FrameState& top = stack_.back();
    if (top == FrameState::ObjectAfterValue) {
      if (!push_char(',')) return;
    } else if (top != FrameState::ObjectStart) {
      fail(JsonWriteError::InvalidState);
      return;
    }
    if (!write_escaped_string(k)) return;
    if (!push_char(':')) return;
    top = FrameState::ObjectExpectValue;
  }

  void str(std::string_view v) {
    if (!begin_value()) return;
    (void)write_escaped_string(v);
  }

  void integer(int64_t v) {
    if (!begin_value()) return;
    char tmp[32]{};
    const auto res = std::to_chars(tmp, tmp + sizeof(tmp), v);
    if (res.ec != std::errc{}) {
      fail(JsonWriteError::InvalidState);
      return;
    }
    (void)append_raw(std::string_view(tmp, static_cast<size_t>(res.ptr - tmp)));
  }

  void uinteger(uint64_t v) {
    if (!begin_value()) return;
    char tmp[32]{};
    const auto res = std::to_chars(tmp, tmp + sizeof(tmp), v);
    if (res.ec != std::errc{}) {
      fail(JsonWriteError::InvalidState);
      return;
    }
    (void)append_raw(std::string_view(tmp, static_cast<size_t>(res.ptr - tmp)));
  }

  void number(double v) {
    if (!begin_value()) return;
    if (!std::isfinite(v)) {
      fail(JsonWriteError::NonFiniteNumber);
      return;
    }
    if (v == 0.0) v = 0.0;  // normalize -0.0 to 0
    char tmp[48]{};
    const auto res = std::to_chars(tmp, tmp + sizeof(tmp), v, std::chars_format::general);
    if (res.ec != std::errc{}) {
      fail(JsonWriteError::NonFiniteNumber);
      return;
    }
    (void)append_raw(std::string_view(tmp, static_cast<size_t>(res.ptr - tmp)));
  }

  void boolean(bool v) {
    if (!begin_value()) return;
    (void)append_raw(v ? std::string_view("true") : std::string_view("false"));
  }

  void null_value() {
    if (!begin_value()) return;
    (void)append_raw("null");
  }

 private:
  enum class FrameState : uint8_t {
    ObjectStart = 0u,
    ObjectExpectValue = 1u,
    ObjectAfterValue = 2u,
    ArrayStart = 3u,
    ArrayAfterValue = 4u,
  };

  void fail(JsonWriteError err) noexcept {
    if (error_ == JsonWriteError::None) error_ = err;
  }

  [[nodiscard]] bool begin_value() {
    if (!ok()) return false;
    if (stack_.empty()) {
      if (has_root_) {
        fail(JsonWriteError::InvalidState);
        return false;
      }
      has_root_ = true;
      return true;
    }
    FrameState& top = stack_.back();
    if (top == FrameState::ObjectExpectValue) {
      top = FrameState::ObjectAfterValue;
      return true;
    }
    if (top == FrameState::ArrayStart) {
      top = FrameState::ArrayAfterValue;
      return true;
    }
    if (top == FrameState::ArrayAfterValue) {
      return push_char(',');
    }
    fail(JsonWriteError::InvalidState);
    return false;
  }

  [[nodiscard]] bool push_char(char c) {
    if (!ok()) return false;
    if (buf_.size() + 1u > max_bytes_) {
      fail(JsonWriteError::CapacityExceeded);
      return false;
    }
    buf_.push_back(c);
    return true;
  }

  [[nodiscard]] bool append_raw(std::string_view sv) {
    if (!ok()) return false;
    if (sv.size() > max_bytes_ - buf_.size()) {
      fail(JsonWriteError::CapacityExceeded);
      return false;
    }
    buf_.append(sv);
    return true;
  }

  [[nodiscard]] bool write_escaped_string(std::string_view s) {
    static constexpr char kHex[] = "0123456789abcdef";
    if (!push_char('"')) return false;
    size_t run_start = 0u;
    for (size_t i = 0u; i < s.size(); ++i) {
      const auto ch = static_cast<unsigned char>(s[i]);
      if (ch >= 0x20u && ch != '"' && ch != '\\') continue;
      if (i > run_start) {
        if (!append_raw(s.substr(run_start, i - run_start))) return false;
      }
      if (ch == '"') {
        if (!append_raw("\\\"")) return false;
      } else if (ch == '\\') {
        if (!append_raw("\\\\")) return false;
      } else if (ch == '\b') {
        if (!append_raw("\\b")) return false;
      } else if (ch == '\f') {
        if (!append_raw("\\f")) return false;
      } else if (ch == '\n') {
        if (!append_raw("\\n")) return false;
      } else if (ch == '\r') {
        if (!append_raw("\\r")) return false;
      } else if (ch == '\t') {
        if (!append_raw("\\t")) return false;
      } else {
        const char esc[6] = {'\\', 'u', '0', '0', kHex[(ch >> 4u) & 0xFu], kHex[ch & 0xFu]};
        if (!append_raw(std::string_view(esc, 6u))) return false;
      }
      run_start = i + 1u;
    }
    if (run_start < s.size()) {
      if (!append_raw(s.substr(run_start))) return false;
    }
    return push_char('"');
  }

  std::string buf_;
  std::vector<FrameState> stack_;
  size_t max_bytes_ = MAX_ADAPTIVE_CARD_BYTES;
  JsonWriteError error_ = JsonWriteError::None;
  bool has_root_ = false;
};

}  // namespace nve::widgets_windows
